//! The parts of the CH582 that several drivers need: registers, interrupts, pins and time.
//! Names and bits come from WCH's data sheet and CH583SFR.h.
#![expect(unsafe_code, reason = "registers are raw memory")]

use core::{
    arch::asm,
    cell::UnsafeCell,
    marker::PhantomData,
    ops::{BitAnd, BitOr, Not},
    ptr,
};

pub const CYCLES_PER_SECOND: u32 = 60_000_000;
pub const CYCLES_PER_MILLI: u32 = CYCLES_PER_SECOND / 1000;
const CYCLES_PER_MICRO: u32 = CYCLES_PER_MILLI / 1000;

#[derive(Clone, Copy)]
pub struct Register<T>(usize, PhantomData<T>);

impl<T: Copy> Register<T> {
    /// Only for addresses of registers with the size of `T`.
    pub const fn at(address: usize) -> Self {
        Self(address, PhantomData)
    }

    #[inline(always)]
    pub fn read(self) -> T {
        // SAFETY: there is a register at this address, see `at`.
        unsafe { ptr::with_exposed_provenance::<T>(self.0).read_volatile() }
    }

    #[inline(always)]
    pub fn write(self, value: T) {
        // SAFETY: there is a register at this address, see `at`.
        unsafe { ptr::with_exposed_provenance_mut::<T>(self.0).write_volatile(value) }
    }
}

impl<T> Register<T>
where
    T: Copy + Default + PartialEq + BitAnd<Output = T> + BitOr<Output = T> + Not<Output = T>,
{
    #[inline(always)]
    pub fn set(self, bits: T) {
        self.write(self.read() | bits);
    }

    #[inline(always)]
    pub fn clear(self, bits: T) {
        self.write(self.read() & !bits);
    }

    /// Writes `value` to the bits of `mask`.
    #[inline(always)]
    pub fn replace(self, mask: T, value: T) {
        self.write(self.read() & !mask | value);
    }

    #[inline(always)]
    pub fn has(self, bits: T) -> bool {
        self.read() & bits != T::default()
    }
}

/// What an interrupt shares with the main loop, or with the hardware.
pub struct Shared<T>(UnsafeCell<T>);

// SAFETY: there is one core. Whoever uses the pointer has to make sure that no interrupt
// uses the value at the same time.
unsafe impl<T> Sync for Shared<T> {}

impl<T> Shared<T> {
    pub const fn new(value: T) -> Self {
        Self(UnsafeCell::new(value))
    }

    #[inline(always)]
    pub const fn get(&self) -> *mut T {
        self.0.get()
    }
}

const SAFE_ACCESS: Register<u8> = Register::at(0x4000_1040);

/// Protected registers can be written for a few cycles after this. An interrupt can use them
/// up.
#[inline(always)]
pub fn unlock() {
    SAFE_ACCESS.write(0x57);
    SAFE_ACCESS.write(0xA8);
    nop();
    nop();
}

#[inline(always)]
pub fn lock() {
    SAFE_ACCESS.write(0);
}

#[derive(Clone, Copy)]
pub enum Interrupt {
    Timer0 = 16,
    PortA = 17,
    Radio = 21,
    Usb = 22,
}

pub enum Priority {
    /// Interrupts the other.
    High = 0,
    Low = 0x80,
}

const ENABLED: [Register<u32>; 2] = [Register::at(0xE000_E000), Register::at(0xE000_E004)];
const ENABLE: [Register<u32>; 2] = [Register::at(0xE000_E100), Register::at(0xE000_E104)];
const DISABLE: [Register<u32>; 2] = [Register::at(0xE000_E180), Register::at(0xE000_E184)];
const PRIORITIES: usize = 0xE000_E400;
const SYSTEM_CONTROL: Register<u32> = Register::at(0xE000_ED10);
const DEEP_SLEEP: u32 = 1 << 2;
const WAIT_FOR_EVENT: u32 = 1 << 3;

impl Interrupt {
    #[inline(always)]
    pub fn enable(self) {
        ENABLE[0].write(1 << self as u32);
    }

    #[inline(always)]
    pub fn disable(self) {
        DISABLE[0].write(1 << self as u32);
        nop();
        nop();
    }

    pub fn set_priority(self, priority: Priority) {
        Register::<u8>::at(PRIORITIES + self as usize).write(priority as u8);
    }
}

pub fn without_interrupts<T>(work: impl FnOnce() -> T) -> T {
    let enabled = [ENABLED[0].read(), ENABLED[1].read()];
    DISABLE[0].write(u32::MAX);
    DISABLE[1].write(u32::MAX);
    let result = work();
    ENABLE[0].write(enabled[0]);
    ENABLE[1].write(enabled[1]);
    result
}

#[inline(always)]
pub fn nop() {
    // SAFETY: does nothing.
    unsafe { asm!("nop", options(nomem, nostack, preserves_flags)) }
}

#[inline(always)]
pub fn wait_for_interrupt() {
    SYSTEM_CONTROL.clear(WAIT_FOR_EVENT);
    // SAFETY: only stops the processor until the next interrupt.
    unsafe { asm!("wfi", options(nostack, preserves_flags)) }
}

