use super::{App, Context, MENU, Press, Screen};
use crate::canvas::{FULL, WIDTH};

pub struct Menu {
    selected: usize,
}

impl Menu {
    pub fn new() -> Self {
        Self { selected: 0 }
    }
}

impl App for Menu {
    fn draw(&mut self, context: &mut Context) {
        const DOT_DISTANCE: i32 = 4;
        context.canvas.text_centered(MENU[self.selected].title, 0, FULL);
        let left = (WIDTH as i32 - (MENU.len() as i32 * DOT_DISTANCE - 2)) / 2;
        for i in 0..MENU.len() {
            let level = if i == self.selected { FULL } else { 95 };
            context.canvas.fill(left + i as i32 * DOT_DISTANCE, 10, 2, 1, level);
        }
    }

    fn press(&mut self, context: &mut Context, press: Press) -> Option<Screen> {
        if press == Press::Side {
            return Some((MENU[self.selected].open)(context));
        }
        self.selected = (self.selected + 1) % MENU.len();
        None
    }
}

/// Stays dark until `Badge::tick` has switched the badge off.
pub struct Off;

impl App for Off {
    fn draw(&mut self, _context: &mut Context) {}
}
