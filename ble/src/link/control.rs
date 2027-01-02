//! The part of the link layer that has time, and therefore runs from flash, see
//! `firmware/board/badge.ld`: the start of a connection, the pauses between its
//! events, and the LL control procedures.

use super::{
    ChannelSelection, Connection, DEFAULT_MAX_PAYLOAD, INTERVAL_UNIT, LL_START_ENC_REQ, PendingUpdate, Phase,
    RX_WARMUP, Timing, Update,
};
use crate::cipher::{Cipher, MAX_SEALED, MIC_LEN};
use crate::l2cap::{L2cap, MAX_PAYLOAD};
use crate::radio::{MICROSECOND, MILLISECOND, Radio, Time, airtime};

/// More than enough time to encrypt the longest packet.
const PREPARATION: u32 = 400 * MICROSECOND;

const TIMEOUT_UNIT: u32 = 10 * MILLISECOND;

/// Worst error of the badge's own clock, in ppm.
const OWN_CLOCK_ACCURACY: u32 = 50;
/// Worst error of the phone's clock in ppm, by its SCA field, Core Vol 6
/// Part B 2.3.3.1.
const SLEEP_CLOCK_ACCURACY: [u32; 8] = [500, 250, 150, 100, 75, 50, 30, 20];

/// The first byte of an LL control PDU, Core Vol 6 Part B 2.4.2.
mod opcode {
    pub const LL_CONNECTION_UPDATE_IND: u8 = 0x00;
    pub const LL_CHANNEL_MAP_IND: u8 = 0x01;
    pub const LL_TERMINATE_IND: u8 = 0x02;
    pub const LL_ENC_REQ: u8 = 0x03;
    pub const LL_ENC_RSP: u8 = 0x04;
    pub const LL_START_ENC_RSP: u8 = 0x06;
    pub const LL_UNKNOWN_RSP: u8 = 0x07;
    pub const LL_FEATURE_REQ: u8 = 0x08;
    pub const LL_FEATURE_RSP: u8 = 0x09;
    pub const LL_VERSION_IND: u8 = 0x0C;
    pub const LL_REJECT_IND: u8 = 0x0D;
    pub const LL_REJECT_EXT_IND: u8 = 0x11;
    pub const LL_LENGTH_REQ: u8 = 0x14;
    pub const LL_LENGTH_RSP: u8 = 0x15;
}

/// How long a phone may stay without encrypting. It keeps others from connecting,
/// so only one that is pairing gets the time that its user needs to compare the
/// digits.
const MAX_UNENCRYPTED: u32 = 15_000 * MILLISECOND;
const MAX_PAIRING: u32 = 60_000 * MILLISECOND;

/// The optional features that the badge supports, Core Vol 6 Part B 4.6.
const LE_ENCRYPTION: u8 = 1 << 0;
const LE_DATA_PACKET_LENGTH_EXTENSION: u8 = 1 << 5;
/// Core Vol 1 Part F 2.6.
const PIN_OR_KEY_MISSING: u8 = 0x06;
/// Bluetooth 5.0, no registered company, subversion 0.
const VERSION: [u8; 6] = [opcode::LL_VERSION_IND, 0x09, 0xFF, 0xFF, 0, 0];

