use crate::platform::Platform;
use crate::scene::NOTHING;
use crate::storage::{self, Object};

const LEN: usize = 8;

/// The display brightness at each step.
const BRIGHTNESS: [u8; 4] = [LOWEST_BRIGHTNESS, 150, 220, 255];
pub const LOWEST_BRIGHTNESS: u8 = 80;

#[derive(Clone, Copy, PartialEq)]
pub struct Settings {
    brightness_step: u8,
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
        backdrop: NOTHING,
        snake_record: 0,
        is_bluetooth_off: false,
        start_scene: NOTHING,
    };

    pub fn load(platform: &dyn Platform) -> Self {
        if Object::Settings.len(platform) != LEN as u32 {
            return Self::DEFAULT;
        }
        let mut bytes = [0; LEN];
        Object::Settings.read(platform, 0, &mut bytes);
        Self::from_bytes(bytes)
    }

    pub fn save(self, platform: &mut dyn Platform) {
        storage::store(platform, Object::Settings, &self.to_bytes());
    }

    /// The layout is part of the protocol, see `Command::GetSettings`.
    pub fn from_bytes(bytes: [u8; LEN]) -> Self {
        Self {
            brightness_step: bytes[0].min(BRIGHTNESS.len() as u8 - 1),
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

    pub fn next_brightness(&mut self) {
        self.brightness_step = (self.brightness_step + 1) % BRIGHTNESS.len() as u8;
    }
}
