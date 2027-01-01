//! Runs the stack against a simulated phone and radio. The phone is written from
//! the specification, not from the stack. It checks channels, times and sequence
//! numbers strictly, and the radio can lose packets.
#![expect(clippy::large_stack_frames, reason = "a computer has enough stack")]
#![expect(clippy::expect_used, clippy::panic, clippy::unwrap_used, reason = "this is how a test fails")]

use aes::{
    Aes128,
    cipher::{BlockCipherEncrypt, KeyInit},
};
use badge_ble::{Beacon, Ble, Block, Channel, KeyPair, KeyResult, KeyTask, Mode, Radio, Time};
use ccm::aead::{Aead, Payload};
use cmac::Mac;
use std::{cell::Cell, collections::VecDeque};

type Ccm = ccm::Ccm<Aes128, ccm::consts::U4, ccm::consts::U13>;

const UNIQUE: [u8; 6] = [1, 2, 3, 4, 5, 6];
/// `UNIQUE` with the bits of a static address.
const IDENTITY_ADDRESS: [u8; 6] = [1, 2, 3, 4, 5, 0xC6];
const ADVERTISING_ACCESS_ADDRESS: u32 = 0x8E89_BED6;
const ACCESS_ADDRESS: u32 = 0x5065_1234;
const CRC_INIT: u32 = 0x00AB_CDEF;

const MICROSECOND: u32 = 2;
/// The unit of connection intervals and transmit windows.
const STEP: u32 = 1250 * MICROSECOND;
/// The time between a packet and the reply to it.
const T_IFS: u32 = 150 * MICROSECOND;
/// How long the badge takes at most to encrypt a block, with all the work around it.
const ENCRYPTION_TIME: u32 = 15 * MICROSECOND;
const SECOND: u32 = 1_000_000 * MICROSECOND;

fn airtime(len: usize) -> u32 {
    (len as u32 + 10) * 8 * MICROSECOND
}

/// What the badge's radio is doing.
#[derive(Clone, Debug, PartialEq)]
enum Doing {
    Nothing,
    Listening,
    Sending(Vec<u8>),
}

fn aes(key: &[u8; 16], block: [u8; 16]) -> [u8; 16] {
    let mut block = block.into();
    Aes128::new(key.into()).encrypt_block(&mut block);
    block.into()
}

fn aes_cmac(key: &[u8], message: &[u8]) -> [u8; 16] {
    let mut mac = cmac::Cmac::<Aes128>::new_from_slice(key).unwrap();
    mac.update(message);
    mac.finalize().into_bytes().into()
}

fn reversed(bytes: &[u8]) -> Vec<u8> {
    bytes.iter().rev().copied().collect()
}

struct Air {
    random: u8,
    now: u32,
    alarm: Option<u32>,
    channel: Option<Channel>,
    doing: Doing,
    /// How many blocks were encrypted since the last packet arrived.
    encryptions: Cell<u32>,
    /// The last reply had to be encrypted first, so it came late.
    was_late: bool,
    /// The phone ignores such replies.
    is_strict: bool,
}

impl Radio for Air {
    fn now(&self) -> Time {
        Time(self.now)
    }

    fn set_alarm(&mut self, at: Time) {
        self.alarm = Some(at.0);
    }

    fn start_sending(&mut self, channel: Channel, header: [u8; 2], payload: &[u8]) {
        self.channel = Some(channel);
        self.doing = Doing::Sending([&header, payload].concat());
    }

    fn start_listening(&mut self, channel: Channel) {
        self.channel = Some(channel);
        self.doing = Doing::Listening;
    }

    fn reply(&mut self, header: [u8; 2], payload: &[u8]) {
        assert_eq!(self.doing, Doing::Listening, "a reply without a packet before it");
        self.was_late = self.encryptions.get() > 0;
        self.doing = Doing::Sending([&header, payload].concat());
    }

    fn keep_listening(&mut self) {
        assert!(matches!(self.doing, Doing::Sending(_)));
        self.doing = Doing::Listening;
    }

    fn stop(&mut self) {
        self.doing = Doing::Nothing;
    }

    fn off(&mut self) {
        self.doing = Doing::Nothing;
        self.alarm = None;
    }

    fn encrypt(&self, key: &Block, block: &Block) -> Block {
        self.encryptions.set(self.encryptions.get() + 1);
        let bytes = |words: &Block| words.map(u32::to_le_bytes).as_flattened().try_into().unwrap();
        let encrypted = aes(&bytes(key), bytes(block));
        std::array::from_fn(|i| u32::from_le_bytes(*encrypted[i * 4..].first_chunk().unwrap()))
    }

    fn random(&mut self) -> [u8; 16] {
        self.random += 1;
        aes(&[7; 16], [self.random; 16])
    }
}

struct Badge {
    ble: Ble,
    air: Air,
}

impl Badge {
    /// Starts a second before the radio's clock wraps around.
    fn new(mode: Mode) -> Self {
        let now = SECOND.wrapping_neg();
        let air = Air {
            random: 0,
            now,
            alarm: None,
            channel: None,
            doing: Doing::Nothing,
            encryptions: Cell::new(0),
            was_late: false,
            is_strict: false,
        };
        let mut badge = Self { ble: Ble::new(), air };
        badge.ble.restore(&mut badge.air, UNIQUE, None);
        badge.ble.set_mode(&mut badge.air, mode);
        badge.calculate();
        badge
    }

    /// What the main loop does.
    fn calculate(&mut self) {
        while let Some(task) = self.ble.take_key_task() {
            let result = match task {
                KeyTask::Generate => {
                    let private = [0x77; 32];
                    let point =
                        p256::Sec1Point::from(p256::SecretKey::from_slice(&private).unwrap().public_key());
                    let public = [1, 33].map(|start| *point.as_bytes()[start..].first_chunk().unwrap());
                    KeyResult::Generated(KeyPair { private, public })
                }
                KeyTask::Combine { private, phone_public } => {
                    let private = p256::SecretKey::from_slice(&private).unwrap();
                    let point = [&[4], phone_public.as_flattened()].concat();
                    p256::PublicKey::from_sec1_bytes(&point).map_or(KeyResult::Failed, |public| {
                        let secret =
                            p256::ecdh::diffie_hellman(private.to_nonzero_scalar(), public.as_affine());
                        KeyResult::Combined((*secret.raw_secret_bytes()).into())
                    })
                }
            };
            self.ble.finish_key_task(&mut self.air, result);
        }
    }