/// The next `wait_for_interrupt` also stops the clocks.
#[inline(always)]
pub fn allow_deep_sleep() {
    SYSTEM_CONTROL.set(DEEP_SLEEP);
}

/// For code that was just written to the RAM.
#[inline(always)]
pub fn forget_fetched_code() {
    // SAFETY: only affects what the processor has fetched ahead.
    unsafe { asm!("fence.i", options(nostack, preserves_flags)) }
}

const SYSTICK_CONTROL: Register<u32> = Register::at(0xE000_F000);
const SYSTICK_COUNT: [Register<u32>; 2] = [Register::at(0xE000_F008), Register::at(0xE000_F00C)];
const SYSTICK_COMPARE: [Register<u32>; 2] = [Register::at(0xE000_F010), Register::at(0xE000_F014)];
const SYSTICK_START: u32 = 1 << 5 | 1 << 2 | 1;

pub fn start_counting() {
    SYSTICK_COMPARE[0].write(u32::MAX);
    SYSTICK_COMPARE[1].write(u32::MAX);
    SYSTICK_CONTROL.write(SYSTICK_START);
}

/// Since the start.
pub fn cycles() -> u64 {
    loop {
        let high = SYSTICK_COUNT[1].read();
        let low = SYSTICK_COUNT[0].read();
        if high == SYSTICK_COUNT[1].read() {
            return u64::from(high) << 32 | u64::from(low);
        }
    }
}

/// The lower half of `cycles`, which wraps every 71 seconds.
#[inline(always)]
pub fn short_cycles() -> u32 {
    SYSTICK_COUNT[0].read()
}

/// Since the start, modulo 2^32. In halves, because the processor divides only 32 bits, and a
/// 64-bit division is a slow function in the flash.
pub fn millis() -> u32 {
    const MILLIS_PER_HIGH: u32 = ((1 << 32) / CYCLES_PER_MILLI as u64) as u32;
    const REST_PER_HIGH: u32 = ((1 << 32) % CYCLES_PER_MILLI as u64) as u32;
    let cycles = cycles();
    // The result repeats after this many wraps, and the sum below fits 32 bits.
    let high = (cycles >> 32) as u32 % CYCLES_PER_MILLI;
    let low = cycles as u32;
    let rest = (high * REST_PER_HIGH + low % CYCLES_PER_MILLI) / CYCLES_PER_MILLI;
    (high * MILLIS_PER_HIGH).wrapping_add(low / CYCLES_PER_MILLI).wrapping_add(rest)
}

pub fn wait_micros(micros: u32) {
    let began_at = short_cycles();
    while short_cycles().wrapping_sub(began_at) < micros * CYCLES_PER_MICRO {}
}

#[derive(Clone, Copy)]
pub struct Port(usize);

pub const PORT_A: Port = Port(0x4000_10A0);
pub const PORT_B: Port = Port(0x4000_10C0);

/// Of an input that nothing drives.
#[derive(Clone, Copy, PartialEq)]
pub enum Pull {
    None,
    Up,
    Down,
}

impl Port {
    /// A set bit makes the pin an output.
    #[inline(always)]
    pub const fn direction(self) -> Register<u32> {
        Register::at(self.0)
    }

    #[inline(always)]
    pub const fn output(self) -> Register<u32> {
        Register::at(self.0 + 0x8)
    }

    /// Writing a set bit clears that bit of `output`.
    const fn clear_output(self) -> Register<u32> {
        Register::at(self.0 + 0xC)
    }

    const fn pull_up(self) -> Register<u32> {
        Register::at(self.0 + 0x10)
    }

    /// For an output, a set bit turns on the strong driver, but for an input the pull-down
    /// resistor.
    #[inline(always)]
    pub const fn pull_down_or_drive(self) -> Register<u32> {
        Register::at(self.0 + 0x14)
    }

    pub fn is_high(self, pin: u32) -> bool {
        Register::<u32>::at(self.0 + 0x4).has(pin)
    }

    pub fn make_inputs(self, pins: u32, pull: Pull) {
        let only = |wanted| if pull == wanted { pins } else { 0 };
        self.pull_down_or_drive().replace(pins, only(Pull::Down));
        self.pull_up().replace(pins, only(Pull::Up));
        self.direction().clear(pins);
    }
}

const PORT_A_INTERRUPT_ENABLE: Register<u16> = Register::at(0x4000_1090);
const PORT_A_INTERRUPT_ON_EDGE: Register<u16> = Register::at(0x4000_1094);
const PORT_A_INTERRUPT_FLAGS: Register<u16> = Register::at(0x4000_109C);

/// Makes a pin of port A cause an interrupt when it changes.
pub fn interrupt_on_edge(pin: u32, rising: bool) {
    PORT_A_INTERRUPT_ON_EDGE.set(pin as u16);
    let level = if rising { PORT_A.output() } else { PORT_A.clear_output() };
    level.set(pin);
    PORT_A_INTERRUPT_FLAGS.write(pin as u16);
    PORT_A_INTERRUPT_ENABLE.set(pin as u16);
}

#[inline(always)]
pub fn clear_port_interrupt(pins: u32) {
    PORT_A_INTERRUPT_FLAGS.write(pins as u16);
}
