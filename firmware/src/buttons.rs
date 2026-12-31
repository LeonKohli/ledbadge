//! The two buttons.
use crate::chip::{self, PORT_A, PORT_B, Pull};
use badge_core::Button;

/// Port A, high or low when pressed, see `Top`.
pub const PIN_TOP: u32 = 1 << 1;
/// Port B, low when pressed.
const PIN_SIDE: u32 = 1 << 22;

// All in milliseconds.
const DEBOUNCE: u32 = 20;
const PULL_SETTLE: u32 = 10;
const LONG_PRESS: u32 = 500;
/// Long, because a jacket can press the button.
const OFF_PRESS: u32 = 3000;
const BOOT_LOADER_PRESS: u32 = 10_000;

enum Press {
    Short,
    Long,
}

#[derive(Default)]
struct State {
    is_down: bool,
    /// This press was reported already, or is to be ignored.
    is_used: bool,
    changed_at: u32,
}

impl State {
    /// The press that switched the badge on does nothing else.
    fn new(is_down: bool) -> Self {
        Self { is_down, is_used: is_down, changed_at: 0 }
    }

    fn is_held(&self, millis: u32, now: u32) -> bool {
        self.is_down && now.wrapping_sub(self.changed_at) > millis
    }

    fn scan(&mut self, is_down: bool, now: u32) -> Option<Press> {
        let age = now.wrapping_sub(self.changed_at);
        if is_down != self.is_down && age > DEBOUNCE {
            self.is_down = is_down;
            self.changed_at = now;
            if !is_down {
                return (!core::mem::take(&mut self.is_used)).then_some(Press::Short);
            }
        } else if self.is_down && !self.is_used && age > LONG_PRESS {
            self.is_used = true;
            return Some(Press::Long);
        }
        None
    }
}

/// The top button connects its pin to the supply on some boards and to ground on others.
/// Released, the pin is open and follows the pull resistor.
struct Top {
    /// A press has shown the wiring, and the pull is opposite to it.
    is_known: bool,
    is_pulled_up: bool,
    /// In a row, while pulled up.
    times_high: u8,
    pulled_at: u32,
}

impl Top {
    fn pull(&mut self, up: bool) {
        let pull = if up { Pull::Up } else { Pull::Down };
        // The LED interrupt changes other bits of the same registers.
        chip::without_interrupts(|| PORT_A.make_inputs(PIN_TOP, pull));
        self.is_pulled_up = up;
        self.pulled_at = chip::millis();
    }

    /// Pulls the pin down and up in turn until it does not follow.
    fn find(&mut self) {
        if self.is_known || chip::millis().wrapping_sub(self.pulled_at) < PULL_SETTLE {
            return;
        }
        let is_high = PORT_A.is_high(PIN_TOP);
        if !self.is_pulled_up {
            self.is_known = is_high;
        } else if !is_high {
            // A pin that was never open is no pressed button: the board may have a pull-down
            // resistor. Once is not enough, as a short press looks the same.
            self.is_known = self.times_high >= 2;
            self.times_high = 0;
        } else if self.times_high < 2 {
            self.times_high += 1;
        }
        if !self.is_known {
            self.pull(!self.is_pulled_up);
        }
    }

    fn is_down(&self) -> bool {
        self.is_known && PORT_A.is_high(PIN_TOP) != self.is_pulled_up
    }
}

fn is_side_down() -> bool {
    !PORT_B.is_high(PIN_SIDE)
}

pub struct Buttons {
    pin: Top,
    top: State,
    side: State,
}

impl Buttons {
    pub fn new() -> Self {
        PORT_B.make_inputs(PIN_SIDE, Pull::Up);
        let mut pin = Top { is_known: false, is_pulled_up: false, times_high: 0, pulled_at: 0 };
        pin.pull(false);
        while !pin.is_known && !pin.is_pulled_up {
            pin.find();
        }
        Self { top: State::new(pin.is_down()), side: State::new(is_side_down()), pin }
    }

    /// The press since the last call. Has to be called often.
    pub fn pressed(&mut self) -> Option<Button> {
        let now = chip::millis();
        self.pin.find();
        if self.top.is_held(OFF_PRESS, now) {
            return Some(Button::Off);
        }
        if let Some(press) = self.top.scan(self.pin.is_down(), now) {
            return Some(match press {
                Press::Short => Button::Top,
                Press::Long => Button::TopLong,
            });
        }
        self.side.scan(is_side_down(), now).map(|press| match press {
            Press::Short => Button::Side,
            Press::Long => Button::SideLong,
        })
    }

    /// Whether the side button is held for so long that the boot loader is wanted.
    pub fn want_boot_loader(&self) -> bool {
        self.side.is_held(BOOT_LOADER_PRESS, chip::millis())
    }

    pub fn is_any_down(&self) -> bool {
        self.pin.is_down() || is_side_down()
    }

    /// Prepares the pin for the sleep. Returns whether a press lets it rise.
    pub fn arm_top(&mut self) -> bool {
        if !self.pin.is_known {
            self.pin.pull(false);
        }
        !self.pin.is_pulled_up
    }
}