    fn wait_until(&mut self, at: u32) {
        while let Some(alarm) = self.air.alarm
            && at.wrapping_sub(alarm).cast_signed() >= 0
        {
            if alarm.wrapping_sub(self.air.now).cast_signed() > 0 {
                self.air.now = alarm;
            }
            self.air.alarm = None;
            self.ble.alarm_fired(&mut self.air);
        }
        self.air.now = at;
    }

    /// The next packet that it sends by itself, within a second.
    fn next_sent(&mut self) -> Vec<u8> {
        let end = self.air.now.wrapping_add(SECOND);
        while end.wrapping_sub(self.air.now).cast_signed() > 0 {
            let alarm = self.air.alarm.expect("no alarm is set");
            self.wait_until(alarm);
            if let Doing::Sending(pdu) = &self.air.doing {
                return pdu.clone();
            }
        }
        panic!("it sent nothing");
    }

    fn finish_sending(&mut self, len: usize) {
        self.wait_until(self.air.now.wrapping_add(airtime(len)));
        let at = self.air.now();
        self.air.encryptions.set(0);
        self.ble.sent(&mut self.air, at);
        if self.air.doing == Doing::Nothing
            && let Some(alarm) = self.air.alarm
        {
            let ends_at = self.air.now.wrapping_add(self.air.encryptions.get() * ENCRYPTION_TIME);
            assert!(alarm.wrapping_sub(ends_at).cast_signed() > 0, "it encrypts when it should listen");
        }
    }

    /// Receives a packet that starts now. Returns the reply, once it is sent.
    fn hear(&mut self, pdu: &[u8], is_intact: bool) -> Option<Vec<u8>> {
        assert_eq!(self.air.doing, Doing::Listening);
        self.wait_until(self.air.now.wrapping_add(airtime(pdu.len() - 2)));
        assert_eq!(self.air.doing, Doing::Listening, "it gave up in the middle of a packet");
        let at = self.air.now();
        self.air.encryptions.set(0);
        self.ble.received(&mut self.air, at, is_intact.then_some(pdu), -50);
        let Doing::Sending(reply) = self.air.doing.clone() else { return None };
        self.wait_until(self.air.now.wrapping_add(T_IFS));
        self.finish_sending(reply.len() - 2);
        Some(reply)
    }
}

/// Decides which packets are lost.
struct Luck {
    state: u32,
    percent: u32,
}

impl Luck {
    fn is_lost(&mut self) -> bool {
        self.state = self.state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.state >> 16) % 100 < self.percent
    }
}

/// An encrypted connection, Core Vol 6 Part B 5.1.3.1 and Part E.
struct Session {
    long_term_key: [u8; 16],
    key: [u8; 16],
    vector: Vec<u8>,
    is_on: bool,
    sent: u32,
    received: u32,
}

impl Session {
    fn nonce(&self, number: u32, is_from_phone: bool) -> [u8; 13] {
        let direction = [u8::from(is_from_phone) << 7];
        [&number.to_le_bytes()[..], &direction, &self.vector].concat().try_into().unwrap()
    }

    fn seal(&self, header: u8, payload: &[u8]) -> Vec<u8> {
        let payload = Payload { msg: payload, aad: &[header & 0xE3] };
        Ccm::new(&self.key.into()).encrypt(&self.nonce(self.sent, true).into(), payload).unwrap()
    }

    fn open(&mut self, header: u8, sealed: &[u8]) -> Vec<u8> {
        let nonce = self.nonce(self.received, false);
        self.received += 1;
        let sealed = Payload { msg: sealed, aad: &[header & 0xE3] };
        Ccm::new(&self.key.into()).decrypt(&nonce.into(), sealed).expect("wrong integrity check")
    }
}

/// What a phone remembers of a badge that it is paired with.
#[derive(Debug)]
struct Bond {
    long_term_key: [u8; 16],
    identity_key: [u8; 16],
}

struct Phone {
    /// What it sends as its public key.
    public_key: Vec<u8>,
    /// Damages its proof that it knows the shared secret.
    has_wrong_check: bool,
    /// Its own address and the badge's.
    addresses: [[u8; 6]; 2],
    session: Option<Session>,
    luck: Luck,
    interval: u32,
    /// How much slower its clock is than the badge's, in millionths.
    drift: u32,
    event: u16,
    /// When this event starts, on the badge's clock.
    anchor: u32,
    channels: Vec<u8>,
    unmapped: u8,
    transmit_seq_num: bool,
    next_expected_seq_num: bool,
    max_len: usize,
    in_air: Option<Vec<u8>>,
    outgoing: VecDeque<Vec<u8>>,
    /// The last message, as far as it has come.
    message: Vec<u8>,
    /// Complete messages with their channel identifiers.
    messages: VecDeque<(u8, Vec<u8>)>,
}

/// The point that belongs to a private key of 32 equal bytes, uncompressed.
fn public_key(private: u8) -> Vec<u8> {
    let secret = p256::SecretKey::from_slice(&[private; 32]).unwrap();
    p256::Sec1Point::from(secret.public_key()).as_bytes().to_vec()
}

const HOP: u8 = 7;
const PHONE_IDENTITY_KEY: [u8; 16] = [0x1D; 16];

/// A resolvable private address, Core Vol 6 Part B 1.3.2.2.
fn private_address(identity_key: &[u8; 16], random: [u8; 3]) -> [u8; 6] {
    let mut block = [0; 16];
    block[13..].copy_from_slice(&random);
    let hash = aes(identity_key, block);
    [hash[15], hash[14], hash[13], random[2], random[1], random[0]]
}

/// The phone uses a new address for each connection.
fn phone_address(random: u8) -> [u8; 6] {
    private_address(&PHONE_IDENTITY_KEY, [0x40, 1, random])
}

fn map(channels: &[u8]) -> [u8; 5] {
    let bits = channels.iter().fold(0_u64, |bits, channel| bits | 1 << channel);
    *bits.to_le_bytes().first_chunk().unwrap()
}

