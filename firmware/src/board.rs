//! Implements `Platform` with the C functions in `firmware/board/`.
#![expect(unsafe_code, reason = "this module is the border to C")]

use crate::{
    battery::{self, Battery},
    chip, leds, radio, usb,
};
use badge_ble::{BONDS_LEN, Ble, KeyPair, KeyResult, KeyTask, Mode};
use badge_core::{
    Beacon, Button, Levels, Link, Overlay, Platform, RadioMode,
    protocol::{PACKET, Stream},
    storage::{self, FLASH_SIZE, Object},
};

mod c {
    // SAFETY: the declarations match board/board.h and p256-m/p256-m.h. The safe functions take only
    // values and references, and the main loop may call them at any time.
    unsafe extern "C" {
        pub safe fn board_init();
        pub safe fn board_poll();
        pub safe fn board_feed_watchdog();
        pub safe fn board_watchdog(enabled: bool);
        pub safe fn board_millis() -> u32;
        pub safe fn crypto_init();
        pub safe fn board_unique(unique: &mut [u8; 6]);
        pub safe fn board_button() -> i32;
        pub safe fn board_power_off();
        pub safe fn board_load(overlay: u8);
        pub fn flash_install(from: u32, len: u32);
        pub fn flash_erase(address: u32);
        pub fn flash_write(address: u32, data: *const u8, len: u32);
        pub safe fn clock_get(millis: &mut u64) -> bool;
        pub safe fn clock_set(millis: u64);
        pub safe fn p256_gen_keypair(private: &mut [u8; 32], public: &mut [[u8; 32]; 2]) -> i32;
        pub safe fn p256_ecdh_shared_secret(
            secret: &mut [u8; 32],
            private: &[u8; 32],
            public: &[[u8; 32]; 2],
        ) -> i32;
    }
}

/// How long an installation waits until the last response is sent.
const LAST_RESPONSE_MILLIS: u32 = 500;

pub struct Board {
    battery: Battery,
    usb: usb::Saver,
    received: Stream,
    /// Not for cryptography, see `crypto_random` in board/board.h.
    random: u32,
    /// The time of the frame that is drawn, as `Badge::tick` gets it.
    pub now: u32,
}

impl Board {
    /// Starts the hardware. Must be called only once.
    pub fn start() -> Self {
        c::board_init();
        let battery = Battery::new();
        c::crypto_init();
        leds::start();
        let mut unique = [0; 6];
        c::board_unique(&mut unique);
        let board = Self { battery, usb: usb::Saver::new(), received: Stream::new(), random: 0, now: 0 };
        let mut bonds = [0; BONDS_LEN];
        let is_stored = Object::BluetoothKeys.len(&board) == BONDS_LEN as u32;
        if is_stored {
            Object::BluetoothKeys.read(&board, 0, &mut bonds);
        }
        radio::with(|ble, radio| ble.restore(radio, unique, is_stored.then_some(&bonds)));
        board
    }

    /// Does the slow parts of pairing. Buttons and display wait meanwhile.
    pub fn pair(&mut self) {
        if let Some(task) = radio::with(|ble, _| ble.take_key_task()) {
            c::board_watchdog(false);
            let result = calculate(&task);
            c::board_watchdog(true);
            radio::with(|ble, radio| ble.finish_key_task(radio, result));
        }
        if let Some(bonds) = radio::with(|ble, _| ble.changed_bonds()) {
            storage::store(self, Object::BluetoothKeys, &bonds);
        }
    }

    /// Sleeps for a millisecond, or until USB or the radio has something, and feeds the watchdog.
    pub fn poll(&mut self) {
        self.usb.poll(self.millis());
        c::board_poll();
    }

    pub fn millis(&self) -> u32 {
        c::board_millis()
    }

    pub fn show(&mut self, levels: &Levels, max: u8) {
        leds::show(levels, max);
    }

    pub fn button(&mut self) -> Option<Button> {
        Button::try_from(u8::try_from(c::board_button()).ok()?).ok()
    }

    /// The next request. Requests over USB wait while the computer has not
    /// fetched the last response, because there is room for only one.
    pub fn receive(&mut self) -> Option<(Link, [u8; PACKET])> {
        if !usb::is_sending() {
            if let Some(packet) = self.received.next_packet() {
                return Some((Link::Usb, packet));
            }
            if let Some(piece) = usb::receive(&mut [0; PACKET]) {
                self.received.add(self.millis(), piece);
                if let Some(packet) = self.received.next_packet() {
                    return Some((Link::Usb, packet));
                }
            }
        }
        radio::with(|ble, _| ble.receive()).map(|packet| (Link::Bluetooth, packet))
    }

    pub fn send(&mut self, link: Link, data: &[u8]) {
        match link {
            Link::Usb => usb::send(data),
            Link::Bluetooth => radio::with(|ble, _| ble.send(data)),
        }
    }

    /// Whether a phone is connected now, if that has changed.
    pub fn link_change(&mut self) -> Option<bool> {
        radio::with(Ble::link_change)
    }

    /// The address and signal strength of a Bluetooth device nearby.
    pub fn heard(&mut self) -> Option<([u8; 6], i8)> {
        radio::with(|ble, _| ble.heard()).map(|advert| (advert.address, advert.rssi))
    }

