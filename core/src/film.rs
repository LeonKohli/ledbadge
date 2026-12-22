//! A film: pictures that the web app makes from a GIF or a video.
//!
//! Layout: milliseconds per picture (2 bytes), number of pictures (2), CRC-32 of
//! the rest, by which the web app recognizes its film (4), then the pictures.
//!
//! Each picture is stored as its difference from the one before, in nibbles, the
//! lower one of a byte first. They go through the pixels column by column. A
//! nibble from 1 to 15 is XORed with the pixel, which has 16 levels. A 0 skips
//! pixels: the next nibble is their number minus one, and 15 there ends the
//! picture.

use crate::canvas::{Canvas, HEIGHT, WIDTH};
use crate::platform::Platform;
use crate::storage::Object;

const HEADER: u32 = 8;

pub fn exists(platform: &dyn Platform) -> bool {
    Object::Film.len(platform) > HEADER
}

/// Plays the film. `Canvas::last` holds the picture from which the next one
/// differs.
#[derive(Default)]
pub struct Film {
    data: Nibbles,
    pictures_left: u16,
    picture_millis: u32,
    next_at: Option<u32>,
}

impl Film {
    #[inline(never)]
    pub fn draw(&mut self, platform: &dyn Platform, canvas: &mut Canvas, now: u32) {
        let next_at = *self.next_at.get_or_insert(now);
        let late = now.wrapping_sub(next_at) as i32;
        if late >= 0 && exists(platform) {
            if self.pictures_left == 0 {
                let mut header = [0; 4];
                Object::Film.read(platform, 0, &mut header);
                let [a, b, c, d] = header;
                self.picture_millis = u32::from(u16::from_le_bytes([a, b]));
                self.pictures_left = u16::from_le_bytes([c, d]);
                self.data = Nibbles { at: HEADER * 2, ..Nibbles::default() };
                canvas.last = [[0; HEIGHT]; WIDTH];
            }
            if self.pictures_left > 0 {
                self.pictures_left -= 1;
                self.apply_changes(platform, canvas.last.as_flattened_mut());
            }
            // After a pause, go on from here instead of catching up.
            self.next_at = Some(if late > 200 { now } else { next_at }.wrapping_add(self.picture_millis));
        }
        canvas.columns = canvas.last;
    }

    fn apply_changes(&mut self, platform: &dyn Platform, levels: &mut [u8]) {
        let mut at = 0;
        while let Some(level) = levels.get_mut(at) {
            at += match self.data.next(platform) {
                0 => match self.data.next(platform) {
                    15 => return,
                    skip => usize::from(skip) + 1,
                },
                change => {
                    // 17 scales a nibble to a whole byte.
                    *level ^= change * 17;
                    1
                }
            };
        }
    }
}

#[derive(Default)]
struct Nibbles {
    at: u32,
    buffer: [u8; 32],
}

impl Nibbles {
    /// Returns zeros after the end.
    fn next(&mut self, platform: &dyn Platform) -> u8 {
        let size = self.buffer.len() as u32;
        let (byte, half) = (self.at / 2, self.at % 2);
        if half == 0 && (byte.is_multiple_of(size) || self.at == HEADER * 2) {
            let start = byte - byte % size;
            let len = Object::Film.len(platform).saturating_sub(start).min(size);
            self.buffer = [0; 32];
            if len > 0 {
                Object::Film.read(platform, start, &mut self.buffer[..len as usize]);
            }
        }
        self.at += 1;
        self.buffer[(byte % size) as usize] >> (4 * half) & 15
    }
}
