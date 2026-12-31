use super::{App, Context, Press, Screen, Text};
use crate::canvas::{FULL, WIDTH};

pub struct Info {
    page: u8,
}

impl Info {
    pub fn new() -> Self {
        Self { page: 0 }
    }
}

impl App for Info {
    fn draw(&mut self, context: &mut Context) {
        let battery = context.battery;
        let text = match self.page {
            0 => Text::new(format_args!("{}%", battery.percent())),
            1 => Text::new(format_args!(
                "{}.{:02}V",
                battery.millivolts / 1000,
                battery.millivolts % 1000 / 10
            )),
            _ => Text::new(format_args!("v{}", context.platform.version())),
        };
        context.canvas.text_centered(text.as_str(), 1, FULL);
        if self.page == 0 {
            let filled = i32::from(battery.percent()) * WIDTH as i32 / 100;
            context.canvas.fill(0, 10, filled, 1, 160);
            if battery.charging {
                context.canvas.set((context.now / 40) as i32 % WIDTH as i32, 10, FULL);
            }
        }
    }

    fn press(&mut self, _context: &mut Context, _press: Press) -> Option<Screen> {
        self.page = (self.page + 1) % 3;
        None
    }
}