impl Timing {
    /// Parses the fields that `CONNECT_IND` and `LL_CONNECTION_UPDATE_IND` have
    /// in common. Also returns the offset of the transmit window.
    fn parse(fields: &[u8]) -> Option<(Self, u32)> {
        // Peripheral latency would allow the badge to skip events. It is
        // ignored, as the badge attends all of them.
        let &[window, offset, offset_high, interval, interval_high, _, _, timeout, timeout_high] =
            fields.first_chunk::<9>()?;
        let timing = Self {
            interval: u32::from(u16::from_le_bytes([interval, interval_high])) * INTERVAL_UNIT,
            supervision_timeout: u32::from(u16::from_le_bytes([timeout, timeout_high])) * TIMEOUT_UNIT,
            transmit_window: u32::from(window) * INTERVAL_UNIT,
        };
        let offset = u32::from(u16::from_le_bytes([offset, offset_high])) * INTERVAL_UNIT;
        // The limits of Core Vol 6 Part B 4.5.1 to 4.5.3: an interval of 7.5 ms
        // to 4 s and a timeout of up to 32 s.
        let is_allowed = (6 * INTERVAL_UNIT..=3200 * INTERVAL_UNIT).contains(&timing.interval)
            && timing.supervision_timeout > timing.interval
            && timing.supervision_timeout <= 3200 * TIMEOUT_UNIT
            && offset <= timing.interval;
        is_allowed.then_some((timing, offset))
    }
}

impl ChannelSelection {
    fn parse_map(map: [u8; 5]) -> Option<u64> {
        let [a, b, c, d, e] = map;
        let map = u64::from_le_bytes([a, b, c, d, e & 0x1F, 0, 0, 0]);
        (map.count_ones() >= 2).then_some(map)
    }
}

impl Connection {
    /// Opens a connection from the `CONNECT_IND` that ended at `at`. `fields` is
    /// its payload without the two addresses.
    #[inline(never)]
    pub fn open(radio: &mut impl Radio, fields: &[u8], at: Time) -> Option<Self> {
        /// Between a `CONNECT_IND` and the transmit window, on top of the offset.
        const TRANSMIT_WINDOW_DELAY: u32 = INTERVAL_UNIT;
        let (&[a, b, c, d, crc @ .., _, _, _, _, _, _, _, _, _], rest) = fields.split_first_chunk::<16>()?;
        let (map, rest) = rest.split_first_chunk::<5>()?;
        let hop_and_sca = rest.first()?;
        let (timing, offset) = Timing::parse(fields.get(7..)?)?;
        let mut connection = Self {
            access_address: u32::from_le_bytes([a, b, c, d]),
            crc_init: u32::from_le_bytes([crc[0], crc[1], crc[2], 0]),
            channels: ChannelSelection {
                map: ChannelSelection::parse_map(*map)?,
                hop_increment: hop_and_sca & 0x1F,
                unmapped_channel: 0,
            },
            timing,
            clock_accuracy: SLEEP_CLOCK_ACCURACY[usize::from(hop_and_sca >> 5)] + OWN_CLOCK_ACCURACY,
            pending_update: None,
            phase: Phase::Waiting,
            event_counter: 0,
            anchor: at.plus(TRANSMIT_WINDOW_DELAY + offset),
            last_anchor: at,
            opened_at: at,
            is_established: false,
            is_closing: false,
            has_requested_interval: false,
            transmit_seq_num: 0,
            next_expected_seq_num: 0,
            max_payload: DEFAULT_MAX_PAYLOAD,
            cipher: None,
        };
        connection.channels.advance();
        radio.stop();
        connection.wait_for_event(radio).then_some(connection)
    }

    /// Returns false once the connection has ended.
    #[inline(never)]
    pub(super) fn end_event(&mut self, radio: &mut impl Radio, l2cap: &mut L2cap) -> bool {
        radio.stop();
        let age = self.last_anchor.since(self.opened_at);
        let max_age = if l2cap.pairing.is_pairing() { MAX_PAIRING } else { MAX_UNENCRYPTED };
        if !self.is_encrypted() && age > max_age {
            return false;
        }
        let is_settled = self.is_established && age > 1000 * MILLISECOND;
        if !self.has_requested_interval && is_settled {
            self.has_requested_interval = l2cap.request_short_interval();
        }
        if !self.advance() || !self.wait_for_event(radio) {
            return false;
        }
        self.encrypt_ahead(radio, l2cap);
        true
    }

