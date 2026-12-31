use super::{App, Context, Press, Screen};
use crate::canvas::{BRIGHT, Canvas, HEIGHT, WIDTH, scale_light};
use crate::math::{self, ONE, fixed, mul};
use crate::platform::Overlay;

/// The shape of an eye, in pixels. Moods differ only in these numbers.
#[derive(Clone, Copy)]
struct Face {
    half_width: i32,
    half_height: i32,
    /// How far the upper lid hangs down, and how much further with each pixel
    /// towards the nose.
    lid: i32,
    slope: i32,
    /// The radius of the cheek that a smile pushes up from below, or 0.
    cheek: i32,
}

#[derive(Clone, Copy, PartialEq)]
enum Mood {
    Awake,
    Happy,
    Grumpy,
    Tired,
    Startled,
}

impl Mood {
    const fn face(self) -> Face {
        const fn face(half_width: f64, half_height: f64, lid: f64, slope: f64, cheek: f64) -> Face {
            Face {
                half_width: fixed(half_width),
                half_height: fixed(half_height),
                lid: fixed(lid),
                slope: fixed(slope),
                cheek: fixed(cheek),
            }
        }
        match self {
            Self::Awake => const { face(5.0, 4.5, -1.0, 0.0, 0.0) },
            Self::Happy => const { face(5.5, 4.5, -1.0, 0.0, 6.5) },
            Self::Grumpy => const { face(5.5, 4.5, 3.0, 0.5, 0.0) },
            Self::Tired => const { face(5.5, 4.0, 4.5, -0.25, 0.0) },
            Self::Startled => const { face(4.0, 5.5, -1.0, 0.0, 0.0) },
        }
    }

    /// The mood that follows, and how many milliseconds it lasts.
    fn next(self, random: u32, is_sleepy: bool) -> (Self, u32) {
        match self {
            Self::Startled => (Self::Happy, 2500),
            Self::Awake if is_sleepy => (Self::Tired, 8000),
            Self::Awake => match random % 4 {
                0 => (Self::Happy, 3000),
                1 => (Self::Grumpy, 2500),
                2 => (Self::Tired, 3000),
                _ => (Self::Awake, 5000),
            },
            _ => (Self::Awake, 6000 + random % 4000),
        }
    }
}

const BLINK_MILLIS: u32 = 140;

/// A pair of eyes that looks around, blinks and has moods. Everything visible
/// moves towards its goal step by step, so a mood can change at any time.
pub struct Eyes {
    mood: Mood,
    mood_until: Option<u32>,
    face: Face,
    look_goal: (i32, i32),
    look: (i32, i32),
    look_until: u32,
    blink_at: u32,
}

/// Whether `at` has passed. This also works while the clock wraps around.
fn is_due(now: u32, at: u32) -> bool {
    now.wrapping_sub(at) < u32::MAX / 2
}

impl Eyes {
    pub fn new() -> Self {
        Self {
            mood: Mood::Awake,
            mood_until: None,
            // The eyes start out closed and open first.
            face: Face { half_height: 0, ..Mood::Awake.face() },
            look_goal: (0, 0),
            look: (0, 0),
            look_until: 0,
            blink_at: 0,
        }
    }

    /// Looks at something in front of the badge, at -1 to 1 from its middle, until
    /// it has not moved for a while, and likes to be stroked. Only the simulator
    /// can tell.
    pub fn sensed(&mut self, now: u32, (x, y): (i32, i32), is_stroke: bool) {
        self.look_goal = (x.clamp(-ONE, ONE) * 7, y.clamp(-ONE, ONE) * 2);
        self.look_until = now.wrapping_add(1500);
        if is_stroke {
            self.feel(Mood::Happy, now.wrapping_add(1500));
        }
    }

    fn feel(&mut self, mood: Mood, until: u32) {
        self.mood = mood;
        self.mood_until = Some(until);
    }

