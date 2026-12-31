//! The system clock, the watchdog, sleeping and switching off.
#![expect(unsafe_code, reason = "code that changes how the flash is read has to lie in the RAM")]

use crate::{
    battery::{self, PIN_CHARGING},
    buttons::{Buttons, PIN_TOP},
    chip::{self, CYCLES_PER_MILLI, Interrupt, PORT_A, PORT_B, Pull, Register, lock, nop, unlock},
    clock::Clock,
    flash, leds, radio, usb,
};
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

const SYSTEM_CLOCK: Register<u16> = Register::at(0x4000_1008);
const CLOCK_POWER: Register<u8> = Register::at(0x4000_100A);
const PLL_CONFIG: Register<u8> = Register::at(0x4000_104B);
const FLASH_TIMING: Register<u8> = Register::at(0x4000_1807);
const WAKE_CONTROL: Register<u8> = Register::at(0x4000_100E);
const SLEEP_POWER: Register<u8> = Register::at(0x4000_100F);
const POWER_PLAN: Register<u16> = Register::at(0x4000_1020);
const BATTERY_MONITOR: Register<u8> = Register::at(0x4000_1024);
const RTC_TICKS: Register<u16> = Register::at(0x4000_1038);
const SLOW_CRYSTAL_TUNE: Register<u8> = Register::at(0x4000_102E);
const CRYSTAL_TUNE: Register<u8> = Register::at(0x4000_104E);
const WATCHDOG_COUNT: Register<u8> = Register::at(0x4000_1043);
const RESET_CONTROL: Register<u8> = Register::at(0x4000_1046);

const SOFTWARE_RESET: u8 = 0x01;
const WATCHDOG_RESETS: u8 = 0x02;
const WAKE_BY_PIN: u8 = 0x10;
const WAKE_BY_EDGE: u8 = 0x40;
const WAKE_DELAY: u8 = 0x03;
const KEEP_RAM_VOLTAGE: u8 = 0x40;
/// Everything is off but what the pins need.
const SHUTDOWN: u16 = 0x9000;

struct Source {
    power: u8,
    /// Turns of a loop until it is stable.
    startup: u32,
    divider: u16,
    flash_timing: u8,
}

const PLL_60_MHZ: Source = Source { power: 0x10, startup: 2000, divider: 0x48, flash_timing: 0x52 };
const CRYSTAL_6_MHZ: Source = Source { power: 0x04, startup: 1200, divider: 0x05, flash_timing: 0x51 };

/// SetSysClock of WCH's library.
#[inline(never)]
#[unsafe(link_section = ".highcode.run_from")]
fn run_from(source: &Source) {
    unlock();
    PLL_CONFIG.clear(0x20);
    lock();
    if !CLOCK_POWER.has(source.power) {
        unlock();
        CLOCK_POWER.set(source.power);
        for _ in 0..source.startup {
            nop();
            nop();
        }
    }
    unlock();
    SYSTEM_CLOCK.write(source.divider);
    nop();
    nop();
    nop();
    nop();
    lock();
    unlock();
    FLASH_TIMING.write(source.flash_timing);
    lock();
    unlock();
    PLL_CONFIG.set(0x80);
    lock();
}

pub fn start() {
    run_from(&PLL_60_MHZ);
    use_watchdog(true);
    chip::start_counting();
}

#[inline(always)]
pub fn feed_watchdog() {
    WATCHDOG_COUNT.write(0);
}

/// While it is on, it resets the badge half a second after `feed_watchdog`.
pub fn use_watchdog(is_on: bool) {
    feed_watchdog();
    chip::without_interrupts(|| {
        let bits = if is_on { WATCHDOG_RESETS } else { 0 };
        let control = RESET_CONTROL.read() & !WATCHDOG_RESETS | bits;
        unlock();
        RESET_CONTROL.write(control);
        lock();
    });
}

static WOKEN: AtomicBool = AtomicBool::new(false);

/// For an interrupt that has something for the main loop.
#[inline(always)]
pub fn wake() {
    WOKEN.store(true, Relaxed);
}

