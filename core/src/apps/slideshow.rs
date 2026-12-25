use super::name_tag::NamePages;
use super::{App, Context, Press, Screen};
use crate::canvas::FULL;
use crate::effect::EFFECTS;
use crate::pattern::Pattern;
use crate::platform::Platform;
use crate::scene::{self, BAD_APPLE, FILM, FIRST_EFFECT, FIRST_PATTERN, NOTHING, Scene, TURN_MILLIS};
use crate::stored_patterns;

const TITLE_MILLIS: u32 = 700;

/// Shows one scene after the other on the whole panel, or lets the user choose one
/// of the patterns that are apps.
pub struct Slideshow {
    number: u8,
    /// When the scene began, or `None` if it is not loaded yet.
    since: Option<u32>,
    /// Stay on this scene.
    is_held: bool,
    is_for_apps: bool,
    /// Show the title before the scene.
    has_title: bool,
    scene: Scene,
    name: NamePages,
}

impl Slideshow {
    pub fn new() -> Self {
        Self { has_title: true, is_held: false, ..Self::only(FIRST_EFFECT) }
    }

    pub fn of_apps(platform: &dyn Platform) -> Self {
        let first = stored_patterns::next(platform, NOTHING, true).unwrap_or(NOTHING);
        Self { number: first, is_for_apps: true, ..Self::new() }
    }

    /// Stays on one scene.
    pub fn only(number: u8) -> Self {
        Self {
            number,
            since: None,
            is_held: true,
            is_for_apps: false,
            has_title: false,
            scene: Scene::Nothing,
            name: NamePages::default(),
        }
    }

    /// Stays on a formula that is not stored.
    pub fn trying(pattern: Pattern, now: u32) -> Self {
        Self { since: Some(now), scene: Scene::Pattern(pattern), ..Self::only(NOTHING) }
    }

    /// The scene that was chosen to stay, if it is stored.
    pub fn chosen(&self) -> Option<u8> {
        (self.is_held && self.number != NOTHING).then_some(self.number)
    }

    fn next(&mut self, context: &Context, has_title: bool) {
        self.number = if self.is_for_apps {
            let next = |after| stored_patterns::next(context.platform, after, true);
            next(self.number).or_else(|| next(NOTHING)).unwrap_or(NOTHING)
        } else {
            scene::next_turn(context.platform, self.number)
        };
        self.since = None;
        self.has_title = has_title;
    }

    /// Also makes the title the last picture, from which a pattern continues.
    fn draw_title(&self, context: &mut Context) {
        let canvas = &mut *context.canvas;
        let mut show = |title: &str| canvas.text_centered(title, 2, FULL);
        match self.number {
            NOTHING => {}
            FILM => show("Film"),
            BAD_APPLE => show("Bad Apple"),
            FIRST_EFFECT.. => show(EFFECTS[usize::from(self.number - FIRST_EFFECT)].1),
            _ => stored_patterns::with_title(context.platform, self.number - FIRST_PATTERN, show),
        }
        context.canvas.last = context.canvas.columns;
    }
}

impl App for Slideshow {
    fn draw(&mut self, context: &mut Context) {
        let since = *self.since.get_or_insert_with(|| {
            self.scene = Scene::load(context.platform, self.number);
            context.now
        });
        let elapsed = context.now.wrapping_sub(since);
        if self.has_title && elapsed < TITLE_MILLIS {
            self.draw_title(context);
        } else if matches!(self.scene, Scene::Nothing) {
            context.canvas.text_centered("?", 2, FULL);
        } else {
            if self.scene.uses_name() {
                self.name.draw(context);
            }
            self.scene.draw(context, false);
        }
        if !self.is_held && !self.is_for_apps && elapsed > TURN_MILLIS {
            self.next(context, false);
        }
    }

    /// Top: next scene. Side: stay on this scene, or go on. An app gets both buttons
    /// once it was chosen.
    fn press(&mut self, context: &mut Context, press: Press) -> Option<Screen> {
        if self.is_held
            && let Scene::Pattern(pattern) = &mut self.scene
            && pattern.is_app()
        {
            pattern.press(press, context.now);
        } else if press == Press::Side && self.is_for_apps {
            // The title shows that it was chosen, and the app starts afresh.
            (self.is_held, self.has_title, self.since) = (true, true, None);
        } else if press == Press::Side {
            self.is_held = !self.is_held;
        } else {
            self.next(context, true);
        }
        None
    }
}
