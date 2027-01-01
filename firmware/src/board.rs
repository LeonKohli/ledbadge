//! Implements `Platform` with the drivers.
#![expect(unsafe_code, reason = "reads the flash, and copies code into the RAM")]

use crate::{
    FRAME_MILLIS,
    battery::{self, Battery},
    buttons::Buttons,
    chip,
    clock::Clock,
    curve, flash, leds, power, radio, usb,
};
use badge_ble::{BONDS_LEN, Ble, Mode};
use badge_core::{
    Beacon, Button, Levels, Link, Overlay, Platform, RadioMode,
    protocol::{PACKET, Stream},
    storage::{self, FLASH_SIZE, Object},
};

/// How long an installation waits until the last response is sent.
const LAST_RESPONSE_MILLIS: u32 = 500;

pub struct Board {
    battery: Battery,
    buttons: Buttons,
    clock: Clock,
    usb: usb::Saver,
    received: Stream,
    /// Not for cryptography, see `crypto::Random`.
    random: u32,
    overlay: Option<Overlay>,
    /// The time of the frame that is drawn, as `Badge::tick` gets it.
    pub now: u32,
}

impl Board {
    /// Starts the hardware. Must be called only once.
    pub fn start() -> Self {
        power::start();
        let buttons = Buttons::new();
        let battery = Battery::new();
        radio::seed_random();
        let clock = Clock::new();
        power::feed_watchdog();
        leds::start();
        let usb = usb::Saver::new();
        radio::start();
        power::feed_watchdog();
        let board =
            Self { battery, buttons, clock, usb, received: Stream::new(), random: 0, overlay: None, now: 0 };
        let mut bonds = [0; BONDS_LEN];
        let is_stored = Object::BluetoothKeys.len(&board) == BONDS_LEN as u32;
        if is_stored {
            Object::BluetoothKeys.read(&board, 0, &mut bonds);
        }
        radio::with(|ble, radio| ble.restore(radio, flash::mac_address(), is_stored.then_some(&bonds)));
        board
    }

    /// Does the slow parts of pairing. Buttons and display wait meanwhile.
    pub fn pair(&mut self) {
        if let Some(task) = radio::with(|ble, _| ble.take_key_task()) {
            power::use_watchdog(false);
            let result = curve::calculate(&task);
            power::use_watchdog(true);
            radio::with(|ble, radio| ble.finish_key_task(radio, result));
        }
        if let Some(bonds) = radio::with(|ble, _| ble.changed_bonds()) {
            storage::store(self, Object::BluetoothKeys, &bonds);
        }
    }

    /// Sleeps for a millisecond, or until USB or the radio has something, and feeds the watchdog.
    pub fn poll(&mut self) {
        power::feed_watchdog();
        self.clock.poll();
        self.usb.poll(self.millis());
        power::sleep();
    }

    pub fn millis(&self) -> u32 {
        chip::millis()
    }

    pub fn show(&mut self, levels: &Levels, max: u8) {
        // `now` is the middle of the time in which it is drawn. It is shown after that.
        let begins_at = self.now.wrapping_add(FRAME_MILLIS / 2).wrapping_mul(chip::CYCLES_PER_MILLI);
        leds::show(levels, max, begins_at);
    }

    pub fn button(&mut self) -> Option<Button> {
        if self.buttons.want_boot_loader() {
            power::enter_boot_loader();
        }
        self.buttons.pressed()
    }

    /// The next request. Requests over USB wait while the computer has not
    /// fetched the last response, because there is room for only one.
    pub fn receive(&mut self) -> Option<(Link, [u8; PACKET])> {
        if !usb::is_sending() {
            if let Some(packet) = self.received.next_packet() {
                return Some((Link::Usb, packet));
            }
            if let Some(piece) = usb::receive(&mut [0; PACKET]) {
                self.received.add(chip::millis(), piece);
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

/// Mixes `value` into the state of the random numbers.
fn stir(state: u32, value: u32) -> u32 {
    let state = (state ^ value).wrapping_mul(0x9E37_79B1);
    state ^ state >> 15
}

impl Platform for Board {
    fn load(&mut self, overlay: Overlay) {
        unsafe extern "C" {
            /// From the linker script: where each overlay lies in the flash, and the end.
            static overlays: [*const u8; Overlay::COUNT + 1];
            static mut overlay_ram: [u8; 0];
        }
        if self.overlay == Some(overlay) {
            return;
        }
        self.overlay = Some(overlay);
        // SAFETY: the linker script defines it.
        let [from, end] = unsafe { [overlays[overlay as usize], overlays[overlay as usize + 1]] };
        // SAFETY: the linker script reserves room for the longest overlay, and nothing runs there
        // now.
        unsafe {
            from.copy_to_nonoverlapping((&raw mut overlay_ram).cast(), end.addr() - from.addr());
        }
        chip::forget_fetched_code();
    }

    fn version(&self) -> &str {
        env!("CARGO_PKG_VERSION")
    }

    fn flash_read(&self, address: u32, buffer: &mut [u8]) {
        assert!(address + buffer.len() as u32 <= FLASH_SIZE);
        // Checking a whole firmware takes about as long as the watchdog waits.
        power::feed_watchdog();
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
        flash::erase(address);
    }

    fn flash_write(&mut self, address: u32, data: &[u8]) {
        assert!(address >= storage::FIRMWARE_MAX && address + data.len() as u32 <= FLASH_SIZE);
        flash::write(address, data);
    }

    fn clock(&self) -> Option<u64> {
        // Patterns move with the clock, so it has to go on as evenly as the frames.
        let until_frame = self.until_frame() as i32;
        Some(self.clock.millis()?.saturating_add_signed(until_frame.into()))
    }

    fn set_clock(&mut self, millis: u64) {
        self.clock.set(millis);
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
        power::switch_off(&mut self.buttons, &mut self.clock);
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
        unsafe { flash::install(storage::STAGING, len) }
    }
}
