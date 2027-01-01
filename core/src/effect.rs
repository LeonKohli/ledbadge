//! Scenes that a formula cannot draw, because they need memory between frames or
//! many steps for each pixel. Each needs a function in one of the modules and a line in
//! `EFFECTS`.
//!
//! Each module is one `Overlay`, so what it shares with another one must be inlined or
//! lie in the RAM.

mod fields;
mod letters;
mod shapes;
mod simulations;

use crate::canvas::{Canvas, HEIGHT, Levels, WIDTH, level_of};
use crate::math::{HALF, ONE, TAU, mul};
use crate::platform::{Overlay, Platform};

const PIXELS: usize = WIDTH * HEIGHT;
const MIDDLE_X: i32 = WIDTH as i32 * HALF;
const MIDDLE_Y: i32 = HEIGHT as i32 * HALF;

pub struct Effect {
    /// For the display and the web app.
    pub title: &'static str,
    /// Whether the effect is made of the name, rather than a picture that can run behind it.
    pub(crate) uses_name: bool,
    /// The one of the module that `draw` comes from.
    overlay: Overlay,
    /// Gets the milliseconds since the beginning, and the name in both `Canvas::name` and
    /// `Canvas::columns`.
    draw: fn(&mut Canvas, u32),
}

impl Effect {
    const fn of_name(title: &'static str, overlay: Overlay, draw: fn(&mut Canvas, u32)) -> Self {
        Self { title, uses_name: true, overlay, draw }
    }

    const fn picture(title: &'static str, overlay: Overlay, draw: fn(&mut Canvas, u32)) -> Self {
        Self { title, uses_name: false, overlay, draw }
    }
}

/// Everything that the badge and the web app know about the effects. Append only: `scene.rs`
/// derives the number of a scene from its position.
pub static EFFECTS: [Effect; 13] = [
    Effect::of_name("Ink", Overlay::Letters, letters::ink),
    Effect::of_name("Spin", Overlay::Letters, letters::spin),
    Effect::of_name("Swarm", Overlay::Letters, letters::swarm),
    Effect::of_name("Sand", Overlay::Simulations, simulations::sand),
    Effect::of_name("Water", Overlay::Simulations, simulations::water),
    Effect::of_name("Coral", Overlay::Simulations, simulations::coral),
    Effect::of_name("Flag", Overlay::Letters, letters::flag),
    Effect::picture("Donut", Overlay::Shapes, shapes::donut),
    Effect::picture("4D", Overlay::Shapes, shapes::tesseract),
    Effect::picture("Lava", Overlay::Fields, fields::lava),
    Effect::picture("Julia", Overlay::Fields, fields::julia),
    Effect::picture("Tunnel", Overlay::Fields, fields::tunnel),
    Effect::picture("Chaos", Overlay::Fields, fields::chaos),
];

/// An effect on the display.
pub struct RunningEffect {
    effect: &'static Effect,
    began_at: Option<u32>,
}

impl RunningEffect {
    pub fn new(number: u8) -> Self {
        Self { effect: &EFFECTS[usize::from(number) % EFFECTS.len()], began_at: None }
    }

    pub fn uses_name(&self) -> bool {
        self.effect.uses_name
    }

    #[inline(never)]
    pub fn draw(&mut self, platform: &mut dyn Platform, canvas: &mut Canvas, now: u32) {
        let began_at = *self.began_at.get_or_insert_with(|| {
            canvas.effect_memory.as_flattened_mut().fill(0);
            canvas.effect_steps = 0;
            now
        });
        platform.load(self.effect.overlay);
        (self.effect.draw)(canvas, now.wrapping_sub(began_at));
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
