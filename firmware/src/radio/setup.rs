//! What the radio needs once after a reset: register values and a calibration. All of it was
//! copied from WCH's library with the help of iSLER.h from <https://github.com/cnlohr/ch32fun>
//! (MIT, see NOTICE). Each part names the library function it comes from. What the bits mean is
//! unknown unless a comment says so. Keep the values and their order.
use super::registers::{BB_CONTROL, BB_PHY, BB_PHY_1M, BB_START_TX, BB_TX, bb, ll, rf};
use crate::chip::{Register, lock, unlock, wait_micros};

const AUXILIARY_POWER: Register<u8> = Register::at(0x4000_1022);

/// The highest step, LL_TX_POWEER_6_DBM in CH58xBLE_LIB.h. Where many devices send, more of a
/// weaker signal is lost.
const POWER_6_DBM: u32 = 0x3D;

pub fn load_registers() {
    // RFEND_Reset and RFEND_DevInit
    rf(3).write(0x1101);
    wait_micros(2);
    rf(3).write(0);
    wait_micros(2);
    rf(3).write(0x1101);
    rf(10).write(0x480);
    for (number, clear, set) in [
        (18, 0x7707_000F, 0xA400_0009),
        (19, 0x0100_0777, 0x0200_0333),
        (20, 0x0000_F000, 0x0000_4000),
        (21, 0x0000_100F, 0x0000_008C),
        (15, 0xE700_F000, 0x4200_8000),
        (11, 0x0703_3000, 0x0072_2000),
        (12, 0x7000_07FF, 0x5070_0000),
        (14, 0x00F8_0000, 0x8088_0000),
    ] {
        rf(number).replace(clear, set);
    }

    // LLE_DevInit. Probably the times for switching between sending and receiving, in pairs for
    // the different PHYs.
    for (i, value) in [0x8C, 0x76, 0x8C, 0x3C, 0x8C, 0x3C, 0x8C, 0x76].into_iter().enumerate() {
        ll(5 + 2 * i).write(value);
    }

    // BB_DevInit, and then the values for the 1M PHY
    BB_CONTROL.set(BB_START_TX | 0x1000_0000);
    bb(13).write(0x1D0);
    BB_TX.write(POWER_6_DBM << 25 | 0x8001_0E78);
    unlock();
    AUXILIARY_POWER.set(0x10);
    lock();
    BB_CONTROL.replace(BB_PHY, BB_PHY_1M);
    for (number, value) in
        [(4, 0x37_22D0), (5, 0x810_1901), (6, 0x3_1624), (8, 0x9_0083), (9, 0x100_6310), (10, 0x28BE)]
    {
        bb(number).write(value);
    }
}

/// The library calls these nCO and nGA.
struct Tuning {
    capacitor: i32,
    gain: i32,
}

/// If the chip takes longer, the library uses the values that are there, too.
fn wait_for(is_done: impl Fn() -> bool) {
    let _ = (0..50_000).any(|_| is_done());
}

/// The chip finds its settings for 2401 MHz + `steps` * 2 MHz.
fn find_tuning(steps: u32) -> Tuning {
    rf(1).clear(1);
    rf(14).replace(0x1_FF00, (0xBF + steps) << 8);
    rf(1).set(1);
    wait_for(|| rf(36).read() >> 25 & 3 == 3);
    Tuning { capacitor: (rf(36).read() & 0x3F) as i32, gain: (rf(37).read() >> 10 & 0x7F) as i32 }
}

/// RF 40 to 52 are a table with four bits for each correction.
fn set_correction(index: usize, value: i32) {
    let shift = index % 8 * 4;
    rf(40 + index / 8).replace(0xF << shift, (value.cast_unsigned() & 0xF) << shift);
}

/// The library divides without a check, and by zero, the processor calculates -1.
fn divide(value: i32, by: i32) -> i32 {
    value.checked_div(by).unwrap_or(-1)
}

/// RFEND_TXCtune and RFEND_TXFtune: measures the lowest, the middle and the highest frequency and
/// interpolates the corrections in between, first those for the capacitor and then those for the
/// gain.
fn tune_transmitter() {
    rf(1).clear(0x100);
    rf(10).clear(0x1000);
    rf(11).clear(0x10);
    rf(2).set(0x2_0000);
    rf(1).set(0x10);
    let low = find_tuning(0);
    let high = find_tuning(40);
    let middle = find_tuning(20);

    let below = low.capacitor - middle.capacitor;
    let above = middle.capacitor - high.capacitor;
    let corrections = (0..40)
        .map(|i| below * (39 - i) / 39)
        .chain((0..42).map(|i| above * (i + 1) / 40))
        .chain((0..11).map(|i| divide((middle.gain - high.gain) * (10 - i), above) | 8))
        .chain((0..10).map(|i| divide((low.gain - middle.gain) * (i + 1), below)));
    for (index, value) in corrections.enumerate() {
        set_correction(index, value);
    }

    rf(1).clear(0x11);
    rf(10).set(0x1000);
    rf(11).set(0x10);
    rf(14).replace(0x7F00_003F, (middle.gain << 24 | middle.capacitor).cast_unsigned());
    rf(1).set(0x100);
}

/// RFEND_RXFilter: the chip measures its filter and the result is written back.
fn tune_receive_filter() {
    rf(20).clear(0x1_0000);
    rf(2).set(0x20_0000);
    rf(3).clear(0x10);
    wait_micros(1);
    rf(3).set(0x10);
    rf(1).set(0x1000);
    wait_for(|| rf(39).has(0x100));
    wait_micros(1);
    rf(20).replace(0x1F, 0x1_0000 | rf(39).read() & 0x1F);
    rf(2).clear(0x20_0000);
}

/// RFEND_RXAdc
fn start_receive_adc() {
    rf(22).clear(0x1_0000);
    rf(2).set(0x1_0000);
    rf(3).clear(0x100);
    rf(1).clear(0x1_0000);
    rf(3).set(0x100);
    rf(1).set(0x1_0000);
}

pub fn calibrate() {
    tune_transmitter();
    tune_receive_filter();
    start_receive_adc();
}
