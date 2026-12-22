use super::{App, Context, Press, Screen, Text};
use crate::canvas::{FULL, WIDTH};
use crate::font;
use crate::time::Time;

enum View {
    Time,
    Date,
    Stopwatch,
}

pub struct Clock {
    view: View,
    /// When the stopwatch was started, if it is running.
    started_at: Option<u32>,
    /// What a stopped stopwatch shows.
    stopped_millis: u32,
}

impl Clock {
    pub fn new() -> Self {
        Self { view: View::Time, started_at: None, stopped_millis: 0 }
    }
}

impl App for Clock {
    fn draw(&mut self, context: &mut Context) {
        if let View::Stopwatch = self.view {
            let millis = self.started_at.map_or(self.stopped_millis, |at| context.now.wrapping_sub(at));
            let (minutes, seconds) = (millis / 60_000 % 100, millis / 1000 % 60);
            let text = Text::new(format_args!("{minutes:02}:{seconds:02}"));
            context.canvas.text(text.as_str(), 2, 2, FULL);
            let tenths = Text::new(format_args!("{}", millis / 100 % 10));
            context.canvas.text(tenths.as_str(), 36, 2, 160);
            return;
        }
        let Some(time) = context.platform.clock().map(Time) else {
            context.canvas.text_centered("--:--", 2, FULL);
            return;
        };
        if let View::Date = self.view {
            const MONTHS: [&str; 12] =
                ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
            let (day, month) = time.date();
            let month = MONTHS[month as usize - 1];
            let text = Text::new(format_args!("{day} {month}"));
            context.canvas.text_centered(text.as_str(), 2, FULL);
            return;
        }
        let seconds = time.seconds_of_day();
        let (hour, minute) = (seconds / 3600, seconds / 60 % 60);
        let canvas = &mut *context.canvas;
        let hour = Text::new(format_args!("{hour:02}"));
        canvas.text(hour.as_str(), 20 - font::width(hour.as_str()), 1, FULL);
        canvas.text(":", 21, 1, if seconds % 2 == 0 { FULL } else { 130 });
        canvas.text(Text::new(format_args!("{minute:02}")).as_str(), 25, 1, FULL);
        let position = (time.0 % 60_000) as i32 * WIDTH as i32 / 60_000;
        canvas.fill(0, 10, position, 1, 95);
        canvas.set(position, 10, 210);
    }

    /// Top: time, date, stopwatch. Side: start, stop and reset the stopwatch.
    fn press(&mut self, context: &mut Context, press: Press) -> Option<Screen> {
        if press == Press::Top {
            self.view = match self.view {
                View::Time => View::Date,
                View::Date => View::Stopwatch,
                View::Stopwatch => View::Time,
            };
        } else if let View::Stopwatch = self.view {
            match self.started_at.take() {
                Some(at) => self.stopped_millis = context.now.wrapping_sub(at),
                None if self.stopped_millis > 0 => self.stopped_millis = 0,
                None => self.started_at = Some(context.now),
            }
        }
        None
    }
}
