//! The registers of the Bluetooth radio, as far as they are known. WCH does not document them.
//! The names follow, where it has one, iSLER.h from <https://github.com/cnlohr/ch32fun> (MIT, see
//! NOTICE).
use crate::chip::Register;

/// Baseband: the digital part, which handles single packets.
pub const fn bb(number: usize) -> Register<u32> {
    Register::at(0x4000_C100 + 4 * number)
}

pub const BB_CONTROL: Register<u32> = bb(0);
pub const BB_CHANNEL: u32 = 0x7F;
pub const BB_MODE: u32 = 0x180;
pub const BB_MODE_OFF: u32 = 0x80;
pub const BB_MODE_ON: u32 = 0x100;
pub const BB_PHY: u32 = 0x3000;
pub const BB_PHY_1M: u32 = 0x1000;
pub const BB_START_TX: u32 = 0x80_0000;
pub const BB_CRC_INIT: Register<u32> = bb(1);
pub const BB_ACCESS_ADDRESS: Register<u32> = bb(2);
pub const BB_TX: Register<u32> = bb(11);
/// Sending waits, because the packet is not ready.
pub const BB_TX_HOLD: u32 = 3;
pub const BB_TX_HOLD_ON: u32 = 1;
pub const BB_RSSI: Register<u32> = bb(12);
pub const BB_RSSI_SHIFT: u32 = 15;
pub const BB_STATUS: Register<u32> = bb(14);
/// An access address was found.
pub const BB_RECEIVING: u32 = 0x40;
pub const BB_CRC_ERROR: u32 = 0x20;

/// Link layer: controls the baseband and has several timers that count down.
pub const fn ll(number: usize) -> Register<u32> {
    Register::at(0x4000_C200 + 4 * number)
}

pub const LL_COMMAND: Register<u32> = ll(0);
pub const LL_RX: u32 = 1;
pub const LL_TX: u32 = 2;
pub const LL_ACTIVE: u32 = LL_RX | LL_TX;
pub const LL_STOP: u32 = 8;
pub const LL_SWITCHING: Register<u32> = ll(1);
/// Receives after sending and sends after receiving.
pub const LL_AUTO: u32 = 1;
/// Cleared by writing ones.
pub const LL_STATUS: Register<u32> = ll(2);
pub const LL_INTERRUPTS: Register<u32> = ll(3);
/// A bit for replies and one for first packets.
pub const LL_TX_DONE: u32 = 0x9;
pub const LL_RX_DONE: u32 = 0x6;
pub const LL_ALARM_DONE: u32 = 0x2000;
pub const LL_CLOCK_DONE: u32 = 0x4000;
pub const LL_MODE: Register<u32> = ll(20);
pub const LL_MODE_RUNNING: u32 = 7;
pub const LL_MODE_OFF: u32 = 0x80;
pub const LL_MODE_RX: u32 = 0xD9;
pub const LL_MODE_TX: u32 = 0xDA;
pub const LL_MODE_TUNE: u32 = 0xDD;
pub const LL_ALARM: Register<u32> = ll(25);
pub const LL_CLOCK: Register<u32> = ll(26);
pub const LL_TX_BUFFER: Register<u32> = ll(28);
pub const LL_RX_BUFFER: Register<u32> = ll(29);

/// RF front end: the analog part.
pub const fn rf(number: usize) -> Register<u32> {
    Register::at(0x4000_D000 + 4 * number)
}

pub const RF_POWER: Register<u32> = rf(2);
pub const RF_POWER_ON: u32 = 0x33_0000;
/// The part that the link layer's timers need.
pub const RF_POWER_TIMERS: u32 = 0x1_0000;
pub const RF_SYNTHESIZER: Register<u32> = rf(11);
/// Instead of the one for BB_CHANNEL.
pub const RF_MANUAL_FREQUENCY: u32 = 2;
