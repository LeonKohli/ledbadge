//! AES for the encryption of Bluetooth, and the random numbers.
//!
//! WCH does not document the AES unit. The registers and their use come from the AES example
//! in <https://github.com/cnlohr/ch32fun> (MIT, see NOTICE).
use crate::{
    battery,
    chip::{self, Register},
};
use badge_ble::Block;

const CONTROL: Register<u32> = Register::at(0x4000_C300);
const START: u32 = 1;
const RESET: u32 = 0x100;
const DATA: usize = 0x4000_C318;
const KEY: usize = 0x4000_C328;

/// The lowest bits of a sample of the battery voltage are noise. This is many times more than
/// the 128 bits that are needed.
const NOISE_BLOCKS: usize = 1024;

const fn word(base: usize, index: usize) -> Register<u32> {
    Register::at(base + 4 * index)
}

/// Only for the radio interrupt, or while it is masked: there is one AES unit.
pub fn encrypt(key: &Block, block: &Block) -> Block {
    CONTROL.write(RESET);
    CONTROL.write(0);
    for (i, (&key, &data)) in key.iter().zip(block).enumerate() {
        word(KEY, i).write(key);
        word(DATA, i).write(data);
    }
    CONTROL.set(START);
    while CONTROL.has(START) {}
    core::array::from_fn(|i| word(DATA, i).read())
}

pub struct Random {
    key: Block,
}

impl Random {
    pub const fn new() -> Self {
        Self { key: [0; 4] }
    }

    /// Condenses the noise with a CBC-MAC. Needs the ADC, so it comes after `Battery::new` and
    /// before the first measurement.
    pub fn seed(&mut self) {
        for _ in 0..NOISE_BLOCKS {
            for word in &mut self.key {
                *word ^= u32::from(battery::convert()) << 20 ^ chip::short_cycles();
            }
            self.key = encrypt(&[0; 4], &self.key);
        }
    }

    /// Replaces the key each time, so that later nobody can calculate what the numbers were
    /// ("fast key erasure").
    pub fn next(&mut self) -> Block {
        let now = chip::short_cycles();
        let random = encrypt(&self.key, &[1, now, 0, 0]);
        self.key = encrypt(&self.key, &[2, now, 0, 0]);
        random
    }
}
