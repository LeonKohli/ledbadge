//! Writes the flash: stored objects, the page of the clock, and new firmware.
#![expect(unsafe_code, reason = "an installation replaces this program")]

mod controller;

use crate::{
    chip::{self, Register},
    leds, power, radio, usb,
};
use controller::{DATA_FLASH, PAGE};

pub use controller::reset;

/// The longest time to write one packet, in milliseconds. An erase takes 17, which is longer
/// than most pauses of the radio: Bluetooth packets are lost, and sent again.
const WRITE_MILLIS: u32 = 5;

const PAGE_WORDS: usize = PAGE / size_of::<u32>();
const PIECE_WORDS: usize = 16;

/// The LEDs have to be dark, as nothing switches them. Interrupts are masked here already, so
/// that the radio does not use the pause.
fn change(work: impl FnOnce()) {
    radio::wait_for_pause(WRITE_MILLIS);
    leds::pause();
    chip::without_interrupts(work);
    leds::resume();
    power::feed_watchdog();
}

/// Erases a block behind the running firmware.
pub fn erase(address: u32) {
    change(|| controller::erase_block(address));
}

/// Writes behind the running firmware. The address is a multiple of 4.
pub fn write(mut address: u32, mut data: &[u8]) {
    while !data.is_empty() {
        let page_left = PAGE - address as usize % PAGE;
        let len = data.len().min(page_left).min(PIECE_WORDS * size_of::<u32>());
        let (piece, rest) = data.split_at(len);
        let mut words = [u32::MAX; PIECE_WORDS];
        for (word, bytes) in words.iter_mut().zip(piece.chunks(size_of::<u32>())) {
            let mut filled = [0xFF; size_of::<u32>()];
            for (to, &from) in filled.iter_mut().zip(bytes) {
                *to = from;
            }
            *word = u32::from_le_bytes(filled);
        }
        change(|| controller::write_words(address, &words[..len.div_ceil(size_of::<u32>())]));
        address += len as u32;
        data = rest;
    }
}

/// Reads from the data flash, which is separate and has its own addresses.
pub fn read_data<const N: usize>(address: u32) -> [u32; N] {
    let mut words = [0; N];
    controller::read_data(DATA_FLASH + address, &mut words);
    words
}

/// Replaces a page of the data flash.
pub fn save_data<const N: usize>(address: u32, words: [u32; N]) {
    change(|| {
        controller::erase_page(DATA_FLASH + address);
        controller::write_data(DATA_FLASH + address, &words);
    });
}

pub fn mac_address() -> [u8; 6] {
    let words = controller::mac_address();
    core::array::from_fn(|i| words[i / 4].to_le_bytes()[i % 4])
}

/// Copies a firmware image over the running one and restarts.
///
/// # Safety
/// A whole image has to lie at `from`.
pub unsafe fn install(from: u32, len: u32) -> ! {
    leds::pause();
    // So that the host notices the restart.
    usb::stop();
    chip::without_interrupts(|| {
        // SAFETY: as the caller promises.
        unsafe { replace_firmware(from as usize, len as usize) }
    })
}

/// Runs from the RAM, because it overwrites the code in the flash, and never returns to it.
/// The start comes last: if the power fails before that, the chip has no half firmware to run,
/// and its boot loader can wait for a new one.
#[inline(never)]
#[unsafe(link_section = ".flash_writing.replace_firmware")]
unsafe fn replace_firmware(from: usize, len: usize) -> ! {
    const BLOCK: usize = badge_core::storage::BLOCK as usize;
    let end = len.next_multiple_of(PAGE);
    let mut buffer = [0; PAGE_WORDS];
    let mut lowest = usize::MAX;
    let mut at = end;

    controller::erase_block(0);
    while at > 0 {
        // If a page never takes its content, the watchdog ends the attempts, so that the boot
        // loader can be reached.
        if at < lowest {
            lowest = at;
            power::feed_watchdog();
        }
        if at == end || at.is_multiple_of(BLOCK) {
            controller::erase_block(((at - 1) & !(BLOCK - 1)) as u32);
        }
        at -= PAGE;
        for (i, word) in buffer.iter_mut().enumerate() {
            *word = flash_word(from + at, i);
        }
        controller::write_words(at as u32, &buffer);
        for (i, word) in buffer.iter().enumerate() {
            if flash_word(at, i) != *word {
                // Start this block again.
                at = ((at | (BLOCK - 1)) + 1).min(end);
                break;
            }
        }
    }
    power::restart()
}

/// The compiler must not remember what was in the flash, so it is read like a register.
#[inline(always)]
fn flash_word(page: usize, index: usize) -> u32 {
    Register::at(page + index * size_of::<u32>()).read()
}
