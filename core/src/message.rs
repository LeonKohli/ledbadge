use crate::canvas::{Canvas, FULL, WIDTH};
use crate::font;
use crate::protocol::PACKET;

const SCROLL_MILLIS: u32 = 30;
/// How long a message stays that needs no scrolling.
const REST_MILLIS: u32 = 3000;

/// A text that covers the screen once. What was there goes on behind it.
pub struct Message {
    text: [u8; PACKET],
    len: usize,
    since: Option<u32>,
}

impl Message {
    pub const fn new() -> Self {
        Self { text: [0; PACKET], len: 0, since: None }
    }

    pub fn show(&mut self, text: &str, now: u32) -> Option<()> {
        self.text.get_mut(..text.len())?.copy_from_slice(text.as_bytes());
        self.len = text.len();
        self.since = (!text.is_empty()).then_some(now);
        Some(())
    }

    /// Returns whether there was one.
    pub fn end(&mut self) -> bool {
        self.since.take().is_some()
    }

    /// Returns false if there is no message, or if it is over.
    pub fn draw(&mut self, canvas: &mut Canvas, now: u32) -> bool {
        let Some(since) = self.since else { return false };
        let elapsed = now.wrapping_sub(since);
        let text = core::str::from_utf8(&self.text[..self.len]).unwrap_or("");
        let width = font::width(text);
        let columns = WIDTH as i32;
        if width <= columns && elapsed < REST_MILLIS {
            canvas.text_centered(text, 2, FULL);
            return true;
        }
        let moved = (elapsed / SCROLL_MILLIS) as i32;
        if width > columns && moved < columns + width {
            canvas.text(text, columns - moved, 2, FULL);
            return true;
        }
        self.end();
        false
    }
}
