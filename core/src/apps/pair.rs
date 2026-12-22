use super::{App, Context, Press, Screen, Text};
use crate::canvas::{FULL, HEIGHT, WIDTH};

/// Lets a new phone pair while this screen is open, and switches Bluetooth on and
/// off with the side button.
pub struct Pair;

impl App for Pair {
    fn draw(&mut self, context: &mut Context) {
        let code = context.platform.pairing_code();
        let text = match code {
            // The side button means yes.
            Some(_) if context.now % 4000 >= 3000 => Text::new(format_args!("Same?")),
            Some(code) => Text::new(format_args!("{code:06}")),
            None if context.settings.is_bluetooth_off => Text::new(format_args!("Off")),
            None if context.is_phone_connected => Text::new(format_args!("In use")),
            None => Text::new(format_args!("Pair")),
        };
        context.canvas.text_centered(text.as_str(), 2, FULL);
        if code.is_some() || context.settings.is_bluetooth_off || context.is_phone_connected {
            return;
        }
        let phase = (context.now / 120) as i32;
        for x in [0, WIDTH as i32 - 1] {
            for y in (0..HEIGHT as i32).filter(|y| (y + phase) % 4 == 0) {
                context.canvas.set(x, y, 185);
            }
        }
    }

    fn press(&mut self, context: &mut Context, press: Press) -> Option<Screen> {
        if context.platform.pairing_code().is_some() {
            context.platform.confirm_pairing(press == Press::Side);
        } else if press == Press::Side {
            context.settings.is_bluetooth_off = !context.settings.is_bluetooth_off;
        }
        None
    }
}