impl Phone {
    fn connect(badge: &mut Badge, loss: u32) -> Self {
        Self::connect_as(badge, phone_address(1), loss).expect("the badge refused the connection")
    }

    fn connect_as(badge: &mut Badge, address: [u8; 6], loss: u32) -> Option<Self> {
        let channels: Vec<u8> = (0..37).filter(|channel| channel % 5 != 2).collect();
        let offer = badge.next_sent();
        badge.finish_sending(offer.len() - 2);
        badge.wait_until(badge.air.now.wrapping_add(T_IFS));
        let (window, offset, interval) = (2, 3_u16, 24_u16);
        let request = [
            &[0xC0 | 5, 34][..],
            &address,
            &offer[2..8],
            &ACCESS_ADDRESS.to_le_bytes(),
            &CRC_INIT.to_le_bytes()[..3],
            &[window],
            &offset.to_le_bytes(),
            &interval.to_le_bytes(),
            &[0, 0],
            &200_u16.to_le_bytes(),
            &map(&channels),
            &[1 << 5 | HOP],
        ]
        .concat();
        badge.hear(&request, true);
        badge.ble.is_connected().then(|| Self {
            addresses: [address, offer[2..8].try_into().unwrap()],
            session: None,
            public_key: public_key(0x33),
            has_wrong_check: false,
            luck: Luck { state: 1, percent: loss },
            interval: u32::from(interval) * STEP,
            drift: 240,
            event: 0,
            // In the middle of the second half of the transmit window.
            anchor: badge.air.now.wrapping_add(STEP + u32::from(offset) * STEP + STEP * 3 / 2),
            channels,
            unmapped: HOP,
            transmit_seq_num: false,
            next_expected_seq_num: false,
            max_len: 27,
            in_air: None,
            outgoing: VecDeque::new(),
            message: Vec::new(),
            messages: VecDeque::new(),
        })
    }

    fn channel(&self) -> u8 {
        if self.channels.contains(&self.unmapped) {
            self.unmapped
        } else {
            self.channels[usize::from(self.unmapped) % self.channels.len()]
        }
    }

    /// The two take turns until neither has more data.
    fn hold_event(&mut self, badge: &mut Badge) {
        badge.wait_until(self.anchor);
        assert_eq!(badge.air.doing, Doing::Listening, "event {}", self.event);
        let channel = Channel { index: self.channel(), access_address: ACCESS_ADDRESS, crc_init: CRC_INIT };
        assert_eq!(badge.air.channel, Some(channel), "event {}", self.event);
        for _ in 0..12 {
            let payload =
                self.in_air.get_or_insert_with(|| self.outgoing.pop_front().unwrap_or(vec![1])).clone();
            let mut header = payload[0];
            header |= u8::from(self.next_expected_seq_num) << 2 | u8::from(self.transmit_seq_num) << 3;
            header |= u8::from(!self.outgoing.is_empty()) << 4;
            let mut body = payload[1..].to_vec();
            if let Some(session) = self.session.as_ref().filter(|session| session.is_on && !body.is_empty()) {
                body = session.seal(header, &body);
            }
            let pdu = [&[header, body.len() as u8], &body[..]].concat();
            let Some(reply) = badge.hear(&pdu, !self.luck.is_lost()) else { break };
            if self.luck.is_lost() || badge.air.is_strict && badge.air.was_late {
                break;
            }
            if (reply[0] >> 2 & 1 != 0) != self.transmit_seq_num {
                self.transmit_seq_num = !self.transmit_seq_num;
                self.in_air = None;
                if let Some(session) = self.session.as_mut().filter(|session| session.is_on)
                    && payload.len() > 1
                {
                    session.sent += 1;
                }
            }
            if (reply[0] >> 3 & 1 != 0) == self.next_expected_seq_num {
                self.next_expected_seq_num = !self.next_expected_seq_num;
                assert_eq!(reply.len(), usize::from(reply[1]) + 2);
                if reply.len() > 2 {
                    self.receive(reply[0], &reply[2..]);
                }
            }
            if header & 0x10 == 0 && reply[0] & 0x10 == 0 || badge.air.doing != Doing::Listening {
                break;
            }
            badge.wait_until(badge.air.now.wrapping_add(T_IFS));
        }
        self.pass_event();
    }

    fn receive(&mut self, header: u8, payload: &[u8]) {
        let mut payload = payload.to_vec();
        if let Some(session) = self.session.as_mut().filter(|session| session.is_on) {
            payload = session.open(header, &payload);
        }
        assert!(payload.len() <= self.max_len);
        match (header & 3, &mut self.session) {
            (3, Some(session)) if payload[0] == 4 => {
                let diversifier = [&[0x5D; 8], &payload[1..9]].concat();
                session.key = aes(&session.long_term_key, reversed(&diversifier).try_into().unwrap());
                session.vector = [&[0x1F; 4], &payload[9..]].concat();
            }
            (3, Some(session)) if payload == [5] => {
                session.is_on = true;
                self.control(&[6]);
            }
            (3, _) => self.messages.push_back((0, payload)),
            (llid, _) => {
                if llid == 2 {
                    self.message.clear();
                }
                self.message.extend(payload);
                if usize::from(self.message[0]) == self.message.len() - 4 {
                    self.messages.push_back((self.message[2], self.message[4..].to_vec()));
                }
            }
        }
    }

    fn pass_event(&mut self) {
        self.event = self.event.wrapping_add(1);
        self.unmapped = (self.unmapped + HOP) % 37;
        self.anchor = self.anchor.wrapping_add(
            (u64::from(self.interval) * (1_000_000 + u64::from(self.drift)) / 1_000_000) as u32,
        );
    }

    fn hold_events(&mut self, badge: &mut Badge, count: usize) {
        for _ in 0..count {
            self.hold_event(badge);
        }
    }

    fn control(&mut self, body: &[u8]) {
        self.outgoing.push_back([&[3], body].concat());
    }

    fn send(&mut self, att_pdu: &[u8]) {
        self.send_to(4, att_pdu);
    }

