//! The LED matrix. It is charlieplexed: 23 pins drive 44 x 11 LEDs, because any pin can be high,
//! low or disconnected. Two neighbouring columns form a group, whose 22 LEDs connect one pin with
//! each of the 22 others. The groups take turns: the pin of the group is high, and the pins of
//! the LEDs to be lit are low.
//!
//! Brightness is binary code modulation: a group is lit once for each bit that is set in the
//! brightness of its LEDs, for a time proportional to the value of the bit. Bit 0 would be too
//! short to switch. It is as long as bit 1, but only shown in every other frame. Showing it less
//! often would flicker.
//!
//! Text has few different levels. A group with fewer of them than bits is lit once for each level
//! instead, with all LEDs that are at least that bright, for as long as the level is above the
//! next lower one. Every time costs an interrupt.
//!
//! All LEDs of a group share the current of one pin. The more are lit, the less each one gets:
//! about 1 / (n + SHARED_LOAD). The time is stretched by the same factor, so a pixel looks the
//! same whatever is lit next to it. A picture with few lit pixels therefore takes less time. Up to
//! STEADY_MAX the rest of the frame is dark. Above, such a picture repeats more often and is
//! brighter, until MIN_FRAME_CYCLES limits it.
#![expect(unsafe_code, reason = "an interrupt shares the frames")]

use crate::{
    chip::{self, CYCLES_PER_SECOND, Interrupt, PORT_A, PORT_B, Port, Priority, Register, Shared},
    radio,
};
use badge_core::{HEIGHT, Levels, WIDTH};
use core::sync::atomic::{AtomicBool, AtomicU8, Ordering::Relaxed, Ordering::SeqCst, compiler_fence};

const PINS: usize = 23;
const GROUPS: usize = WIDTH / 2;
/// From bit 1 to bit 7.
const BITS: usize = 7;

/// Fits the measured voltage at the low side of the LEDs.
const SHARED_LOAD: u32 = 5;
/// For bit 1 and one LED. Full brightness is 252, which is bits 2 to 7, or 2 + 4 + ... + 64 = 126
/// times bit 1. With all LEDs lit, a frame takes 22 groups * 126 * (22 + SHARED_LOAD) * 7 cycles,
/// which is 114 frames per second at 60 MHz.
const UNIT_CYCLES: u32 = 7;
const MIN_FRAME_CYCLES: u32 = CYCLES_PER_SECOND / 230;
/// Up to this brightness a frame has a fixed length, of which three make one picture. So every
/// picture is shown for the same time, and there is time for finer steps of brightness. Brighter,
/// a frame with all LEDs lit would take longer.
const STEADY_MAX: u8 = 140;
const STEADY_CYCLES: u32 = CYCLES_PER_SECOND / 150;
/// Slots up to this length end by busy-waiting in the interrupt that began them.
const BUSY_WAIT_CYCLES: u32 = 400;
/// Time until the LEDs really change, after the timer has expired and after a busy-wait.
const TIMER_LATENCY: u32 = 224;
const BUSY_WAIT_LATENCY: u32 = 28;
/// Slots longer than this vary in length.
const JITTER_MIN_CYCLES: u32 = 2500;
/// Until the interrupt checks again whether the radio is busy.
const RADIO_RETRY_CYCLES: u32 = 500;

/// Pins of both ports in one word: port B as it is, and port A shifted to bits that the LEDs on
/// port B do not use.
const A_SHIFT: u32 = 12;
const ALL_A: u32 = 1 << 4 | 1 << 10 | 1 << 11 | 1 << 12 | 1 << 15;
const ALL_B: u32 = 0x3C_F3FF;

const fn a(pin: u8) -> u8 {
    pin + A_SHIFT as u8
}

const fn b(pin: u8) -> u8 {
    pin
}

