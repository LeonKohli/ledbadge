//! The apps, one file each.
//!
//! A new app needs a file here whose type implements `App`, a variant in
//! `Screen` with its line in `Screen::app`, a variant in `Entry`, and a place in
//! `MORE`. An app that needs the radio also has a line in `Screen::radio_mode`.

mod clock;
mod eyes;
mod info;
mod light;
mod menu;
mod name_tag;
mod pair;
mod scanner;
mod slideshow;
mod snake;
mod together;

pub use light::draw_steps;

use crate::canvas::Canvas;
use crate::film;
use crate::pattern::{INPUTS, Pattern};
use crate::platform::{Battery, Beacon, Platform, RadioMode};
use crate::scene::{BAD_APPLE, FILM, FIRST_PATTERN, NOTHING};
use crate::settings::Settings;
use crate::storage::Object;
use crate::stored_patterns;
use crate::time::Time;

/// What an app can work with.
pub struct Context<'a> {
    /// Milliseconds since the start.
    pub now: u32,
    pub canvas: &'a mut Canvas,
    pub settings: &'a mut Settings,
    pub battery: Battery,
    pub is_phone_connected: bool,
    /// The selected entries of `MAIN` and `MORE`.
    pub menu_places: &'a mut [usize; 2],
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

    /// Called for every beacon of another badge in `RadioMode::Together`.
    fn heard_beacon(&mut self, _now: u32, _address: [u8; 6], _beacon: Beacon) {}
}

pub enum Screen {
    Menu(menu::Menu),
    More(menu::Menu),
    Light(light::Light),
    Name(name_tag::NameTag),
    Clock(clock::Clock),
    Slideshow(slideshow::Slideshow),
    Eyes(eyes::Eyes),
    Snake(snake::Snake),
    Scanner(scanner::Scanner),
    Together(together::Together),
    Pair(pair::Pair),
    Info(info::Info),
    Off(menu::Off),
}

/// An entry of a menu. The numbers are part of the protocol, see `Command::Open`.
#[derive(Clone, Copy, num_enum::TryFromPrimitive)]
#[repr(u8)]
pub enum Entry {
    Name = 0,
    Phone = 1,
    Effects = 2,
    Clock = 3,
    Eyes = 4,
    Snake = 5,
    Radio = 6,
    Battery = 7,
    Apps = 8,
    BadApple = 9,
    Group = 10,
    Off = 11,
    More = 12,
    Light = 13,
    Film = 14,
}

/// What is needed in a hurry comes first. "Off" comes last, so that nobody opens it by
/// miscounting. Holding the top button is quicker.
static MAIN: [Entry; 8] = [
    Entry::Name,
    Entry::Phone,
    Entry::Light,
    Entry::Effects,
    Entry::BadApple,
    Entry::Battery,
    Entry::More,
    Entry::Off,
];

static MORE: [Entry; 7] =
    [Entry::Clock, Entry::Snake, Entry::Eyes, Entry::Film, Entry::Radio, Entry::Group, Entry::Apps];

impl Entry {
    /// The title in the menu, and what opens the screen.
    pub fn parts(self) -> (&'static str, fn(&mut Context) -> Screen) {
        match self {
            Self::Name => ("Name", |_| Screen::name()),
            Self::Phone => ("Phone", |_| Screen::Pair(pair::Pair::new())),
            Self::Effects => ("Effects", |c| Screen::Slideshow(slideshow::Slideshow::new(c.platform))),
            Self::Clock => ("Clock", |_| Screen::Clock(clock::Clock::new())),
            Self::Eyes => ("Eyes", |_| Screen::Eyes(eyes::Eyes::new())),
            Self::Snake => ("Snake", |c| Screen::Snake(snake::Snake::new(c))),
            Self::Radio => ("Radio", |_| Screen::Scanner(scanner::Scanner::new())),
            Self::Battery => ("Battery", |_| Screen::info()),
            Self::Apps => ("Apps", |c| Screen::Slideshow(slideshow::Slideshow::of_apps(c.platform))),
            Self::BadApple => ("Bad Apple", |_| Screen::scene(BAD_APPLE)),
            Self::Group => ("Group", |c| Screen::Together(together::Together::new(c.now))),
            Self::Off => ("Off", |_| Screen::off()),
            Self::More => ("More", |_| Screen::more()),
            Self::Light => ("Light", |_| Screen::Light(light::Light)),
            Self::Film => ("Film", |_| Screen::scene(FILM)),
        }
    }

    /// Whether there is nothing to open, so that the menu leaves it out.
    fn is_empty(self, platform: &dyn Platform) -> bool {
        match self {
            Self::Apps => stored_patterns::next(platform, NOTHING, true).is_none(),
            Self::Film => !film::exists(platform),
            _ => false,
        }
    }
}

impl Screen {
    pub fn name() -> Self {
        Self::Name(name_tag::NameTag::new())
    }

    pub fn menu() -> Self {
        Self::Menu(menu::Menu::new(&MAIN, 0))
    }

    pub fn more() -> Self {
        Self::More(menu::Menu::new(&MORE, 1))
    }

    pub fn off() -> Self {
        Self::Off(menu::Off)
    }

    /// What the badge shows when it is switched on: the name, or the scene that the
    /// user keeps in its place with the side button.
    pub fn start(scene: u8) -> Self {
        if scene == NOTHING { Self::name() } else { Self::Slideshow(slideshow::Slideshow::kept(scene)) }
    }

    /// The scene for `start` that brings this screen back. `None` for what is only
    /// opened for a while.
    pub fn start_scene(&self) -> Option<u8> {
        match self {
            Self::Name(_) => Some(NOTHING),
            Self::Slideshow(slideshow) => slideshow.kept_scene(),
            _ => None,
        }
    }

    /// Shows one scene, until the user keeps it or goes elsewhere.
    pub fn scene(number: u8) -> Self {
        Self::Slideshow(slideshow::Slideshow::visiting(number))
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
        matches!(self, Self::Menu(_) | Self::More(_))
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
            Self::Together(_) => RadioMode::Together,
            _ => RadioMode::Paired,
        }
    }

    pub fn app(&mut self) -> &mut dyn App {
        match self {
            Self::Menu(app) | Self::More(app) => app,
            Self::Light(app) => app,
            Self::Name(app) => app,
            Self::Clock(app) => app,
            Self::Slideshow(app) => app,
            Self::Eyes(app) => app,
            Self::Snake(app) => app,
            Self::Scanner(app) => app,
            Self::Together(app) => app,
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