    fn send_to(&mut self, cid: u8, pdu: &[u8]) {
        let len = pdu.len() as u16;
        let message = [&len.to_le_bytes(), &[cid, 0], pdu].concat();
        for (i, part) in message.chunks(self.max_len).enumerate() {
            self.outgoing.push_back([&[if i == 0 { 2 } else { 1 }], part].concat());
        }
    }

    /// The ATT PDUs that have arrived.
    fn att_pdus(&mut self) -> Vec<Vec<u8>> {
        self.messages.drain(..).filter(|(cid, _)| *cid == 4).map(|(_, pdu)| pdu).collect()
    }

    /// Waits for the next message on a channel. LL control PDUs count as 0.
    fn next_from(&mut self, badge: &mut Badge, cid: u8) -> Vec<u8> {
        for _ in 0..100 {
            while let Some((from, message)) = self.messages.pop_front() {
                if from == cid {
                    return message;
                }
            }
            self.hold_event(badge);
        }
        panic!("no message on channel {cid}");
    }

    fn ask(&mut self, badge: &mut Badge, request: &[u8]) -> Vec<u8> {
        self.send(request);
        self.next_from(badge, 4)
    }

    /// Core Vol 3 Part H 2.3.5.6. `confirm` answers for the user of the badge.
    /// Returns the reason if the badge refuses.
    fn pair(&mut self, badge: &mut Badge, request: [u8; 6], confirm: bool) -> Result<Bond, u8> {
        const SMP: u8 = 6;
        let answer = |message: Vec<u8>, code| if message[0] == code { Ok(message) } else { Err(message[1]) };
        self.send_to(SMP, &[&[1], &request[..]].concat());
        let response = answer(self.next_from(badge, SMP), 2)?;
        assert_eq!(response[1..], [1, 0, 0x0D, 16, 2, 2]);

        let secret = p256::SecretKey::from_slice(&[0x33; 32]).unwrap();
        let own = self.public_key.clone();
        self.send_to(SMP, &[vec![0x0C], reversed(&own[1..33]), reversed(&own[33..65])].concat());
        let other = answer(self.next_from(badge, SMP), 0x0C)?;
        let other = [vec![4], reversed(&other[1..33]), reversed(&other[33..65])].concat();
        let public = p256::PublicKey::from_sec1_bytes(&other).unwrap();
        let shared = p256::ecdh::diffie_hellman(secret.to_nonzero_scalar(), public.as_affine());

        let confirm_value = answer(self.next_from(badge, SMP), 3)?;
        let own_random = [0x44; 16];
        self.send_to(SMP, &[&[4], &own_random[..]].concat());
        let random = reversed(&answer(self.next_from(badge, SMP), 4)?[1..]);
        let expected = aes_cmac(&random, &[&other[1..33], &own[1..33], &[0]].concat());
        assert_eq!(reversed(&confirm_value[1..]), expected);
        let code = aes_cmac(&own_random, &[&own[1..33], &other[1..33], &random].concat());
        let code = u32::from_be_bytes(*code.last_chunk().unwrap()) % 1_000_000;
        assert_eq!(badge.ble.pairing_code(), Some(code));

        let salt = 0x6C88_8391_AAF5_A538_6037_0BDB_5A60_83BE_u128.to_be_bytes();
        let key = aes_cmac(&salt, shared.raw_secret_bytes());
        let addresses = self.addresses.map(|address| [vec![1], reversed(&address)].concat());
        let derive = |counter| {
            let start = [&[counter], &b"btle"[..], &own_random, &random].concat();
            aes_cmac(&key, &[&start, &addresses.concat()[..], &[1, 0]].concat())
        };
        let (mac_key, long_term_key) = (derive(0), derive(1));
        let check = |randoms: [&[u8]; 2], capabilities: [u8; 3], [from, to]: [&[u8]; 2]| {
            aes_cmac(
                &mac_key,
                &[randoms.concat(), vec![0; 16], capabilities.to_vec(), [from, to].concat()].concat(),
            )
        };
        let mut own_check = check(
            [&own_random, &random],
            [request[2], request[1], request[0]],
            [&addresses[0], &addresses[1]],
        );
        own_check[0] ^= u8::from(self.has_wrong_check);
        self.send_to(SMP, &[vec![0x0D], reversed(&own_check)].concat());
        self.hold_events(badge, 3);
        assert_eq!(self.messages, [], "it did not wait for its user");
        badge.ble.confirm_pairing(&badge.air, confirm);
        self.hold_events(badge, 3);
        if confirm {
            assert_eq!(self.messages, [], "it did not wait for the shared secret");
            badge.calculate();
        }
        let other_check = answer(self.next_from(badge, SMP), 0x0D)?;
        let expected = check([&random, &own_random], [0x0D, 0, 1], [&addresses[1], &addresses[0]]);
        assert_eq!(reversed(&other_check[1..]), expected);

        self.start_encryption(badge, long_term_key);
        let identity_key = reversed(&answer(self.next_from(badge, SMP), 8)?[1..]).try_into().unwrap();
        assert_eq!(self.next_from(badge, SMP), [&[9, 1], &IDENTITY_ADDRESS[..]].concat());
        self.send_to(SMP, &[vec![8], reversed(&PHONE_IDENTITY_KEY)].concat());
        self.send_to(SMP, &[9, 0, 6, 5, 4, 3, 2, 1]);
        self.hold_events(badge, 3);
        Ok(Bond { long_term_key, identity_key })
    }

    fn start_encryption(&mut self, badge: &mut Badge, long_term_key: [u8; 16]) {
        self.session = Some(Session {
            long_term_key,
            key: [0; 16],
            vector: Vec::new(),
            is_on: false,
            sent: 0,
            received: 0,
        });
        self.control(&[&[3][..], &[0; 10], &[0x5D; 8], &[0x1F; 4]].concat());
        assert_eq!(self.next_from(badge, 0), [6]);
    }
}

/// A phone with a display and two buttons that wants to be sure who it talks to.
const SECURE: [u8; 6] = [1, 0, 0x0D, 16, 2, 2];

fn paired(loss: u32) -> (Badge, Phone, Bond) {
    let mut badge = Badge::new(Mode::Pairing);
    let mut phone = Phone::connect(&mut badge, loss);
    let bond = phone.pair(&mut badge, SECURE, true).unwrap();
    (badge, phone, bond)
}

