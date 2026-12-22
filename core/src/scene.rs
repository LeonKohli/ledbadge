//! Scenes are everything that moves, on the whole panel or with the name.
//!
//! Their numbers are stored in the settings and part of the protocol: 0 is
//! nothing, 1 to 99 are the patterns, 200 onwards the effects in the order of
//! `EFFECTS`, and 255 is the film.

use crate::apps::Context;
use crate::effect::{EFFECTS, Effect};
use crate::film::{self, Film};
use crate::pattern::Pattern;
use crate::platform::Platform;
use crate::stored_patterns;

pub const NOTHING: u8 = 0;
pub const FIRST_PATTERN: u8 = 1;
pub const FIRST_EFFECT: u8 = 200;
pub const FILM: u8 = 255;

const LAST_EFFECT: u8 = FIRST_EFFECT + EFFECTS.len() as u8 - 1;

#[expect(clippy::large_enum_variant, reason = "there is no heap, and only one scene at a time")]
pub enum Scene {
    Nothing,
    Pattern(Pattern),
    Effect(Effect),
    Film(Film),
}

impl Scene {
    pub fn load(platform: &dyn Platform, number: u8) -> Self {
        match number {
            NOTHING => Self::Nothing,
            FIRST_EFFECT..=LAST_EFFECT => Self::Effect(Effect::new(number - FIRST_EFFECT)),
            FILM if film::exists(platform) => Self::Film(Film::default()),
            _ => {
                let mut pattern = Pattern::new();
                stored_patterns::load(platform, number - FIRST_PATTERN, &mut pattern);
                if pattern.is_empty() { Self::Nothing } else { Self::Pattern(pattern) }
            }
        }
    }

    /// Whether the scene is made of the name, rather than something that can run
    /// behind it.
    pub fn uses_name(&self) -> bool {
        match self {
            Self::Pattern(pattern) => pattern.uses_name(),
            Self::Effect(effect) => effect.uses_name(),
            Self::Nothing | Self::Film(_) => false,
        }
    }

    /// Replaces the picture on the canvas, which is the name if the scene uses it
    /// or if `keeps_name` is set. In that case the name stays readable in front
    /// of a scene that does not use it.
    pub fn draw(&mut self, context: &mut Context, keeps_name: bool) {
        let clock = context.seconds_of_day();
        let canvas = &mut *context.canvas;
        canvas.name = canvas.columns;
        match self {
            Self::Nothing => return,
            Self::Pattern(pattern) => pattern.draw(canvas, context.now, clock),
            Self::Effect(effect) => effect.draw(canvas, context.now),
            Self::Film(film) => film.draw(context.platform, canvas, context.now),
        }
        if keeps_name && !self.uses_name() {
            context.canvas.draw_name_in_front();
        }
    }
}

/// The number of the next scene: first the effects, then the film, the patterns
/// and nothing.
pub fn after(platform: &dyn Platform, number: u8) -> u8 {
    match number {
        NOTHING => FIRST_EFFECT,
        LAST_EFFECT if film::exists(platform) => FILM,
        LAST_EFFECT | FILM => FIRST_PATTERN,
        FIRST_EFFECT..LAST_EFFECT => number + 1,
        _ if number < stored_patterns::count(platform) => number + 1,
        _ => NOTHING,
    }
}
