//! Writes the flash: stored objects, the page of the clock, and new firmware.
#![expect(unsafe_code, reason = "WCH's routine is a library, and an installation replaces this program")]

use crate::{
    chip::{self, Register},
    leds, power, radio, usb,
};
use badge_core::storage::BLOCK;
use core::ptr::null_mut;

/// The longest time to write one packet, in milliseconds. An erase takes 17, which is longer
/// than most pauses of the radio: Bluetooth packets are lost, and sent again.
const WRITE_MILLIS: u32 = 5;

const PAGE: usize = 256;
const PAGE_WORDS: usize = PAGE / size_of::<u32>();
const PIECE_WORDS: usize = 16;

#[derive(Clone, Copy)]
enum Command {
    Erase = 0x01,
    Write = 0x02,
    Reset = 0x04,
    Information = 0x06,
    EraseData = 0x09,
    WriteData = 0x0A,
    ReadData = 0x0B,
}

const MAC_ADDRESS: u32 = 0x7F018;

/// WCH's routine. While flash is erased or written, no code can run from it, so the routine
/// runs from the RAM and masks all interrupts itself.
///
/// # Safety
/// `buffer` has to fit the command, and the running code must not lie in what it changes.
#[inline(always)]
unsafe fn run(command: Command, address: u32, buffer: *mut u32, len: usize) {
    unsafe extern "C" {
        fn FLASH_EEPROM_CMD(command: u8, address: u32, buffer: *mut u32, len: u32) -> u32;
    }
    // The result is not used: whoever writes reads it back, as Upload::commit in
    // core/src/storage.rs does.
    // SAFETY: as the caller promises.
    let _ = unsafe { FLASH_EEPROM_CMD(command as u8, address, buffer, len as u32) };
}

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
    // SAFETY: Board::flash_erase has checked the address.
    change(|| unsafe { run(Command::Erase, address, null_mut(), BLOCK as usize) });
}

/// Writes behind the running firmware.
pub fn write(mut address: u32, data: &[u8]) {
    for piece in data.chunks(PIECE_WORDS * size_of::<u32>()) {
        let mut words = [u32::MAX; PIECE_WORDS];
        for (word, bytes) in words.iter_mut().zip(piece.chunks(size_of::<u32>())) {
            let mut filled = [0xFF; size_of::<u32>()];
            for (to, &from) in filled.iter_mut().zip(bytes) {
                *to = from;
            }
            *word = u32::from_le_bytes(filled);
        }
        // SAFETY: Board::flash_write has checked the address, and the routine only reads the
        // buffer.
        change(|| unsafe {
            run(Command::Write, address, words.as_mut_ptr(), piece.len().next_multiple_of(size_of::<u32>()));
        });
        address += piece.len() as u32;
    }
}

/// Reads from the data flash, which is separate and has its own addresses.
pub fn read_data<const N: usize>(address: u32) -> [u32; N] {
    let mut words = [0; N];
    // SAFETY: fills the buffer.
    unsafe { run(Command::ReadData, address, words.as_mut_ptr(), size_of::<[u32; N]>()) };
    words
}

/// Replaces a page of the data flash.
pub fn save_data<const N: usize>(address: u32, mut words: [u32; N]) {
    change(|| {
        // SAFETY: no code lies in the data flash.
        unsafe { run(Command::EraseData, address, null_mut(), PAGE) };
        // SAFETY: as above, and the routine only reads the buffer.
        unsafe { run(Command::WriteData, address, words.as_mut_ptr(), size_of::<[u32; N]>()) };
    });
}

/// The MAC address that WCH gave the chip.
pub fn mac_address() -> [u8; 6] {
    let mut words = [0; 2];
    // SAFETY: writes two words.
    unsafe { run(Command::Information, MAC_ADDRESS, words.as_mut_ptr(), 0) };
    core::array::from_fn(|i| words[i / 4].to_le_bytes()[i % 4])
}

/// The flash must not be in the middle of a command when the chip restarts or sleeps.
#[inline(always)]
pub fn reset() {
    // SAFETY: only ends commands.
    unsafe { run(Command::Reset, 0, null_mut(), 0) };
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
#[unsafe(link_section = ".highcode.replace_firmware")]
unsafe fn replace_firmware(from: usize, len: usize) -> ! {
    const BLOCK: usize = badge_core::storage::BLOCK as usize;
    let end = len.next_multiple_of(PAGE);
    let mut buffer = [0; PAGE_WORDS];
    let mut lowest = usize::MAX;
    let mut at = end;

    // SAFETY: nothing runs from the flash any more, here and below.
    unsafe { run(Command::Erase, 0, null_mut(), BLOCK) };
    while at > 0 {
        // If a page never takes its content, the watchdog ends the attempts, so that the boot
        // loader can be reached.
        if at < lowest {
            lowest = at;
            power::feed_watchdog();
        }
        if at == end || at.is_multiple_of(BLOCK) {
            // SAFETY: see above.
            unsafe { run(Command::Erase, ((at - 1) & !(BLOCK - 1)) as u32, null_mut(), BLOCK) };
        }
        at -= PAGE;
        for (i, word) in buffer.iter_mut().enumerate() {
            *word = flash_word(from + at, i);
        }
        // SAFETY: see above.
        unsafe { run(Command::Write, at as u32, buffer.as_mut_ptr(), PAGE) };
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
