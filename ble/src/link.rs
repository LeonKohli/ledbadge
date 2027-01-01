mod control;

use crate::cipher::{Cipher, MAX_SEALED};
use crate::l2cap::{L2cap, MAX_PAYLOAD};
use crate::radio::{Channel, MARGIN, MICROSECOND, Radio, T_IFS, Time, airtime};

/// The unit of the times that the phone sends.
const INTERVAL_UNIT: u32 = 1250 * MICROSECOND;

/// How early the receiver is turned on before a packet can arrive.
const RX_WARMUP: u32 = 200 * MICROSECOND;
/// Time for one more packet and its reply, and to prepare for the next event.
const EXCHANGE: u32 = 2 * (T_IFS + airtime(MAX_SEALED) + MARGIN) + RX_WARMUP;

const DATA_CHANNELS: u8 = 37;

/// Without the Data Length Update procedure, no payload is longer than this.
const DEFAULT_MAX_PAYLOAD: usize = 27;

/// The first header byte of a data packet, Core Vol 6 Part B 2.4: the LLID, the
/// sequence number (SN), the next expected sequence number (NESN) and whether
/// the sender has more data (MD).
pub const LLID_MASK: u8 = 0b11;
const NESN_SHIFT: u8 = 2;
const SN_SHIFT: u8 = 3;
const MD: u8 = 1 << 4;

/// What a packet contains. An empty packet is a continuation.
pub enum Llid {
    Continuation = 0b01,
    Start = 0b10,
    Control = 0b11,
}

impl Llid {
    fn from_header(header: u8) -> Option<Self> {
        match header & LLID_MASK {
            0b01 => Some(Self::Continuation),
            0b10 => Some(Self::Start),
            0b11 => Some(Self::Control),
            _ => None,
        }
    }
}

/// The badge has sent everything that is not encrypted.
pub const LL_START_ENC_REQ: u8 = 0x05;

#[derive(Clone, Copy)]
struct Timing {
    interval: u32,
    supervision_timeout: u32,
    /// How much later than expected the phone may start. Zero once its first
    /// packet has shown when the events really start.
    transmit_window: u32,
}

/// Every event is on another channel, chosen by Channel Selection algorithm #1,
/// Core Vol 6 Part B 4.5.8.2.
struct ChannelSelection {
    /// A bit for each channel that may be used.
    map: u64,
    hop_increment: u8,
    unmapped_channel: u8,
}

impl ChannelSelection {
    fn advance(&mut self) {
        self.unmapped_channel = (self.unmapped_channel + self.hop_increment) % DATA_CHANNELS;
    }

    fn channel(&self) -> u8 {
        let is_used = |channel: &u8| self.map >> channel & 1 != 0;
        if is_used(&self.unmapped_channel) {
            return self.unmapped_channel;
        }
        let remapping_index = u32::from(self.unmapped_channel) % self.map.count_ones();
        (0..DATA_CHANNELS).filter(is_used).nth(remapping_index as usize).unwrap_or(self.unmapped_channel)
    }
}

enum Update {
    ChannelMap(u64),
    /// The new timing and the offset of its transmit window.
    Timing(Timing, u32),
}

/// An update that phone and badge both apply at the same event, the instant,
/// Core Vol 6 Part B 5.1.1 and 5.1.2.
struct PendingUpdate {
    instant: u16,
    update: Update,
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    /// Until shortly before the next event.
    Waiting,
    /// Listening for the first packet of an event.
    Searching,
    /// Listening for a further packet.
    Listening,
    Replying {
        is_more_expected: bool,
    },
}

/// The peripheral's side of a connection, Core Vol 6 Part B 4.5. At regular
/// intervals the phone starts a connection event. In it phone and badge take
/// turns sending, until neither has more data.
pub struct Connection {
    access_address: u32,
    crc_init: u32,
    channels: ChannelSelection,
    timing: Timing,
    /// Worst error of both clocks together, in ppm.
    clock_accuracy: u32,
    pending_update: Option<PendingUpdate>,

    phase: Phase,
    event_counter: u16,
    /// The anchor point, which is the start, of the current or next event. An
    /// estimate, until the phone's first packet arrives.
    anchor: Time,
    /// The anchor point of the last event in which the phone was heard.
    last_anchor: Time,
    opened_at: Time,
    /// The phone was heard at least once.
    is_established: bool,
    is_closing: bool,
    has_requested_interval: bool,

    /// One bit each, Core Vol 6 Part B 4.5.9: the number of the packet that the
    /// badge sends, and of the one it expects.
    transmit_seq_num: u8,
    next_expected_seq_num: u8,
    /// The longest payload that the phone accepts.
    max_payload: usize,
    /// Once the phone has started to encrypt.
    cipher: Option<Cipher>,
}

impl Connection {
    /// Only a paired phone can encrypt.
    pub fn is_encrypted(&self) -> bool {
        self.cipher.as_ref().is_some_and(|cipher| cipher.is_sending)
    }