/// The bits of the pins. In the RAM, as the flash is slow to read.
#[unsafe(link_section = ".data.pins")]
static LED_PINS: [u8; PINS] = [
    a(15),
    b(18),
    b(0),
    b(7),
    a(12),
    a(10),
    a(11),
    b(9),
    b(8),
    b(15),
    b(14),
    b(13),
    b(12),
    b(5),
    a(4),
    b(3),
    b(4),
    b(2),
    b(1),
    b(6),
    b(21),
    b(20),
    b(19),
];

const MAX_SLOTS: usize = GROUPS * (BITS + 1);
/// Marks a slot that is only shown in every other frame.
const ALTERNATES: u8 = 0x80;

/// A slot is the time in which one group shows the same LEDs. A frame lists the slots in the order
/// in which they are shown.
struct Frame {
    /// The pins that are low.
    low: [u32; MAX_SLOTS],
    cycles: [u16; MAX_SLOTS],
    /// May have ALTERNATES.
    group: [u8; MAX_SLOTS],
    len: u8,
    /// When to show it first, if its length is fixed.
    begins_at: Option<u32>,
}

impl Frame {
    const EMPTY: Self = Self { low: [0; _], cycles: [0; _], group: [0; _], len: 0, begins_at: None };

    /// `weight` is the time for one LED, in multiples of bit 1.
    #[inline(never)]
    fn add(&mut self, group: u8, low: u32, weight: u32) {
        let slot = usize::from(self.len);
        if slot < MAX_SLOTS {
            self.low[slot] = low;
            self.cycles[slot] = ((low.count_ones() + SHARED_LOAD) * UNIT_CYCLES * weight) as u16;
            self.group[slot] = group;
            self.len += 1;
        }
    }
}

/// A double buffer. The interrupt reads the frame `SHOWN`. The main loop fills the other one, but
/// only while `PENDING` is false, and then sets it. At the end of a frame, and once it is time for
/// the other one, the interrupt swaps them and clears `PENDING`.
static FRAMES: [Shared<Frame>; 2] = [const { Shared::new(Frame::EMPTY) }; 2];
static SHOWN: AtomicU8 = AtomicU8::new(0);
static PENDING: AtomicBool = AtomicBool::new(false);
static PAUSED: AtomicBool = AtomicBool::new(true);

#[inline(always)]
fn release() {
    PORT_A.direction().clear(ALL_A);
    PORT_B.direction().clear(ALL_B);
}

#[inline(always)]
fn light(high: u32, low: u32) {
    #[inline(always)]
    fn set(port: Port, all: u32, high: u32, low: u32) {
        port.output().replace(all, high & all);
        port.pull_down_or_drive().replace(all, (high | low) & all);
    }
    release();
    set(PORT_A, ALL_A, high >> A_SHIFT, low >> A_SHIFT);
    set(PORT_B, ALL_B, high, low);
    PORT_A.direction().set((high | low) >> A_SHIFT & ALL_A);
    PORT_B.direction().set((high | low) & ALL_B);
}

/// How bright the LEDs of a group are, in bytes: the pin with bit `n` has byte `n / 8` of word
/// `n % 8`. So one bit of all bytes makes a word of pins with only 8 steps.
type Amounts = [u32; 8];

/// The pins for which `lit` sets the lowest bit of their byte.
#[inline(always)]
fn pins(amounts: &Amounts, lit: impl Fn(u32) -> u32) -> u32 {
    amounts.iter().rev().fold(0, |pins, &four| pins << 1 | lit(four) & 0x0101_0101)
}

/// One slot for each level. An LED is also lit in the slots of all lower levels.
fn add_levels(frame: &mut Frame, group: u8, amounts: &Amounts, levels: [u32; 4]) {
    let mut below = 0;
    for (start, mut levels) in (0..).step_by(32).zip(levels) {
        while levels != 0 {
            let level = start + levels.trailing_zeros();
            levels &= levels - 1;
            // From `level` on, the sum reaches bit 7 of the byte.
            let rest = (0x80 - level) * 0x0101_0101;
            let low = pins(amounts, |four| ((four >> 1 & 0x7F7F_7F7F) + rest) >> 7);
            frame.add(group, low, level - below);
            below = level;
        }
    }
}

