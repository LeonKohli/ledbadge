use super::{App, Context, Press, Screen, Text};
use crate::canvas::{FULL, HEIGHT, WIDTH};
use crate::math;

const DEVICES: usize = 100;
const FORGET_SECONDS: u8 = 30;
const FADE_MILLIS: u32 = 1500;

/// Times are kept short to save memory. They wrap around, so the frames have to drop
/// the entries that are too old. While a message covers the screen, there are none.
fn seconds(millis: u32) -> u8 {
    (millis / 1000) as u8
}

fn hundredths(millis: u32) -> u16 {
    (millis / 10) as u16
}

/// Shows the Bluetooth devices nearby. When a device sends something, its column
/// lights up to the height of its signal strength. The side button shows how
/// many devices there are.
pub struct Scanner {
    /// A hash of each device's address, or 0 for a free place.
    ids: [u16; DEVICES],
    heard_at: [u8; DEVICES],
    /// The bar in each column, or 0 for none.
    heights: [u8; WIDTH],
    lit_at: [u16; WIDTH],
    is_counting: bool,
}

impl Scanner {
    pub fn new() -> Self {
        Self {
            ids: [0; DEVICES],
            heard_at: [0; DEVICES],
            heights: [0; WIDTH],
            lit_at: [0; WIDTH],
            is_counting: false,
        }
    }

    fn draw_bars(&mut self, context: &mut Context) {
        let now = hundredths(context.now);
        for (x, (height, lit_at)) in self.heights.iter_mut().zip(self.lit_at).enumerate() {
            let age = u32::from(now.wrapping_sub(lit_at)) * 10;
            if age >= FADE_MILLIS {
                *height = 0;
            }
            if *height > 0 {
                let level = FULL - (age * 230 / FADE_MILLIS) as u8;
                let (x, top) = (x as i32, HEIGHT as i32 - i32::from(*height));
                context.canvas.fill(x, top, 1, i32::from(*height), level / 2);
                context.canvas.set(x, top, level);
            }
        }
    }
}

impl App for Scanner {
    fn draw(&mut self, context: &mut Context) {
        let now = seconds(context.now);
        for (id, heard_at) in self.ids.iter_mut().zip(self.heard_at) {
            if now.wrapping_sub(heard_at) >= FORGET_SECONDS {
                *id = 0;
            }
        }
        self.draw_bars(context);
        if context.is_phone_connected {
            // The radio cannot scan during a connection.
            context.canvas.clear();
            context.canvas.text_centered("in use", 2, FULL);
        } else if self.is_counting {
            let count = self.ids.iter().filter(|&&id| id != 0).count();
            let more = if count == DEVICES { "+" } else { "" };
            context.canvas.clear();
            context.canvas.text_centered(Text::new(format_args!("{count}{more}")).as_str(), 2, FULL);
        }
    }

    fn press(&mut self, _context: &mut Context, press: Press) -> Option<Screen> {
        if press == Press::Side {
            self.is_counting = !self.is_counting;
        }
        None
    }

    fn heard(&mut self, now: u32, address: [u8; 6], rssi: i8) {
        let [a, b, c, d, e, f] = address;
        let hash =
            math::hash(u32::from_le_bytes([a, b, c, d]) ^ math::hash(u32::from_le_bytes([e, f, 0, 0])));
        let id = (hash as u16).max(1);
        let column = usize::from(id) % WIDTH;
        self.heights[column] = ((i32::from(rssi) + 100) / 6).clamp(1, HEIGHT as i32) as u8;
        self.lit_at[column] = hundredths(now);

        let place = |wanted: u16| self.ids.iter().position(|&id| id == wanted);
        if let Some(place) = place(id).or_else(|| place(0)) {
            self.ids[place] = id;
            self.heard_at[place] = seconds(now);
        }
    }
}
