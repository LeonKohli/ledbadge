use super::{App, Context, Press, Screen, Text};
use crate::canvas::{FULL, HEIGHT, WIDTH};

const CELLS: usize = WIDTH * HEIGHT;
const MAX_LEN: usize = 128;
const START_LEN: usize = 3;
/// Presses that were still meant to steer do not start the next game.
const OVER_MILLIS: u32 = 1000;

/// The snake turns left with the top button and right with the side button.
pub struct Snake {
    /// A ring buffer of cells. The head is at index `head`, and the tail lies
    /// before it.
    body: [u16; MAX_LEN],
    head: usize,
    len: usize,
    /// An index into `DIRECTIONS`.
    direction: usize,
    /// Quarter turns to the right before the next step.
    turn: usize,
    food: u16,
    moved_at: u32,
    over_at: Option<u32>,
}

const DIRECTIONS: [(i32, i32); 4] = [(1, 0), (0, 1), (-1, 0), (0, -1)];

fn cell(x: i32, y: i32) -> u16 {
    (x.rem_euclid(WIDTH as i32) * HEIGHT as i32 + y.rem_euclid(HEIGHT as i32)) as u16
}

fn position(cell: u16) -> (i32, i32) {
    (i32::from(cell) / HEIGHT as i32, i32::from(cell) % HEIGHT as i32)
}

impl Snake {
    pub fn new(context: &mut Context) -> Self {
        let mut body = [0; MAX_LEN];
        for (i, part) in body.iter_mut().take(START_LEN).enumerate() {
            *part = cell(10 + i as i32, 5);
        }
        let mut snake = Self {
            body,
            head: START_LEN - 1,
            len: START_LEN,
            direction: 0,
            turn: 0,
            food: 0,
            moved_at: context.now,
            over_at: None,
        };
        snake.place_food(context);
        snake
    }

    fn score(&self) -> u16 {
        (self.len - START_LEN) as u16
    }

    fn parts(&self) -> impl Iterator<Item = u16> {
        (0..self.len).map(|i| self.body[(self.head + MAX_LEN - i) % MAX_LEN])
    }

    fn place_food(&mut self, context: &mut Context) {
        let start = context.platform.random() as usize;
        let free = (0..CELLS).map(|i| ((start + i) % CELLS) as u16);
        self.food = free.into_iter().find(|&c| self.parts().all(|part| part != c)).unwrap_or(0);
    }

    fn step(&mut self, context: &mut Context) {
        self.direction = (self.direction + self.turn) % 4;
        self.turn = 0;
        let (x, y) = position(self.body[self.head]);
        let (dx, dy) = DIRECTIONS[self.direction];
        let next = cell(x + dx, y + dy);
        if self.parts().take(self.len - 1).any(|part| part == next) {
            self.over_at = Some(context.now);
            context.settings.snake_record = context.settings.snake_record.max(self.score());
            return;
        }
        self.head = (self.head + 1) % MAX_LEN;
        self.body[self.head] = next;
        if next == self.food {
            self.len = (self.len + 1).min(MAX_LEN);
            self.place_food(context);
        }
    }
}

impl App for Snake {
    fn draw(&mut self, context: &mut Context) {
        let pace = 220u32.saturating_sub(self.len as u32 * 3).max(90);
        if self.over_at.is_none() && context.now.wrapping_sub(self.moved_at) >= pace {
            self.moved_at = context.now;
            self.step(context);
        }
        if self.over_at.is_some() {
            let text = Text::new(format_args!("{}/{}", self.score(), context.settings.snake_record));
            context.canvas.text_centered(text.as_str(), 2, FULL);
            return;
        }
        for (i, part) in self.parts().enumerate() {
            let (x, y) = position(part);
            context.canvas.set(x, y, if i == 0 { FULL } else { 175 });
        }
        let (x, y) = position(self.food);
        context.canvas.set(x, y, if (context.now / 200).is_multiple_of(2) { FULL } else { 130 });
    }

    fn press(&mut self, context: &mut Context, press: Press) -> Option<Screen> {
        if let Some(at) = self.over_at {
            let is_seen = context.now.wrapping_sub(at) > OVER_MILLIS;
            return is_seen.then(|| Screen::Snake(Self::new(context)));
        }
        // The second of two quick turns would replace the first one.
        if self.turn != 0 {
            self.moved_at = context.now;
            self.step(context);
        }
        self.turn = if press == Press::Side { 1 } else { 3 };
        None
    }
}
