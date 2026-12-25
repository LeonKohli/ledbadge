riscv := "riscv32imac-unknown-none-elf"
wasm := "wasm32-unknown-unknown"
elf := "target" / riscv / "release/badge-firmware"
image := elf + ".bin"
# Rust's core library is compiled with the settings of the firmware, which makes the
# image 5 KB smaller. That is not stable yet and needs RUSTC_BOOTSTRAP.
firmware := "-Z build-std=core --release -p badge-firmware --target " + riscv

# list the recipes
default:
    @just --list

# run every check that CI runs
[parallel]
check: test test-web lint-rust lint-firmware lint-c lint-web build-web

# run the Rust tests
test:
    cargo test --workspace --exclude badge-firmware

# run the web app's tests
[working-directory('web')]
test-web: bundled install
    bun test

# format all sources
format: install
    cargo fmt
    cd web && biome check --write

# build the firmware image
build:
    RUSTC_BOOTSTRAP=1 CARGO_PROFILE_RELEASE_OPT_LEVEL=z cargo build {{ firmware }}
    riscv-none-elf-objcopy -O binary {{ elf }} {{ image }}
    riscv-none-elf-size {{ elf }}

# build the firmware and install it over USB
update: build
    cargo run --release -p badge-cli -- update {{ image }}

# build the firmware and install it through the boot loader (hold the side button while plugging in)
rescue: build
    wchisp flash {{ image }}

# serve the web app on http://localhost:4040 and reload it on changes
web: bundled install
    bun --port=4040 web/index.html

# build the web app into web/dist
[working-directory('web')]
build-web: bundled install
    rm -rf dist
    bun build index.html --outdir dist --minify
    cat ../LICENSE ../NOTICE > dist/licenses.txt
    cp ../.github/assets/social-preview.png dist/

# copy the files that the web app bundles: the simulator and the firmware
[private]
bundled: build
    cargo build --release -p badge-sim --target {{ wasm }}
    cp target/{{ wasm }}/release/badge_sim.wasm web/badge.wasm
    cp {{ image }} web/firmware.bin

[private]
[working-directory('web')]
install:
    bun install --frozen-lockfile

[private]
lint-rust:
    cargo fmt --check
    cargo clippy --workspace --exclude badge-firmware --all-targets -- -D warnings

[private]
lint-firmware:
    RUSTC_BOOTSTRAP=1 CARGO_PROFILE_RELEASE_OPT_LEVEL=z cargo clippy {{ firmware }} -- -D warnings

[private]
lint-c:
    cppcheck -j 5 --std=c11 --enable=warning,style,performance,portability \
        --check-level=exhaustive --error-exitcode=1 --quiet --inline-suppr \
        --suppress=missingIncludeSystem --suppress='*:firmware/wch/*' \
        -DINT_SOFT -DCLK_OSC32K=2 -Ifirmware/wch/inc firmware/board

[private]
[working-directory('web')]
lint-web: bundled install
    tsc
    biome check --error-on-warnings
