//! The Security Manager: pairs with a phone, Core Vol 3 Part H.
//!
//! The badge supports one way to pair, LE Secure Connections with Numeric
//! Comparison. Phone and badge agree on a secret, and both show six digits that
//! are calculated from it. If the user confirms on both that the digits are the
//! same, nobody is in between. From then on the two have a common key and need
//! no user any more.

use crate::bonds::{Bond, Bonds};
use crate::crypto::{self, Address, Coordinate, Key, check_value, comparison_code, confirm_value, reversed};
use crate::gatt::TABLE_HASH;
use crate::l2cap::{CID_SECURITY_MANAGER, MAX_PAYLOAD, Message, Outgoing};
use crate::radio::Radio;

/// The first byte of a command, 3.3.
mod code {
    pub const PAIRING_REQUEST: u8 = 0x01;
    pub const PAIRING_RESPONSE: u8 = 0x02;
    pub const PAIRING_CONFIRM: u8 = 0x03;
    pub const PAIRING_RANDOM: u8 = 0x04;
    pub const PAIRING_FAILED: u8 = 0x05;
    pub const IDENTITY_INFORMATION: u8 = 0x08;
    pub const IDENTITY_ADDRESS_INFORMATION: u8 = 0x09;
    pub const PAIRING_PUBLIC_KEY: u8 = 0x0C;
    pub const PAIRING_DHKEY_CHECK: u8 = 0x0D;
}

/// Why pairing failed, 3.5.5.
#[derive(Clone, Copy)]
enum Reason {
    AuthenticationRequirements = 0x03,
    PairingNotSupported = 0x05,
    EncryptionKeySize = 0x06,
    Unspecified = 0x08,
    InvalidParameters = 0x0A,
    DhKeyCheckFailed = 0x0B,
    NumericComparisonFailed = 0x0C,
}

/// The fields of the pairing request and response, 3.5.1.
const DISPLAY_YES_NO: u8 = 1;
const KEYBOARD_DISPLAY: u8 = 4;
const BONDING: u8 = 1;
const MITM_PROTECTION: u8 = 1 << 2;
const SECURE_CONNECTIONS: u8 = 1 << 3;
const KEY_SIZE: u8 = 16;
const DISTRIBUTE_IDENTITY: u8 = 1 << 1;

/// AuthReq, OOB data flag and IO capability, the order that `check_value` needs.
const OWN_CAPABILITIES: [u8; 3] = [BONDING | MITM_PROTECTION | SECURE_CONNECTIONS, 0, DISPLAY_YES_NO];

/// A calculation on the elliptic curve P-256, for the Diffie-Hellman key exchange.
/// It is too long for an interrupt.
pub enum KeyTask {
    /// Make a new key pair.
    Generate,
    /// Calculate the shared secret, which is the x coordinate of the product. The
    /// phone's key has to be refused if it is not on the curve.
    Combine { private: Coordinate, phone_public: [Coordinate; 2] },
}

pub enum KeyResult {
    Generated(KeyPair),
    Combined(Coordinate),
    Failed,
}

pub struct KeyPair {
    pub private: Coordinate,
    pub public: [Coordinate; 2],
}

/// What the phone has to send next.
#[derive(Clone, Copy, PartialEq)]
enum Step {
    Request,
    PublicKey,
    Random,
    Check,
    /// Not a command: the link layer starts to encrypt with the new key.
    Encryption,
    IdentityKey,
    IdentityAddress,
}

/// What is known about the phone that is pairing.
struct Exchange {
    phone_capabilities: [u8; 3],
    /// The keys that both sides hand out, as `DISTRIBUTE_IDENTITY`.
    phone_keys: u8,
    own_keys: u8,
    phone_public: [Coordinate; 2],
    own_x: Coordinate,
    shared_secret: Option<Coordinate>,
    phone_random: Key,
    own_random: Key,
    phone_check: Option<Key>,
    /// The digits, until the user has confirmed them.
    code: Option<u32>,
    bond: Bond,
}

