//! The boundary between the badge and the hardware it runs on.

/// A button press. The numbers are part of the protocol.
#[derive(Clone, Copy, Debug, PartialEq, num_enum::TryFromPrimitive)]
#[repr(u8)]
pub enum Button {
    Top = 0,
    TopLong = 1,
    Side = 2,
    SideLong = 3,
    /// The top button, held on after `TopLong`.
    Off = 4,
}

/// Where a request came from.
#[derive(Clone, Copy, PartialEq)]
pub enum Link {
    Usb,
    Bluetooth,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RadioMode {
    Off,
    /// Listens for Bluetooth devices nearby, for `Badge::heard`.
    Scan,
    /// Lets phones connect that are paired.
    Paired,
    /// Lets any phone connect and pair, see `Platform::pairing_code`.
    Pairing,
    /// Sends the beacon from `Platform::set_beacon`, and listens to those of other
    /// badges for `Badge::heard_beacon`.
    Together,
}

/// What badges tell each other in `RadioMode::Together`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Beacon {
    /// The clock of the sender in milliseconds, at the frame that is being drawn or
    /// was drawn last.
    pub time: u32,
    pub data: [u8; 8],
}

#[derive(Clone, Copy, Default)]
pub struct Battery {
    pub millivolts: u16,
    pub charging: bool,
}

impl Battery {
    pub fn percent(self) -> u8 {
        /// The voltage of a lithium cell at 0, 10, ... 100 %. It falls quickly
        /// at both ends and hardly at all in between.
        const CURVE: [u16; 11] = [3350, 3670, 3720, 3760, 3780, 3800, 3860, 3920, 3980, 4060, 4180];
        let above = CURVE.partition_point(|&millivolts| millivolts <= self.millivolts);
        match (above.checked_sub(1).and_then(|i| CURVE.get(i)), CURVE.get(above)) {
            (None, _) => 0,
            (_, None) => 100,
            (Some(from), Some(to)) => {
                ((above as u16 - 1) * 10 + (self.millivolts - from) * 10 / (to - from)) as u8
            }
        }
    }
}

/// Code that draws, of which only one part is needed at a time. The RAM of the chip has
/// room for one, and from the flash it would run several times slower. The linker
/// script lists what belongs to each, in this order.
#[derive(Clone, Copy, PartialEq)]
#[repr(u8)]
pub enum Overlay {
    /// `pattern::run`
    Pattern,
    /// `motion`
    Entrance,
    /// `film`
    Film,
    /// `apps::eyes`
    Eyes,
    /// `effect::letters`
    Letters,
    /// `effect::simulations`
    Simulations,
    /// `effect::shapes`
    Shapes,
    /// `effect::fields`
    Fields,
}

impl Overlay {
    pub const COUNT: usize = Self::Fields as usize + 1;
}

/// What the badge needs from the hardware. The firmware, the simulator and the
/// tests each implement it.
pub trait Platform {
    /// Must come before any call into the overlay, and replaces the one before.
    fn load(&mut self, _overlay: Overlay) {}
    /// The firmware version, for the display and `Command::Hello`.
    fn version(&self) -> &str;
    fn flash_read(&self, address: u32, buffer: &mut [u8]);
    /// Erases the block of `storage::BLOCK` bytes that starts at `address`.
    fn flash_erase(&mut self, address: u32);
    /// Can only clear bits, so new data needs erased flash. `address` is a multiple
    /// of 4.
    fn flash_write(&mut self, address: u32, data: &[u8]);
    /// Local time in milliseconds since 2020, or `None` if it was never set.
    fn clock(&self) -> Option<u64>;
    fn set_clock(&mut self, millis: u64);
    fn battery(&mut self) -> Battery;
    fn random(&mut self) -> u32;
    fn set_radio(&mut self, mode: RadioMode);
    fn set_beacon(&mut self, beacon: Beacon);
    /// In `RadioMode::Pairing`, the number in the name that phones see, from 0 to
    /// 99. `None` while the badge cannot be found.
    fn pairing_number(&mut self) -> Option<u8>;
    /// Six digits, while a phone pairs that shows some as well. If they are the
    /// same, nobody is listening in or pretending to be the phone.
    fn pairing_code(&mut self) -> Option<u32>;
    /// Passes on whether the user has seen the same digits on the phone.
    fn confirm_pairing(&mut self, are_same: bool);
    /// Drops the Bluetooth connection.
    fn disconnect(&mut self);
    /// Does not return on the hardware.
    fn power_off(&mut self);
    /// Copies `len` bytes from `storage::STAGING` over the running firmware and
    /// restarts. Does not return on the hardware.
    fn install_firmware(&mut self, len: u32);
}
