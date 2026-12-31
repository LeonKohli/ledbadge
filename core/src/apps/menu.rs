use super::{App, Context, Entry, Press, Screen};
use crate::canvas::{FULL, WIDTH};
use crate::font;

pub struct Menu {
    entries: &'static [Entry],
    /// Which of `Context::menu_places` belongs to this menu.
    level: usize,
}

impl Menu {
    /// The first entry must never be empty.
    pub fn new(entries: &'static [Entry], level: usize) -> Self {
        Self { entries, level }
    }
}

impl App for Menu {
    fn draw(&mut self, context: &mut Context) {
        const DOT_DISTANCE: i32 = 4;
        let selected = context.menu_places[self.level];
        let (title, _) = self.entries[selected].parts();
        // One that is too wide moves to its end and back, and rests at both.
        let hidden = (font::width(title) - WIDTH as i32).max(0);
        if hidden > 0 {
            let step = (context.now / 100) as i32 % 30;
            let moved = if step < 15 { step } else { 29 - step };
            context.canvas.text(title, -(moved - 5).clamp(0, hidden), 0, FULL);
        } else {
            context.canvas.text_centered(title, 0, FULL);
        }
        let shown = |entry: &Entry| !entry.is_empty(context.platform);
        let count = self.entries.iter().copied().filter(shown).count() as i32;
        let place = self.entries[..selected].iter().copied().filter(shown).count() as i32;
        let left = (WIDTH as i32 - (count * DOT_DISTANCE - 2)) / 2;
        for i in 0..count {
            let level = if i == place { FULL } else { 110 };
            context.canvas.fill(left + i * DOT_DISTANCE, 10, 2, 1, level);
        }
    }

    fn press(&mut self, context: &mut Context, press: Press) -> Option<Screen> {
        let mut selected = context.menu_places[self.level];
        if press == Press::Side {
            let (_, open) = self.entries[selected].parts();
            return Some(open(context));
        }
        loop {
            selected = (selected + 1) % self.entries.len();
            if !self.entries[selected].is_empty(context.platform) {
                break;
            }
        }
        context.menu_places[self.level] = selected;
        None
    }
}

/// Stays dark until `Badge::tick` has switched the badge off.
pub struct Off;

impl App for Off {
    fn draw(&mut self, _context: &mut Context) {}
}