impl Exchange {
    const EMPTY: Self = Self {
        phone_capabilities: [0; 3],
        phone_keys: 0,
        own_keys: 0,
        phone_public: [[0; 32]; 2],
        own_x: [0; 32],
        shared_secret: None,
        phone_random: [0; 16],
        own_random: [0; 16],
        phone_check: None,
        code: None,
        bond: Bond {
            long_term_key: [0; 16],
            identity_key: [0; 16],
            address: Address { is_random: false, bytes: [0; 6] },
            known_table: TABLE_HASH,
        },
    };
}

pub struct Pairing {
    pub bonds: Bonds,
    /// The bonds have to be stored.
    pub have_bonds_changed: bool,
    /// Whether phones that are not paired may pair now.
    pub is_allowed: bool,
    /// Used for one shared secret, so that nobody can learn about it from many.
    key_pair: Option<KeyPair>,
    is_combining: bool,
    /// The addresses of the connection: the phone's and the badge's own.
    addresses: [Address; 2],
    /// Of the badge, never sent before the link is encrypted.
    identity_address: Address,
    step: Step,
    exchange: Exchange,
}

impl Pairing {
    pub const fn new() -> Self {
        const NOBODY: Address = Address { is_random: true, bytes: [0; 6] };
        Self {
            bonds: Bonds::EMPTY,
            have_bonds_changed: false,
            is_allowed: false,
            key_pair: None,
            is_combining: false,
            addresses: [NOBODY; 2],
            identity_address: NOBODY,
            step: Step::Request,
            exchange: Exchange::EMPTY,
        }
    }

    pub fn set_identity_address(&mut self, address: Address) {
        self.identity_address = address;
    }

    /// Starts over with another phone.
    pub fn reset(&mut self, addresses: [Address; 2]) {
        self.addresses = addresses;
        self.start_over();
    }

    /// Forgets the phone that was about to pair.
    // Not inlined, or it would end up in RAM with the interrupt handler.
    #[inline(never)]
    pub fn start_over(&mut self) {
        self.step = Step::Request;
        self.exchange = Exchange::EMPTY;
        self.is_combining = false;
    }

    /// Phones have to wait for a key pair.
    pub fn is_ready(&self) -> bool {
        self.key_pair.is_some()
    }

    /// Hands out each task once.
    pub fn take_key_task(&mut self) -> Option<KeyTask> {
        if self.is_combining {
            let KeyPair { private, .. } = self.key_pair.take()?;
            return Some(KeyTask::Combine { private, phone_public: self.exchange.phone_public });
        }
        (self.is_allowed && self.key_pair.is_none()).then_some(KeyTask::Generate)
    }

    pub fn finish_key_task(&mut self, radio: &impl Radio, outgoing: &mut Outgoing, result: KeyResult) {
        match result {
            KeyResult::Generated(key_pair) => self.key_pair = Some(key_pair),
            // The phone may have gone meanwhile.
            KeyResult::Combined(secret) if self.is_combining => {
                self.exchange.shared_secret = Some(secret);
                self.answer_check(radio, outgoing);
            }
            KeyResult::Failed if self.is_combining => self.fail(outgoing, Reason::DhKeyCheckFailed),
            KeyResult::Combined(_) | KeyResult::Failed => {}
        }
    }

    /// Whether the phone has started to pair and is not done.
    pub fn is_pairing(&self) -> bool {
        self.step != Step::Request
    }

    pub fn code(&self) -> Option<u32> {
        self.exchange.code
    }

    /// Takes the user's answer, whether the digits are the same.
    pub fn answer(&mut self, radio: &impl Radio, outgoing: &mut Outgoing, are_same: bool) {
        if self.exchange.code.take().is_none() {
            return;
        }
        if are_same {
            self.answer_check(radio, outgoing);
        } else {
            self.fail(outgoing, Reason::NumericComparisonFailed);
        }
    }

    pub fn handle(&mut self, radio: &mut impl Radio, outgoing: &mut Outgoing, command: &[u8]) {
        let Some((&code, body)) = command.split_first() else { return };
        if code == code::PAIRING_FAILED {
            return self.start_over();
        }
        if let Err(reason) = self.execute(radio, outgoing, code, body) {
            self.fail(outgoing, reason);
        }
    }