/// 9bfc000n-ef32-4d55-ae7b-73b33a9f318e, last byte first.
fn uuid(n: u8) -> [u8; 16] {
    [0x8E, 0x31, 0x9F, 0x3A, 0xB3, 0x73, 0x7B, 0xAE, 0x55, 0x4D, 0x32, 0xEF, n, 0x00, 0xFC, 0x9B]
}

#[test]
fn tells_its_name_and_service_on_all_channels_and_answers_scans() {
    let mut badge = Badge::new(Mode::Pairing);
    let mut channels = Vec::new();
    let mut address = [0; 6];
    for _ in 0..3 {
        let offer = badge.next_sent();
        assert_eq!(offer[..2], [0x40, 37]);
        address.copy_from_slice(&offer[2..8]);
        let name = format!("{:02}", badge.ble.pairing_number().unwrap()).into_bytes();
        assert_eq!(offer[8..], [&[2, 1, 0x06, 17, 7][..], &uuid(1), b"\x09\x09badge ", &name].concat());
        let channel = badge.air.channel.unwrap();
        assert_eq!((channel.access_address, channel.crc_init), (ADVERTISING_ACCESS_ADDRESS, 0x55_5555));
        channels.push(channel.index);
        badge.finish_sending(offer.len() - 2);
    }
    assert_eq!(channels, [37, 38, 39]);

    let scan_request = |address: [u8; 6]| [&[0x80 | 3, 12, 9, 9, 9, 9, 9, 9][..], &address].concat();
    badge.wait_until(badge.air.now.wrapping_add(T_IFS));
    let response = badge.hear(&scan_request(address), true).unwrap();
    assert_eq!(response, [&[0x44, 6], &address[..]].concat());

    let offer = badge.next_sent();
    badge.finish_sending(offer.len() - 2);
    badge.wait_until(badge.air.now.wrapping_add(T_IFS));
    badge.air.alarm = None;
    let pdu = scan_request([7; 6]);
    badge.wait_until(badge.air.now.wrapping_add(airtime(12)));
    let at = badge.air.now();
    badge.ble.received(&mut badge.air, at, Some(&pdu), -50);
    assert_ne!(badge.air.doing, Doing::Listening);
    if let Doing::Sending(pdu) = &badge.air.doing {
        assert_eq!(pdu[0], 0x40, "the scan request was for another device");
    }
}

#[test]
fn a_phone_finds_the_service_and_its_characteristics() {
    let mut badge = Badge::new(Mode::Pairing);
    let mut phone = Phone::connect(&mut badge, 0);
    assert_eq!(phone.ask(&mut badge, &[2, 5, 2]), [3, 67, 0]);

    let all = [1, 0, 0xFF, 0xFF];
    let services = phone.ask(&mut badge, &[&[0x10], &all[..], &[0x00, 0x28]].concat());
    assert_eq!(services, [0x11, 6, 1, 0, 3, 0, 0x00, 0x18, 4, 0, 7, 0, 0x01, 0x18]);
    let services = phone.ask(&mut badge, &[0x10, 8, 0, 0xFF, 0xFF, 0x00, 0x28]);
    assert_eq!(services, [&[0x11, 20, 8, 0, 13, 0], &uuid(1)[..]].concat());
    assert_eq!(phone.ask(&mut badge, &[0x10, 17, 0, 0xFF, 0xFF, 0x00, 0x28]), [1, 0x10, 17, 0, 0x0A]);
    let found = phone.ask(&mut badge, &[&[6], &all[..], &[0x00, 0x28], &uuid(1)].concat());
    assert_eq!(found, [7, 8, 0, 13, 0]);

    let characteristics = phone.ask(&mut badge, &[8, 8, 0, 13, 0, 0x03, 0x28]);
    let expected = [&[9, 21, 9, 0, 0x0C, 10, 0], &uuid(2)[..], &[11, 0, 0x10, 12, 0], &uuid(3)].concat();
    assert_eq!(characteristics, expected);
    assert_eq!(phone.ask(&mut badge, &[4, 13, 0, 13, 0]), [5, 1, 13, 0, 0x02, 0x29]);
    assert_eq!(phone.ask(&mut badge, &[0x0A, 3, 0]), b"\x0bledbadge");

    let services = phone.ask(&mut badge, &[0x10, 14, 0, 0xFF, 0xFF, 0x00, 0x28]);
    assert_eq!(services, [0x11, 6, 14, 0, 16, 0, 0x0F, 0x18]);
    let characteristics = phone.ask(&mut badge, &[8, 14, 0, 16, 0, 0x03, 0x28]);
    assert_eq!(characteristics, [9, 7, 15, 0, 0x02, 16, 0, 0x19, 0x2A]);
    badge.ble.set_battery_level(73);
    assert_eq!(phone.ask(&mut badge, &[0x0A, 16, 0]), [0x0B, 73]);

    // Service Changed, whose indications the phone turns on.
    let characteristics = phone.ask(&mut badge, &[8, 4, 0, 7, 0, 0x03, 0x28]);
    assert_eq!(characteristics, [9, 7, 5, 0, 0x20, 6, 0, 0x05, 0x2A]);
    assert_eq!(phone.ask(&mut badge, &[0x12, 7, 0, 2, 0]), [0x13]);
    assert_eq!(phone.ask(&mut badge, &[0x0A, 7, 0]), [0x0B, 2, 0]);
}

/// The phone asks for longer packets and has nine requests, as fast as it can.
#[test]
fn every_request_and_response_arrives_once_and_in_order_though_packets_are_lost() {
    let (mut badge, mut phone, _) = paired(25);
    phone.ask(&mut badge, &[2, 5, 2]);
    assert_eq!(phone.ask(&mut badge, &[0x12, 13, 0, 1, 0]), [0x13]);

    let mut answered = 0;
    for round in 0..2 {
        for i in 0..9 {
            let request: Vec<u8> = (0..64).map(|k| round * 9 + i + k).collect();
            phone.send(&[&[0x52, 10, 0], &request[..]].concat());
        }
        let mut responses = Vec::new();
        for _ in 0..200 {
            phone.hold_event(&mut badge);
            while let Some(request) = badge.ble.receive() {
                assert_eq!(request.map(|byte| byte - answered), std::array::from_fn(|k| k as u8));
                answered += 1;
                badge.ble.send(&request);
            }
            responses.extend(phone.att_pdus());
        }
        assert_eq!(responses.len(), 9);
        for (i, response) in (0..).zip(responses) {
            assert_eq!(response[..4], [0x1B, 12, 0, round * 9 + i]);
            assert_eq!(response.len(), 67);
        }
        phone.control(&[0x14, 251, 0, 0x48, 8, 251, 0, 0x48, 8]);
        phone.hold_events(&mut badge, 20);
        phone.max_len = 71;
    }
}

