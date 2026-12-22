//! The name as the web app draws it: up to eight pages, each a picture of 11
//! pixels in height, shown one after the other.
//!
//! Layout: number of pages (1 byte), then for each page its width (2), its text
//! effect in the lower and its entrance in the upper nibble (1), and the seconds
//! that it is shown (1). The columns of all pages follow, 6 bytes each, packed as
//! in `canvas::unpack`.

use crate::canvas::{HEIGHT, Levels, WIDTH, unpack};
use crate::motion::Entrance;
use crate::platform::Platform;
use crate::storage::Object;

const COLUMN_BYTES: usize = 6;
const MAX_PAGES: u8 = 8;

#[derive(Clone, Copy, PartialEq)]
pub enum TextEffect {
    Still,
    Scroll,
    /// A bright band runs across the text, which is dimmed otherwise.
    Shine,
    Breathe,
}

#[derive(Clone, Copy)]
pub struct Page {
    pub width: i32,
    pub effect: TextEffect,
    pub entrance: Entrance,
    pub seconds: u8,
    /// Where the columns of this page start.
    data: u32,
}

pub fn page_count(platform: &dyn Platform) -> u8 {
    if Object::Name.len(platform) == 0 {
        return 0;
    }
    let mut count = [0];
    Object::Name.read(platform, 0, &mut count);
    count[0].min(MAX_PAGES)
}

pub fn page(platform: &dyn Platform, index: u8) -> Option<Page> {
    let count = page_count(platform);
    let mut data = 1 + u32::from(count) * 4;
    for i in 0..count {
        let mut entry = [0; 4];
        Object::Name.read(platform, 1 + u32::from(i) * 4, &mut entry);
        let width = u16::from_le_bytes([entry[0], entry[1]]);
        if i == index {
            let effect = match entry[2] & 15 {
                1 => TextEffect::Scroll,
                2 => TextEffect::Shine,
                3 => TextEffect::Breathe,
                _ => TextEffect::Still,
            };
            let is_complete = data + u32::from(width) * COLUMN_BYTES as u32 <= Object::Name.len(platform);
            return is_complete.then_some(Page {
                width: i32::from(width),
                effect,
                entrance: Entrance::from_id(entry[2] >> 4),
                seconds: entry[3].max(1),
                data,
            });
        }
        data += u32::from(width) * COLUMN_BYTES as u32;
    }
    None
}

impl Page {
    /// The part of the page on the panel when its left edge is at `left`.
    pub fn picture(&self, platform: &dyn Platform, left: i32) -> Levels {
        let mut picture = [[0; HEIGHT]; WIDTH];
        let first = (-left).max(0);
        let shown = (left + self.width).min(WIDTH as i32) - left.max(0);
        let Some(columns) =
            picture.get_mut(left.max(0) as usize..).and_then(|c| c.get_mut(..shown.max(0) as usize))
        else {
            return picture;
        };
        let mut packed = [0; COLUMN_BYTES * WIDTH];
        let packed = &mut packed[..columns.len() * COLUMN_BYTES];
        Object::Name.read(platform, self.data + first as u32 * COLUMN_BYTES as u32, packed);
        for (column, packed) in columns.iter_mut().zip(packed.as_chunks::<COLUMN_BYTES>().0) {
            unpack(packed, column);
        }
        picture
    }
}