    fn think(&mut self, context: &mut Context) {
        let now = context.now;
        let mut random = || context.platform.random() >> 8;
        let Some(until) = self.mood_until else {
            self.blink_at = now.wrapping_add(3000);
            self.look_until = now.wrapping_add(1500);
            self.feel(Mood::Awake, now.wrapping_add(6000));
            return;
        };
        if is_due(now, self.look_until) {
            let far = random() % 3 > 0;
            let mut to =
                |reach: i32| if far { (random() % 65_536) as i32 * 2 * reach - reach * ONE } else { 0 };
            self.look_goal = (to(5), to(1));
            self.look_until = now.wrapping_add(900 + random() % 2200);
        }
        if is_due(now, self.blink_at.wrapping_add(BLINK_MILLIS)) {
            // Sometimes the eyes blink twice in a row.
            let pause = if random() % 6 == 0 { 120 } else { 2500 + random() % 3500 };
            self.blink_at = now.wrapping_add(pause);
        }
        if is_due(now, until) {
            let is_night = context.platform.clock().is_some()
                && (2 * 3600..7 * 3600).contains(&context.seconds_of_day());
            let is_sleepy = is_night || context.battery.percent() < 15;
            let random = context.platform.random() >> 8;
            let (mood, millis) = self.mood.next(random, is_sleepy);
            self.feel(mood, now.wrapping_add(millis));
        }
    }

    fn follow(&mut self, now: u32) {
        let toward = |value: &mut i32, goal: i32| *value += (goal - *value) / 4;
        let goal = self.mood.face();
        let is_blinking = is_due(now, self.blink_at);
        toward(&mut self.face.half_width, goal.half_width);
        // Eyelids are faster than anything else in a face.
        self.face.half_height += (if is_blinking { 0 } else { goal.half_height } - self.face.half_height) / 2;
        toward(&mut self.face.lid, goal.lid);
        toward(&mut self.face.slope, goal.slope);
        toward(&mut self.face.cheek, goal.cheek);
        toward(&mut self.look.0, self.look_goal.0);
        toward(&mut self.look.1, self.look_goal.1);
    }
}

impl Face {
    /// The nose is to the right of the eye if `side` is 1, to the left if it is
    /// -1.
    #[inline(never)]
    fn draw(&self, middle: (i32, i32), side: i32, canvas: &mut Canvas) {
        for x in 0..WIDTH as i32 {
            let from_middle = side * ((x << 16) - middle.0);
            if from_middle.abs() > self.half_width + ONE {
                continue;
            }
            for y in 0..HEIGHT as i32 {
                let part = self.coverage(from_middle, (y << 16) - middle.1);
                canvas.add_light(x, y, scale_light(BRIGHT, part as u32 >> 8));
            }
        }
    }

    /// How much of a pixel lies inside the eye, from 0 to 1. `x` and `y` are its
    /// distance from the middle of the eye, and the nose is at positive `x`.
    fn coverage(&self, x: i32, y: i32) -> i32 {
        const CORNER: i32 = fixed(3.0);
        const HALF: i32 = ONE / 2;
        let half_height = self.half_height.max(HALF);
        let corner = CORNER.min(half_height);
        let outside =
            math::hypot((x.abs() - self.half_width + corner).max(0), (y.abs() - half_height + corner).max(0))
                - corner;
        let lid = y + half_height - self.lid - mul(self.slope, x);
        let smile =
            if self.cheek > ONE { math::hypot(x, y - half_height - 2 * ONE) - self.cheek } else { ONE };
        (HALF - outside).min(HALF + lid).min(HALF + smile).clamp(0, ONE)
    }
}

impl App for Eyes {
    fn draw(&mut self, context: &mut Context) {
        const MIDDLE: i32 = fixed(HEIGHT as f64 / 2.0 - 0.5);
        const EYES: [(i32, i32); 2] = [(fixed(13.5), 1), (fixed(29.5), -1)];
        self.think(context);
        self.follow(context.now);
        context.platform.load(Overlay::Eyes);
        for (middle, side) in EYES {
            // The eye on the side that they look to seems closer.
            let near = -side * self.look.0 / 8;
            let face =
                Face { half_height: self.face.half_height + near.min(self.face.half_height), ..self.face };
            face.draw((middle + self.look.0, MIDDLE + self.look.1), side, context.canvas);
        }
    }

    /// Top: next mood. Side: poke the eyes.
    fn press(&mut self, context: &mut Context, press: Press) -> Option<Screen> {
        if press == Press::Side {
            self.feel(Mood::Startled, context.now.wrapping_add(700));
            self.look_goal = (0, 0);
        } else {
            let mood = match self.mood {
                Mood::Awake | Mood::Startled => Mood::Happy,
                Mood::Happy => Mood::Grumpy,
                Mood::Grumpy => Mood::Tired,
                Mood::Tired => Mood::Awake,
            };
            self.feel(mood, context.now.wrapping_add(8000));
        }
        None
    }
}
