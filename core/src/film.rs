//! Films: pictures that follow each other, from a video or a GIF.
//!
//! Layout: milliseconds per picture (1 byte), the highest level of a pixel and
//! `BLENDS` (1), number of pictures (2), CRC-32 of the rest, by which the web app
//! recognizes its film (4), then the pictures as one arithmetic code.
//!
//! A pixel is a series of yes-or-no questions, see `ask_for_pixel`. How likely a
//! yes is gets learned along the way, and the likelier the answer, the less space
//! it takes: a pixel that stays as its neighbours do costs a hundredth of a bit.
//! The crate `badge-film` encodes films with the same questions.

use crate::canvas::{Canvas, HEIGHT, Levels, WIDTH, level_of, light_of};
use crate::platform::Platform;
use crate::storage::Object;

pub const HEADER: usize = 8;
/// In the second byte: fade from each picture to the next.
pub const BLENDS: u8 = 0x10;
/// The number of different questions.
pub const QUESTIONS: usize = CHANGED + 8 * 16;
const CHANGED: usize = 256;

static BAD_APPLE: &[u8] = include_bytes!("bad_apple.film");

#[derive(Clone, Copy, PartialEq)]
pub enum Source {
    Stored,
    BadApple,
}

impl Source {
    fn len(self, platform: &dyn Platform) -> usize {
        match self {
            Self::Stored => Object::Film.len(platform) as usize,
            Self::BadApple => BAD_APPLE.len(),
        }
    }

    /// Fills what lies after the end with zeros.
    fn read(self, platform: &dyn Platform, offset: usize, buffer: &mut [u8]) {
        buffer.fill(0);
        let len = self.len(platform).saturating_sub(offset).min(buffer.len());
        let Some(buffer) = buffer.get_mut(..len).filter(|buffer| !buffer.is_empty()) else { return };
        match self {
            Self::Stored => Object::Film.read(platform, offset as u32, buffer),
            Self::BadApple => buffer.copy_from_slice(&BAD_APPLE[offset..][..len]),
        }
    }
}

/// Whether a film is stored. Up to version 1.2, films had another layout, with a 0
/// in the second byte.
pub fn exists(platform: &dyn Platform) -> bool {
    let mut start = [0; 2];
    Source::Stored.read(platform, 0, &mut start);
    start[1] != 0
}

/// Plays a film again and again. `Canvas::last` holds two pictures, the new one in
/// the lower half of each byte, and `Canvas::effect_memory` the chances.
pub struct Film {
    source: Source,
    code: Code,
    pictures_left: u16,
    picture_millis: u8,
    max: u8,
    blends: bool,
    /// When the new picture arrived.
    since: Option<u32>,
}

impl Film {
    pub fn new(source: Source) -> Self {
        Self {
            source,
            code: Code::default(),
            pictures_left: 0,
            picture_millis: 0,
            max: 1,
            blends: false,
            since: None,
        }
    }

    #[inline(never)]
    pub fn draw(&mut self, platform: &dyn Platform, canvas: &mut Canvas, now: u32) {
        // While another film replaces it, there is none.
        if self.source.len(platform) == 0 {
            *self = Self::new(self.source);
            return;
        }
        let millis = u32::from(self.picture_millis);
        let mut elapsed = self.since.map_or(millis, |since| now.wrapping_sub(since));
        if elapsed >= millis {
            // After a pause, go on from here instead of catching up.
            elapsed = if elapsed > millis + 200 { 0 } else { elapsed - millis };
            let is_first = self.since.is_none();
            self.since = Some(now.wrapping_sub(elapsed));
            let ended = canvas.last;
            let starts = self.pictures_left == 0;
            if starts {
                self.start(platform, canvas);
            }
            self.pictures_left = self.pictures_left.saturating_sub(1);
            self.next_picture(platform, canvas);
            if starts && !is_first {
                // The first picture is encoded as if a dark one came before it.
                for (both, ended) in canvas.last.as_flattened_mut().iter_mut().zip(ended.as_flattened()) {
                    *both = *both & 15 | ended << 4;
                }
            }
        }
        let part = if self.blends { elapsed * 256 / u32::from(self.picture_millis.max(1)) } else { 256 };
        self.show(canvas, part.min(256));
    }

    fn start(&mut self, platform: &dyn Platform, canvas: &mut Canvas) {
        let mut header = [0; HEADER];
        self.source.read(platform, 0, &mut header);
        let [millis, levels, low, high, ..] = header;
        self.picture_millis = millis;
        self.max = (levels % BLENDS).max(1);
        self.blends = levels & BLENDS != 0;
        self.pictures_left = u16::from_le_bytes([low, high]);
        self.code = Code::start(self.source, platform);
        canvas.last = [[0; HEIGHT]; WIDTH];
        let [fast, slow] = &mut canvas.effect_memory;
        fast.fill(Chance::START.fast as i16);
        slow.fill(Chance::START.slow as i16);
    }

