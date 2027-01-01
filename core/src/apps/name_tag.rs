use super::{App, Context, Press, Screen};
use crate::canvas::{FULL, Levels, WIDTH};
use crate::font;
use crate::math;
use crate::motion::{ENTER_MILLIS, Entrance, LEAVE_MILLIS, Phase};
use crate::name_pages::{self, Page, TextEffect};
use crate::platform::Overlay;
use crate::scene::{self, ALL_IN_TURN, NOTHING, Scene, TITLE_MILLIS, TURN_MILLIS};

const SCROLL_MILLIS: u32 = 40;
/// After this long without a press, the side button switches the scene off instead of
/// going to the next one, because the way through all scenes is long.
const BROWSE_MILLIS: u32 = 4000;
const WELCOME: &str = "Hello! Hold the top button for the menu - Set your name at ledbadge.vercel.app";

/// Shows the pages of the name one after the other.
#[derive(Default)]
pub struct NamePages {
    page: u8,
    since: Option<u32>,
}

impl NamePages {
    pub fn draw(&mut self, context: &mut Context) {
        let since = *self.since.get_or_insert(context.now);
        let elapsed = context.now.wrapping_sub(since);
        let Some(page) = name_pages::page(context.platform, self.page) else {
            let distance = font::width(WELCOME) + WIDTH as i32;
            let x = WIDTH as i32 - (elapsed / SCROLL_MILLIS) as i32 % distance;
            context.canvas.text(WELCOME, x, 2, FULL);
            return;
        };
        let left = left_edge(&page, elapsed);
        let picture = page.picture(context.platform, left);
        match phase(&page, elapsed) {
            Some(phase) => {
                context.platform.load(Overlay::Entrance);
                page.entrance.draw(&picture, phase, context.canvas);
            }
            None => context.canvas.columns = picture,
        }
        if matches!(page.effect, TextEffect::Shine | TextEffect::Breathe) {
            context.platform.load(Overlay::Entrance);
            shade_all(page.effect, &mut context.canvas.columns, elapsed);
        }
        if elapsed > duration(&page) {
            self.turn(context);
        }
    }

    fn turn(&mut self, context: &Context) {
        self.page = (self.page + 1) % name_pages::page_count(context.platform).max(1);
        self.since = None;
    }
}

/// The name, alone or with a scene.
pub struct NameTag {
    pages: NamePages,
    /// The setting for which the scene was loaded.
    backdrop: u8,
    number: u8,
    since: u32,
    /// When the side button was pressed last. The title of the scene is shown then.
    chosen_at: Option<u32>,
    /// The scene that the side button switched off. The next press goes on from there.
    left_at: u8,
    scene: Scene,
}

impl NameTag {
    pub fn new() -> Self {
        Self {
            pages: NamePages::default(),
            backdrop: NOTHING,
            number: NOTHING,
            since: 0,
            chosen_at: None,
            left_at: NOTHING,
            scene: Scene::Nothing,
        }
    }
}

impl App for NameTag {
    fn draw(&mut self, context: &mut Context) {
        let backdrop = context.settings.backdrop;
        let is_turn_over = backdrop == ALL_IN_TURN && context.now.wrapping_sub(self.since) > TURN_MILLIS;
        if self.backdrop != backdrop || is_turn_over {
            self.number = match backdrop {
                ALL_IN_TURN => scene::next_turn(context.platform, self.number),
                number => number,
            };
            (self.backdrop, self.since) = (backdrop, context.now);
            self.scene = Scene::load(context.platform, self.number);
        }
        self.chosen_at.take_if(|at| context.now.wrapping_sub(*at) > BROWSE_MILLIS);
        if self.chosen_at.is_some_and(|at| context.now.wrapping_sub(at) <= TITLE_MILLIS) {
            scene::draw_title(context, backdrop);
            return;
        }
        self.pages.draw(context);
        let share =
            if backdrop == ALL_IN_TURN { scene::fade(context.now.wrapping_sub(self.since)) } else { FULL };
        self.scene.draw(context, true, share);
    }

