//! The cryptographic functions of Core Vol 3 Part H 2.2. They are all built on
//! AES-128, which the chip computes. The key exchange is a `KeyTask`.
//!
//! All values have their most significant byte first, as in the specification.
//! Bluetooth sends most of them the other way round, see `reversed`.

use crate::radio::{Block, Radio};

pub type Key = [u8; 16];
/// The x or y coordinate of a point on the elliptic curve P-256, or a secret.
pub type Coordinate = [u8; 32];

pub fn reversed<const N: usize>(mut bytes: [u8; N]) -> [u8; N] {
    bytes.reverse();
    bytes
}

pub fn to_words(bytes: Key) -> Block {
    let (words, _) = bytes.as_chunks();
    core::array::from_fn(|i| u32::from_le_bytes(words[i]))
}

pub fn to_bytes(words: Block) -> Key {
    core::array::from_fn(|i| words[i / 4].to_le_bytes()[i % 4])
}

fn encrypt(radio: &impl Radio, key: &Key, block: Key) -> Key {
    to_bytes(radio.encrypt(&to_words(*key), &to_words(block)))
}

/// A device address. In calculations its type comes first.
#[derive(Clone, Copy, PartialEq)]
pub struct Address {
    pub is_random: bool,
    /// Last byte first, as Bluetooth sends it.
    pub bytes: [u8; 6],
}

impl Address {
    fn to_bytes(self) -> [u8; 7] {
        let [a, b, c, d, e, f] = reversed(self.bytes);
        [u8::from(self.is_random), a, b, c, d, e, f]
    }

    /// A resolvable private address, Core Vol 3 Part C 10.8.2.2. It looks random
    /// to everyone but the devices that have `identity_key`.
    pub fn private(radio: &mut impl Radio, identity_key: &Key) -> Self {
        let [a, b, c, ..] = radio.random();
        let random = [a & 0x3F | 0x40, b, c];
        let hash = address_hash(radio, identity_key, random);
        Self {
            is_random: true,
            bytes: reversed([random[0], random[1], random[2], hash[0], hash[1], hash[2]]),
        }
    }

    pub fn is_private_address_of(self, radio: &impl Radio, identity_key: &Key) -> bool {
        let [a, b, c, hash @ ..] = reversed(self.bytes);
        self.is_random && a >> 6 == 0b01 && address_hash(radio, identity_key, [a, b, c]) == hash
    }
}

/// `ah`, 2.2.2.
fn address_hash(radio: &impl Radio, key: &Key, random: [u8; 3]) -> [u8; 3] {
    let mut block = [0; 16];
    block[13..].copy_from_slice(&random);
    let [.., a, b, c] = encrypt(radio, key, block);
    [a, b, c]
}

/// AES-CMAC of the concatenated `parts`, RFC 4493. None of its uses here has an
/// empty message.
fn cmac(radio: &impl Radio, key: &Key, parts: &[&[u8]]) -> Key {
    let double = |block: Key| {
        let value = u128::from_be_bytes(block);
        (value << 1 ^ if value >> 127 != 0 { 0x87 } else { 0 }).to_be_bytes()
    };
    let mut state = [0; 16];
    let mut used = 0;
    for &byte in parts.iter().copied().flatten() {
        if used == 16 {
            state = encrypt(radio, key, state);
            used = 0;
        }
        state[used] ^= byte;
        used += 1;
    }
    let mut subkey = double(encrypt(radio, key, [0; 16]));
    if used < 16 {
        state[used] ^= 0x80;
        subkey = double(subkey);
    }
    encrypt(radio, key, (u128::from_be_bytes(state) ^ u128::from_be_bytes(subkey)).to_be_bytes())
}

/// `f4`, 2.2.6: commits to a random number before it is revealed.
pub fn confirm_value(radio: &impl Radio, own_x: &Coordinate, other_x: &Coordinate, random: &Key) -> Key {
    cmac(radio, random, &[own_x, other_x, &[0]])
}

/// `f5`, 2.2.7. Returns the MacKey, which is for `check_value`, and the long term
/// key.
pub fn derive_keys(
    radio: &impl Radio,
    shared_secret: &Coordinate,
    [phone_random, own_random]: [&Key; 2],
    [phone, own]: [Address; 2],
) -> (Key, Key) {
    const SALT: Key = 0x6C88_8391_AAF5_A538_6037_0BDB_5A60_83BE_u128.to_be_bytes();
    const LENGTH: [u8; 2] = 256_u16.to_be_bytes();
    let key = cmac(radio, &SALT, &[shared_secret]);
    let derive = |counter: u8| {
        let parts: [&[u8]; 7] =
            [&[counter], b"btle", phone_random, own_random, &phone.to_bytes(), &own.to_bytes(), &LENGTH];
        cmac(radio, &key, &parts)
    };
    (derive(0), derive(1))
}

