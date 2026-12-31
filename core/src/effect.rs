//! Scenes that a formula cannot draw, because they need memory between frames or
//! many steps for each pixel. The first seven change the name in the canvas, the
//! others draw a picture of their own.
//!
//! Each module is one `Overlay`, so what it shares with another one must be inlined or
//! lie in the RAM.

mod fields;
mod letters;
mod shapes;
mod simulations;

use crate::canvas::{Canvas, HEIGHT, Levels, WIDTH, level_of};
use crate::math::{ONE, TAU, mul};
use crate::platform::{Overlay, Platform};

const PIXELS: usize = WIDTH * HEIGHT;
const HALF: i32 = ONE / 2;
const MIDDLE_X: i32 = WIDTH as i32 * HALF;
const MIDDLE_Y: i32 = HEIGHT as i32 * HALF;

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Ink,
    Spin,
    Swarm,
    Sand,
    Water,
    Coral,
    Flag,
    Donut,
    Tesseract,
    Lava,
    Julia,
    Tunnel,
    Chaos,
}

/// Append only: `scene.rs` derives the number of a scene from its position.
pub static EFFECTS: [(Kind, &str); 13] = [
    (Kind::Ink, "Ink"),
    (Kind::Spin, "Spin"),
    (Kind::Swarm, "Swarm"),
    (Kind::Sand, "Sand"),
    (Kind::Water, "Water"),
    (Kind::Coral, "Coral"),
    (Kind::Flag, "Flag"),
    (Kind::Donut, "Donut"),
    (Kind::Tesseract, "4D"),
    (Kind::Lava, "Lava"),
    (Kind::Julia, "Julia"),
    (Kind::Tunnel, "Tunnel"),
    (Kind::Chaos, "Chaos"),
];

pub struct Effect {
    kind: Kind,
    began_at: Option<u32>,
    /// The number of steps since the beginning.
    steps: u32,
}

impl Effect {
    pub fn new(number: u8) -> Self {
        let (kind, _) = EFFECTS[usize::from(number) % EFFECTS.len()];
        Self { kind, began_at: None, steps: 0 }
    }

    /// Whether the effect is made of the name, rather than a picture that can run
    /// behind it.
    pub fn uses_name(&self) -> bool {
        matches!(
            self.kind,
            Kind::Ink | Kind::Spin | Kind::Swarm | Kind::Sand | Kind::Water | Kind::Coral | Kind::Flag
        )
    }

    /// Expects the name in both `Canvas::name` and `Canvas::columns`.
    #[inline(never)]
    pub fn draw(&mut self, platform: &mut dyn Platform, canvas: &mut Canvas, now: u32) {
        let now = now.wrapping_sub(*self.began_at.get_or_insert_with(|| {
            canvas.effect_memory.as_flattened_mut().fill(0);
            now
        }));
        platform.load(match self.kind {
            Kind::Ink | Kind::Spin | Kind::Swarm | Kind::Flag => Overlay::Letters,
            Kind::Sand | Kind::Water | Kind::Coral => Overlay::Simulations,
            Kind::Donut | Kind::Tesseract => Overlay::Shapes,
            Kind::Lava | Kind::Julia | Kind::Tunnel | Kind::Chaos => Overlay::Fields,
        });
        match self.kind {
            Kind::Ink => letters::ink(canvas, now),
            Kind::Spin => letters::spin(canvas, now),
            Kind::Swarm => letters::swarm(canvas, now),
            Kind::Sand => self.sand(canvas, now),
            Kind::Water => self.water(canvas, now),
            Kind::Coral => self.coral(canvas, now),
            Kind::Flag => letters::flag(canvas, now),
            Kind::Donut => shapes::donut(canvas, now),
            Kind::Tesseract => shapes::tesseract(canvas, now),
            Kind::Lava => fields::lava(canvas, now),
            Kind::Julia => fields::julia(canvas, now),
            Kind::Tunnel => fields::tunnel(canvas, now),
            Kind::Chaos => fields::chaos(canvas),
        }
    }

    /// How many steps of `millis` have to be calculated, at most 2 so that the
    /// effect does not catch up after a pause.
    fn steps_due(&mut self, now: u32, millis: u32) -> u32 {
        let steps = (now / millis).wrapping_sub(self.steps).min(2);
        self.steps = now / millis;
        steps
    }
}

#[inline(always)]
fn is_lit(name: &Levels, i: usize) -> bool {
    name.as_flattened()[i] > 100
}

/// Smooths a movement from 0 to 1 at both ends.
#[inline(always)]
fn ease(progress: i32) -> i32 {
    let x = progress.clamp(0, ONE);
    mul(mul(x, x), 3 * ONE - 2 * x)
}

/// An angle that goes around once in `period` milliseconds, at most 10 000.
pub fn cycle(now: u32, period: u32) -> i32 {
    ((now % period) * TAU as u32 / period) as i32
}

/// Sets every pixel to the light at its position.
#[inline(always)]
fn paint(columns: &mut Levels, light: impl Fn(i32, i32) -> u32) {
    for (x, column) in columns.iter_mut().enumerate() {
        for (y, level) in column.iter_mut().enumerate() {
            *level = level_of(light((x as i32) << 16, (y as i32) << 16));
        }
    }
}