    /// The address and beacon of a badge nearby.
    pub fn heard_beacon(&mut self) -> Option<([u8; 6], Beacon)> {
        let (address, badge_ble::Beacon { time, data }) = radio::with(|ble, radio| ble.heard_beacon(radio))?;
        Some((address, Beacon { time: time.wrapping_add(self.until_frame()), data }))
    }

    /// The milliseconds from now to the time of the frame. If that is over, they wrap
    /// around.
    fn until_frame(&self) -> u32 {
        self.now.wrapping_sub(self.millis())
    }
}

fn calculate(task: &KeyTask) -> KeyResult {
    const SUCCESS: i32 = 0;
    match task {
        KeyTask::Generate => {
            let mut pair = KeyPair { private: [0; 32], public: [[0; 32]; 2] };
            match c::p256_gen_keypair(&mut pair.private, &mut pair.public) {
                SUCCESS => KeyResult::Generated(pair),
                _ => KeyResult::Failed,
            }
        }
        KeyTask::Combine { private, phone_public } => {
            let mut secret = [0; 32];
            match c::p256_ecdh_shared_secret(&mut secret, private, phone_public) {
                SUCCESS => KeyResult::Combined(secret),
                _ => KeyResult::Failed,
            }
        }
    }
}

/// Mixes `value` into the state of the random numbers.
fn stir(state: u32, value: u32) -> u32 {
    let state = (state ^ value).wrapping_mul(0x9E37_79B1);
    state ^ state >> 15
}

impl Platform for Board {
    fn load(&mut self, overlay: Overlay) {
        c::board_load(overlay as u8);
    }

    fn version(&self) -> &str {
        env!("CARGO_PKG_VERSION")
    }

    fn flash_read(&self, address: u32, buffer: &mut [u8]) {
        assert!(address + buffer.len() as u32 <= FLASH_SIZE);
        // Checking a whole firmware takes about as long as the watchdog waits.
        c::board_feed_watchdog();
        let from = core::ptr::with_exposed_provenance::<u8>(address as usize);
        // SAFETY: the range lies inside the flash, which is mapped at 0. The core
        // only reads objects, which all lie behind the running firmware, so
        // `from` is not null.
        unsafe { from.copy_to_nonoverlapping(buffer.as_mut_ptr(), buffer.len()) }
    }

    fn flash_erase(&mut self, address: u32) {
        assert!(
            (storage::FIRMWARE_MAX..FLASH_SIZE).contains(&address) && address.is_multiple_of(storage::BLOCK)
        );
        // SAFETY: this is a whole block behind the running firmware.
        unsafe { c::flash_erase(address) }
    }

    fn flash_write(&mut self, address: u32, data: &[u8]) {
        assert!(address >= storage::FIRMWARE_MAX && address + data.len() as u32 <= FLASH_SIZE);
        // SAFETY: the range lies behind the running firmware, and `data` is only read.
        unsafe { c::flash_write(address, data.as_ptr(), data.len() as u32) }
    }

    fn clock(&self) -> Option<u64> {
        let mut millis = 0;
        let is_set = c::clock_get(&mut millis);
        // Patterns move with the clock, so it has to go on as evenly as the frames.
        let until_frame = self.until_frame() as i32;
        is_set.then(|| millis.saturating_add_signed(until_frame.into()))
    }

    fn set_clock(&mut self, millis: u64) {
        c::clock_set(millis);
    }

    fn battery(&mut self) -> badge_core::Battery {
        // The noise makes the random numbers differ after each start.
        let millivolts = self.battery.millivolts(|sample| self.random = stir(self.random, sample));
        let battery = badge_core::Battery { millivolts, charging: battery::is_charging() };
        radio::with(|ble, _| ble.set_battery_level(battery.percent()));
        battery
    }

    fn random(&mut self) -> u32 {
        self.random = stir(self.random, chip::short_cycles());
        self.random
    }

    fn set_radio(&mut self, mode: RadioMode) {
        let mode = match mode {
            RadioMode::Off => Mode::Off,
            RadioMode::Scan => Mode::Scan,
            RadioMode::Paired => Mode::Paired,
            RadioMode::Pairing => Mode::Pairing,
            RadioMode::Together => Mode::Together,
        };
        radio::with(|ble, radio| ble.set_mode(radio, mode));
    }

    fn set_beacon(&mut self, Beacon { time, data }: Beacon) {
        let time = time.wrapping_sub(self.until_frame());
        radio::with(|ble, radio| ble.set_beacon(radio, badge_ble::Beacon { time, data }));
    }

    fn pairing_number(&mut self) -> Option<u8> {
        radio::with(|ble, _| ble.pairing_number())
    }

    fn pairing_code(&mut self) -> Option<u32> {
        radio::with(|ble, _| ble.pairing_code())
    }

    fn confirm_pairing(&mut self, are_same: bool) {
        radio::with(|ble, radio| ble.confirm_pairing(radio, are_same));
    }

    fn disconnect(&mut self) {
        radio::with(Ble::disconnect);
    }

    fn power_off(&mut self) {
        c::board_power_off();
    }

    fn install_firmware(&mut self, len: u32) {
        let began_at = self.millis();
        while (usb::is_sending() || !radio::with(|ble, _| ble.is_done()))
            && self.millis().wrapping_sub(began_at) < LAST_RESPONSE_MILLIS
        {
            self.poll();
        }
        // SAFETY: `Uploads` in the core has checked the image that lies there, and
        // nothing has written to it since.
        unsafe { c::flash_install(storage::STAGING, len) }
    }
}
