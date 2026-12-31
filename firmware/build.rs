//! Compiles and links the elliptic curve.
use std::{env, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?);

    cc::Build::new()
        .compiler("riscv-none-elf-gcc")
        .archiver("riscv-none-elf-ar")
        .no_default_flags(true)
        .flags(["-march=rv32imac_zicsr_zifencei", "-mabi=ilp32", "-Os", "-ffunction-sections"])
        // Or its short loops become calls to memmove, which is in the slow flash.
        .flag("-fno-tree-loop-distribute-patterns")
        // The processor has an instruction for it.
        .define("MUL64_IS_CONSTANT_TIME", None)
        .file(root.join("p256-m/p256-m.c"))
        .compile("p256-m");

    println!("cargo:rustc-link-arg=-nostartfiles");
    println!("cargo:rustc-link-arg=-T{}", root.join("board/badge.ld").display());
    for folder in ["board", "p256-m"] {
        println!("cargo:rerun-if-changed={}", root.join(folder).display());
    }
    Ok(())
}
