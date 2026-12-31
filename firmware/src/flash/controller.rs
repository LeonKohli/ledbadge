//! The controller of the flash, which behaves like a serial flash chip: a transfer sends a
//! command, an address and data byte by byte.
//!
//! The processor cannot read the flash between `open` and `close`, not even its code. So the
//! linker script puts this module into the RAM and refuses calls from here into the flash,
//! interrupts are masked, and what other modules call must not be inlined there.
//!
//! WCH does not document any of this. It comes from ch5xx_flash.h of
//! <https://github.com/cnlohr/ch32fun> and from WCH's library libISP583.

use crate::chip::{Register, lock, nop, unlock, without_interrupts};

/// One command can write only within a multiple of this.
pub const PAGE: usize = 256;

/// The controller's addresses of the data flash and the MAC address.
pub const DATA_FLASH: u32 = 0xF_0000;
const MAC_ADDRESS: u32 = 0xF_F018;

const ACCESS: Register<u8> = Register::at(0x4000_1044);
const WORD: Register<u32> = Register::at(0x4000_1800);
const BYTE: Register<u8> = Register::at(0x4000_1804);
const CONTROL: Register<u8> = Register::at(0x4000_1806);

const ALLOW_TRANSFERS: u8 = 0x20;
const ALLOW_CHANGES: u8 = 0xC0;

const IDLE: u8 = 0x00;
const RESET: u8 = 0x04;
const TRANSFER: u8 = 0x05;
/// Sends the next byte of `WORD`.
const SEND_FROM_WORD: u8 = 0x15;
const BUSY: u8 = 0x80;

const STATUS_CHANGING: u8 = 0x01;

#[derive(Clone, Copy)]
enum Command {
    Write = 0x02,
    ReadStatus = 0x05,
    AllowChange = 0x06,
    Read = 0x0B,
    EraseBlock = 0x20,
    AllowReset = 0x66,
    ErasePage = 0x81,
    Reset = 0x99,
    /// Ends the mode in which the processor reads the flash.
    EndReading = 0xFF,
}

fn open(access: u8) {
    unlock();
    ACCESS.set(access);
    lock();
    CONTROL.write(RESET);
    begin(Command::EndReading);
    end();
}

fn close() {
    unlock();
    ACCESS.clear(ALLOW_TRANSFERS | ALLOW_CHANGES);
    lock();
}

#[inline(always)]
fn wait() {
    while CONTROL.has(BUSY) {}
}

fn begin(command: Command) {
    CONTROL.write(IDLE);
    CONTROL.write(TRANSFER);
    nop();
    nop();
    BYTE.write(command as u8);
}

fn end() {
    wait();
    CONTROL.write(IDLE);
}

fn send(byte: u8) {
    wait();
    BYTE.write(byte);
}

/// Returns the byte of the last transfer and starts the next one.
fn receive() -> u8 {
    wait();
    BYTE.read()
}

fn begin_at(command: Command, address: u32) {
    begin(command);
    let [_, high, middle, low] = address.to_be_bytes();
    send(high);
    send(middle);
    send(low);
}

fn begin_reading(address: u32) {
    open(ALLOW_TRANSFERS);
    begin_at(Command::Read, address);
    send(0);
    send(0);
}

fn end_reading() {
    end();
    close();
}

fn begin_change(command: Command, address: u32) {
    open(ALLOW_TRANSFERS | ALLOW_CHANGES);
    begin(Command::AllowChange);
    end();
    begin_at(command, address);
}

/// Waits until the flash has erased or written. If that never happens, the watchdog restarts
/// the badge.
fn end_change() {
    end();
    loop {
        begin(Command::ReadStatus);
        receive();
        let status = receive();
        end();
        if status & STATUS_CHANGING == 0 {
            break;
        }
    }
    close();
}

fn erase(command: Command, address: u32) {
    without_interrupts(|| {
        begin_change(command, address);
        end_change();
    });
}

/// Erases 4 KiB.
#[inline(never)]
pub fn erase_block(address: u32) {
    erase(Command::EraseBlock, address);
}

/// Erases 256 bytes of the data flash.
#[inline(never)]
pub fn erase_page(address: u32) {
    erase(Command::ErasePage, address);
}

/// Writes to the program flash, which is encoded. Only `WORD` does that.
#[inline(never)]
pub fn write_words(address: u32, words: &[u32]) {
    without_interrupts(|| {
        begin_change(Command::Write, address);
        for &word in words {
            wait();
            WORD.write(word);
            for _ in 0..size_of::<u32>() {
                wait();
                CONTROL.write(SEND_FROM_WORD);
            }
        }
        end_change();
    });
}

/// Writes to the data flash, which is not encoded.
#[inline(never)]
pub fn write_data(address: u32, words: &[u32]) {
    without_interrupts(|| {
        begin_change(Command::Write, address);
        for word in words {
            for &byte in &word.to_le_bytes() {
                send(byte);
            }
        }
        end_change();
    });
}

#[inline(never)]
pub fn read_data(address: u32, words: &mut [u32]) {
    without_interrupts(|| {
        begin_reading(address);
        for word in words {
            *word = u32::from_le_bytes([receive(), receive(), receive(), receive()]);
        }
        end_reading();
    });
}

/// The MAC address that WCH gave the chip. Like the program flash, it is read through `WORD`.
#[inline(never)]
pub fn mac_address() -> [u32; 2] {
    without_interrupts(|| {
        begin_reading(MAC_ADDRESS);
        let words = [receive_word(), receive_word()];
        end_reading();
        words
    })
}

fn receive_word() -> u32 {
    for _ in 0..size_of::<u32>() {
        receive();
    }
    WORD.read()
}

/// The flash must not be in the middle of a command when the chip restarts or sleeps.
#[inline(never)]
pub fn reset() {
    without_interrupts(|| {
        open(ALLOW_TRANSFERS);
        begin(Command::AllowReset);
        end();
        begin(Command::Reset);
        end();
        close();
    });
}
