use crate::platform::Platform;
use crate::scene::NOTHING;
use crate::storage::{self, Object};

const LEN: usize = 8;

/// The display brightness at each step. To the eye, each is about twice as bright as
/// the one before. The lowest is for dark rooms.
const BRIGHTNESS: [u8; 4] = [40, 75, 140, 255];
pub const BRIGHTNESS_STEPS: u8 = BRIGHTNESS.len() as u8;

#[derive(Clone, Copy, PartialEq)]
pub struct Settings {
    pub brightness_step: u8,
    /// Where `next_brightness` goes. It is not stored.
    gets_brighter: bool,
    /// The scene that runs with the name, by its number in `scene.rs`.
    pub backdrop: u8,
    pub snake_record: u16,
    pub is_bluetooth_off: bool,
    /// See `Screen::start`.
    pub start_scene: u8,
}

impl Settings {
    const DEFAULT: Self = Self {
        brightness_step: 2,
        gets_brighter: false,
        backdrop: NOTHING,
        snake_record: 0,
        is_bluetooth_off: false,
        start_scene: NOTHING,
    };

    /// Another firmware may have stored fewer or more bytes, so new settings go to the end.
    pub fn load(platform: &dyn Platform) -> Self {
        let mut bytes = Self::DEFAULT.to_bytes();
        let len = Object::Settings.len(platform).min(LEN as u32) as usize;
        Object::Settings.read(platform, 0, &mut bytes[..len]);
        Self::from_bytes(bytes)
    }

    pub fn save(self, platform: &mut dyn Platform) {
        storage::store(platform, Object::Settings, &self.to_bytes());
    }

    /// The layout is part of the protocol, see `Command::GetSettings`.
    pub fn from_bytes(bytes: [u8; LEN]) -> Self {
        Self {
            brightness_step: bytes[0].min(BRIGHTNESS_STEPS - 1),
            gets_brighter: false,
            backdrop: bytes[1],
            snake_record: u16::from_le_bytes([bytes[2], bytes[3]]),
            is_bluetooth_off: bytes[4] == 1,
            start_scene: bytes[5],
        }
    }

    pub fn to_bytes(self) -> [u8; LEN] {
        let [low, high] = self.snake_record.to_le_bytes();
        [
            self.brightness_step,
            self.backdrop,
            low,
            high,
            u8::from(self.is_bluetooth_off),
            self.start_scene,
            0,
            0,
        ]
    }

    /// The level that a fully lit pixel gets.
    pub fn brightness(self) -> u8 {
        BRIGHTNESS[usize::from(self.brightness_step)]
    }

    /// Goes down step by step and then up again, because a jump from the darkest step to
    /// the brightest would dazzle in a dark room.
    pub fn next_brightness(&mut self) {
        match self.brightness_step {
            0 => self.gets_brighter = true,
            step if step == BRIGHTNESS_STEPS - 1 => self.gets_brighter = false,
            _ => {}
        }
        if self.gets_brighter {
            self.brightness_step += 1;
        } else {
            self.brightness_step -= 1;
        }
    }
}
