//! The time of day. The board has no 32 kHz crystal, so the real-time clock (RTC) runs on the
//! chip's RC oscillator, which is off by several percent. While the badge is on, the time comes
//! from the CPU's cycle counter, and thus from the 32 MHz crystal. The RTC only covers the time
//! while it is off.
//!
//! What the RTC counts in that time is corrected by its error. The error is measured when the
//! clock is set for the first time after a start: this shows how long the badge was really off.
//! It is kept in the data flash.
//!
//! Internally, times are in ticks of 1/32768 s since 2020.
use crate::{
    chip::{self, CYCLES_PER_SECOND, Register, cycles, lock, unlock},
    flash,
};

const SECOND: u64 = 32768;
const DAY: u64 = 86400 * SECOND;
/// If the RTC is before this, it was reset and never set again.
const YEAR_2025: u64 = 1827 * DAY;

/// A page in the data flash.
const CALIBRATION_ADDRESS: u32 = 0x7E00;
const CALIBRATION_MAGIC: u32 = 0x434B_4C43;

const OSCILLATOR_TUNE: Register<u16> = Register::at(0x4000_102C);
const CRYSTAL_TUNE: Register<u8> = Register::at(0x4000_102E);
const CONFIG: Register<u8> = Register::at(0x4000_102F);
const CRYSTAL_ON: u8 = 0x01;
const OSCILLATOR_ON: u8 = 0x02;
const USE_CRYSTAL: u8 = 0x04;
const FILTER: u8 = 0x08;
const IS_CLOCK_HIGH: u8 = 0x80;

const RTC_MODE: Register<u8> = Register::at(0x4000_1031);
const LOAD_TIME: u8 = 0x40;
const LOAD_DAY: u8 = 0x80;
const RTC_VALUE: Register<u32> = Register::at(0x4000_1034);
const RTC_TICKS: Register<u16> = Register::at(0x4000_1038);
const RTC_TWO_SECONDS: Register<u16> = Register::at(0x4000_103A);
const RTC_DAY: Register<u32> = Register::at(0x4000_103C);

/// What is kept while the badge is off.
#[derive(Clone, Copy, Default)]
struct Calibration {
    /// When the badge was switched off, if it was switched off by this firmware.
    off_at: Option<u64>,
    /// RTC ticks per million real ones while off, 0 if unknown.
    rate: u32,
}

impl Calibration {
    /// The layout has to stay: magic, whether `off_at` is valid, `off_at`, rate, check.
    fn load() -> Self {
        let words: [u32; 6] = flash::read_data(CALIBRATION_ADDRESS);
        let [magic, was_off, low, high, rate, check] = words;
        if magic != CALIBRATION_MAGIC || check != checksum([magic, was_off, low, high, rate]) {
            return Self::default();
        }
        let off_at = u64::from(high) << 32 | u64::from(low);
        Self { off_at: (was_off != 0).then_some(off_at), rate }
    }

    fn save(self) {
        let off_at = self.off_at.unwrap_or_default();
        let content = [
            CALIBRATION_MAGIC,
            self.off_at.is_some().into(),
            off_at as u32,
            (off_at >> 32) as u32,
            self.rate,
        ];
        let [magic, was_off, low, high, rate] = content;
        flash::save_data(CALIBRATION_ADDRESS, [magic, was_off, low, high, rate, checksum(content)]);
    }
}

fn checksum(words: [u32; 5]) -> u32 {
    words.iter().fold(0, |sum: u32, word| sum.rotate_left(5) ^ word)
}

/// How long the badge was off, for the first time that the clock is set after a start.
struct Absence {
    off_at: u64,
    /// According to the RTC.
    counted: u64,
    /// The cycle counter at the start.
    ended_at: u64,
}

pub struct Clock {
    is_set: bool,
    /// The time is counted from this moment, given as time and as cycle counter.
    anchor_ticks: u64,
    anchor_cycles: u64,
    rate: u32,
    absence: Option<Absence>,
}