/// `f6`, 2.2.8: proves that the sender knows the MacKey and saw the same pairing.
pub fn check_value(
    radio: &impl Radio,
    mac_key: &Key,
    [sender_random, receiver_random]: [&Key; 2],
    sender_capabilities: [u8; 3],
    [sender, receiver]: [Address; 2],
) -> Key {
    let no_passkey = [0; 16];
    let parts: [&[u8]; 6] = [
        sender_random,
        receiver_random,
        &no_passkey,
        &sender_capabilities,
        &sender.to_bytes(),
        &receiver.to_bytes(),
    ];
    cmac(radio, mac_key, &parts)
}

/// `g2`, 2.2.9: the six digits that the user compares.
pub fn comparison_code(
    radio: &impl Radio,
    [phone_x, own_x]: [&Coordinate; 2],
    [phone_random, own_random]: [&Key; 2],
) -> u32 {
    let [.., a, b, c, d] = cmac(radio, phone_random, &[phone_x, own_x, own_random]);
    u32::from_be_bytes([a, b, c, d]) % 1_000_000
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::{Channel, Time};
    use aes::cipher::{BlockCipherEncrypt, KeyInit};

    /// Computes AES in software. The rest is not used.
    pub struct Software;

    impl Radio for Software {
        fn encrypt(&self, key: &Block, block: &Block) -> Block {
            let mut block = to_bytes(*block).into();
            aes::Aes128::new(&to_bytes(*key).into()).encrypt_block(&mut block);
            to_words(block.into())
        }
        fn random(&mut self) -> Key {
            [0x5A; 16]
        }
        fn now(&self) -> Time {
            Time(0)
        }
        fn set_alarm(&mut self, _: Time) {}
        fn start_sending(&mut self, _: Channel, _: [u8; 2], _: &[u8]) {}
        fn start_listening(&mut self, _: Channel) {}
        fn reply(&mut self, _: [u8; 2], _: &[u8]) {}
        fn keep_listening(&mut self) {}
        fn stop(&mut self) {}
        fn off(&mut self) {}
    }

    pub fn hex<const N: usize>(digits: &str) -> [u8; N] {
        let digits: Vec<u8> = digits.bytes().filter(|byte| *byte != b' ').collect();
        assert_eq!(digits.len(), 2 * N);
        let digit = |at: usize| char::from(digits[at]).to_digit(16).unwrap() as u8;
        std::array::from_fn(|i| digit(2 * i) << 4 | digit(2 * i + 1))
    }

    /// The sample data of Core Vol 3 Part H, Appendix D.
    #[test]
    fn agrees_with_the_specification() {
        let radio = Software;
        let u = hex("20b003d2 f297be2c 5e2c83a7 e9f9a5b9 eff49111 acf4fddb cc030148 0e359de6");
        let v = hex("55188b3d 32f6bb9a 900afcfb eed4e72a 59cb9ac2 f19d7cfb 6b4fdd49 f47fc5fd");
        let n1 = hex("d5cb8454 d177733e ffffb2ec 712baeab");
        let n2 = hex("a6e8e7cc 25a75f6e 216583f7 ff3dc4cf");
        let address = |digits| Address { is_random: false, bytes: reversed(hex(digits)) };
        let addresses = [address("56123737bfce"), address("a713702dcfc1")];

        assert_eq!(confirm_value(&radio, &u, &v, &n1), hex("f2c916f1 07a9bd1c f1eda1be a974872d"));
        assert_eq!(comparison_code(&radio, [&u, &v], [&n1, &n2]), 0x2f9e_d5ba % 1_000_000);

        let secret = hex("ec0234a3 57c8ad05 341010a6 0a397d9b 99796b13 b4f866f1 868d34f3 73bfa698");
        let (mac_key, long_term_key) = derive_keys(&radio, &secret, [&n1, &n2], addresses);
        assert_eq!(mac_key, hex("2965f176 a1084a02 fd3f6a20 ce636e20"));
        assert_eq!(long_term_key, hex("69867911 69d7cd23 980522b5 94750a38"));

        let identity_key = hex("ec0234a3 57c8ad05 341010a6 0a397d9b");
        assert_eq!(address_hash(&radio, &identity_key, hex("708194")), hex("0dfbaa"));
    }

    #[test]
    fn a_private_address_is_known_only_with_its_key() {
        let address = Address::private(&mut Software, &[7; 16]);
        assert_eq!(address.bytes[5] >> 6, 0b01);
        assert!(address.is_private_address_of(&Software, &[7; 16]));
        assert!(!address.is_private_address_of(&Software, &[8; 16]));
    }
}
