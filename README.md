# ledbadge

Open firmware and a browser app for the 44×11 LED name badge.

![A shaggy orange creature wears the LED badge as its eyes; they blink and spell "ledbadge", and the letters fly off as a flock](.github/assets/hero.webp)

The badge shows your name in any font, with effects that transform the letters
or run behind them. It plays GIFs and videos, draws animations from formulas such
as `sin(x / 4 + t)`, and has a clock, eyes, snake and a Bluetooth scanner.

You set it up in the [web app](https://ledbadge.vercel.app), over Bluetooth or
USB. The preview there is the firmware itself, compiled to WebAssembly.

![Six furry creatures wear badges: names turning to sand, ink and water, a tesseract, a donut, and rings from a formula](.github/assets/effects.webp)

The firmware computed every frame in these pictures.

## Supported hardware

Only the badge with 44×11 LEDs, two buttons, **USB-C** and a WCH **CH582M** chip.
Versions with Micro-USB or 48×12 LEDs look alike but are wired differently, and
stay dark with this firmware.

## Installation

The first installation replaces the original firmware, which this project cannot
restore.

1. Download the `.bin` file of the
   [latest release](https://github.com/LeonKohli/ledbadge/releases/latest) and
   install [wchisp](https://github.com/ch32-rs/wchisp#installing). On Windows and
   Linux, it needs a driver or a permission first, as described there.
2. Hold the side button while you connect the badge to the computer.
3. Run `wchisp flash ledbadge-<version>.bin`.

After that, the web app installs updates. If one is interrupted and the badge
stays dark, repeat these steps.

### Troubleshooting

When flashing fails it is almost always the USB ISP handshake, not the firmware.

`wchisp` reports `No WCH ISP USB device found` although the badge is in ISP mode.
In ISP the CH582 enumerates but selects no USB configuration, and `wchisp` opens
it expecting one to be set. Select it once, then flash. The configuration stays
set until the badge is reset or unplugged:

```sh
# needs pyusb and libusb (macOS: brew install libusb)
python3 -c "import usb.core; d = usb.core.find(idVendor=0x4348, idProduct=0x55e0) or usb.core.find(idVendor=0x1a86, idProduct=0x55e0); d.set_configuration()"
wchisp flash ledbadge-<version>.bin
```

The first command times out, or the badge stops responding part way through a
flash. A crashed ISP session leaves the bootloader's command engine hung while
USB still enumerates, so the next run times out on its first command. Unplug the
badge to remove power - a reset alone may not clear it - then hold the side
button while you connect it again and retry.

The side button does not enter ISP at all. On some boards the bootloader can be
forced by briefly shorting capacitor **C3** while power is applied. This is a
hardware workaround and a slip can damage the board, so use it only as a last
resort. *(Reported to work; confirm the capacitor for your board before trying.)*

## Usage

| Button | Press | Hold |
| --- | --- | --- |
| Top | next page of the name; if it has only one, the menu | menu; after three seconds, off |
| Side | next effect; after a pause, the plain name | darker, then brighter again |

A press of the top button switches the badge on again. In the menu, the top button
goes to the next entry and the side button opens it. **Effects** there runs effects
without the name: the top button goes to the next one, and the side button keeps it.
The badge then also starts with it, until you go back to the name.

When the battery is low, the display gets darker. Updates need some charge or the
cable.

To pair a phone or computer, open **Phone** in the menu and connect in the web
app. Choose the badge with the number that yours shows. Your device and the badge
then show the same six digits. Confirm them on your device, and with the side
button on the badge. From then on, they connect without digits. The badge
remembers the last four devices.

The connection is encrypted with standard Bluetooth pairing (LE Secure
Connections), and only paired devices can connect. In **Phone**, the side button
switches Bluetooth off and on, once the badge shows what it does.

Bluetooth needs Chrome or Edge, or the app
[Bluefy](https://apps.apple.com/app/id1492822055) on iPhones and iPads. On Windows
and Linux, pair the badge in the system's Bluetooth settings first. USB also works
in Firefox.

## Live data

A formula reads with `in(0)` to `in(14)` what a computer sends. This shows the
load of a Mac, and 0 once ten seconds pass without a new number:

```sh
badge try 'num(in(0) * 100)'
while sleep 2; do LC_ALL=C sysctl -n vm.loadavg | tr -d '{}'; done | badge input 10
```

`badge say 'Build done'` shows a text once, then the badge goes on with what it
did. `cargo install --path cli` installs the command.

## Development

[Nix](https://nixos.org/download/) provides all tools on Linux, WSL and Macs with
Apple silicon, once its
[flakes are enabled](https://wiki.nixos.org/wiki/Flakes#Setup):

```sh
nix develop    # open a shell with Rust, the RISC-V compiler, Bun and just
just check     # run all tests and linters
just update    # build the firmware and install it over USB
just web       # serve the web app on http://localhost:4040
```

| Folder | Content |
| --- | --- |
| [`core`](core) | everything the badge decides and draws, without hardware access |
| [`film`](film) | encodes videos for the badge; `core` plays them |
| [`ble`](ble) | a small Bluetooth Low Energy stack |
| [`firmware`](firmware) | runs `core` and `ble` on the chip |
| [`sim`](sim) | `core` and `film` as WebAssembly |
| [`web`](web) | the browser app |
| [`cli`](cli) | a command-line tool for USB |

The app and the badge exchange the packets described in
[`protocol.rs`](core/src/protocol.rs), whether over USB, Bluetooth or in the
preview.

Most changes need neither a badge nor knowledge of the chip: `just web` shows
them in the browser, and for `core` alone, plain Rust with
`cargo test -p badge-core` is enough.

| To add | Start in |
| --- | --- |
| a pattern | a line in [`patterns.txt`](core/src/patterns.txt) |
| an effect | [`effect.rs`](core/src/effect.rs) |
| an app for the menu | [`apps/mod.rs`](core/src/apps/mod.rs) |
| a function for formulas | [`pattern.rs`](core/src/pattern.rs) |
| a command | [`protocol.rs`](core/src/protocol.rs) and [`protocol.ts`](web/src/protocol.ts) |

Badges keep the numbers of scenes, menu entries and commands, so new ones go to the
end. A pull request has to pass `just check`. Say in it whether you tried the change
on a badge.

To publish a release, push a tag that matches the version in
`Cargo.toml`.

## Acknowledgements

This project began as a fork of FOSSASIA's
[badgemagic-firmware](https://github.com/fossasia/badgemagic-firmware) and was
then rewritten; the ASCII font, the linker script and the power-off sequence
still come from there. The startup code comes from
[WCH](https://github.com/openwch/ch583), whose drivers were also the model for
those in Rust. [ch32fun](https://github.com/cnlohr/ch32fun) showed how to use
the radio, the AES unit and the flash controller, and
[p256-m](https://github.com/mpg/p256-m) computes the elliptic curve for pairing.
[tixy.land](https://tixy.land) inspired the formulas and
[RoboEyes](https://github.com/FluxGarage/RoboEyes) the eyes.

It is a hobby project and not affiliated with the maker of the badge.

## License

[Apache-2.0](LICENSE). [NOTICE](NOTICE) lists the parts from others and their
licenses.
