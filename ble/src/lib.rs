//! A small Bluetooth Low Energy stack in the peripheral role: one phone
//! connects, writes requests, and receives the responses as notifications.
//! Without a connection the badge can also scan for devices nearby, or share a
//! clock with other badges.
//!
//! - `advertising` sends advertisements until a phone connects.
//! - `beacon` is what badges send to each other.
//! - `link` is the link layer of a connection: connection events, channel
//!   hopping, acknowledgments and LL control PDUs.
//! - `l2cap` splits messages into packets and joins them again.
//! - `gatt` offers a service with two characteristics, one for requests and one
//!   for responses. Only a phone that is paired may use it.
//! - `pairing` makes a common key with a new phone, `bonds` keeps it, and
//!   `cipher` encrypts the packets with it.
//!
//! The stack runs in the radio's interrupt. The driver, an implementation of
//! `Radio`, calls `sent`, `received` and `alarm_fired` from there. The main loop
//! uses the other methods of `Ble` and has to mask that interrupt meanwhile.
//!
//! "Core" in the comments is the Bluetooth Core Specification, with the section
//! numbers of version 6.0:
//! <https://www.bluetooth.com/specifications/specs/core60-html/>
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

mod advertising;
mod beacon;
mod bonds;
mod cipher;
mod crypto;
mod gatt;
mod l2cap;
mod link;
mod pairing;
mod queue;
mod radio;

use advertising::Advertising;
use bonds::Bonds;
use crypto::Address;
use l2cap::L2cap;
use link::Connection;
use queue::Queue;
use radio::ADVERTISING_CHANNELS;

pub use beacon::{BEACON_DATA, Beacon};
pub use bonds::BONDS_LEN;
pub use cipher::MAX_SEALED;
pub use gatt::PACKET;
pub use pairing::{KeyPair, KeyResult, KeyTask};
pub use radio::{Block, Channel, Radio, Time};

/// How long a scan stays on each advertising channel.
const SCAN_TIME: u32 = 150 * radio::MILLISECOND;
/// Core Vol 3 Part C Appendix A: `TGAP(private_addr_int)`.
const ADDRESS_LIFETIME: u32 = 15 * 60_000 * radio::MILLISECOND;

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Off,
    /// Collects advertisements for `heard`.
    Scan,
    /// Lets phones connect that are paired. Off, if there are none.
    Paired,
    /// Lets any phone connect and pair.
    Pairing,
    /// Sends the beacon from `set_beacon`, and collects others for
    /// `heard_beacon`.
    Together,
}

/// Address and signal strength of an advertisement from another device.
#[derive(Clone, Copy)]
pub struct Advert {
    pub address: [u8; 6],
    pub rssi: i8,
}

#[expect(clippy::large_enum_variant, reason = "there is no heap, and only one state")]
enum State {
    Off,
    Scanning {
        channel: usize,
    },
    Advertising(Advertising),
    Together,
    Connected(Connection),
    /// The badge stays silent until the main loop has seen the disconnect.
    /// Otherwise a new phone could inherit the permissions of the old one.
    Ended,
}

pub struct Ble {
    /// The address for now, and since when it is used.
    address: Option<(Address, Time)>,
    /// What to do when there is no connection.
    mode: Mode,
    state: State,
    /// What `link_change` reported last.
    was_encrypted: bool,
    l2cap: L2cap,
    adverts: Queue<Advert, 16>,
    /// The beacon to send, and when it was set.
    beacon: (Beacon, Time),
    /// The addresses and beacons of other badges, and when they arrived.
    beacons: Queue<([u8; 6], Beacon, Time), 8>,
}

impl Ble {
    pub const fn new() -> Self {
        Self {
            address: None,
            mode: Mode::Off,
            state: State::Off,
            was_encrypted: false,
            l2cap: L2cap::new(),
            adverts: Queue::new(Advert { address: [0; 6], rssi: 0 }),
            beacon: (Beacon::EMPTY, Time(0)),
            beacons: Queue::new(([0; 6], Beacon::EMPTY, Time(0))),
        }
    }

    /// Has to be called first. `unique` are six bytes that no other device has.
    /// `bonds` is what `changed_bonds` returned last, before the badge was
    /// switched off.
    pub fn restore(&mut self, radio: &mut impl Radio, mut unique: [u8; 6], bonds: Option<&[u8; BONDS_LEN]>) {
        // A static device address, Core Vol 6 Part B 1.3.2.1.
        unique[5] |= 0xC0;
        let pairing = &mut self.l2cap.pairing;
        pairing.identity_address = Address { is_random: true, bytes: unique };
        if let Some(bonds) = bonds {
            pairing.bonds = Bonds::from_bytes(bonds);
        } else {
            pairing.bonds.identity_key = radio.random();
            pairing.have_bonds_changed = true;
        }
    }