impl Clock {
    /// Needs to come before the first interrupt, which would disturb the calibration.
    pub fn new() -> Self {
        unlock();
        CONFIG.clear(USE_CRYSTAL | CRYSTAL_ON);
        unlock();
        CONFIG.set(OSCILLATOR_ON);
        lock();
        tune_oscillator();

        let stored = Calibration::load();
        let mut ticks = rtc_read();
        let mut clock = Self {
            is_set: ticks > YEAR_2025,
            anchor_ticks: 0,
            anchor_cycles: 0,
            rate: stored.rate,
            absence: None,
        };
        if clock.is_set
            && let Some(off_at) = stored.off_at
            && ticks >= off_at
        {
            let counted = ticks - off_at;
            clock.absence = Some(Absence { off_at, counted, ended_at: cycles() });
            if stored.rate > 0 {
                ticks = off_at + counted * 1_000_000 / u64::from(stored.rate);
                rtc_write(ticks);
            }
        }
        clock.anchor(ticks);
        if stored.off_at.is_some() {
            Calibration { off_at: None, ..stored }.save();
        }
        clock
    }

    fn anchor(&mut self, ticks: u64) {
        self.anchor_ticks = ticks;
        self.anchor_cycles = cycles();
    }

    fn ticks(&self) -> u64 {
        self.anchor_ticks + to_ticks(cycles() - self.anchor_cycles)
    }

    /// Local time in milliseconds since 2020, if it was ever set.
    pub fn millis(&self) -> Option<u64> {
        self.is_set.then(|| self.ticks() * 1000 / SECOND)
    }

    pub fn set(&mut self, millis: u64) {
        let ticks = millis * SECOND / 1000;
        if let Some(absence) = self.absence.take() {
            self.calibrate(&absence, ticks);
        }
        rtc_write(ticks);
        self.anchor(ticks);
        self.is_set = true;
    }

    /// `ticks` is the right time now.
    fn calibrate(&mut self, absence: &Absence, ticks: u64) {
        let started_at = ticks.wrapping_sub(to_ticks(cycles() - absence.ended_at));
        if started_at < absence.off_at + 600 * SECOND {
            return;
        }
        let rate = (absence.counted * 1_000_000 / (started_at - absence.off_at)) as u32;
        if rate > 500_000 && rate < 1_500_000 {
            // After a trip or a change to summer time, the new time says nothing about the
            // oscillator. The next one then counts as the first.
            let is_plausible = self.rate == 0 || rate.abs_diff(self.rate) < self.rate / 50;
            self.rate = if is_plausible { rate } else { 0 };
            Calibration { off_at: None, rate: self.rate }.save();
        }
    }

    /// Every ten minutes, moves the anchor, so that the product in `to_ticks` cannot overflow,
    /// and corrects the RTC, in case the battery is removed.
    pub fn poll(&mut self) {
        if cycles() - self.anchor_cycles > 600 * u64::from(CYCLES_PER_SECOND) {
            self.anchor(self.ticks());
            if self.is_set {
                rtc_write(self.ticks());
            }
        }
    }

    pub fn switch_off(&mut self) {
        if self.is_set {
            rtc_write(self.ticks());
            Calibration { off_at: Some(self.ticks()), rate: self.rate }.save();
        }
    }
}

fn to_ticks(cycles: u64) -> u64 {
    cycles * SECOND / u64::from(CYCLES_PER_SECOND)
}

/// The RTC counts ticks, units of two seconds, and days.
fn rtc_read() -> u64 {
    loop {
        let day = rtc_day();
        let two_seconds = RTC_TWO_SECONDS.read();
        let ticks = RTC_TICKS.read();
        if day == rtc_day() && two_seconds == RTC_TWO_SECONDS.read() {
            return u64::from(day) * DAY + u64::from(two_seconds) * 2 * SECOND + u64::from(ticks);
        }
    }
}

fn rtc_day() -> u32 {
    RTC_DAY.read() & 0x3FFF
}

fn rtc_load(value: u32, part: u8) {
    chip::without_interrupts(|| {
        unlock();
        RTC_VALUE.write(value);
        RTC_MODE.set(part);
        lock();
    });
}

