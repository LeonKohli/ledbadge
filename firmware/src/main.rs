//! The firmware: the main loop, which connects the badge in `core/` to the
//! hardware.
//!
//! The loop sleeps until an interrupt, passes on what has arrived, and draws a
//! frame every 20 milliseconds. Three interrupts work beside it. The timer
//! switches the LEDs and can interrupt the other two. The radio runs the
//! Bluetooth stack in `ble/`, which the loop may only use through
//! `radio::with`. USB moves packets in and out of buffers.
//!
//! If the loop hangs for half a second, the watchdog restarts the badge.
#![no_std]
#![no_main]

mod board;
mod radio;

use badge_core::Badge;
use board::Board;

const FRAME_MILLIS: u32 = 20;

#[expect(unsafe_code, reason = "the startup code calls it by this name")]
#[unsafe(no_mangle)]
extern "C" fn main() -> ! {
    let mut board = Board::start();
    let mut badge = Badge::new(&mut board);
    let mut drawn_at = 0;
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
        if let Some(button) = board.button() {
            badge.press(&mut board, button);
        }
        let now = board.millis();
        if now.wrapping_sub(drawn_at) >= FRAME_MILLIS {
            drawn_at = now;
            let (levels, max) = badge.tick(&mut board, now);
            board.show(levels, max);
            board.pair();
        }
    }
}

/// Waits for the watchdog to restart the badge.
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