    fn next_picture(&mut self, platform: &dyn Platform, canvas: &mut Canvas) {
        let [fast, slow] = &mut canvas.effect_memory;
        begin_picture(&mut canvas.last);
        for x in 0..WIDTH {
            for y in 0..HEIGHT {
                let level = ask_for_pixel(&canvas.last, x, y, self.max, |question| {
                    let (fast, slow) = (&mut fast[question], &mut slow[question]);
                    let mut chance = Chance { fast: *fast as u16, slow: *slow as u16 };
                    let answer = self.code.answer(chance.yes(), self.source, platform);
                    chance.learn(answer);
                    (*fast, *slow) = (chance.fast as i16, chance.slow as i16);
                    answer
                });
                set_pixel(&mut canvas.last, x, y, level);
            }
        }
    }

    /// Shows `part` / 256 of the new picture and the rest of the old one.
    fn show(&self, canvas: &mut Canvas, part: u32) {
        let max = u32::from(self.max);
        let shown = |level: u8| (u32::from(level).min(max) * 255 / max) as u8;
        for (pixel, both) in canvas.columns.as_flattened_mut().iter_mut().zip(canvas.last.as_flattened()) {
            let (old, new) = (shown(both >> 4), shown(both & 15));
            *pixel = if old == new {
                new
            } else {
                level_of((light_of(old) * (256 - part) + light_of(new) * part) >> 8)
            };
        }
    }
}

/// Makes the new picture the old one. Until a pixel is set, both have its old level.
pub fn begin_picture(levels: &mut Levels) {
    for level in levels.as_flattened_mut() {
        *level = *level % 16 * 17;
    }
}

pub fn set_pixel(levels: &mut Levels, x: usize, y: usize, level: u8) {
    levels[x][y] = levels[x][y] & 0xf0 | level;
}

/// Finds out the new level of a pixel, column by column. `ask` answers a question
/// by its number.
///
/// First: does it change? The number tells which neighbours differ from its old
/// level. Those on the left and above count twice, in the new picture and in the old
/// one. Then come the four bits of the new level, which depend on what the
/// neighbours suggest.
pub fn ask_for_pixel(levels: &Levels, x: usize, y: usize, max: u8, mut ask: impl FnMut(usize) -> bool) -> u8 {
    let both = |dx: isize, dy: isize| {
        let column = x.checked_add_signed(dx).and_then(|x| levels.get(x));
        column.and_then(|column| column.get(y.checked_add_signed(dy)?)).copied().unwrap_or(0)
    };
    let near = |dx, dy| both(dx, dy) % 16;
    let old = near(0, 0);
    let (left, above, corner) = (near(-1, 0), near(0, -1), near(-1, -1));
    let (left_was, above_was) = (both(-1, 0) >> 4, both(0, -1) >> 4);
    let around = [left, above, corner, left_was, above_was, near(-1, 1), near(1, 0), near(0, 1)];
    let differing = around.iter().fold(0, |bits, &level| bits << 1 | usize::from(level != old));
    if !ask(differing) {
        return old;
    }
    if max == 1 {
        return 1 - old.min(1);
    }
    // The prediction of JPEG-LS: an edge continues, and a slope goes on.
    let slope = (left + above).saturating_sub(corner);
    let expected = slope.clamp(left.min(above), left.max(above));
    let start = CHANGED + usize::from(expected / 2) * 16;
    let bits = (0..4).fold(1, |bits, _| bits << 1 | usize::from(ask(start + bits)));
    bits as u8 % 16
}

/// How likely the answer to a question is yes, of 65536. The mean of two guesses is
/// better than either: one follows the last few answers, the other many.
#[derive(Clone, Copy)]
pub struct Chance {
    fast: u16,
    slow: u16,
}

impl Chance {
    pub const START: Self = Self { fast: 1 << 13, slow: 1 << 13 };

    pub fn yes(self) -> u16 {
        self.fast.midpoint(self.slow)
    }

    pub fn learn(&mut self, answer: bool) {
        for (guess, speed) in [(&mut self.fast, 3), (&mut self.slow, 6)] {
            if answer {
                *guess += (u16::MAX - *guess) >> speed;
            } else {
                *guess -= *guess >> speed;
            }
        }
    }
}

/// Reads the arithmetic code, a range coder as in LZMA.
#[derive(Default)]
struct Code {
    range: u32,
    value: u32,
    at: usize,
    buffer: [u8; 32],
}

impl Code {
    fn start(source: Source, platform: &dyn Platform) -> Self {
        let mut code = Self { range: u32::MAX, at: HEADER, ..Self::default() };
        source.read(platform, 0, &mut code.buffer);
        for _ in 0..4 {
            code.next_byte(source, platform);
        }
        code
    }

    fn answer(&mut self, chance: u16, source: Source, platform: &dyn Platform) -> bool {
        let yes = (self.range >> 16) * u32::from(chance);
        let answer = self.value < yes;
        if answer {
            self.range = yes;
        } else {
            self.value -= yes;
            self.range -= yes;
        }
        while self.range < 1 << 24 {
            self.range <<= 8;
            self.next_byte(source, platform);
        }
        answer
    }

    fn next_byte(&mut self, source: Source, platform: &dyn Platform) {
        let place = self.at % self.buffer.len();
        if place == 0 {
            source.read(platform, self.at, &mut self.buffer);
        }
        self.value = self.value << 8 | u32::from(self.buffer[place]);
        self.at += 1;
    }
}
