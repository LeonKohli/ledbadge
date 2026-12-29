use crate::crypto::Address;
use crate::gatt::{DEVICE_NAME, SERVICE_UUID};
use crate::link::Connection;
use crate::radio::{
    ADVERTISING_CHANNELS, Channel, MARGIN, MICROSECOND, MILLISECOND, Radio, T_IFS, Time, airtime,
};

/// Apple's devices expect exactly these intervals, first the fast one for a while and
/// then a slow one: <https://developer.apple.com/library/archive/qa/qa1931/_index.html>
const FAST_INTERVAL: u32 = 20 * MILLISECOND;
/// Longer ones save little next to the LEDs, but where many devices send, a computer
/// then hardly finds the badge.
const SLOW_INTERVAL: u32 = 152_500 * MICROSECOND;
const FAST_TIME: u32 = 30_000 * MILLISECOND;

/// PDU types, the lower four bits of the header, Core Vol 6 Part B 2.3.
const ADV_IND: u8 = 0;
const SCAN_REQ: u8 = 3;
const SCAN_RSP: u8 = 4;
const CONNECT_IND: u8 = 5;
/// The address of the sender or receiver is a random one.
const TX_ADD: u8 = 0x40;
const RX_ADD: u8 = 0x80;

const ADDRESS_LEN: usize = 6;
const CONNECT_IND_LEN: usize = 34;
const DATA_LEN: usize = 3 + 2 + SERVICE_UUID.len() + 2 + DEVICE_NAME.len();
const _: () = assert!(DATA_LEN <= 31);

const FLAGS: u8 = 0x01;
const COMPLETE_LOCAL_NAME: u8 = 0x09;
const COMPLETE_LIST_OF_128_BIT_UUIDS: u8 = 0x07;
const GENERAL_DISCOVERABLE: u8 = 0x02;
const BR_EDR_NOT_SUPPORTED: u8 = 0x04;

/// A list of [length, type, value], Core Vol 3 Part C 11. It uses all 31 bytes that
/// an advertisement can have. Nothing is left for the answer to a scan request,
/// which macOS does not send to a private address.
fn advertising_data(flags: u8, name: [u8; DEVICE_NAME.len()]) -> [u8; DATA_LEN] {
    let mut data = [0; DATA_LEN];
    let (flags_part, rest) = data.split_at_mut(3);
    let (service_part, name_part) = rest.split_at_mut(2 + SERVICE_UUID.len());
    flags_part.copy_from_slice(&[2, FLAGS, flags]);
    service_part[0] = 1 + SERVICE_UUID.len() as u8;
    service_part[1] = COMPLETE_LIST_OF_128_BIT_UUIDS;
    service_part.split_at_mut(2).1.copy_from_slice(&SERVICE_UUID);
    name_part[0] = 1 + DEVICE_NAME.len() as u8;
    name_part[1] = COMPLETE_LOCAL_NAME;
    name_part.split_at_mut(2).1.copy_from_slice(&name);
    data
}

/// Tells badges apart that are open to all at the same time. Two digits, which
/// change with the address.
pub fn number(address: Address) -> u8 {
    address.bytes[0] % 100
}

/// As long as `DEVICE_NAME`, which has just enough room.
fn numbered_name(address: Address) -> [u8; DEVICE_NAME.len()] {
    let number = number(address);
    let mut name = *b"badge 00";
    name[6] += number / 10;
    name[7] += number % 10;
    name
}

enum Phase {
    /// Until the next advertising event.
    Pause,
    /// The advertisement is being sent, or a reply to it may follow.
    Advertising,
    SendingScanResponse,
}

/// The advertising state, Core Vol 6 Part B 4.4.2. In every advertising event
/// the badge sends its advertisement once on each of the three channels.
pub struct Advertising {
    pub address: Address,
    is_open_to_all: bool,
    phase: Phase,
    /// Index into `ADVERTISING_CHANNELS`.
    channel: usize,
    /// The interval counts from the start of an advertising event.
    event_at: Time,
    began_at: Time,
    is_fast: bool,
}

impl Advertising {
    /// Without `is_open_to_all`, only paired phones will be able to connect.
    pub fn start(radio: &mut impl Radio, address: Address, is_open_to_all: bool) -> Self {
        let now = radio.now();
        radio.set_alarm(now.plus(MILLISECOND));
        Self {
            address,
            is_open_to_all,
            phase: Phase::Pause,
            channel: 0,
            event_at: now,
            began_at: now,
            is_fast: true,
        }
    }

