//! What runs before `main`. After WCH's startup_CH583.S, see NOTICE.
#![expect(unsafe_code, reason = "sets up what Rust relies on")]

use crate::{chip::Interrupt, leds, power, radio, usb};
use core::arch::naked_asm;

/// The start of the image: a jump, and what `is_firmware` in core/src/storage.rs checks.
#[unsafe(naked)]
#[unsafe(no_mangle)]
#[unsafe(link_section = ".init")]
extern "C" fn _start() -> ! {
    naked_asm!(
        ".option push",
        // The mark has to lie at 4, so the jump must not get shorter.
        ".option norvc",
        "j {start}",
        ".option pop",
        ".ascii \"LEDB\"",
        ".word _image_size",
        start = sym start,
    )
}

/// Fills the RAM, sets up the processor and enters `main`. The names come from the linker
/// script.
#[unsafe(naked)]
extern "C" fn start() -> ! {
    naked_asm!(
        ".option push",
        // Or the linker would shorten this with the gp that it is about to set.
        ".option norelax",
        "la gp, __global_pointer$",
        ".option pop",
        "la sp, _eusrstack",
        // Code that runs from the RAM.
        "la a0, _highcode_lma",
        "la a1, _highcode_vma_start",
        "la a2, _highcode_vma_end",
        "2:",
        "lw t0, (a0)",
        "sw t0, (a1)",
        "addi a0, a0, 4",
        "addi a1, a1, 4",
        "bltu a1, a2, 2b",
        // Statics with a value.
        "la a0, _data_lma",
        "la a1, _data_vma",
        "la a2, _edata",
        "2:",
        "lw t0, (a0)",
        "sw t0, (a1)",
        "addi a0, a0, 4",
        "addi a1, a1, 4",
        "bltu a1, a2, 2b",
        // Statics that are zero.
        "la a0, _sbss",
        "la a1, _ebss",
        "2:",
        "sw zero, (a0)",
        "addi a0, a0, 4",
        "bltu a0, a1, 2b",
        // Pipeline and branch prediction.
        "li t0, 0x1f",
        "csrw 0xbc0, t0",
        // Interrupts may interrupt each other, and the processor saves the registers.
        "li t0, 0x3",
        "csrw 0x804, t0",
        // Interrupts are on after mret.
        "li t0, 0x88",
        "csrs mstatus, t0",
        // The table contains addresses, not jumps.
        "la t0, {vectors}",
        "ori t0, t0, 3",
        "csrw mtvec, t0",
        "la t0, {main}",
        "csrw mepc, t0",
        "mret",
        vectors = sym VECTORS,
        main = sym crate::main,
    )
}

/// The processor saves the registers that a function may change, and `mret` restores them. This
/// works two levels deep: the timer may interrupt another interrupt, and nothing else may.
macro_rules! interrupt {
    ($work:path) => {{
        #[unsafe(naked)]
        #[unsafe(link_section = ".highcode.interrupt")]
        extern "C" fn enter() -> ! {
            naked_asm!("jal {work}", "mret", work = sym $work)
        }
        Vector { code: enter }
    }};
}

#[derive(Clone, Copy)]
union Vector {
    code: extern "C" fn() -> !,
    number: usize,
}

#[unsafe(link_section = ".vector")]
static VECTORS: [Vector; 36] = {
    let mut vectors = [Vector { code: power::restart_after_fault }; 36];
    // In WCH's table too. What reads it is not documented.
    vectors[4] = Vector { number: 0xF5F9_BDA9 };
    vectors[Interrupt::Timer0 as usize] = interrupt!(leds::on_timer);
    vectors[Interrupt::PortA as usize] = interrupt!(power::on_wake_pin);
    vectors[Interrupt::Radio as usize] = interrupt!(radio::on_radio);
    vectors[Interrupt::Usb as usize] = interrupt!(usb::on_usb);
    vectors
};
