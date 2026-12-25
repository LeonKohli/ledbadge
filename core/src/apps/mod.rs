//! The apps, one file each.
//!
//! A new app needs a file here whose type implements `App`, a variant in
//! `Screen` with its line in `Screen::app`, and an entry in `MENU`. An app that
//! needs the radio also has a line in `Screen::radio_mode`.

mod clock;
mod eyes;
mod info;
mod menu;
mod name_tag;
mod pair;
mod scanner;
mod slideshow;
mod snake;

use crate::canvas::Canvas;
use crate::pattern::{INPUTS, Pattern};
use crate::platform::{Battery, Platform, RadioMode};
use crate::scene::{BAD_APPLE, FILM, FIRST_PATTERN, NOTHING};
use crate::settings::Settings;
use crate::storage::Object;
use crate::time::Time;

/// What an app can work with.
pub struct Context<'a> {
    /// Milliseconds since the start.
    pub now: u32,
    pub canvas: &'a mut Canvas,
    pub settings: &'a mut Settings,
    pub battery: Battery,
    pub is_phone_connected: bool,
    /// See `Command::Input`.
    pub inputs: &'a [i32; INPUTS],
    pub platform: &'a mut dyn Platform,
}

impl Context<'_> {
    /// The time of day, or 0 if the clock is not set.
    pub fn seconds_of_day(&self) -> u32 {
        self.platform.clock().map_or(0, |millis| Time(millis).seconds_of_day())
    }
}

/// A short press of a button.
#[derive(Clone, Copy, PartialEq)]
pub enum Press {
    Top,
    Side,
}

pub trait App {
    /// Draws a frame on an empty canvas, about 50 times a second.
    fn draw(&mut self, context: &mut Context);

    /// Returns the screen to go to, if any.
    fn press(&mut self, _context: &mut Context, _press: Press) -> Option<Screen> {
        None
    }

    /// Called for every Bluetooth device heard in `RadioMode::Scan`.
    fn heard(&mut self, _now: u32, _address: [u8; 6], _rssi: i8) {}
}

pub enum Screen {
    Menu(menu::Menu),
    Name(name_tag::NameTag),
    Clock(clock::Clock),
    Slideshow(slideshow::Slideshow),
    Eyes(eyes::Eyes),
    Snake(snake::Snake),
    Scanner(scanner::Scanner),
    Pair(pair::Pair),
    Info(info::Info),
    Off(menu::Off),
}

/// An entry of the menu.
pub struct Entry {
    title: &'static str,
    pub open: fn(&mut Context) -> Screen,
}

/// `Command::Open` refers to an entry by its position.
pub static MENU: [Entry; 11] = [
    Entry { title: "Name", open: |_| Screen::name() },
    Entry { title: "Phone", open: |_| Screen::Pair(pair::Pair) },
    Entry { title: "Scenes", open: |_| Screen::Slideshow(slideshow::Slideshow::new()) },
    Entry { title: "Clock", open: |_| Screen::Clock(clock::Clock::new()) },
    Entry { title: "Eyes", open: |_| Screen::Eyes(eyes::Eyes::new()) },
    Entry { title: "Snake", open: |c| Screen::Snake(snake::Snake::new(c)) },
    Entry { title: "Radio", open: |_| Screen::Scanner(scanner::Scanner::new()) },
    Entry { title: "Info", open: |_| Screen::info() },
    Entry { title: "Apps", open: |c| Screen::Slideshow(slideshow::Slideshow::of_apps(c.platform)) },
    Entry { title: "Bad Apple", open: |_| Screen::scene(BAD_APPLE) },
    Entry { title: "Off", open: |_| Screen::off() },
];

impl Screen {
    pub fn name() -> Self {
        Self::Name(name_tag::NameTag::new())
    }

    pub fn menu() -> Self {
        Self::Menu(menu::Menu::new())
    }

    pub fn off() -> Self {
        Self::Off(menu::Off)
    }

    /// What the badge shows when it is switched on: the name, or the scene that was
    /// last chosen to stay alone.
    pub fn start(scene: u8) -> Self {
        if scene == NOTHING { Self::name() } else { Self::scene(scene) }
    }

    /// The scene for `start` that brings this screen back. `None` for what is only
    /// opened for a while.
    pub fn start_scene(&self) -> Option<u8> {
        match self {
            Self::Name(_) => Some(NOTHING),
            Self::Slideshow(slideshow) => slideshow.chosen(),
            _ => None,
        }
    }

    /// Stays on one scene.
    pub fn scene(number: u8) -> Self {
        Self::Slideshow(slideshow::Slideshow::only(number))
    }

    /// Shows a formula that is not stored.
    pub fn trying(pattern: Pattern, now: u32) -> Self {
        Self::Slideshow(slideshow::Slideshow::trying(pattern, now))
    }

    /// Shows an object that was just stored.
    pub fn showing(object: Object) -> Self {
        match object {
            Object::Patterns => Self::scene(FIRST_PATTERN),
            Object::Film => Self::scene(FILM),
            _ => Self::name(),
        }
    }

    pub fn info() -> Self {
        Self::Info(info::Info::new())
    }

    pub fn is_menu(&self) -> bool {
        matches!(self, Self::Menu(_))
    }

    pub fn is_off(&self) -> bool {
        matches!(self, Self::Off(_))
    }

    pub fn is_pairing(&self) -> bool {
        matches!(self, Self::Pair(_))
    }

    pub fn radio_mode(&self, is_bluetooth_off: bool) -> RadioMode {
        match self {
            Self::Scanner(_) => RadioMode::Scan,
            _ if is_bluetooth_off => RadioMode::Off,
            Self::Pair(_) => RadioMode::Pairing,
            _ => RadioMode::Paired,
        }
    }

    pub fn app(&mut self) -> &mut dyn App {
        match self {
            Self::Menu(app) => app,
            Self::Name(app) => app,
            Self::Clock(app) => app,
            Self::Slideshow(app) => app,
            Self::Eyes(app) => app,
            Self::Snake(app) => app,
            Self::Scanner(app) => app,
            Self::Pair(app) => app,
            Self::Info(app) => app,
            Self::Off(app) => app,
        }
    }
}

/// A short text on the stack. The first piece that does not fit is left out, and
/// everything after it.
pub struct Text {
    bytes: [u8; 24],
    len: usize,
}

impl Text {
    pub fn new(arguments: core::fmt::Arguments) -> Self {
        let mut text = Self { bytes: [0; 24], len: 0 };
        let _ = core::fmt::Write::write_fmt(&mut text, arguments);
        text
    }

    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap_or("")
    }
}

impl core::fmt::Write for Text {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        let end = self.len + text.len();
        self.bytes.get_mut(self.len..end).ok_or(core::fmt::Error)?.copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}
