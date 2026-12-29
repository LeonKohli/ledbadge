use super::{App, Context, Press, Screen};
use crate::canvas::{Canvas, FULL, WIDTH};
use crate::settings::BRIGHTNESS_STEPS;

/// The top button changes the brightness, and the side button leaves.
pub struct Light;

impl App for Light {
    fn draw(&mut self, context: &mut Context) {
        draw_steps(context.canvas, context.settings.brightness_step);
    }

    fn press(&mut self, context: &mut Context, press: Press) -> Option<Screen> {
        if press == Press::Side {
            return Some(Screen::start(context.settings.start_scene));
        }
        context.settings.next_brightness();
        None
    }
}

/// A row of bars that get taller. Those up to `step` are lit, the others are only a line.
pub fn draw_steps(canvas: &mut Canvas, step: u8) {
    const BAR: i32 = 5;
    let left = (WIDTH as i32 - (i32::from(BRIGHTNESS_STEPS) * (BAR + 2) - 2)) / 2;
    for i in 0..BRIGHTNESS_STEPS {
        let height = if i <= step { 3 + 2 * i32::from(i) } else { 1 };
        canvas.fill(left + i32::from(i) * (BAR + 2), 10 - height, BAR, height, FULL);
    }
}
