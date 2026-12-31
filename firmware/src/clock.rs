//! The time of day. The driver is still in C, see board/clock.c.
#![expect(unsafe_code, reason = "this module is the border to C")]

use crate::{chip, flash};

mod c {
    // SAFETY: matches board/board.h.
    unsafe extern "C" {
        pub safe fn clock_init();
        pub safe fn clock_get(millis: &mut u64) -> bool;
        pub safe fn clock_set(millis: u64);
        pub safe fn clock_poll();
        pub safe fn clock_power_off();
    }
}

pub struct Clock;

impl Clock {
    /// Needs to come before the first interrupt, which would disturb the calibration.
    pub fn new() -> Self {
        c::clock_init();
        Self
    }

    /// Local time in milliseconds since 2020, if it was ever set.
    pub fn millis(&self) -> Option<u64> {
        let mut millis = 0;
        c::clock_get(&mut millis).then_some(millis)
    }

    pub fn set(&mut self, millis: u64) {
        c::clock_set(millis);
    }

    pub fn poll(&mut self) {
        c::clock_poll();
    }

    pub fn switch_off(&mut self) {
        c::clock_power_off();
    }
}

#[unsafe(no_mangle)]
extern "C" fn board_cycles() -> u64 {
    chip::cycles()
}

#[unsafe(no_mangle)]
extern "C" fn flash_save_data(address: u32, words: &[u32; 6]) {
    flash::save_data(address, *words);
}