    /// The keys, whenever they have to be stored. They are secret.
    pub fn changed_bonds(&mut self) -> Option<[u8; BONDS_LEN]> {
        let pairing = &mut self.l2cap.pairing;
        core::mem::take(&mut pairing.have_bonds_changed).then(|| pairing.bonds.to_bytes())
    }

    /// The mode applies once there is no connection. Only a phone that has not
    /// finished pairing is disconnected when `Mode::Pairing` ends.
    pub fn set_mode(&mut self, radio: &mut impl Radio, mode: Mode) {
        self.mode = mode;
        self.l2cap.pairing.is_allowed = mode == Mode::Pairing;
        if mode != Mode::Pairing && self.is_connected() && !self.is_encrypted() {
            self.end(radio);
        }
        if !matches!(self.state, State::Connected(_) | State::Ended) {
            self.start(radio);
        }
    }

    /// Drops the connection without telling the phone, which notices after its
    /// supervision timeout.
    pub fn disconnect(&mut self, radio: &mut impl Radio) {
        if self.is_connected() {
            self.end(radio);
        }
    }

    /// Reports whether a paired phone has connected (true) or disconnected (false)
    /// since the last call. After a disconnect, the next phone can only connect
    /// once this was called.
    pub fn link_change(&mut self, radio: &mut impl Radio) -> Option<bool> {
        let is_encrypted = self.is_encrypted();
        if matches!(self.state, State::Ended) {
            self.start(radio);
        }
        let has_changed = core::mem::replace(&mut self.was_encrypted, is_encrypted) != is_encrypted;
        has_changed.then_some(is_encrypted)
    }

    /// The charge in percent, for systems that show it.
    pub fn set_battery_level(&mut self, percent: u8) {
        self.l2cap.gatt.battery_level = percent;
    }

    /// The two digits in the name that phones see, while any may connect.
    pub fn pairing_number(&self) -> Option<u8> {
        match &self.state {
            State::Advertising(advertising) if self.mode == Mode::Pairing => {
                Some(advertising::number(advertising.address))
            }
            _ => None,
        }
    }

    /// Six digits, as long as the user has to compare them with the ones on the
    /// phone.
    pub fn pairing_code(&self) -> Option<u32> {
        self.l2cap.pairing.code()
    }

    /// Passes on the user's answer.
    pub fn confirm_pairing(&mut self, radio: &impl Radio, are_same: bool) {
        self.l2cap.pairing.answer(radio, &mut self.l2cap.outgoing, are_same);
    }

    /// Work for the main loop, which must not mask the interrupt meanwhile.
    pub fn take_key_task(&mut self) -> Option<KeyTask> {
        self.l2cap.pairing.take_key_task()
    }

    pub fn finish_key_task(&mut self, radio: &mut impl Radio, result: KeyResult) {
        self.l2cap.pairing.finish_key_task(radio, &mut self.l2cap.outgoing, result);
        if self.mode == Mode::Pairing && matches!(self.state, State::Off) {
            self.start(radio);
        }
    }

    pub fn is_connected(&self) -> bool {
        matches!(self.state, State::Connected(_))
    }

    fn is_encrypted(&self) -> bool {
        matches!(&self.state, State::Connected(connection) if connection.is_encrypted())
    }

    /// The next request, or `None` while there is no room for its response.
    pub fn receive(&mut self) -> Option<[u8; PACKET]> {
        self.l2cap.next_request()
    }

    pub fn send(&mut self, response: &[u8]) {
        self.l2cap.send_response(response);
    }

    /// Whether the phone has received every response, or is gone.
    pub fn is_done(&self) -> bool {
        !self.is_connected() || self.l2cap.is_all_acknowledged()
    }

    /// The next advertisement that was received while scanning.
    pub fn heard(&mut self) -> Option<Advert> {
        self.adverts.pop()
    }

    /// Replaces the beacon for `Mode::Together`. Its time is the one now.
    pub fn set_beacon(&mut self, radio: &impl Radio, beacon: Beacon) {
        self.beacon = (beacon, radio.now());
    }

    /// The next beacon of another badge, with the time that it has now, and the
    /// address of that badge.
    pub fn heard_beacon(&mut self, radio: &impl Radio) -> Option<([u8; 6], Beacon)> {
        let (address, beacon, at) = self.beacons.pop()?;
        Some((address, beacon.after(at, radio.now())))
    }

    /// A packet was sent, which ended at `at`.
    pub fn sent(&mut self, radio: &mut impl Radio, at: Time) {
        match &mut self.state {
            State::Advertising(advertising) => advertising.sent(radio, at),
            State::Connected(connection) => {
                if !connection.sent(radio, &mut self.l2cap, at) {
                    self.end(radio);
                }
            }
            State::Together => beacon::listen(radio),
            State::Off | State::Ended | State::Scanning { .. } => radio.stop(),
        }
    }