/// One slot for each bit from bit 1.
fn add_bits(frame: &mut Frame, group: u8, amounts: &Amounts, used_bits: u32) {
    for bit in (1..=BITS as u32).filter(|bit| used_bits >> bit & 1 != 0) {
        frame.add(group, pins(amounts, |four| four >> bit), 1 << (bit - 1));
    }
}

/// From the top, the LEDs of a group alternate between its two columns.
fn add_group(frame: &mut Frame, group: usize, columns: &[[u8; HEIGHT]; 2], scale: u32) {
    let mut amounts = [0; _];
    let mut levels = [0_u32; 4];
    let mut used_bits = 0;
    for (side, column) in columns.iter().enumerate() {
        for (y, &level) in column.iter().enumerate() {
            let level = u32::from(level);
            // Squared, as the eye sees about the square root of the light. sim/src/lib.rs
            // calculates the same.
            let amount = level.wrapping_mul(level).wrapping_mul(scale).wrapping_add(0x80_0000) >> 24;
            if amount == 0 {
                continue;
            }
            // The board swaps the top LEDs of the first two columns.
            let led = (2 * y + side) ^ usize::from(group == 0 && y == 0);
            let pin = LED_PINS[if led < group { led } else { led + 1 }];
            amounts[usize::from(pin % 8)] |= amount << (pin & !7);
            levels[amount as usize / 64] |= 1 << (amount / 2 % 32);
            used_bits |= amount;
        }
    }
    if used_bits & 1 != 0 {
        frame.add(group as u8 | ALTERNATES, pins(&amounts, |four| four), 1);
    }
    levels[0] &= !1;
    if levels.iter().map(|levels| levels.count_ones()).sum::<u32>() <= (used_bits >> 1).count_ones() {
        add_levels(frame, group as u8, &amounts, levels);
    } else {
        add_bits(frame, group as u8, &amounts, used_bits);
    }
}

/// Levels from 0 to 255 are perceptually even steps and are scaled down so that 255 becomes
/// `max`. Drops the picture if the previous one has not been shown yet. It should appear when
/// `chip::short_cycles` is `begins_at`.
#[inline(never)]
#[optimize(speed)]
pub fn show(levels: &Levels, max: u8, begins_at: u32) {
    /// Only the main loop uses it.
    static LAST: Shared<(Levels, u8)> = Shared::new(([[0; HEIGHT]; WIDTH], 0));

    if PENDING.load(Relaxed) {
        return;
    }
    // SAFETY: this function does not call itself.
    let last = unsafe { &mut *LAST.get() };
    if last.1 == max && last.0 == *levels {
        return;
    }
    *last = (*levels, max);
    // SAFETY: the interrupt does not read this frame while PENDING is false.
    let frame = unsafe { &mut *FRAMES[usize::from(SHOWN.load(Relaxed) ^ 1) % 2].get() };
    frame.len = 0;
    let mut scale = u32::from(max) * u32::from(max);
    frame.begins_at = (max <= STEADY_MAX).then_some(begins_at);
    if frame.begins_at.is_some() {
        // Lit longer, as the frame is longer.
        scale = scale * (STEADY_CYCLES / 1000) / (MIN_FRAME_CYCLES / 1000);
    }
    for (group, columns) in levels.as_chunks().0.iter().enumerate() {
        add_group(frame, group, columns, scale);
    }
    // The interrupt may read the frame as soon as PENDING is set.
    compiler_fence(SeqCst);
    PENDING.store(true, Relaxed);
}

