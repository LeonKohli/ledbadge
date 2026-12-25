//! Encodes films, see `core/src/film.rs` for the format.

use badge_core::film::{BLENDS, Chance, HEADER, QUESTIONS, ask_for_pixel, begin_picture, set_pixel};
use badge_core::storage::crc32;
use badge_core::{HEIGHT, Levels, WIDTH};

pub const PIXELS: usize = WIDTH * HEIGHT;
/// How far to look ahead when a pixel keeps its level.
const LOOKAHEAD: usize = 10;

pub struct Settings {
    pub picture_millis: u8,
    /// The highest level: 1 for black and white, up to 15.
    pub max: u8,
    pub blends: bool,
}

/// Encodes pictures of `PIXELS` bytes each, column by column, as brightness from 0
/// to 255. If the film gets longer than `room`, it gives up detail, and at last the
/// pictures at the end.
pub fn encode_to_fit(pictures: &[u8], settings: &Settings, room: usize) -> Vec<u8> {
    let mut film = Vec::new();
    for thrift in [0.001, 0.003, 0.01, 0.03] {
        film = encode(pictures, settings, thrift);
        if film.len() <= room {
            return film;
        }
    }
    let count = pictures.len() / PIXELS;
    let fitting = count * room / film.len() * 9 / 10;
    encode_to_fit(&pictures[..fitting * PIXELS], settings, room)
}

/// The bigger `thrift`, the smaller the film and the more it differs.
pub fn encode(pictures: &[u8], settings: &Settings, thrift: f32) -> Vec<u8> {
    let (pictures, _) = pictures.as_chunks::<PIXELS>();
    let max = settings.max;
    let mut levels: Levels = [[0; HEIGHT]; WIDTH];
    let mut chances = [Chance::START; QUESTIONS];
    let mut coder = Coder::default();
    for i in 0..pictures.len() {
        let ahead = &pictures[i..pictures.len().min(i + LOOKAHEAD)];
        begin_picture(&mut levels);
        for x in 0..WIDTH {
            for y in 0..HEIGHT {
                let loss = Loss::new(ahead.iter().map(|picture| picture[x * HEIGHT + y]), max);
                let near = |x: usize, y: usize| levels.get(x).map_or(0, |column| column[y] % 16);
                let wanted = loss.wanted.round() as u8;
                let candidates = [
                    near(x, y),
                    wanted,
                    wanted.saturating_sub(1),
                    wanted + 1,
                    near(x.wrapping_sub(1), y),
                    near(x, y.saturating_sub(1)),
                ];
                let price = |level: u8| {
                    let mut bits = 0.0;
                    ask_for_pixel(
                        &levels,
                        x,
                        y,
                        max,
                        answers(near(x, y), level, |question, answer| {
                            let yes = f32::from(chances[question].yes()) / 65536.0;
                            bits -= if answer { yes } else { 1.0 - yes }.log2();
                        }),
                    );
                    loss.of(level) + thrift * bits
                };
                let level = candidates
                    .into_iter()
                    .filter(|&level| level <= max)
                    .map(|level| (price(level), level))
                    .min_by(|a, b| a.0.total_cmp(&b.0))
                    .map_or(0, |(_, level)| level);
                ask_for_pixel(
                    &levels,
                    x,
                    y,
                    max,
                    answers(near(x, y), level, |question, answer| {
                        coder.encode(chances[question].yes(), answer);
                        chances[question].learn(answer);
                    }),
                );
                set_pixel(&mut levels, x, y, level);
            }
        }
    }
    let code = coder.finish();
    let blends = if settings.blends { BLENDS } else { 0 };
    let mut film = Vec::with_capacity(HEADER + code.len());
    film.extend([settings.picture_millis, max | blends]);
    film.extend((pictures.len() as u16).to_le_bytes());
    film.extend(crc32(&code).to_le_bytes());
    film.extend(code);
    film
}

/// Answers the questions of `ask_for_pixel` so that they lead from `old` to `new`.
fn answers(old: u8, new: u8, mut note: impl FnMut(usize, bool)) -> impl FnMut(usize) -> bool {
    let mut bits_left = 4;
    let mut is_first = true;
    move |question| {
        let answer = if is_first {
            old != new
        } else {
            bits_left -= 1;
            new >> bits_left & 1 == 1
        };
        is_first = false;
        note(question, answer);
        answer
    }
}

/// How wrong a level would look, for as long as the pixel wants to stay the same.
struct Loss {
    wanted: f32,
    mean: f32,
    weight: f32,
}

impl Loss {
    fn new(ahead: impl Iterator<Item = u8>, max: u8) -> Self {
        let mut ahead = ahead.map(|brightness| f32::from(brightness) * f32::from(max) / 255.0).peekable();
        let wanted = ahead.peek().copied().unwrap_or(0.0);
        let (mut sum, mut count) = (0.0, 0.0);
        for level in ahead.take_while(|level| (level - wanted).abs() <= 0.5) {
            sum += level;
            count += 1.0;
        }
        Self { wanted, mean: sum / count, weight: count / f32::from(max).powi(2) }
    }

    fn of(&self, level: u8) -> f32 {
        (f32::from(level) - self.mean).powi(2) * self.weight
    }
}

/// Writes the arithmetic code that `Film` reads.
struct Coder {
    low: u64,
    range: u32,
    bytes: Vec<u8>,
}

impl Default for Coder {
    fn default() -> Self {
        Self { low: 0, range: u32::MAX, bytes: Vec::new() }
    }
}

impl Coder {
    fn encode(&mut self, chance: u16, answer: bool) {
        let yes = (self.range >> 16) * u32::from(chance);
        if answer {
            self.range = yes;
        } else {
            self.low += u64::from(yes);
            self.range -= yes;
        }
        while self.range < 1 << 24 {
            self.range <<= 8;
            self.shift();
        }
    }

    /// Moves the top byte out, and adds a carry to those before it.
    fn shift(&mut self) {
        if self.low >> 32 != 0 {
            for byte in self.bytes.iter_mut().rev() {
                *byte = byte.wrapping_add(1);
                if *byte != 0 {
                    break;
                }
            }
        }
        self.bytes.push((self.low >> 24) as u8);
        self.low = (self.low & 0xff_ffff) << 8;
    }

    fn finish(mut self) -> Vec<u8> {
        for _ in 0..4 {
            self.shift();
        }
        // The badge reads zeros after the end.
        while self.bytes.last() == Some(&0) {
            self.bytes.pop();
        }
        self.bytes
    }
}
