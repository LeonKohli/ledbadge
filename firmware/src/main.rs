//! The firmware: the main loop, which connects the badge in `core/` to the
//! hardware.
//!
//! The loop sleeps for a millisecond at a time, passes on what has arrived, and draws a
//! frame every 20 milliseconds. Three interrupts work beside it. The timer
//! switches the LEDs and can interrupt the other two. The radio runs the
//! Bluetooth stack in `ble/`, which the loop may only use through
//! `radio::with`. USB moves packets in and out of buffers.
//!
//! If the loop hangs for half a second, the watchdog restarts the badge.
#![no_std]
#![no_main]
#![feature(abi_riscv_interrupt, optimize_attribute)]

mod battery;
mod board;
#[expect(dead_code, reason = "for the drivers that are still in C")]
mod chip;
mod crypto;
mod curve;
mod leds;
mod power;
mod radio;
mod usb;

use badge_core::Badge;
use board::Board;

const FRAME_MILLIS: u32 = 20;

#[expect(unsafe_code, reason = "the startup code calls it by this name")]
#[unsafe(no_mangle)]
extern "C" fn main() -> ! {
    let mut board = Board::start();
    let mut badge = Badge::new(&mut board);
    let mut drawn = 0;
    loop {
        board.poll();
        if let Some(connected) = board.link_change() {
            badge.bluetooth_connected(connected);
        }
        while let Some((link, packet)) = board.receive() {
            if let Some(response) = badge.request(&mut board, link, &packet) {
                board.send(link, response.as_bytes());
            }
        }
        while let Some((address, rssi)) = board.heard() {
            badge.heard(address, rssi);
        }
        while let Some((address, beacon)) = board.heard_beacon() {
            badge.heard_beacon(address, beacon);
        }
        if let Some(button) = board.button() {
            badge.press(&mut board, button);
        }
        let frame = board.millis() / FRAME_MILLIS;
        if frame != drawn {
            drawn = frame;
            // The loop wakes up a few milliseconds late, sometimes more, sometimes
            // less. With the real time, some steps of a scrolling text would last
            // only half as long. The middle of the frame is far from the rounding
            // errors at its edges.
            board.now = frame * FRAME_MILLIS + FRAME_MILLIS / 2;
            let now = board.now;
            let (levels, max) = badge.tick(&mut board, now);
            board.show(levels, max);
            board.pair();
        }
    }
}

/// Never called, see `.cargo/config.toml`, but Rust demands one.
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