    pub fn alarm_fired(&mut self, radio: &mut impl Radio) {
        match self.phase {
            Phase::Pause => {
                self.event_at = radio.now();
                self.advertise(radio);
            }
            Phase::Advertising | Phase::SendingScanResponse => self.next_channel(radio),
        }
    }

    pub fn sent(&mut self, radio: &mut impl Radio, at: Time) {
        match self.phase {
            Phase::Advertising => {
                radio.keep_listening();
                radio.set_alarm(at.plus(T_IFS + airtime(CONNECT_IND_LEN) + MARGIN));
            }
            Phase::Pause | Phase::SendingScanResponse => self.next_channel(radio),
        }
    }

    /// Returns the new connection and the address of the phone if the packet was a
    /// valid `CONNECT_IND`. `is_paired` tells whether the phone with an address is.
    pub fn received<R: Radio>(
        &mut self,
        radio: &mut R,
        at: Time,
        pdu: Option<&[u8]>,
        is_paired: impl FnOnce(&R, Address) -> bool,
    ) -> Option<(Connection, Address)> {
        let Some((pdu_type, phone, payload)) = pdu.and_then(|pdu| self.addressed_to_us(pdu)) else {
            self.next_channel(radio);
            return None;
        };
        match pdu_type {
            SCAN_REQ => {
                self.phase = Phase::SendingScanResponse;
                self.send(SCAN_RSP, &[], |header, payload| radio.reply(header, payload));
                radio.set_alarm(at.plus(T_IFS + airtime(ADDRESS_LEN) + MARGIN));
            }
            CONNECT_IND if self.is_open_to_all || is_paired(radio, phone) => {
                if let Some(connection) = Connection::open(radio, payload, at) {
                    return Some((connection, phone));
                }
                self.next_channel(radio);
            }
            _ => self.next_channel(radio),
        }
        None
    }

    fn advertise(&mut self, radio: &mut impl Radio) {
        self.phase = Phase::Advertising;
        let channel = Channel::advertising(self.channel);
        let (discoverable, name) = if self.is_open_to_all {
            (GENERAL_DISCOVERABLE, numbered_name(self.address))
        } else {
            (0, *DEVICE_NAME)
        };
        self.send(
            ADV_IND,
            &advertising_data(discoverable | BR_EDR_NOT_SUPPORTED, name),
            |header, payload| {
                radio.start_sending(channel, header, payload);
            },
        );
        // Only fires if the radio never reports the packet as sent.
        radio.set_alarm(radio.now().plus(2 * MILLISECOND));
    }

    fn next_channel(&mut self, radio: &mut impl Radio) {
        self.channel = (self.channel + 1) % ADVERTISING_CHANNELS.len();
        if self.channel > 0 {
            return self.advertise(radio);
        }
        radio.stop();
        self.phase = Phase::Pause;
        // While it is open to all, the user waits for a phone to find it.
        self.is_fast &= self.is_open_to_all || self.event_at.since(self.began_at) < FAST_TIME;
        let interval = if self.is_fast { FAST_INTERVAL } else { SLOW_INTERVAL };
        // A random delay of up to 8 ms keeps two badges from colliding again
        // and again, Core Vol 6 Part B 4.4.2.2.1.
        let delay = radio.now().0.wrapping_mul(0x9E37_79B1) >> 18;
        radio.set_alarm(self.event_at.plus(interval + delay));
    }

    /// Passes the header and payload of a PDU to `send`.
    fn send(&self, pdu_type: u8, data: &[u8], send: impl FnOnce([u8; 2], &[u8])) {
        let mut payload = [0; ADDRESS_LEN + DATA_LEN];
        let len = ADDRESS_LEN + data.len();
        payload[..ADDRESS_LEN].copy_from_slice(&self.address.bytes);
        payload[ADDRESS_LEN..len].copy_from_slice(data);
        send([pdu_type | TX_ADD, len as u8], &payload[..len]);
    }

    /// The type of a PDU, its sender, and what follows its two addresses, if the
    /// second is the badge's.
    fn addressed_to_us<'a>(&self, pdu: &'a [u8]) -> Option<(u8, Address, &'a [u8])> {
        let (header, payload) = pdu.split_first_chunk::<2>()?;
        let (&sender, payload) = payload.split_first_chunk::<ADDRESS_LEN>()?;
        let (receiver, rest) = payload.split_first_chunk::<ADDRESS_LEN>()?;
        let sender = Address { is_random: header[0] & TX_ADD != 0, bytes: sender };
        let is_ours = *receiver == self.address.bytes && header[0] & RX_ADD != 0;
        is_ours.then_some((header[0] & 0x0F, sender, rest))
    }
}
