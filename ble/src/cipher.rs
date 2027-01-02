//! The encryption of the link layer: AES-CCM, Core Vol 6 Part E.

use crate::crypto::{Key, reversed, to_words};
use crate::l2cap::MAX_PAYLOAD;
use crate::radio::{Block, Radio};

/// The Message Integrity Check at the end of an encrypted payload.
pub const MIC_LEN: usize = 4;
/// The largest payload in the air.
pub const MAX_SEALED: usize = MAX_PAYLOAD + MIC_LEN;

/// Keys and packet counters of an encrypted connection.
pub struct Cipher {
    session_key: Block,
    initialization_vector: [u8; 8],
    /// The number of the packet that is sent now, and of the next one to arrive.
    sent: u64,
    received: u64,
    /// The phone starts to encrypt first.
    pub is_sending: bool,
    /// The packet that is sent now, once it is encrypted.
    sealed: [u8; MAX_SEALED],
    is_sealed: bool,
}

impl Cipher {
    /// The phone and the badge each choose half of the session key diversifier
    /// and of the initialization vector.
    pub fn new(
        radio: &impl Radio,
        long_term_key: &Key,
        diversifier: [[u8; 8]; 2],
        initialization_vector: [[u8; 4]; 2],
    ) -> Self {
        let mut block = [0; 16];
        block.copy_from_slice(diversifier.as_flattened());
        let mut vector = [0; 8];
        vector.copy_from_slice(initialization_vector.as_flattened());
        Self {
            session_key: radio.encrypt(&to_words(*long_term_key), &to_words(reversed(block))),
            initialization_vector: vector,
            sent: 0,
            received: 0,
            is_sending: false,
            sealed: [0; MAX_SEALED],
            is_sealed: false,
        }
    }

    /// Encrypts a payload that is not empty. Until it is acknowledged, this returns the same
    /// packet again: if it took too long the first time, it is ready when the phone asks again.
    /// Macs and iPhones ignore a reply that comes a little late.
    pub fn seal(&mut self, radio: &impl Radio, header: u8, payload: &[u8]) -> &[u8] {
        let len = payload.len();
        if !self.is_sealed {
            let packet = Packet { cipher: self, radio, number: self.sent, is_from_phone: false };
            let mut sealed = [0; MAX_SEALED];
            sealed[..len].copy_from_slice(payload);
            packet.apply_key_stream(&mut sealed[..len]);
            sealed[len..len + MIC_LEN].copy_from_slice(&packet.mic(header, payload));
            self.sealed = sealed;
            self.is_sealed = true;
        }
        &self.sealed[..len + MIC_LEN]
    }

    pub fn acknowledged(&mut self) {
        self.sent += 1;
        self.is_sealed = false;
    }

    /// Decrypts a payload that is not empty. Returns `None` if it is not from the
    /// phone that has the key.
    pub fn open<'a>(
        &mut self,
        radio: &impl Radio,
        header: u8,
        sealed: &[u8],
        payload: &'a mut [u8; MAX_PAYLOAD],
    ) -> Option<&'a [u8]> {
        let (encrypted, mic) = sealed.split_last_chunk::<MIC_LEN>()?;
        let payload = payload.get_mut(..encrypted.len())?;
        payload.copy_from_slice(encrypted);
        let packet = Packet { cipher: self, radio, number: self.received, is_from_phone: true };
        packet.apply_key_stream(payload);
        let is_genuine = packet.mic(header, payload) == *mic;
        self.received += 1;
        is_genuine.then_some(payload)
    }
}

struct Packet<'a, R> {
    cipher: &'a Cipher,
    radio: &'a R,
    number: u64,
    is_from_phone: bool,
}

/// Written without iterators over chunks: the compiler, which optimizes for size, would leave
/// them as functions in the flash and call them for every byte. That makes a reply too slow.
impl<R: Radio> Packet<'_, R> {
    /// Encrypts a block with the nonce of Part E 2.1 in its middle.
    fn encrypt_nonce(&self, flags: u8, last: u16) -> Block {
        let [a, b, c, d, e, ..] = self.number.to_le_bytes();
        let e = e & 0x7F | u8::from(self.is_from_phone) << 7;
        let [f, g, h, i, j, k, l, m] = self.cipher.initialization_vector;
        let [n, o] = last.to_be_bytes();
        let block = [[flags, a, b, c], [d, e, f, g], [h, i, j, k], [l, m, n, o]];
        self.radio.encrypt(&self.cipher.session_key, &block.map(u32::from_le_bytes))
    }

    fn apply_key_stream(&self, payload: &mut [u8]) {
        let mut number = 1;
        let mut key = [0; 4];
        for (i, byte) in payload.iter_mut().enumerate() {
            if i % 16 == 0 {
                key = self.encrypt_nonce(0x01, number);
                number += 1;
            }
            *byte ^= (key[i / 4 % 4] >> (i % 4 * 8)) as u8;
        }
    }

    /// The encrypted MIC of a payload that is not encrypted.
    fn mic(&self, header: u8, payload: &[u8]) -> [u8; MIC_LEN] {
        /// The sequence numbers and MD may change when a packet is sent again.
        const AUTHENTICATED_HEADER_BITS: u8 = 0b1110_0011;
        let key = &self.cipher.session_key;
        let mut state = self.encrypt_nonce(0x49, payload.len() as u16);
        state[0] ^= u32::from_le_bytes([0, 1, header & AUTHENTICATED_HEADER_BITS, 0]);
        for (i, &byte) in payload.iter().enumerate() {
            if i % 16 == 0 {
                state = self.radio.encrypt(key, &state);
            }
            state[i / 4 % 4] ^= u32::from(byte) << (i % 4 * 8);
        }
        state = self.radio.encrypt(key, &state);
        (state[0] ^ self.encrypt_nonce(0x01, 0)[0]).to_le_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::tests::{Software, hex};

    /// The first packet of the phone in the sample data of Core Vol 6 Part C 1.
    #[test]
    fn agrees_with_the_specification() {
        let mut cipher = Cipher::new(
            &Software,
            &hex("4C68384139F574D836BCF34E9DFB01BF"),
            [reversed(hex("ACBDCEDFE0F10213")), reversed(hex("0213243546576879"))],
            [reversed(hex("BADCAB24")), reversed(hex("DEAFBABE"))],
        );
        assert_eq!(cipher.session_key, to_words(hex("99AD1B5226A37E3E058E3B8E27C2C666")));
        let sealed: [u8; 5] = hex("9F CDA7F448");
        let mut payload = [0; MAX_PAYLOAD];
        assert_eq!(cipher.open(&Software, 0x0F, &sealed, &mut payload), Some(&[6][..]));
        assert_eq!(cipher.open(&Software, 0x0F, &sealed, &mut payload), None, "a repeated packet");
    }
}
