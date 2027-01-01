//! The picture on the display, and drawing on it.
//!
//! A level is what the eye sees, and the light of an LED is about its square.
//! Everything that mixes or shares pixels calculates with light, or a dot halfway
//! between two pixels would look darker than one on a pixel.
//!
//! `firmware/board/badge.ld` puts the functions that run for every pixel into the
//! RAM. It finds them by name, so they must not be inlined.

use crate::font;
use crate::math::small_root;

pub const WIDTH: usize = 44;
pub const HEIGHT: usize = 11;
/// The size of a packed picture, see `Canvas::packed_byte`.
pub const FRAME_BYTES: usize = WIDTH * HEIGHT / 2;

/// The level of each pixel, from 0 to 255, by column and row.
pub type Levels = [[u8; HEIGHT]; WIDTH];

pub const FULL: u8 = 255;
/// The light of a fully lit pixel.
pub const BRIGHT: u32 = light_of(FULL);

pub struct Canvas {
    pub columns: Levels,
    /// What the scene drew last. Many patterns and effects build on it.
    pub last: Levels,
    /// The name, while a scene draws. The scene changes it or runs behind it.
    pub name: Levels,
    /// What the effects keep between two frames. It is here because it is too
    /// big to be moved around on the stack.
    pub effect_memory: [[i16; WIDTH * HEIGHT]; 2],
    /// How many steps an effect has calculated since its beginning.
    pub effect_steps: u32,
}

impl Canvas {
    /// A constant, so that no copy is built on the stack first.
    pub const EMPTY: Self = Self {
        columns: [[0; HEIGHT]; WIDTH],
        last: [[0; HEIGHT]; WIDTH],
        name: [[0; HEIGHT]; WIDTH],
        effect_memory: [[0; WIDTH * HEIGHT]; 2],
        effect_steps: 0,
    };

    pub fn clear(&mut self) {
        self.columns = [[0; HEIGHT]; WIDTH];
    }

    /// Ignores pixels outside the panel.
    pub fn set(&mut self, x: i32, y: i32, level: u8) {
        let (Ok(x), Ok(y)) = (usize::try_from(x), usize::try_from(y)) else { return };
        if let Some(pixel) = self.columns.get_mut(x).and_then(|column| column.get_mut(y)) {
            *pixel = level;
        }
    }

    /// Adds light to a pixel. Ignores pixels outside the panel.
    #[inline(never)]
    pub fn add_light(&mut self, x: i32, y: i32, light: u32) {
        let (Ok(x), Ok(y)) = (usize::try_from(x), usize::try_from(y)) else { return };
        if let Some(pixel) = self.columns.get_mut(x).and_then(|column| column.get_mut(y))
            && light > 0
        {
            *pixel = level_of(light_of(*pixel) + light);
        }
    }

    /// Draws a dot and shares its light between the four pixels around it. The
    /// position is in the fixed-point format of `math.rs`.
    #[inline(never)]
    pub fn splat(&mut self, x: i32, y: i32, light: u32) {
        let (right, below) = ((x >> 8 & 0xff) as u32, (y >> 8 & 0xff) as u32);
        let (x, y) = (x >> 16, y >> 16);
        for (dx, across) in [(0, 256 - right), (1, right)] {
            self.add_light(x + dx, y, scale_light(scale_light(light, across), 256 - below));
            self.add_light(x + dx, y + 1, scale_light(scale_light(light, across), below));
        }
    }

    pub fn fill(&mut self, x: i32, y: i32, width: i32, height: i32, level: u8) {
        for x in x..x + width {
            for y in y..y + height {
                self.set(x, y, level);
            }
        }
    }