#[test]
fn follows_when_the_phone_changes_channels_and_times() {
    let mut badge = Badge::new(Mode::Pairing);
    let mut phone = Phone::connect(&mut badge, 0);
    phone.hold_events(&mut badge, 3);

    let channels = vec![3, 9, 21, 22, 36];
    let at = phone.event + 8;
    phone.control(&[&[1], &map(&channels)[..], &at.to_le_bytes()].concat());
    phone.hold_events(&mut badge, 8);
    phone.channels = channels;
    phone.hold_events(&mut badge, 8);

    let at = phone.event + 7;
    let (window, offset, interval, timeout) = (1, 4_u16, 12_u16, 400_u16);
    let times =
        [offset.to_le_bytes(), interval.to_le_bytes(), [0, 0], timeout.to_le_bytes(), at.to_le_bytes()];
    phone.control(&[&[0, window], times.as_flattened()].concat());
    phone.hold_events(&mut badge, 7);
    phone.anchor = phone.anchor.wrapping_add(u32::from(offset) * STEP + STEP / 2);
    phone.interval = u32::from(interval) * STEP;
    phone.hold_events(&mut badge, 100);
    assert!(badge.ble.is_connected());
}

/// As iPhones and Macs do, unlike Android and Linux.
#[test]
fn pairs_and_answers_when_the_phone_ignores_late_replies() {
    let mut badge = Badge::new(Mode::Pairing);
    let mut phone = Phone::connect(&mut badge, 0);
    badge.air.is_strict = true;
    phone.pair(&mut badge, SECURE, true).unwrap();
    for n in 0..20 {
        assert_eq!(phone.ask(&mut badge, &[0x0A, 3, 0])[0], 0x0B, "request {n}");
    }
}

#[test]
fn listens_in_time_after_an_event_that_left_no_pause() {
    let (mut badge, mut phone, _) = paired(0);
    phone.ask(&mut badge, &[2, 71, 0]);
    assert_eq!(phone.ask(&mut badge, &[0x12, 13, 0, 1, 0]), [0x13]);
    phone.control(&[0x14, 251, 0, 0x48, 8, 251, 0, 0x48, 8]);
    phone.hold_events(&mut badge, 20);
    phone.max_len = 71;

    let at = phone.event + 7;
    let (interval, timeout) = (6_u16, 400_u16);
    let times = [[0, 0], interval.to_le_bytes(), [0, 0], timeout.to_le_bytes(), at.to_le_bytes()];
    phone.control(&[&[0, 1], times.as_flattened()].concat());
    phone.hold_events(&mut badge, 7);
    phone.interval = u32::from(interval) * STEP;
    phone.hold_events(&mut badge, 3);

    // Writes that the badge ignores. The first ones have every length, so that events end at all
    // times. Enough notifications wait that the badge has something to encrypt then.
    for len in 0..128_usize {
        for part in [len.min(64), len.saturating_sub(64), 64, 64, 64, 64, 64, 64] {
            phone.send(&[&[0x52, 99, 0], &vec![0; part][..]].concat());
        }
        for n in 0..6 {
            badge.ble.send(&[n; 64]);
        }
        phone.hold_events(&mut badge, 8);
        let arrived: Vec<u8> = phone.att_pdus().iter().map(|pdu| pdu[3]).collect();
        assert_eq!(arrived, [0, 1, 2, 3, 4, 5], "writes of {len} bytes");
    }
}

#[test]
fn survives_silence_but_not_for_longer_than_agreed() {
    let mut badge = Badge::new(Mode::Pairing);
    let mut phone = Phone::connect(&mut badge, 0);
    phone.hold_events(&mut badge, 5);
    for _ in 0..60 {
        phone.pass_event();
    }
    phone.hold_events(&mut badge, 5);
    assert!(badge.ble.is_connected());

    badge.wait_until(badge.air.now.wrapping_add(2 * SECOND + SECOND / 10));
    assert!(!badge.ble.is_connected());
    badge.ble.link_change(&mut badge.air);
    assert_eq!(badge.next_sent()[0], 0x40);
}

#[test]
fn advertises_again_after_the_phone_has_gone() {
    let mut badge = Badge::new(Mode::Pairing);
    let mut phone = Phone::connect(&mut badge, 0);
    phone.control(&[2, 0x13]);
    phone.hold_event(&mut badge);
    assert!(!badge.ble.is_connected());

    // Nobody can connect before the main loop has seen the disconnect.
    badge.wait_until(badge.air.now.wrapping_add(SECOND));
    assert_eq!(badge.air.doing, Doing::Nothing);
    badge.ble.link_change(&mut badge.air);
    let mut phone = Phone::connect(&mut badge, 0);
    assert_eq!(phone.ask(&mut badge, &[2, 5, 2]), [3, 67, 0]);
}

