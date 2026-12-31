//! The part of the board that is still in C, and what the C code calls.
#![expect(unsafe_code, reason = "this module is the border to C")]

use crate::{
    chip::{self, CYCLES_PER_MILLI, Register},
    leds, radio, usb,
};
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

const WATCHDOG_COUNT: Register<u8> = Register::at(0x4000_1043);

#[inline(always)]
pub fn feed_watchdog() {
    WATCHDOG_COUNT.write(0);
}

static WOKEN: AtomicBool = AtomicBool::new(false);

/// For an interrupt that has something for the main loop.
#[inline(always)]
pub fn wake() {
    WOKEN.store(true, Relaxed);
}

/// Sleeps for a millisecond or until `wake`. The LED interrupt ends the wait up to 30 times in
/// that time. If the main loop ran every time, that would take more power than drawing the
/// picture.
#[inline(never)]
#[unsafe(link_section = ".highcode.sleep")]
pub fn sleep() {
    let began_at = chip::short_cycles();
    while !WOKEN.load(Relaxed) && chip::short_cycles().wrapping_sub(began_at) < CYCLES_PER_MILLI {
        chip::wait_for_interrupt();
    }
    WOKEN.store(false, Relaxed);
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
extern "C" fn radio_wait_for_pause(millis: u32) {
    radio::wait_for_pause(millis);
}

#[unsafe(no_mangle)]
extern "C" fn radio_switch_off() {
    radio::switch_off();
}

#[unsafe(no_mangle)]
extern "C" fn usb_off() {
    usb::stop();
}