    /// Draws the name over the picture. The picture lights up the letters, because a
    /// long name leaves no other place to see it. Around them it gets a twelfth of its
    /// light: signs are easiest to read at a contrast from 8:1 to 12:1. The pixels next
    /// to a letter stay dark.
    #[inline(never)]
    pub fn draw_name_in_front(&mut self) {
        /// Of a letter where the picture is dark.
        const LETTER_LEVEL: u32 = 150;
        const LIGHT: u32 = FULL as u32;
        let letters = &self.name;
        let lit = |x: usize| {
            let column = letters.get(x).unwrap_or(&[0; HEIGHT]);
            column.iter().rev().fold(0u16, |bits, &level| bits << 1 | u16::from(level > 0))
        };
        let (mut before, mut here) = (0, lit(0));
        for (x, (column, letters)) in self.columns.iter_mut().zip(letters).enumerate() {
            let after = lit(x + 1);
            let wide = before | here | after;
            let covered = wide | wide << 1 | wide >> 1;
            for (y, (level, &letter)) in column.iter_mut().zip(letters).enumerate() {
                let picture = u32::from(*level);
                *level = if covered >> y & 1 == 1 {
                    let share = LETTER_LEVEL + (LIGHT - LETTER_LEVEL) * picture / LIGHT;
                    (u32::from(letter) * share / LIGHT) as u8
                } else {
                    (picture * 74 / 256) as u8
                };
            }
            (before, here) = (here, after);
        }
    }

    /// Scales all levels, where `FULL` keeps them.
    pub fn dim(&mut self, share: u8) {
        for level in self.columns.as_flattened_mut() {
            *level = (u32::from(*level) * u32::from(share) / u32::from(FULL)) as u8;
        }
    }

    /// Draws `text` with its left edge at `x`. Returns where the next text would
    /// start.
    pub fn text(&mut self, text: &str, mut x: i32, y: i32, level: u8) -> i32 {
        for c in text.chars() {
            for &bits in font::columns(c) {
                for row in 0..8 {
                    if bits >> row & 1 == 1 {
                        self.set(x, y + row, level);
                    }
                }
                x += 1;
            }
            x += 1;
        }
        x
    }

    pub fn text_centered(&mut self, text: &str, y: i32, level: u8) {
        let x = (WIDTH as i32 - font::width(text)) / 2;
        self.text(text, x, y, level);
    }

    /// A byte of the packed picture, which has 16 levels. Each byte holds two
    /// pixels, column by column, the first in the lower nibble.
    pub fn packed_byte(&self, index: usize) -> u8 {
        let at = |i: usize| self.columns[i / HEIGHT][i % HEIGHT] >> 4;
        at(index * 2) | at(index * 2 + 1) << 4
    }
}

/// Turns nibbles into levels, the lower one of each byte first. 17 scales 15 to
/// 255.
#[inline(never)]
pub fn unpack(packed: &[u8], levels: &mut [u8]) {
    for (pair, byte) in levels.chunks_mut(2).zip(packed) {
        pair[0] = byte % 16 * 17;
        if let Some(second) = pair.get_mut(1) {
            *second = byte / 16 * 17;
        }
    }
}

/// Returns `part` / 256 of the light.
pub const fn scale_light(light: u32, part: u32) -> u32 {
    (light * part) >> 8
}

/// The light of a picture at a position between its pixels, in the fixed-point
/// format of `math.rs`. Squaring it at the end darkens what lies between a lit
/// and a dark pixel, which would otherwise make letters look bold.
#[inline(never)]
pub fn sample_light(picture: &[[u8; HEIGHT]], x: i32, y: i32) -> u32 {
    let (right, below) = ((x >> 8 & 0xff) as u32, (y >> 8 & 0xff) as u32);
    let (x, y) = ((x >> 16) as usize, (y >> 16) as usize);
    // The light of a pixel and of the one below it.
    let pair = |x: usize| {
        let Some(column) = picture.get(x) else { return (0, 0) };
        let at = |y: usize| light_of(column.get(y).copied().unwrap_or(0));
        (at(y), at(y.wrapping_add(1)))
    };
    let ((a, c), (b, d)) = (pair(x), pair(x.wrapping_add(1)));
    if a | b | c | d == 0 {
        return 0;
    }
    let mix = |left, other| scale_light(left, 256 - right) + scale_light(other, right);
    let light = scale_light(mix(a, b), 256 - below) + scale_light(mix(c, d), below);
    (light * light) >> 16
}

pub const fn light_of(level: u8) -> u32 {
    level as u32 * level as u32
}

/// The level that belongs to an amount of light: its square root, and `FULL` from
/// `BRIGHT` on.
#[inline(never)]
pub fn level_of(light: u32) -> u8 {
    if light >= BRIGHT { FULL } else { small_root(light) as u8 }
}