    /// Macs and iPhones ignore a reply that comes a little late. If it were encrypted only when it
    /// is sent, they would ignore every repetition too, until the connection is lost.
    fn encrypt_ahead(&mut self, radio: &impl Radio, l2cap: &L2cap) {
        let latest = self.listen_at().minus(PREPARATION);
        let Some(cipher) = self.cipher.as_mut().filter(|cipher| cipher.is_sending) else { return };
        for ((llid, payload), ahead) in l2cap.upcoming(self.max_payload).into_iter().flatten().zip(0..) {
            if !latest.is_after(radio.now()) {
                return;
            }
            cipher.prepare(radio, ahead, llid as u8, payload);
        }
    }

    /// Sets the alarm for the next event that can still be reached. Returns
    /// false if the phone has been silent for too long.
    fn wait_for_event(&mut self, radio: &mut impl Radio) -> bool {
        // Until the phone was heard, the limit is six intervals, Core Vol 6
        // Part B 4.5.2, and a small margin.
        let timeout = if self.is_established {
            self.timing.supervision_timeout
        } else {
            6 * self.timing.interval + 2 * INTERVAL_UNIT
        };
        self.phase = Phase::Waiting;
        loop {
            if self.anchor.is_after(self.last_anchor) && self.anchor.since(self.last_anchor) > timeout {
                return false;
            }
            let listen_at = self.listen_at();
            if listen_at.is_after(radio.now()) {
                radio.set_alarm(listen_at);
                return true;
            }
            if !self.advance() {
                return false;
            }
        }
    }

    /// When the receiver is turned on for the event at `anchor`.
    fn listen_at(&self) -> Time {
        self.anchor.minus(self.window_widening() + RX_WARMUP)
    }

    /// Moves on to the next event. Returns false if the instant of an update was
    /// missed, after which phone and badge no longer agree.
    fn advance(&mut self) -> bool {
        self.event_counter = self.event_counter.wrapping_add(1);
        self.anchor = self.anchor.plus(self.timing.interval);
        self.channels.advance();
        if let Some(pending) = self.pending_update.take_if(|pending| pending.instant == self.event_counter) {
            match pending.update {
                Update::ChannelMap(map) => self.channels.map = map,
                Update::Timing(timing, offset) => {
                    self.timing = timing;
                    self.anchor = self.anchor.plus(offset);
                }
            }
        }
        self.pending_update.as_ref().is_none_or(|pending| self.is_ahead(pending.instant))
    }

    fn is_ahead(&self, instant: u16) -> bool {
        instant.wrapping_sub(self.event_counter).cast_signed() > 0
    }

    /// Handles an LL control PDU. Returns false if the connection cannot go on.
    #[inline(never)]
    pub(super) fn control(&mut self, radio: &mut impl Radio, l2cap: &mut L2cap, pdu: &[u8]) -> bool {
        let Some((&opcode, data)) = pdu.split_first() else { return true };
        match opcode {
            // The connection ends once the acknowledgment has been sent.
            opcode::LL_TERMINATE_IND => self.is_closing = true,
            opcode::LL_CONNECTION_UPDATE_IND => {
                let Some((timing, offset)) = Timing::parse(data) else { return false };
                return self.update_at(data.get(9..), Update::Timing(timing, offset));
            }
            opcode::LL_CHANNEL_MAP_IND => {
                let map = data.first_chunk().copied();
                let Some(map) = map.and_then(ChannelSelection::parse_map) else { return false };
                return self.update_at(data.get(5..), Update::ChannelMap(map));
            }
            opcode::LL_FEATURE_REQ => {
                let common =
                    data.first().copied().unwrap_or(0) & (LE_ENCRYPTION | LE_DATA_PACKET_LENGTH_EXTENSION);
                l2cap.send_ll_control(&[opcode::LL_FEATURE_RSP, common, 0, 0, 0, 0, 0, 0, 0]);
            }
            opcode::LL_VERSION_IND => l2cap.send_ll_control(&VERSION),
            opcode::LL_LENGTH_REQ => self.update_data_length(l2cap, data),
            opcode::LL_ENC_REQ => return self.start_encryption(radio, l2cap, data),
            opcode::LL_START_ENC_RSP => {
                // Only the answer to `LL_START_ENC_REQ` is valid.
                let Some(cipher) = self.cipher.as_mut().filter(|_| l2cap.is_paused) else { return false };
                cipher.is_sending = true;
                l2cap.encrypted(radio, &[opcode::LL_START_ENC_RSP]);
            }
            opcode::LL_UNKNOWN_RSP | opcode::LL_REJECT_IND | opcode::LL_REJECT_EXT_IND => {}
            _ => l2cap.send_ll_control(&[opcode::LL_UNKNOWN_RSP, opcode]),
        }
        true
    }