/// What the interrupt remembers.
struct Player {
    /// Prepared by one interrupt for the following one.
    high: u32,
    low: u32,
    cycles: u32,
    slot: usize,
    round: u32,
    /// How long the current frame has taken so far.
    frame_cycles: u32,
    /// When the next frame begins, while their length is fixed.
    next_at: u32,
    /// Whether the prepared slot is the one that waits for that.
    is_waiting: bool,
    random: u16,
}

static PLAYER: Shared<Player> = Shared::new(Player {
    high: 0,
    low: 0,
    cycles: 0,
    slot: 0,
    round: 0,
    frame_cycles: 0,
    next_at: 0,
    is_waiting: false,
    random: 0xACE1,
});

impl Player {
    /// From 0 to 255. Without jitter, the LEDs can switch in step with the radio events for
    /// seconds, and Bluetooth connections break.
    #[inline(always)]
    fn jitter(&mut self) -> u32 {
        self.random ^= self.random << 7;
        self.random ^= self.random >> 9;
        self.random ^= self.random << 8;
        u32::from(self.random & 0xFF)
    }

    /// Neighbouring groups alternate in different frames.
    #[inline(always)]
    fn is_due(&self, group: u8) -> bool {
        group & ALTERNATES == 0 || (self.round ^ u32::from(group)) & 1 == 1
    }

    /// Whether the next frame can be this one. Moves `next_at` to the time at which it should begin,
    /// if that is near.
    #[inline(always)]
    fn is_time_for(&mut self, frame: &Frame) -> bool {
        let Some(begins_at) = frame.begins_at else { return true };
        let ahead = begins_at.wrapping_sub(self.next_at).cast_signed();
        if ahead.unsigned_abs() <= STEADY_CYCLES / 2 {
            self.next_at = begins_at;
        }
        ahead <= (STEADY_CYCLES / 2).cast_signed()
    }

    /// How long to stay dark until the next frame.
    #[inline(always)]
    fn wait(&mut self) -> u32 {
        let now = chip::short_cycles();
        let rest = self.next_at.wrapping_sub(now);
        // `is_time_for` adds up to half a frame.
        if rest > 2 * STEADY_CYCLES {
            // It is over: something took longer than a frame.
            self.next_at = now;
            return BUSY_WAIT_CYCLES;
        }
        rest.max(BUSY_WAIT_CYCLES) + self.jitter()
    }

    /// Prepares the next slot, or a dark one to fill up a short frame.
    #[inline(never)]
    fn prepare_next(&mut self) {
        let mut frame = shown_frame();
        while self.slot < usize::from(frame.len) && !self.is_due(frame.group[self.slot % MAX_SLOTS]) {
            self.slot += 1;
        }
        if self.slot >= usize::from(frame.len) {
            let rest = if self.frame_cycles + BUSY_WAIT_CYCLES < MIN_FRAME_CYCLES {
                MIN_FRAME_CYCLES - self.frame_cycles
            } else {
                0
            };
            self.slot = 0;
            self.frame_cycles = 0;
            self.round = self.round.wrapping_add(1);
            self.next_at = self.next_at.wrapping_add(STEADY_CYCLES);
            if PENDING.load(Relaxed) && self.is_time_for(pending_frame()) {
                SHOWN.store(SHOWN.load(Relaxed) ^ 1, Relaxed);
                PENDING.store(false, Relaxed);
                frame = shown_frame();
            }
            if frame.begins_at.is_some() {
                self.high = 0;
                self.low = 0;
                self.is_waiting = true;
                return;
            }
            // If the first slot is not due, a dark one goes first, and the next call looks for
            // one that is.
            if rest > 0 || frame.len == 0 || !self.is_due(frame.group[0]) {
                self.high = 0;
                self.low = 0;
                self.cycles = rest + BUSY_WAIT_CYCLES + self.jitter();
                return;
            }
        }
        let slot = self.slot % MAX_SLOTS;
        self.high = 1 << LED_PINS[usize::from(frame.group[slot] & !ALTERNATES) % PINS];
        self.low = frame.low[slot];
        self.cycles = frame.cycles[slot].into();
        // Centred on zero, to keep the brightness.
        if self.cycles > JITTER_MIN_CYCLES {
            self.cycles = self.cycles + self.jitter() - 128;
        }
        self.frame_cycles += self.cycles;
        self.slot += 1;
    }
}