    /// Returns false once the connection has ended.
    #[must_use]
    pub fn alarm_fired(&mut self, radio: &mut impl Radio, l2cap: &mut L2cap) -> bool {
        if self.phase != Phase::Waiting {
            return self.end_event(radio, l2cap);
        }
        self.phase = Phase::Searching;
        radio.start_listening(Channel {
            index: self.channels.channel(),
            access_address: self.access_address,
            crc_init: self.crc_init,
        });
        let latest = self.anchor.plus(self.timing.transmit_window + self.window_widening());
        radio.set_alarm(latest.plus(airtime(MAX_SEALED) + MARGIN));
        true
    }

    /// Returns false once the connection has ended.
    #[must_use]
    pub fn received(
        &mut self,
        radio: &mut impl Radio,
        l2cap: &mut L2cap,
        at: Time,
        pdu: Option<&[u8]>,
    ) -> bool {
        let Some((&[header, _], payload)) = pdu.and_then(|pdu| pdu.split_first_chunk::<2>()) else {
            // A packet that is not acknowledged is sent again in the next event.
            return self.end_event(radio, l2cap);
        };
        if self.phase == Phase::Searching {
            self.is_established = true;
            self.anchor = at.minus(airtime(payload.len()));
            self.last_anchor = self.anchor;
            self.timing.transmit_window = 0;
        }

        let nesn = header >> NESN_SHIFT & 1;
        if nesn != self.transmit_seq_num {
            self.transmit_seq_num ^= 1;
            if l2cap.acknowledged()
                && let Some(cipher) = self.cipher.as_mut().filter(|cipher| cipher.is_sending)
            {
                cipher.acknowledged();
            }
        }
        let sn = header >> SN_SHIFT & 1;
        let is_new = sn == self.next_expected_seq_num;
        // Without room, the packet is not acknowledged and the phone repeats it.
        let is_accepted = is_new && (payload.is_empty() || l2cap.has_room());
        if is_accepted {
            self.next_expected_seq_num ^= 1;
        }

        self.reply(radio, l2cap, at, header & MD != 0);
        // The reply had to be ready within `T_IFS`. The rest can take longer.
        if !is_accepted || payload.is_empty() {
            return true;
        }
        let mut opened = [0; MAX_PAYLOAD];
        let payload = match &mut self.cipher {
            Some(cipher) => match cipher.open(radio, header, payload, &mut opened) {
                Some(payload) => payload,
                None => return false,
            },
            None => payload,
        };
        match Llid::from_header(header) {
            Some(Llid::Control) => return self.control(radio, l2cap, payload),
            Some(Llid::Start) => l2cap.receive_fragment(radio, payload, true),
            Some(Llid::Continuation) => l2cap.receive_fragment(radio, payload, false),
            None => {}
        }
        true
    }

    /// Returns false once the connection has ended.
    #[must_use]
    pub fn sent(&mut self, radio: &mut impl Radio, l2cap: &mut L2cap, at: Time) -> bool {
        if self.is_closing {
            return false;
        }
        let next_event = self.anchor.plus(self.timing.interval).minus(self.window_widening());
        let is_more_expected = matches!(self.phase, Phase::Replying { is_more_expected: true });
        if !is_more_expected || !next_event.is_after(at.plus(EXCHANGE)) {
            return self.end_event(radio, l2cap);
        }
        self.phase = Phase::Listening;
        radio.keep_listening();
        radio.set_alarm(at.plus(T_IFS + airtime(MAX_SEALED) + MARGIN));
        true
    }

    fn reply(&mut self, radio: &mut impl Radio, l2cap: &mut L2cap, at: Time, has_phone_more: bool) {
        let fragment = l2cap.next_fragment(self.max_payload);
        let header = fragment.llid as u8
            | self.next_expected_seq_num << NESN_SHIFT
            | self.transmit_seq_num << SN_SHIFT
            | if fragment.is_more_waiting { MD } else { 0 };
        self.phase = Phase::Replying { is_more_expected: has_phone_more || fragment.is_more_waiting };
        let mut sealed = [0; MAX_SEALED];
        let payload = match &self.cipher {
            Some(cipher) if cipher.is_sending && !fragment.payload.is_empty() => {
                cipher.seal(radio, header, fragment.payload, &mut sealed)
            }
            _ => fragment.payload,
        };
        let len = payload.len();
        radio.reply([header, len as u8], payload);
        radio.set_alarm(at.plus(T_IFS + airtime(len) + MARGIN));
    }

    /// How far the two clocks can have drifted apart since the phone was heard,
    /// Core Vol 6 Part B 4.2.4.
    fn window_widening(&self) -> u32 {
        /// Of both clocks together.
        const JITTER: u32 = 32 * MICROSECOND;
        self.anchor.since(self.last_anchor) / 1000 * self.clock_accuracy / 1000 + JITTER
    }
}
