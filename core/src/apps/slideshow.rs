use super::name_tag::NamePages;
use super::{App, Context, Press, Screen};
use crate::canvas::FULL;
use crate::pattern::Pattern;
use crate::platform::Platform;
use crate::scene::{self, FIRST_EFFECT, NOTHING, Scene, TITLE_MILLIS, TURN_MILLIS};
use crate::stored_patterns;

#[derive(Clone, Copy, PartialEq)]
enum Stay {
    /// Go on to the next scene after a while.
    No,
    /// Stay on this scene, but only to look at it.
    Visit,
    /// Stay on this scene, and start with it.
    Kept,
}

/// Shows one scene after the other on the whole panel and without the name, or lets
/// the user choose one of the patterns that are apps.
pub struct Slideshow {
    number: u8,
    /// When the scene began, or `None` if it is not loaded yet.
    since: Option<u32>,
    stay: Stay,
    is_for_apps: bool,
    /// Show the title before the scene.
    has_title: bool,
    scene: Scene,
    name: NamePages,
}

impl Slideshow {
    pub fn new(platform: &dyn Platform) -> Self {
        let first = without_name(platform, FIRST_EFFECT);
        Self { has_title: true, stay: Stay::No, ..Self::visiting(first) }
    }

    pub fn of_apps(platform: &dyn Platform) -> Self {
        let first = stored_patterns::next(platform, NOTHING, true).unwrap_or(NOTHING);
        Self { number: first, is_for_apps: true, ..Self::new(platform) }
    }

    /// Shows one scene, which is not `kept_scene` until the side button was pressed.
    pub fn visiting(number: u8) -> Self {
        Self {
            number,
            since: None,
            stay: Stay::Visit,
            is_for_apps: false,
            has_title: false,
            scene: Scene::Nothing,
            name: NamePages::default(),
        }
    }

    pub fn kept(number: u8) -> Self {
        Self { stay: Stay::Kept, ..Self::visiting(number) }
    }

    /// Stays on a formula that is not stored.
    pub fn trying(pattern: Pattern, now: u32) -> Self {
        Self { since: Some(now), scene: Scene::Pattern(pattern), ..Self::visiting(NOTHING) }
    }

    /// The scene that the user keeps, if it is stored.
    pub fn kept_scene(&self) -> Option<u8> {
        (self.stay == Stay::Kept && self.number != NOTHING).then_some(self.number)
    }

    fn next(&mut self, context: &Context, has_title: bool) {
        self.number = if self.is_for_apps {
            let next = |after| stored_patterns::next(context.platform, after, true);
            next(self.number).or_else(|| next(NOTHING)).unwrap_or(NOTHING)
        } else {
            without_name(context.platform, scene::next_turn(context.platform, self.number))
        };
        self.since = None;
        self.has_title = has_title;
    }
}

/// Skips the scenes made of the name. They have their place on the screen with the name.
fn without_name(platform: &dyn Platform, mut number: u8) -> u8 {
    while scene::uses_name(platform, number) {
        number = scene::next_turn(platform, number);
    }
    number
}

impl App for Slideshow {
    fn draw(&mut self, context: &mut Context) {
        let since = *self.since.get_or_insert_with(|| {
            self.scene = Scene::load(context.platform, self.number);
            context.now
        });
        let elapsed = context.now.wrapping_sub(since);
        let takes_turns = self.stay == Stay::No && !self.is_for_apps;
        if self.has_title && elapsed < TITLE_MILLIS {
            scene::draw_title(context, self.number);
        } else if matches!(self.scene, Scene::Nothing) {
            context.canvas.text_centered("?", 2, FULL);
        } else {
            if self.scene.uses_name() {
                self.name.draw(context);
            }
            let share = if takes_turns { scene::fade(elapsed) } else { FULL };
            self.scene.draw(context, false, share);
        }
        if takes_turns && elapsed > TURN_MILLIS {
            self.next(context, false);
        }
    }

    /// Top: next scene. Side: keep this scene, or go on. An app gets both buttons
    /// once it was chosen.
    fn press(&mut self, context: &mut Context, press: Press) -> Option<Screen> {
        if self.stay != Stay::No
            && let Scene::Pattern(pattern) = &mut self.scene
            && pattern.is_app()
        {
            pattern.press(press, context.now);
        } else if press == Press::Side && self.is_for_apps {
            // The title shows that it was chosen, and the app starts afresh.
            (self.stay, self.has_title, self.since) = (Stay::Visit, true, None);
        } else if press == Press::Side && self.stay == Stay::Kept {
            self.stay = Stay::No;
            context.settings.start_scene = NOTHING;
        } else if press == Press::Side {
            self.stay = Stay::Kept;
        } else {
            self.next(context, true);
        }
        None
    }
}
