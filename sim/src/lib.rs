//! The core as WebAssembly, on a board that exists only in memory. The web app
//! talks to it with the same packets as to a real badge.
#![expect(unsafe_code, reason = "JavaScript finds the functions by their exported names")]
#![expect(clippy::large_stack_frames, reason = "WebAssembly has a stack of a megabyte")]

use badge_core::protocol::{Command, PACKET};
use badge_core::storage::{BLOCK, FLASH_SIZE};
use badge_core::{Badge, Battery, Beacon, Button, EFFECTS, HEIGHT, Link, Platform, RadioMode, WIDTH};
use badge_film::{PIXELS, Settings, encode_to_fit};
use std::cell::RefCell;

const SECTOR: usize = BLOCK as usize;
const PAIRING_MILLIS: u32 = 3000;

struct Board {
    /// One entry per sector, empty while erased. A page runs dozens of badges,
    /// which would otherwise take 448 KiB each.
    flash: Vec<Vec<u8>>,
    now: u32,
    clock_offset: Option<u64>,
    random: u32,
    radio: RadioMode,
    /// When the badge began to wait for a phone.
    pairing_since: Option<u32>,
    is_off: bool,
}

impl Platform for Board {
    fn version(&self) -> &str {
        env!("CARGO_PKG_VERSION")
    }

    fn flash_read(&self, address: u32, buffer: &mut [u8]) {
        for (at, byte) in (address as usize..).zip(buffer) {
            *byte = self.flash[at / SECTOR].get(at % SECTOR).copied().unwrap_or(0xff);
        }
    }

    fn flash_erase(&mut self, address: u32) {
        self.flash[address as usize / SECTOR] = Vec::new();
    }

    fn flash_write(&mut self, address: u32, data: &[u8]) {
        for (at, byte) in (address as usize..).zip(data) {
            let sector = &mut self.flash[at / SECTOR];
            sector.resize(SECTOR, 0xff);
            // As in the chip, writing can only clear bits.
            sector[at % SECTOR] &= byte;
        }
    }

    fn clock(&self) -> Option<u64> {
        self.clock_offset.map(|offset| offset + u64::from(self.now))
    }

    fn set_clock(&mut self, millis: u64) {
        self.clock_offset = Some(millis.saturating_sub(u64::from(self.now)));
    }

    fn battery(&mut self) -> Battery {
        Battery { millivolts: 4000, charging: false }
    }

    fn random(&mut self) -> u32 {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 17;
        self.random ^= self.random << 5;
        self.random
    }

    fn set_radio(&mut self, mode: RadioMode) {
        self.radio = mode;
        self.pairing_since = (mode == RadioMode::Pairing).then_some(self.now);
    }

    fn set_beacon(&mut self, _beacon: Beacon) {}

    fn pairing_number(&mut self) -> Option<u8> {
        self.pairing_since.map(|_| 42)
    }

    /// A phone always comes after a while.
    fn pairing_code(&mut self) -> Option<u32> {
        let since = self.pairing_since?;
        (self.now.wrapping_sub(since) > PAIRING_MILLIS).then_some(482_913)
    }

    /// After a no, the phone tries again.
    fn confirm_pairing(&mut self, are_same: bool) {
        self.pairing_since = (!are_same).then_some(self.now);
    }

    fn disconnect(&mut self) {}

    fn power_off(&mut self) {
        self.is_off = true;
    }

    fn install_firmware(&mut self, _len: u32) {}
}

struct Simulator {
    board: Board,
    badge: Badge,
    pixels: [u8; WIDTH * HEIGHT],
    packet: [u8; PACKET],
}

impl Simulator {
    fn new() -> Self {
        let mut board = Board {
            flash: vec![Vec::new(); FLASH_SIZE as usize / SECTOR],
            now: 0,
            clock_offset: None,
            random: 0x2f6e_2b1d,
            radio: RadioMode::Off,
            pairing_since: None,
            is_off: false,
        };
        let badge = Badge::new(&mut board);
        Self { board, badge, pixels: [0; WIDTH * HEIGHT], packet: [0; PACKET] }
    }

    /// Makes up nearby Bluetooth devices for the radio app.
    fn hear(&mut self) {
        if self.board.radio == RadioMode::Scan && self.board.random().is_multiple_of(3) {
            let device = self.board.random() % 60;
            let rssi = -90 + (device % 45) as i8 + (self.board.random() % 6) as i8;
            self.badge.heard([device as u8, 1, 2, 3, 4, 5], rssi);
        }
    }

    /// The top button switches the badge on and does nothing else, as on the real
    /// one. Here, new content does so too, because the app has no other way.
    fn wake(&mut self) {
        let [_, _, command, button, ..] = self.packet;
        let is_press = command == Command::Press as u8;
        let wakes = if is_press {
            button == Button::Top as u8 || button == Button::TopLong as u8
        } else {
            command != Command::GetSettings as u8
        };
        if wakes {
            self.board.is_off = false;
            self.badge = Badge::new(&mut self.board);
            // It dates the request by its last frame.
            let now = self.board.now;
            self.badge.tick(&mut self.board, now);
        }
        if is_press {
            self.packet[2] = Command::Hello as u8;
        }
    }