    /// A packet arrived, which ended at `at`. `pdu` is `None` if its CRC was
    /// wrong.
    pub fn received(&mut self, radio: &mut impl Radio, at: Time, pdu: Option<&[u8]>, rssi: i8) {
        match &mut self.state {
            State::Off | State::Ended => radio.stop(),
            State::Scanning { channel } => {
                if let Some(advert) = pdu.and_then(|pdu| parse_advert(pdu, rssi)) {
                    self.adverts.push(advert);
                }
                radio.start_listening(Channel::advertising(*channel));
            }
            State::Together => {
                if let Some((address, beacon)) = pdu.and_then(Beacon::parse) {
                    self.beacons.push((address, beacon, at));
                }
                beacon::listen(radio);
            }
            State::Advertising(advertising) => {
                let bonds = &self.l2cap.pairing.bonds;
                let is_paired = |radio: &_, phone| bonds.find(radio, phone).is_some();
                let own = advertising.address;
                if let Some((connection, phone)) = advertising.received(radio, at, pdu, is_paired) {
                    self.l2cap.reset([phone, own]);
                    self.state = State::Connected(connection);
                }
            }
            State::Connected(connection) => {
                if !connection.received(radio, &mut self.l2cap, at, pdu) {
                    self.end(radio);
                }
            }
        }
    }

    /// The time given to `Radio::set_alarm` has come.
    pub fn alarm_fired(&mut self, radio: &mut impl Radio) {
        // Checked in a connection too, because the age wraps around. Other badges in
        // `Mode::Together` know this one by its address.
        let is_address_old = !matches!(self.state, State::Together)
            && self.address.is_some_and(|(_, since)| radio.now().since(since) > ADDRESS_LIFETIME);
        if is_address_old {
            self.address = None;
        }
        match &mut self.state {
            State::Off | State::Ended => {}
            State::Scanning { channel } => {
                *channel = (*channel + 1) % ADVERTISING_CHANNELS.len();
                radio.start_listening(Channel::advertising(*channel));
                radio.set_alarm(radio.now().plus(SCAN_TIME));
            }
            State::Together => {
                let sender = self.own_address(radio);
                let (beacon, set_at) = self.beacon;
                beacon.after(set_at, radio.now()).send(radio, sender);
                beacon::schedule(radio);
            }
            State::Advertising(advertising) => {
                advertising.alarm_fired(radio);
                if is_address_old {
                    self.start(radio);
                }
            }
            State::Connected(connection) => {
                if !connection.alarm_fired(radio, &mut self.l2cap) {
                    self.end(radio);
                }
            }
        }
    }

    fn end(&mut self, radio: &mut impl Radio) {
        radio.off();
        self.l2cap.pairing.start_over();
        self.state = State::Ended;
    }

    fn start(&mut self, radio: &mut impl Radio) {
        radio.stop();
        if matches!(self.state, State::Together) {
            self.address = None;
        }
        let pairing = &self.l2cap.pairing;
        self.state = match self.mode {
            Mode::Paired if !pairing.bonds.is_empty() => self.advertise(radio),
            Mode::Pairing if pairing.is_ready() => self.advertise(radio),
            Mode::Off | Mode::Paired | Mode::Pairing => {
                radio.off();
                // The clock stops, so the age of the address is not known later.
                self.address = None;
                State::Off
            }
            Mode::Scan => {
                radio.start_listening(Channel::advertising(0));
                radio.set_alarm(radio.now().plus(SCAN_TIME));
                State::Scanning { channel: 0 }
            }
            Mode::Together => {
                self.beacons.clear();
                beacon::listen(radio);
                beacon::schedule(radio);
                State::Together
            }
        }
    }

    fn own_address(&mut self, radio: &mut impl Radio) -> Address {
        let identity_key = self.l2cap.pairing.bonds.identity_key;
        self.address.get_or_insert_with(|| (Address::private(radio, &identity_key), radio.now())).0
    }

    fn advertise(&mut self, radio: &mut impl Radio) -> State {
        let address = self.own_address(radio);
        State::Advertising(Advertising::start(radio, address, self.mode == Mode::Pairing))
    }
}

impl Default for Ble {
    fn default() -> Self {
        Self::new()
    }
}

fn parse_advert(pdu: &[u8], rssi: i8) -> Option<Advert> {
    const ADV_IND: u8 = 0;
    const ADV_DIRECT_IND: u8 = 1;
    const ADV_NONCONN_IND: u8 = 2;
    const SCAN_RSP: u8 = 4;
    const ADV_SCAN_IND: u8 = 6;
    let (header, payload) = pdu.split_first_chunk::<2>()?;
    let is_advert =
        matches!(header[0] & 0x0F, ADV_IND | ADV_DIRECT_IND | ADV_NONCONN_IND | SCAN_RSP | ADV_SCAN_IND);
    // The payload of all of these starts with the sender's address.
    let address = *payload.first_chunk()?;
    is_advert.then_some(Advert { address, rssi })
}
