use crate::apps::Screen;
use crate::platform::{Battery, Platform};

const INTERVAL_MILLIS: u32 = 10_000;
/// Below `EMPTY` the cell would be damaged, below `NO_CELL` there is none.
const EMPTY_MILLIVOLTS: u16 = 3300;
const NO_CELL_MILLIVOLTS: u16 = 2500;
/// About a tenth of the charge is left.
const LOW_MILLIVOLTS: u16 = 3670;
/// With less, the power could fail while a new firmware replaces the old one.
const INSTALL_MILLIVOLTS: u16 = 3600;
/// A low battery limits the brightness to this.
const LOW_BRIGHTNESS: u8 = 75;

/// Watches the battery and saves power when it is low.
#[derive(Default)]
pub struct Power {
    pub battery: Battery,
    read_at: Option<u32>,
    empty_readings: u8,
    /// Stays true until the badge is charged, as the voltage rises again when the
    /// display gets darker.
    is_low: bool,
}

impl Power {
    /// When the battery is empty, returns the screen that shows the charge, and a
    /// moment later the one that switches the badge off.
    pub fn check(&mut self, platform: &mut dyn Platform, now: u32) -> Option<Screen> {
        if self.read_at.is_some_and(|at| now.wrapping_sub(at) < INTERVAL_MILLIS) {
            return None;
        }
        self.read_at = Some(now);
        self.battery = platform.battery();
        self.is_low = !self.battery.charging && (self.is_low || self.is_below(LOW_MILLIVOLTS));
        self.empty_readings = if self.is_below(EMPTY_MILLIVOLTS) { self.empty_readings + 1 } else { 0 };
        match self.empty_readings {
            0 | 1 => None,
            2 => Some(Screen::info()),
            _ => {
                self.empty_readings = 0;
                Some(Screen::off())
            }
        }
    }

    pub fn brightness_limit(&self) -> u8 {
        if self.is_low { LOW_BRIGHTNESS } else { u8::MAX }
    }

    pub fn can_install(&self) -> bool {
        !self.is_below(INSTALL_MILLIVOLTS)
    }

    fn is_below(&self, millivolts: u16) -> bool {
        !self.battery.charging && (NO_CELL_MILLIVOLTS..millivolts).contains(&self.battery.millivolts)
    }
}