    fn execute(
        &mut self,
        radio: &mut impl Radio,
        outgoing: &mut Outgoing,
        code: u8,
        body: &[u8],
    ) -> Result<(), Reason> {
        match (self.step, code) {
            (_, code::PAIRING_REQUEST) => {
                self.start_over();
                self.agree(outgoing, body)?;
                self.step = Step::PublicKey;
            }
            (Step::PublicKey, code::PAIRING_PUBLIC_KEY) => {
                let (x, y) = body.split_first_chunk().ok_or(Reason::InvalidParameters)?;
                let phone_public = [reversed(*x), reversed(value(y)?)];
                let own = self.key_pair.as_ref().ok_or(Reason::Unspecified)?.public;
                if phone_public[0] == own[0] {
                    return Err(Reason::InvalidParameters);
                }
                self.exchange.phone_public = phone_public;
                self.exchange.own_x = own[0];
                self.exchange.own_random = radio.random();
                self.is_combining = true;
                send(outgoing, code::PAIRING_PUBLIC_KEY, &[&reversed(own[0]), &reversed(own[1])]);
                let confirm = confirm_value(radio, &own[0], &phone_public[0], &self.exchange.own_random);
                send(outgoing, code::PAIRING_CONFIRM, &[&reversed(confirm)]);
                self.step = Step::Random;
            }
            (Step::Random, code::PAIRING_RANDOM) => {
                let exchange = &mut self.exchange;
                exchange.phone_random = reversed(value(body)?);
                send(outgoing, code::PAIRING_RANDOM, &[&reversed(exchange.own_random)]);
                exchange.code = Some(comparison_code(
                    radio,
                    [&exchange.phone_public[0], &exchange.own_x],
                    [&exchange.phone_random, &exchange.own_random],
                ));
                self.step = Step::Check;
            }
            (Step::Check, code::PAIRING_DHKEY_CHECK) => {
                self.exchange.phone_check = Some(reversed(value(body)?));
                self.answer_check(radio, outgoing);
            }
            (Step::IdentityKey, code::IDENTITY_INFORMATION) => {
                self.exchange.bond.identity_key = reversed(value(body)?);
                self.step = Step::IdentityAddress;
            }
            (Step::IdentityAddress, code::IDENTITY_ADDRESS_INFORMATION) => {
                let [kind, bytes @ ..]: [u8; 7] = value(body)?;
                self.exchange.bond.address = Address { is_random: kind != 0, bytes };
                self.finish();
            }
            // The phone cannot be ahead, and what it does not know it repeats.
            _ => return Err(Reason::Unspecified),
        }
        Ok(())
    }

    /// Answers a pairing request, unless the phone supports only what is unsafe.
    fn agree(&mut self, outgoing: &mut Outgoing, request: &[u8]) -> Result<(), Reason> {
        let [io_capability, oob, auth_req, key_size, phone_keys, own_keys] = value(request)?;
        if !self.is_allowed || self.key_pair.is_none() {
            return Err(Reason::PairingNotSupported);
        }
        let can_compare = matches!(io_capability, DISPLAY_YES_NO | KEYBOARD_DISPLAY);
        if auth_req & SECURE_CONNECTIONS == 0 || !can_compare || oob != 0 {
            return Err(Reason::AuthenticationRequirements);
        }
        if key_size != KEY_SIZE {
            return Err(Reason::EncryptionKeySize);
        }
        let exchange = &mut self.exchange;
        exchange.phone_capabilities = [auth_req, oob, io_capability];
        exchange.phone_keys = phone_keys & DISTRIBUTE_IDENTITY;
        exchange.own_keys = own_keys & DISTRIBUTE_IDENTITY;
        let [own_auth_req, own_oob, own_io_capability] = OWN_CAPABILITIES;
        let response =
            [own_io_capability, own_oob, own_auth_req, KEY_SIZE, exchange.phone_keys, exchange.own_keys];
        send(outgoing, code::PAIRING_RESPONSE, &[&response]);
        Ok(())
    }

