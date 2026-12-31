//! Compiles and links the hardware layer in `board/`, the vendor's drivers in
//! `wch/` and the elliptic curve in `p256-m/`.
use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?);
    let vendor = root.join("wch");
    let curve = root.join("p256-m");
    let board = root.join("board");

    let mut build = common_build(&vendor, &curve, &board);
    build.clone().warnings(false).files(sources(&vendor)?).link_lib_modifier("+whole-archive").compile("wch");
    build
        .clone()
        .warnings(false)
        // The processor has an instruction for it.
        .define("MUL64_IS_CONSTANT_TIME", None)
        .opt_level(2)
        // Or its short loops become calls to memmove, which is in the slow flash.
        .flag("-fno-tree-loop-distribute-patterns")
        .files(sources(&curve)?)
        .compile("p256-m");
    build
        .flags(["-std=gnu11", "-Wall", "-Wextra", "-Wshadow", "-Wundef", "-Wvla", "-Wstrict-prototypes"])
        .flags([
            "-Wmissing-prototypes",
            "-Wpointer-arith",
            "-Wcast-qual",
            "-Wimplicit-fallthrough",
            "-Wconversion",
            "-Wno-sign-conversion",
        ])
        .flags([
            "-Wstack-usage=512",
            "-fanalyzer",
            // Flash starts at address 0.
            "-Wno-analyzer-null-dereference",
            "-Werror",
            "-Wno-unused-parameter",
        ])
        .files(sources(&board)?)
        .link_lib_modifier("+whole-archive")
        .compile("board");

    for argument in ["-nostartfiles", "--specs=nano.specs", "-Wl,--gc-sections"] {
        println!("cargo:rustc-link-arg={argument}");
    }
    println!("cargo:rustc-link-arg=-T{}", board.join("badge.ld").display());
    println!("cargo:rustc-link-arg={}", vendor.join("libISP583.a").display());
    // For the 64-bit arithmetic in the C code.
    println!("cargo:rustc-link-arg=-lgcc");
    println!("cargo:rerun-if-changed={}", vendor.display());
    println!("cargo:rerun-if-changed={}", curve.display());
    println!("cargo:rerun-if-changed={}", board.display());
    Ok(())
}

/// The settings for all C code, and the constants that it shares with Rust.
fn common_build(vendor: &Path, curve: &Path, board: &Path) -> cc::Build {
    let mut build = cc::Build::new();
    build
        .compiler("riscv-none-elf-gcc")
        .archiver("riscv-none-elf-ar")
        .no_default_flags(true)
        .flags(["-march=rv32imac_zicsr_zifencei", "-mabi=ilp32", "-msmall-data-limit=8"])
        .flags(["-Os", "-ffunction-sections", "-fdata-sections"])
        // Only WCH's own compiler knows their interrupt attribute.
        .define("INT_SOFT", None)
        // One section for each function that runs from RAM, so that the linker
        // can drop the unused ones.
        .define("__HIGH_CODE", "HIGH_CODE(__LINE__)")
        .define("HIGH_CODE(line)", "HIGH_CODE_SECTION(line)")
        .define("HIGH_CODE_SECTION(line)", "__attribute__((section(\".highcode.\" #line)))")
        // The internal RC oscillator with 32768 Hz.
        .define("CLK_OSC32K", "2")
        .flag("-isystem")
        .flag(vendor.join("inc"))
        .include(curve)
        .include(board);

    for (name, value) in [
        ("LED_COLS", badge_core::WIDTH),
        ("LED_ROWS", badge_core::HEIGHT),
        ("PACKET", badge_core::protocol::PACKET),
        ("RADIO_MAX_PAYLOAD", badge_ble::MAX_SEALED),
    ] {
        build.define(name, value.to_string().as_str());
    }
    build
}

fn sources(folder: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        if path.extension().is_some_and(|e| e == "c" || e == "S") {
            files.push(path);
        }
    }
    files.sort();
    Ok(files)
}