#[test]
fn a_paired_phone_is_recognized_and_no_other_can_connect() {
    let (mut badge, mut phone, bond) = paired(0);
    assert_eq!(badge.ble.link_change(&mut badge.air), Some(true));
    let stored = badge.ble.changed_bonds().unwrap();
    assert_eq!(phone.ask(&mut badge, &[0x12, 10, 0, 42]), [0x13]);
    assert_eq!(badge.ble.receive().unwrap()[0], 42);

    // The badge is switched off and on again.
    let mut badge = Badge::new(Mode::Off);
    badge.ble.restore(&mut badge.air, UNIQUE, Some(&stored));
    badge.ble.set_mode(&mut badge.air, Mode::Paired);
    assert!(Phone::connect_as(&mut badge, [9; 6], 0).is_none());
    let mut phone = Phone::connect_as(&mut badge, phone_address(2), 0).unwrap();
    let badge_address = phone.addresses[1];
    let random = [badge_address[5], badge_address[4], badge_address[3]];
    assert_eq!(badge_address, private_address(&bond.identity_key, random));
    assert_eq!(badge.ble.link_change(&mut badge.air), None);
    phone.start_encryption(&mut badge, bond.long_term_key);
    assert_eq!(badge.ble.link_change(&mut badge.air), Some(true));
    // It is still subscribed.
    badge.ble.send(&[43]);
    assert_eq!(phone.next_from(&mut badge, 4), [0x1B, 12, 0, 43]);
}

#[test]
fn a_paired_phone_with_an_old_table_is_told_to_read_it_again() {
    let (mut badge, _, bond) = paired(0);
    let mut stored = badge.ble.changed_bonds().unwrap();
    // The first byte that tells which table the phone knows, see `Bonds::to_bytes`.
    stored[16 + 39] ^= 1;

    let mut badge = Badge::new(Mode::Off);
    badge.ble.restore(&mut badge.air, UNIQUE, Some(&stored));
    badge.ble.set_mode(&mut badge.air, Mode::Paired);
    let mut phone = Phone::connect_as(&mut badge, phone_address(2), 0).unwrap();
    phone.start_encryption(&mut badge, bond.long_term_key);
    assert_eq!(phone.next_from(&mut badge, 4), [0x1D, 6, 0, 1, 0, 0xFF, 0xFF]);
    phone.send(&[0x1E]);
    phone.hold_events(&mut badge, 3);

    // It only has to be told once.
    let stored = badge.ble.changed_bonds().unwrap();
    let mut badge = Badge::new(Mode::Off);
    badge.ble.restore(&mut badge.air, UNIQUE, Some(&stored));
    badge.ble.set_mode(&mut badge.air, Mode::Paired);
    let mut phone = Phone::connect_as(&mut badge, phone_address(3), 0).unwrap();
    phone.hold_events(&mut badge, 5);
    assert!(phone.messages.is_empty());
}

#[test]
fn a_paired_phone_without_an_identity_key_lets_no_stranger_connect() {
    let (mut badge, _, _) = paired(0);
    let mut stored = badge.ble.changed_bonds().unwrap();
    // After the badge's own identity key and the long term key of the bond.
    stored[32..48].fill(0);
    let mut badge = Badge::new(Mode::Off);
    badge.ble.restore(&mut badge.air, UNIQUE, Some(&stored));
    badge.ble.set_mode(&mut badge.air, Mode::Paired);
    let stranger = private_address(&[0; 16], [0x40, 7, 7]);
    assert!(Phone::connect_as(&mut badge, stranger, 0).is_none());
}

#[test]
fn a_phone_can_pair_after_another_one_left_in_the_middle() {
    let mut badge = Badge::new(Mode::Pairing);
    let mut phone = Phone::connect(&mut badge, 0);
    phone.send_to(6, &[&[1], &SECURE[..]].concat());
    phone.next_from(&mut badge, 6);
    let key = p256::Sec1Point::from(p256::SecretKey::from_slice(&[0x33; 32]).unwrap().public_key());
    let (x, y) = key.as_bytes()[1..].split_at(32);
    phone.send_to(6, &[vec![0x0C], reversed(x), reversed(y)].concat());
    phone.next_from(&mut badge, 6);
    phone.next_from(&mut badge, 6);
    phone.send_to(6, &[4; 17]);
    phone.next_from(&mut badge, 6);
    badge.calculate();
    // The user takes a while to compare the digits: 1200 events are 36 seconds.
    phone.hold_events(&mut badge, 1200);
    assert!(badge.ble.pairing_code().is_some());

    badge.wait_until(badge.air.now.wrapping_add(5 * SECOND));
    badge.ble.link_change(&mut badge.air);
    assert_eq!(badge.ble.pairing_code(), None);
    badge.calculate();
    let mut phone = Phone::connect(&mut badge, 0);
    assert!(phone.pair(&mut badge, SECURE, true).is_ok());
}

#[test]
fn a_phone_that_is_not_paired_can_do_nothing() {
    let mut badge = Badge::new(Mode::Pairing);
    let mut phone = Phone::connect(&mut badge, 0);
    // "Insufficient Authentication" makes phones start to pair.
    assert_eq!(phone.ask(&mut badge, &[0x12, 10, 0, 42]), [1, 0x12, 10, 0, 5]);
    assert_eq!(phone.ask(&mut badge, &[0x12, 13, 0, 1, 0]), [1, 0x12, 13, 0, 5]);
    phone.send(&[0x52, 10, 0, 42]);
    phone.hold_events(&mut badge, 3);
    assert!(badge.ble.receive().is_none());
    phone.control(&[&[3][..], &[0; 22]].concat());
    assert_eq!(phone.next_from(&mut badge, 0), [0x0D, 6], "it has no key");

    // It would keep others from connecting.
    while badge.ble.is_connected() {
        assert!(u32::from(phone.event) * phone.interval < 16 * SECOND);
        phone.hold_event(&mut badge);
    }
}

#[test]
fn refuses_to_pair_when_somebody_could_be_in_between() {
    const REQUIREMENTS: u8 = 3;
    const NOT_SUPPORTED: u8 = 5;
    const NOT_THE_SAME: u8 = 0x0C;
    let mut badge = Badge::new(Mode::Pairing);
    let mut phone = Phone::connect(&mut badge, 0);
    let without_display = [3, 0, 0x0D, 16, 2, 2];
    let without_secure_connections = [1, 0, 0x05, 16, 2, 2];
    for request in [without_display, without_secure_connections] {
        assert_eq!(phone.pair(&mut badge, request, true).unwrap_err(), REQUIREMENTS);
    }
    assert_eq!(phone.pair(&mut badge, SECURE, false).unwrap_err(), NOT_THE_SAME);

    let (mut badge, ..) = paired(0);
    badge.ble.set_mode(&mut badge.air, Mode::Paired);
    badge.ble.disconnect(&mut badge.air);
    badge.ble.link_change(&mut badge.air);
    let mut phone = Phone::connect(&mut badge, 0);
    assert_eq!(phone.pair(&mut badge, SECURE, true).unwrap_err(), NOT_SUPPORTED);
}