    /// Completes the authentication once the user has confirmed the digits on
    /// both sides and the shared secret is there.
    fn answer_check(&mut self, radio: &impl Radio, outgoing: &mut Outgoing) {
        let exchange = &mut self.exchange;
        let (Some(secret), Some(phone_check), None) =
            (&exchange.shared_secret, exchange.phone_check, exchange.code)
        else {
            return;
        };
        let randoms = [&exchange.phone_random, &exchange.own_random];
        let (mac_key, long_term_key) = crypto::derive_keys(radio, secret, randoms, self.addresses);
        let [phone, own] = self.addresses;
        let expected = check_value(radio, &mac_key, randoms, exchange.phone_capabilities, [phone, own]);
        if phone_check != expected {
            return self.fail(outgoing, Reason::DhKeyCheckFailed);
        }
        let randoms = [&exchange.own_random, &exchange.phone_random];
        let check = check_value(radio, &mac_key, randoms, OWN_CAPABILITIES, [own, phone]);
        send(outgoing, code::PAIRING_DHKEY_CHECK, &[&reversed(check)]);
        exchange.bond.long_term_key = long_term_key;
        self.step = Step::Encryption;
    }

    /// The key for an encryption that the phone starts. With Secure Connections
    /// its two identifiers of the key are always zero.
    pub fn long_term_key(&self, radio: &impl Radio, identifiers: [u8; 10]) -> Option<Key> {
        if identifiers != [0; 10] {
            None
        } else if self.step == Step::Encryption {
            Some(self.exchange.bond.long_term_key)
        } else {
            self.bond(radio).map(|bond| bond.long_term_key)
        }
    }

    pub fn is_bonded(&self, radio: &impl Radio) -> bool {
        self.bond(radio).is_some()
    }

    /// The bond with the connected phone.
    fn bond(&self, radio: &impl Radio) -> Option<Bond> {
        self.bonds.find(radio, self.addresses[0])
    }

    /// The link is encrypted now, which proves that the phone has the key.
    /// Returns true if the phone remembers another table of attributes.
    pub fn encrypted(&mut self, radio: &impl Radio, outgoing: &mut Outgoing) -> bool {
        if self.step != Step::Encryption {
            return self.bond(radio).is_some_and(|bond| bond.known_table != TABLE_HASH);
        }
        if self.exchange.own_keys != 0 {
            let Address { is_random, bytes } = self.identity_address;
            send(outgoing, code::IDENTITY_INFORMATION, &[&reversed(self.bonds.identity_key)]);
            send(outgoing, code::IDENTITY_ADDRESS_INFORMATION, &[&[u8::from(is_random)], &bytes]);
        }
        if self.exchange.phone_keys != 0 {
            self.step = Step::IdentityKey;
        } else {
            self.exchange.bond.address = self.addresses[0];
            self.finish();
        }
        false
    }

    fn finish(&mut self) {
        self.bonds.insert(self.exchange.bond);
        self.have_bonds_changed = true;
        self.start_over();
    }

    /// The phone knows the current table of attributes.
    pub fn table_is_known(&mut self, radio: &impl Radio) {
        if let Some(bond) = self.bond(radio).filter(|bond| bond.known_table != TABLE_HASH) {
            self.bonds.insert(Bond { known_table: TABLE_HASH, ..bond });
            self.have_bonds_changed = true;
        }
    }

    fn fail(&mut self, outgoing: &mut Outgoing, reason: Reason) {
        send(outgoing, code::PAIRING_FAILED, &[&[reason as u8]]);
        self.start_over();
    }
}

fn value<const N: usize>(body: &[u8]) -> Result<[u8; N], Reason> {
    body.try_into().map_err(|_| Reason::InvalidParameters)
}

fn send(outgoing: &mut Outgoing, code: u8, parts: &[&[u8]]) {
    let mut message = Message::to(CID_SECURITY_MANAGER, MAX_PAYLOAD);
    message.add(&[code]);
    for part in parts {
        message.add(part);
    }
    outgoing.push(message);
}
