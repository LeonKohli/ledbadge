use super::{App, Context, Press, Screen, Text};
use crate::canvas::{FULL, HEIGHT, WIDTH};

/// Lets a new phone pair while this screen is open, and switches Bluetooth on and
/// off with the side button. It goes off only once the screen has said so, because
/// the same button opens the screen.
pub struct Pair {
    /// The digits, whether Bluetooth is off, whether a phone is connected, and
    /// since when. The texts take turns from there.
    state: Option<(State, u32)>,
}

type State = (Option<u32>, bool, bool);

/// A press this soon after the digits appear was not an answer to them.
const UNREAD_MILLIS: u32 = 1000;
/// When the screen says that the side button switches Bluetooth off.
const OFF_HINT_MILLIS: u32 = 5000;

impl Pair {
    pub fn new() -> Self {
        Self { state: None }
    }
}

impl App for Pair {
    fn draw(&mut self, context: &mut Context) {
        let code = context.platform.pairing_code();
        let state = (code, context.settings.is_bluetooth_off, context.is_phone_connected);
        self.state.take_if(|(shown, _)| *shown != state);
        let (_, since) = *self.state.get_or_insert((state, context.now));
        let elapsed = context.now.wrapping_sub(since);
        let turn = elapsed % 6000;
        let text = match code {
            Some(code) => match elapsed % 8600 {
                0..4000 => Text::new(format_args!("{code:06}")),
                4000..5000 => Text::new(format_args!("Same on")),
                5000..6000 => Text::new(format_args!("phone?")),
                6000..7300 => Text::new(format_args!("Side yes")),
                _ => Text::new(format_args!("Top no")),
            },
            None if context.settings.is_bluetooth_off => {
                Text::new(format_args!("{}", if turn >= 4000 { "Side=on" } else { "BT off" }))
            }
            None if turn >= OFF_HINT_MILLIS => Text::new(format_args!("Side=off")),
            None if turn >= 4000 => Text::new(format_args!("BT on")),
            None if context.is_phone_connected => Text::new(format_args!("In use")),
            None => match context.platform.pairing_number() {
                Some(number) => Text::new(format_args!("badge {number:02}")),
                None => Text::new(format_args!("Pair")),
            },
        };
        context.canvas.text_centered(text.as_str(), 2, FULL);
        if code.is_some() || context.settings.is_bluetooth_off || context.is_phone_connected {
            return;
        }
        let phase = (context.now / 120) as i32;
        for x in (0..WIDTH as i32).filter(|x| (x - phase) % 4 == 0) {
            context.canvas.set(x, HEIGHT as i32 - 1, 185);
        }
    }

    fn press(&mut self, context: &mut Context, press: Press) -> Option<Screen> {
        let ((code, is_off, _), since) = self.state?;
        let elapsed = context.now.wrapping_sub(since);
        if code.is_some() {
            if elapsed >= UNREAD_MILLIS {
                context.platform.confirm_pairing(press == Press::Side);
            }
        } else if press == Press::Side && (is_off || elapsed >= OFF_HINT_MILLIS) {
            context.settings.is_bluetooth_off = !is_off;
        }
        None
    }
}