    fn tick(&mut self, now: u32) {
        self.board.now = now;
        if self.board.is_off {
            self.pixels.fill(0);
            return;
        }
        self.hear();
        if self.board.radio == RadioMode::Pairing && self.board.pairing_since.is_none() {
            self.badge.bluetooth_connected(true);
            self.badge.bluetooth_connected(false);
        }
        let (levels, max) = self.badge.tick(&mut self.board, now);
        for (i, pixel) in self.pixels.iter_mut().enumerate() {
            let (x, y) = (i % WIDTH, i / WIDTH);
            let level = u32::from(levels[x][y]) * u32::from(max);
            // As in firmware/src/leds.rs, which has finer steps up to STEADY_MAX.
            *pixel = ((level * level + 0x80_0000) >> 24) as u8;
        }
    }
}

thread_local! {
    static BADGES: RefCell<Vec<Option<Simulator>>> = const { RefCell::new(Vec::new()) };
    static FILM: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

fn with_badge<T>(id: usize, work: impl FnOnce(&mut Simulator) -> T) -> Option<T> {
    BADGES.with_borrow_mut(|badges| badges.get_mut(id)?.as_mut().map(work))
}

/// Creates a badge and returns the id by which the other functions know it.
#[unsafe(no_mangle)]
pub extern "C" fn create() -> usize {
    BADGES.with_borrow_mut(|badges| {
        let id = badges.iter().position(Option::is_none).unwrap_or(badges.len());
        if id == badges.len() {
            badges.push(None);
        }
        badges[id] = Some(Simulator::new());
        id
    })
}

/// Destroys a badge. Its id can be given to another one.
#[unsafe(no_mangle)]
pub extern "C" fn discard(id: usize) {
    BADGES.with_borrow_mut(|badges| badges[id] = None);
}

/// Draws the frame for `now` and returns the light of its 484 pixels, 0 to 252,
/// row by row. The pointer is valid until the next call of any function.
#[unsafe(no_mangle)]
pub extern "C" fn tick(id: usize, now: u32) -> *const u8 {
    with_badge(id, |sim| {
        sim.tick(now);
        sim.pixels.as_ptr()
    })
    .unwrap_or(std::ptr::null())
}

/// The buffer of 64 bytes for a request and its answer.
#[unsafe(no_mangle)]
pub extern "C" fn packet(id: usize) -> *mut u8 {
    with_badge(id, |sim| sim.packet.as_mut_ptr()).unwrap_or(std::ptr::null_mut())
}

/// Handles the request in the buffer and returns the length of the answer, 0 if
/// there is none.
#[unsafe(no_mangle)]
pub extern "C" fn request(id: usize) -> usize {
    with_badge(id, |sim| {
        if sim.board.is_off {
            sim.wake();
        }
        let packet = sim.packet;
        let Some(reply) = sim.badge.request(&mut sim.board, Link::Usb, &packet) else {
            return 0;
        };
        let reply = reply.as_bytes();
        sim.packet[..reply.len()].copy_from_slice(reply);
        reply.len()
    })
    .unwrap_or(0)
}

/// Tells the badge that the pointer is at `x` and `y`, -1 to 1 from its middle,
/// and whether it strokes the fur around the badge.
#[unsafe(no_mangle)]
pub extern "C" fn sense(id: usize, x: f32, y: f32, is_stroke: bool) {
    let fixed = |value: f32| (value * 65_536.0) as i32;
    with_badge(id, |sim| sim.badge.sensed((fixed(x), fixed(y)), is_stroke));
}

/// The titles of the effects in the order of their numbers, one per line. The length comes first,
/// in 4 bytes.
#[unsafe(no_mangle)]
pub extern "C" fn effect_titles() -> *const u8 {
    thread_local! {
        static TITLES: Vec<u8> = with_length(EFFECTS.each_ref().map(|effect| effect.title).join("\n").as_bytes());
    }
    TITLES.with(Vec::as_ptr)
}

fn with_length(bytes: &[u8]) -> Vec<u8> {
    [&(bytes.len() as u32).to_le_bytes()[..], bytes].concat()
}

/// The buffer for the pictures of a film, see `encode_film`.
#[unsafe(no_mangle)]
pub extern "C" fn film(pictures: usize) -> *mut u8 {
    FILM.with_borrow_mut(|film| {
        *film = vec![0; pictures * PIXELS];
        film.as_mut_ptr()
    })
}

/// Encodes the pictures in the buffer, see `badge_film::encode_to_fit`. Its length
/// comes first in the result, in 4 bytes.
#[unsafe(no_mangle)]
pub extern "C" fn encode_film(picture_millis: u8, max: u8, blends: bool, room: usize) -> *const u8 {
    FILM.with_borrow_mut(|film| {
        let encoded = encode_to_fit(film, &Settings { picture_millis, max, blends }, room);
        *film = with_length(&encoded);
        film.as_ptr()
    })
}