#[test]
fn refuses_a_phone_that_cheats_with_its_key() {
    const KEY_TOO_SHORT: u8 = 6;
    const NO_NUMERIC_COMPARISON: u8 = 0x0A;
    const CHECK_FAILED: u8 = 0x0B;
    let refusal = |request, change: fn(&mut Phone)| {
        let mut badge = Badge::new(Mode::Pairing);
        let mut phone = Phone::connect(&mut badge, 0);
        change(&mut phone);
        phone.pair(&mut badge, request, true).unwrap_err()
    };
    assert_eq!(refusal([1, 0, 0x0D, 7, 2, 2], |_| {}), KEY_TOO_SHORT);
    let not_on_the_curve = |phone: &mut Phone| phone.public_key = [vec![4], vec![5; 64]].concat();
    assert_eq!(refusal(SECURE, not_on_the_curve), CHECK_FAILED);
    let key_of_the_badge = |phone: &mut Phone| phone.public_key = public_key(0x77);
    assert_eq!(refusal(SECURE, key_of_the_badge), NO_NUMERIC_COMPARISON);
    assert_eq!(refusal(SECURE, |phone| phone.has_wrong_check = true), CHECK_FAILED);
}

#[test]
fn a_forged_packet_ends_an_encrypted_connection() {
    let (mut badge, mut phone, _) = paired(0);
    phone.session.as_mut().unwrap().key[0] ^= 1;
    phone.send(&[0x12, 10, 0, 42]);
    phone.hold_event(&mut badge);
    assert!(!badge.ble.is_connected());
    assert_eq!(badge.ble.receive(), None);
}

/// Random packets of all kinds, some of them close to valid requests.
#[test]
fn nothing_a_phone_sends_makes_it_panic() {
    let mut badge = Badge::new(Mode::Pairing);
    let mut phone = Phone::connect(&mut badge, 0);
    phone.send(&[0xFF]);
    phone.hold_events(&mut badge, 3);
    let mut random = Luck { state: 7, percent: 50 };
    let mut byte = || (0..8).fold(0, |byte, _| byte << 1 | u8::from(random.is_lost()));
    for _ in 0..30_000 {
        if !badge.ble.is_connected() {
            badge.ble.link_change(&mut badge.air);
            phone = Phone::connect(&mut badge, 0);
        }
        let mut body: Vec<u8> = (0..byte() % 80).map(|_| byte()).collect();
        match byte() % 4 {
            0 => phone.control(&body),
            1 => phone.outgoing.push_back([&[byte() & 3], &body[..]].concat()),
            _ => {
                if let Some(code) = body.first_mut() {
                    *code %= 0x20;
                }
                for handle_byte in body.iter_mut().skip(2).step_by(2).take(2) {
                    *handle_byte = 0;
                }
                phone.send(&body);
            }
        }
        for _ in 0..3 {
            // A random packet may have changed the times or the channels.
            badge.wait_until(phone.anchor);
            if badge.air.doing != Doing::Listening || !badge.ble.is_connected() {
                break;
            }
            let pdu = phone.outgoing.pop_front().unwrap_or(vec![1]);
            let header = pdu[0] & 3
                | u8::from(phone.next_expected_seq_num) << 2
                | u8::from(phone.transmit_seq_num) << 3;
            badge.hear(&[&[header, pdu.len() as u8 - 1], &pdu[1..]].concat(), true);
            phone.transmit_seq_num = !phone.transmit_seq_num;
            phone.pass_event();
        }
        while badge.ble.receive().is_some() {
            badge.ble.send(&[0; 64]);
        }
    }
}

#[test]
fn reports_devices_that_it_hears_on_each_channel() {
    let mut badge = Badge::new(Mode::Scan);
    let mut channels = Vec::new();
    for i in 0..3 {
        channels.push(badge.air.channel.unwrap().index);
        let advert = [&[0, 9, i, 2, 3, 4, 5, 6][..], &[2, 1, 6]].concat();
        assert_eq!(badge.hear(&advert, true), None);
        assert_eq!(badge.ble.heard().map(|advert| advert.address), Some([i, 2, 3, 4, 5, 6]));
        assert_eq!(badge.hear(&advert, false), None);
        assert!(badge.ble.heard().is_none());
        badge.wait_until(badge.air.alarm.unwrap());
    }
    channels.sort_unstable();
    assert_eq!(channels, [37, 38, 39]);
    badge.ble.set_mode(&mut badge.air, Mode::Off);
    assert_eq!(badge.air.doing, Doing::Nothing);
}

#[test]
fn a_beacon_keeps_its_time_while_it_waits_and_travels() {
    let mut sender = Badge::new(Mode::Together);
    let mut receiver = Badge::new(Mode::Together);
    let set_at = sender.air.now;
    sender.ble.set_beacon(&sender.air, Beacon { time: u32::MAX - 20, data: [1, 2, 3, 4, 5, 6, 7, 8] });
    let pdu = sender.next_sent();
    assert_eq!(sender.air.channel, receiver.air.channel);
    let waited = (sender.air.now.wrapping_sub(set_at)) / (1000 * MICROSECOND);
    sender.finish_sending(pdu.len() - 2);
    assert_eq!(sender.air.doing, Doing::Listening);

    let foreign = [&[0x42, 9, 1, 2, 3, 4, 5, 6][..], &[2, 1, 6]].concat();
    assert_eq!(receiver.hear(&foreign, true), None);
    assert_eq!(receiver.ble.heard_beacon(&receiver.air), None);
    assert_eq!(receiver.hear(&pdu, true), None);
    receiver.air.now = receiver.air.now.wrapping_add(7000 * MICROSECOND);
    let time = (u32::MAX - 20).wrapping_add(waited + 7);
    let address = *pdu[2..].first_chunk().unwrap();
    let beacon = Beacon { time, data: [1, 2, 3, 4, 5, 6, 7, 8] };
    assert_eq!(receiver.ble.heard_beacon(&receiver.air), Some((address, beacon)));
}