    fn press(&mut self, context: &mut Context, press: Press) -> Option<Screen> {
        if press == Press::Side {
            let backdrop = &mut context.settings.backdrop;
            if *backdrop == NOTHING {
                *backdrop = scene::after(context.platform, core::mem::take(&mut self.left_at));
            } else if self.chosen_at.is_some() {
                *backdrop = scene::after(context.platform, *backdrop);
            } else {
                self.left_at = *backdrop;
                *backdrop = NOTHING;
            }
            self.chosen_at = Some(context.now);
        } else if name_pages::page_count(context.platform) > 1 {
            self.pages.turn(context);
        } else {
            return Some(Screen::menu());
        }
        None
    }
}

/// The columns of a page that do not fit on the panel. The page moves by them
/// while it rests, so it can be read to its end.
fn overhang(page: &Page) -> u32 {
    (page.width as u32).saturating_sub(WIDTH as u32)
}

/// How long a page is shown between its entrance and its exit.
fn rest(page: &Page) -> u32 {
    const PAUSE_MILLIS: u32 = 1200;
    let shown = u32::from(page.seconds) * 1000;
    match overhang(page) {
        0 => shown,
        columns => shown.max(columns * SCROLL_MILLIS + 2 * PAUSE_MILLIS),
    }
}

fn left_edge(page: &Page, elapsed: u32) -> i32 {
    if page.effect == TextEffect::Scroll {
        let distance = page.width + WIDTH as i32;
        return WIDTH as i32 - (elapsed / SCROLL_MILLIS) as i32 % distance;
    }
    let overhang = overhang(page);
    if overhang == 0 {
        return (WIDTH as i32 - page.width) / 2;
    }
    let entrance = if page.entrance == Entrance::None { 0 } else { ENTER_MILLIS };
    let pause = (rest(page) - overhang * SCROLL_MILLIS) / 2;
    -((elapsed.saturating_sub(entrance + pause) / SCROLL_MILLIS).min(overhang) as i32)
}

fn duration(page: &Page) -> u32 {
    if page.effect == TextEffect::Scroll {
        let pass = (page.width as u32 + WIDTH as u32) * SCROLL_MILLIS;
        (u32::from(page.seconds) * 1000).div_ceil(pass) * pass - 1
    } else if page.entrance == Entrance::None {
        rest(page)
    } else {
        ENTER_MILLIS + rest(page) + LEAVE_MILLIS
    }
}

/// How far a page has come between its entrance and its exit, or `None` if it
/// has neither.
fn phase(page: &Page, elapsed: u32) -> Option<Phase> {
    if page.effect == TextEffect::Scroll || page.entrance == Entrance::None {
        return None;
    }
    let leaves_at = duration(page) - LEAVE_MILLIS;
    Some(match elapsed {
        ..ENTER_MILLIS => Phase::Entering(elapsed),
        _ if elapsed < leaves_at => Phase::Resting,
        // Another screen may have been open for a long time.
        _ => Phase::Leaving((elapsed - leaves_at).min(LEAVE_MILLIS)),
    })
}

/// Part of `Overlay::Entrance`.
#[inline(never)]
fn shade_all(effect: TextEffect, columns: &mut Levels, elapsed: u32) {
    for (x, column) in columns.iter_mut().enumerate() {
        for (y, level) in column.iter_mut().enumerate() {
            *level = shade(effect, *level, x, y, elapsed);
        }
    }
}

#[inline(always)]
fn shade(effect: TextEffect, level: u8, x: usize, y: usize, elapsed: u32) -> u8 {
    if level == 0 {
        return 0;
    }
    let part = |share: i32| (i32::from(level) * share / 256).max(1) as u8;
    match effect {
        TextEffect::Still | TextEffect::Scroll => level,
        TextEffect::Shine => {
            let band = (elapsed / 25) as i32 % 100 - 10;
            let distance = (x as i32 + y as i32 / 2 - band).abs();
            part((256 - distance * 14).max(110))
        }
        TextEffect::Breathe => {
            let angle = (elapsed % 3000) as i32 * (math::TAU / 3000);
            part(170 + ((math::cos(angle) * 86) >> 16))
        }
    }
}
