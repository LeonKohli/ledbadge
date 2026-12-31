//! The part of the board that is still in C, and what the C code calls.
#![expect(unsafe_code, reason = "this module is the border to C")]

use crate::{leds, usb};

mod c {
    // SAFETY: matches board/board.h.
    unsafe extern "C" {
        pub safe fn board_wake();
    }
}

/// For an interrupt that has something for the main loop.
#[inline(always)]
pub fn wake() {
    c::board_wake();
}

#[unsafe(no_mangle)]
extern "C" fn leds_pause() {
    leds::pause();
}

#[unsafe(no_mangle)]
extern "C" fn leds_resume() {
    leds::resume();
}

#[unsafe(no_mangle)]
extern "C" fn usb_off() {
    usb::stop();
}