/// The RTC takes over a value with its own slow clock, days and time of day one after the other,
/// and sometimes that needs a second attempt. If all of them fail, the RTC stays wrong until the
/// next call.
fn rtc_write(ticks: u64) {
    const ATTEMPTS: usize = 5;
    /// A tick is 1831 cycles.
    const SPINS: usize = 20_000;
    let day = (ticks / DAY) as u32;
    for _ in 0..ATTEMPTS {
        let _ = (0..SPINS).any(|_| CONFIG.has(IS_CLOCK_HIGH));
        rtc_load(day, LOAD_DAY);
        if (0..SPINS).any(|_| !RTC_MODE.has(LOAD_DAY) && rtc_day() == day) {
            rtc_load((ticks % DAY) as u32, LOAD_TIME);
            return;
        }
    }
}

// ---- the oscillator

const COUNT: Register<u16> = Register::at(0x4000_1050);
const CLEAR_OVERFLOWS: u16 = 0x4000;
const COUNT_MASK: u16 = 0x3FFF;
const OVERFLOWS: Register<u8> = Register::at(0x4000_1052);
const COUNT_CONTROL: Register<u8> = Register::at(0x4000_1053);
/// How many periods of the oscillator are counted, as a power of two.
const LENGTH: u8 = 0x07;
const IS_DONE: u8 = 0x08;
const COUNT_ON: u8 = 0x20;

/// Cycles in 2^(length + 1) periods of the oscillator. The counter is never reset, so only the
/// difference between two measurements counts.
fn measure() -> i32 {
    while !COUNT_CONTROL.has(IS_DONE) {}
    let before = COUNT.read() & COUNT_MASK;
    while COUNT_CONTROL.has(IS_DONE) {}
    COUNT.set(CLEAR_OVERFLOWS);
    while !COUNT_CONTROL.has(IS_DONE) {}
    let after = COUNT.read() & COUNT_MASK;
    i32::from(after) - i32::from(before) + i32::from(OVERFLOWS.read()) * i32::from(COUNT_MASK + 1)
}

/// The lowest 5 bits of the tune value are the coarse steps, the 8 above them the fine ones.
const COARSE: u16 = 0x1F;
const FINE_SHIFT: u16 = 5;
const FINE_MIDDLE: u16 = 0x80 << FINE_SHIFT;

/// Changes the speed until `length` takes `cycles`, but for less than one `step`.
fn approach(length: u8, cycles: i32, step: i32, shift: u16) {
    const ATTEMPTS: usize = 6;
    while COUNT_CONTROL.read() & LENGTH != length {
        unlock();
        COUNT_CONTROL.replace(LENGTH, length);
    }
    for _ in 0..ATTEMPTS {
        let steps = (measure() - cycles) / step;
        if steps == 0 {
            break;
        }
        let tune = OSCILLATOR_TUNE.read().wrapping_add((steps as u16) << shift);
        unlock();
        OSCILLATOR_TUNE.write(tune);
    }
}

/// The numbers come from Calibration_LSI of WCH's library, which corrects the fine steps once
/// without another measurement. That often leaves an error of several percent.
fn tune_oscillator() {
    unlock();
    CONFIG.set(FILTER);
    CONFIG.clear(FILTER);
    unlock();
    CRYSTAL_TUNE.clear(3);
    CRYSTAL_TUNE.set(1);
    // The value from before a restart is still there. From the end of their range, the fine
    // steps would wrap around to the other one, which is 6 percent away.
    let tune = OSCILLATOR_TUNE.read() & COARSE | FINE_MIDDLE;
    unlock();
    OSCILLATOR_TUNE.write(tune);

    while !COUNT_CONTROL.has(COUNT_ON) {
        unlock();
        COUNT_CONTROL.set(COUNT_ON);
    }
    approach(1, 3662, 74, 0);
    approach(5, 234_375, 55, FINE_SHIFT);
    unlock();
    COUNT_CONTROL.clear(COUNT_ON);
}