/// Sleeps for a millisecond or until `wake`. The LED interrupt ends the wait up to 30 times in
/// that time. If the main loop ran every time, that would take more power than drawing the
/// picture.
#[inline(never)]
#[unsafe(link_section = ".highcode.sleep")]
pub fn sleep() {
    let began_at = chip::short_cycles();
    while !WOKEN.load(Relaxed) && chip::short_cycles().wrapping_sub(began_at) < CYCLES_PER_MILLI {
        chip::wait_for_interrupt();
    }
    WOKEN.store(false, Relaxed);
}

/// After any reset but one by software, the chip's boot loader runs first, and it stays active
/// while the side button is held.
pub fn enter_boot_loader() -> ! {
    leds::pause();
    loop {
        nop();
    }
}

#[inline(always)]
pub fn restart() -> ! {
    flash::reset();
    unlock();
    RESET_CONTROL.set(SOFTWARE_RESET);
    lock();
    loop {
        nop();
    }
}

/// The processor jumps here after an illegal instruction, which is also what a panic becomes.
#[unsafe(no_mangle)]
#[unsafe(link_section = ".highcode.HardFault_Handler")]
extern "C" fn HardFault_Handler() -> ! {
    restart()
}

/// A button or USB power starts the badge again. The sequence comes from FOSSASIA
/// badgemagic-firmware (Apache-2.0, see NOTICE).
pub fn switch_off(buttons: &mut Buttons, clock: &mut Clock) -> ! {
    let is_charging = battery::is_charging();

    // Any interrupt would end the sleep at once.
    radio::switch_off();
    // The host would wait for answers.
    usb::stop();
    leds::pause();
    Interrupt::Timer0.disable();
    clock.switch_off();
    // Otherwise a button that is still held would switch the badge on again.
    let mut released = 0;
    while released < 10 {
        released = if buttons.is_any_down() { 0 } else { released + 1 };
        chip::wait_micros(10_000);
        feed_watchdog();
    }
    use_watchdog(false);

    let rises = buttons.arm_top();
    PORT_A.make_inputs(!PIN_TOP, Pull::None);
    PORT_B.make_inputs(u32::MAX, Pull::None);
    chip::interrupt_on_edge(PIN_TOP, rises);
    // Plugging in USB switches the badge on. If it is plugged in already, this pin would do so
    // at once.
    if !is_charging {
        PORT_A.make_inputs(PIN_CHARGING, Pull::Up);
        chip::interrupt_on_edge(PIN_CHARGING, false);
    }
    chip::clear_port_interrupt(PIN_TOP | PIN_CHARGING);
    Interrupt::PortA.enable();
    unlock();
    WAKE_CONTROL.set(WAKE_BY_EDGE | WAKE_BY_PIN);
    unlock();
    SLEEP_POWER.clear(WAKE_DELAY);
    lock();
    shut_down()
}

/// LowPower_Shutdown of WCH's library.
#[inline(never)]
#[unsafe(link_section = ".highcode.shut_down")]
fn shut_down() -> ! {
    flash::reset();
    let mut slow_crystal = SLOW_CRYSTAL_TUNE.read();
    if RTC_TICKS.read() > 0x3FFF {
        slow_crystal = slow_crystal & !3 | 1;
    }
    let crystal = CRYSTAL_TUNE.read() | 3;
    unlock();
    BATTERY_MONITOR.write(0);
    unlock();
    SLOW_CRYSTAL_TUNE.write(slow_crystal);
    CRYSTAL_TUNE.write(crystal);
    lock();
    run_from(&CRYSTAL_6_MHZ);
    chip::allow_deep_sleep();
    unlock();
    SLEEP_POWER.set(KEEP_RAM_VOLTAGE);
    unlock();
    POWER_PLAN.write(SHUTDOWN);
    chip::wait_for_interrupt();
    nop();
    nop();
    restart()
}

/// Ends the sleep in `shut_down`. All that is left to do is to clear the flag.
#[unsafe(no_mangle)]
#[unsafe(link_section = ".highcode.GPIOA_IRQHandler")]
extern "riscv-interrupt-m" fn GPIOA_IRQHandler() {
    chip::clear_port_interrupt(PIN_TOP | PIN_CHARGING);
}