#[inline(always)]
fn shown_frame() -> &'static Frame {
    // SAFETY: only for the interrupt, and the main loop writes to the other frame.
    unsafe { &*FRAMES[usize::from(SHOWN.load(Relaxed)) % 2].get() }
}

/// Only while `PENDING` is true.
#[inline(always)]
fn pending_frame() -> &'static Frame {
    // SAFETY: only for the interrupt, and the main loop leaves the frame alone while it is pending.
    unsafe { &*FRAMES[usize::from(SHOWN.load(Relaxed) ^ 1) % 2].get() }
}

const TIMER_CONTROL: Register<u8> = Register::at(0x4000_2000);
const TIMER_CLEAR: u8 = 0x02;
const TIMER_ON: u8 = 0x04;
const TIMER_INTERRUPTS: Register<u8> = Register::at(0x4000_2002);
const TIMER_FLAGS: Register<u8> = Register::at(0x4000_2006);
const IS_OVER: u8 = 0x01;
const TIMER_COUNT: Register<u32> = Register::at(0x4000_2008);
const TIMER_END: Register<u32> = Register::at(0x4000_200C);

/// The timer expires this many cycles from now.
#[inline(always)]
fn set_timer(cycles: u32) {
    TIMER_END.write(TIMER_COUNT.read().wrapping_add(cycles));
}

#[unsafe(link_section = ".highcode.on_timer")]
pub extern "C" fn on_timer() {
    TIMER_FLAGS.write(IS_OVER);
    // The timer is already counting again and must not reach its old end before the right one is
    // known.
    set_timer(MIN_FRAME_CYCLES);
    if PAUSED.load(Relaxed) {
        return;
    }
    // SAFETY: only this interrupt uses it, and it does not interrupt itself.
    let player = unsafe { &mut *PLAYER.get() };
    if radio::is_busy() {
        // Dark, because a group that stays lit is seen as a bright line. The time is taken from
        // what fills up a short frame.
        release();
        set_timer(RADIO_RETRY_CYCLES);
        player.frame_cycles += RADIO_RETRY_CYCLES;
        return;
    }
    light(player.high, player.low);
    if core::mem::take(&mut player.is_waiting) {
        set_timer(player.wait());
        player.prepare_next();
        return;
    }
    let is_short = player.cycles <= BUSY_WAIT_CYCLES;
    if is_short {
        let began_at = chip::short_cycles();
        while chip::short_cycles().wrapping_sub(began_at) + BUSY_WAIT_LATENCY < player.cycles {}
        release();
    } else {
        set_timer(player.cycles - TIMER_LATENCY);
    }
    player.prepare_next();
    // Stays dark for a while, so that radio and USB interrupts can run.
    if is_short {
        set_timer(BUSY_WAIT_CYCLES);
    }
}

pub fn pause() {
    PAUSED.store(true, Relaxed);
    release();
}

pub fn resume() {
    PAUSED.store(false, Relaxed);
    set_timer(BUSY_WAIT_CYCLES);
}

pub fn start() {
    TIMER_END.write(MIN_FRAME_CYCLES);
    TIMER_CONTROL.write(TIMER_CLEAR);
    TIMER_CONTROL.write(TIMER_ON);
    TIMER_INTERRUPTS.set(IS_OVER);
    // If the radio or USB delayed this interrupt, a group would stay lit for too long.
    Interrupt::Timer0.set_priority(Priority::High);
    Interrupt::Timer0.enable();
    resume();
}
