//! Scenes are everything that moves, on the whole panel or with the name.
//!
//! Their numbers are stored in the settings and part of the protocol: 0 is
//! nothing, 1 to 99 are the patterns, 100 is all scenes in turn, 200 onwards the
//! effects in the order of `EFFECTS`, 254 is Bad Apple and 255 the stored film.

use crate::apps::Context;
use crate::canvas::FULL;
use crate::effect::{EFFECTS, RunningEffect};
use crate::film::{self, Film, Source};
use crate::pattern::Pattern;
use crate::platform::{Overlay, Platform};
use crate::stored_patterns;

pub const NOTHING: u8 = 0;
pub const FIRST_PATTERN: u8 = 1;
/// Only behind the name, see `NameTag`.
pub const ALL_IN_TURN: u8 = 100;
pub const FIRST_EFFECT: u8 = 200;
pub const BAD_APPLE: u8 = 254;
pub const FILM: u8 = 255;

/// How long each scene is shown when they take turns.
pub const TURN_MILLIS: u32 = 15_000;

/// How long a scene takes to appear, and to go dark before the next one.
const FADE_MILLIS: u32 = 400;

/// How long the title of a scene is shown before it.
pub const TITLE_MILLIS: u32 = 700;

const LAST_EFFECT: u8 = FIRST_EFFECT + EFFECTS.len() as u8 - 1;

#[expect(clippy::large_enum_variant, reason = "there is no heap, and only one scene at a time")]
pub enum Scene {
    Nothing,
    Pattern(Pattern),
    Effect(RunningEffect),
    Film(Film),
}

impl Scene {
    pub fn load(platform: &dyn Platform, number: u8) -> Self {
        match number {
            NOTHING => Self::Nothing,
            FIRST_EFFECT..=LAST_EFFECT => Self::Effect(RunningEffect::new(number - FIRST_EFFECT)),
            FILM if film::exists(platform) => Self::Film(Film::new(Source::Stored)),
            BAD_APPLE => Self::Film(Film::new(Source::BadApple)),
            _ => {
                let mut pattern = Pattern::new();
                let loaded = stored_patterns::load(platform, number - FIRST_PATTERN, &mut pattern);
                if loaded.is_ok() { Self::Pattern(pattern) } else { Self::Nothing }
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
    /// of a scene that does not use it. Such a scene is dimmed to `share`.
    pub fn draw(&mut self, context: &mut Context, keeps_name: bool, share: u8) {
        let clock = context.platform.clock();
        let canvas = &mut *context.canvas;
        canvas.name = canvas.columns;
        match self {
            Self::Nothing => return,
            Self::Pattern(pattern) => {
                context.platform.load(Overlay::Pattern);
                pattern.draw(canvas, context.now, clock, context.inputs);
            }
            Self::Effect(effect) => effect.draw(context.platform, canvas, context.now),
            Self::Film(film) => {
                context.platform.load(Overlay::Film);
                film.draw(context.platform, canvas, context.now);
            }
        }
        if self.uses_name() {
            return;
        }
        if share < FULL {
            context.canvas.dim(share);
        }
        if keeps_name {
            context.canvas.draw_name_in_front();
        }
    }
}

/// The share for `Scene::draw` while scenes take turns, so that one fades into the next.
pub fn fade(elapsed: u32) -> u8 {
    let to_edge = elapsed.min(TURN_MILLIS.saturating_sub(elapsed)).min(FADE_MILLIS);
    (to_edge * u32::from(FULL) / FADE_MILLIS) as u8
}

/// `Scene::uses_name` of a scene that is not loaded.
pub fn uses_name(platform: &dyn Platform, number: u8) -> bool {
    match number {
        FIRST_PATTERN..ALL_IN_TURN => stored_patterns::uses_name(platform, number - FIRST_PATTERN),
        FIRST_EFFECT..=LAST_EFFECT => EFFECTS[usize::from(number - FIRST_EFFECT)].uses_name,
        _ => false,
    }
}

/// Whether there is something to show.
// Not inlined: a scene would take up stack in its caller.
#[inline(never)]
pub fn exists(platform: &dyn Platform, number: u8) -> bool {
    !matches!(Scene::load(platform, number), Scene::Nothing)
}

/// Also makes the title the last picture, from which a pattern continues.
pub fn draw_title(context: &mut Context, number: u8) {
    let canvas = &mut *context.canvas;
    let mut show = |title: &str| canvas.text_centered(title, 2, FULL);
    match number {
        NOTHING => show("Plain"),
        ALL_IN_TURN => show("All"),
        FILM => show("Film"),
        BAD_APPLE => show("Apple"),
        FIRST_EFFECT..=LAST_EFFECT => show(EFFECTS[usize::from(number - FIRST_EFFECT)].title),
        _ => stored_patterns::with_title(context.platform, number - FIRST_PATTERN, show),
    }
    context.canvas.last = context.canvas.columns;
}

/// The number of the next scene: first the effects, then the film, the patterns
/// that are no apps, nothing, and all in turn.
pub fn after(platform: &dyn Platform, number: u8) -> u8 {
    match number {
        NOTHING => ALL_IN_TURN,
        ALL_IN_TURN => FIRST_EFFECT,
        LAST_EFFECT => BAD_APPLE,
        BAD_APPLE if film::exists(platform) => FILM,
        FIRST_EFFECT..LAST_EFFECT => number + 1,
        _ => {
            let pattern = if number < FIRST_EFFECT { number } else { NOTHING };
            stored_patterns::next(platform, pattern, false).unwrap_or(NOTHING)
        }
    }
}

/// The number of the scene whose turn is after `number`.
pub fn next_turn(platform: &dyn Platform, number: u8) -> u8 {
    match after(platform, number) {
        NOTHING | ALL_IN_TURN => FIRST_EFFECT,
        next => next,
    }
}