    /// The Encryption Start procedure, Core Vol 6 Part B 5.1.3.1. The phone
    /// encrypts as soon as it receives `LL_START_ENC_REQ`, the badge with its
    /// answer to `LL_START_ENC_RSP`.
    fn start_encryption(&mut self, radio: &mut impl Radio, l2cap: &mut L2cap, data: &[u8]) -> bool {
        let Some((identifiers, data)) = data.split_first_chunk::<10>() else { return false };
        let Some((&phone_diversifier, data)) = data.split_first_chunk::<8>() else { return false };
        let Some(&phone_vector) = data.first_chunk::<4>() else { return false };
        if self.cipher.is_some() {
            return false;
        }
        let Some(key) = l2cap.pairing.long_term_key(radio, *identifiers) else {
            l2cap.send_ll_control(&[opcode::LL_REJECT_IND, PIN_OR_KEY_MISSING]);
            return true;
        };
        let [diversifier @ .., a, b, c, d, _, _, _, _] = radio.random();
        let vector = [a, b, c, d];
        let mut response = [opcode::LL_ENC_RSP; 13];
        response[1..9].copy_from_slice(&diversifier);
        response[9..].copy_from_slice(&vector);
        l2cap.send_ll_control(&response);
        l2cap.send_ll_control(&[LL_START_ENC_REQ]);
        self.cipher =
            Some(Cipher::new(radio, &key, [phone_diversifier, diversifier], [phone_vector, vector]));
        true
    }

    /// The Data Length Update procedure, Core Vol 6 Part B 5.1.9: each side
    /// names the longest packets, in bytes and microseconds, that it receives
    /// and that it sends.
    fn update_data_length(&mut self, l2cap: &mut L2cap, data: &[u8]) {
        if let Some(&[max_len, _, max_time, max_time_high]) = data.first_chunk::<4>() {
            let max_time = u32::from(u16::from_le_bytes([max_time, max_time_high])) * MICROSECOND;
            let fits = |len: &usize| airtime(*len + MIC_LEN) <= max_time;
            self.max_payload = (DEFAULT_MAX_PAYLOAD..=MAX_PAYLOAD.min(usize::from(max_len)))
                .rev()
                .find(fits)
                .unwrap_or(DEFAULT_MAX_PAYLOAD);
        }
        let [len, len_high] = (MAX_PAYLOAD as u16).to_le_bytes();
        let [time, time_high] = ((airtime(MAX_SEALED) / MICROSECOND) as u16).to_le_bytes();
        let limits = [len, len_high, time, time_high];
        let mut response = [opcode::LL_LENGTH_RSP; 9];
        response[1..5].copy_from_slice(&limits);
        response[5..].copy_from_slice(&limits);
        l2cap.send_ll_control(&response);
    }

    fn update_at(&mut self, instant: Option<&[u8]>, update: Update) -> bool {
        let Some(&instant) = instant.and_then(|instant| instant.first_chunk()) else { return false };
        let instant = u16::from_le_bytes(instant);
        self.pending_update = Some(PendingUpdate { instant, update });
        self.is_ahead(instant)
    }
}
