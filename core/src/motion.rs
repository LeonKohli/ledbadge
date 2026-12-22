//! How the letters of the name come and go.
//!
//! Every movement is a function from the time to a `Pose` or to the place of a
//! pixel, so nothing has to be kept between frames.

use crate::canvas::{Canvas, HEIGHT, Levels, WIDTH, sample_light, scale_light};
use crate::math::{self, ONE, fixed, mul};

/// Leaves time for the last letter to arrive.
pub const ENTER_MILLIS: u32 = 1100;
pub const LEAVE_MILLIS: u32 = 500;
/// The delay from one letter to the next. It is shorter in long words, where all
/// delays together must not exceed `MAX_TOTAL_DELAY`.
const LETTER_DELAY: i32 = 60;
const MAX_TOTAL_DELAY: i32 = 400;
const LEAVE_LETTER_DELAY: i32 = 25;
const MAX_TOTAL_LEAVE_DELAY: i32 = 150;
/// How long a single letter takes to leave.
const LETTER_LEAVE_MILLIS: i32 = 300;

#[derive(Clone, Copy, PartialEq)]
pub enum Entrance {
    None,
    /// From above, with a bounce.
    Drop,
    /// From below, swinging into place.
    Spring,
    /// Each letter turns around its middle like a card.
    Flip,
    /// Large at first, as if it hit the panel.
    Slam,
    /// Every pixel flies in on its own.
    Swarm,
    /// The pixels appear in random order.
    Dissolve,
}

#[derive(Clone, Copy)]
pub enum Phase {
    /// Holds the milliseconds since it began, as `Leaving` does.
    Entering(u32),
    Resting,
    Leaving(u32),
}

/// How a letter is drawn: moved by `x` and `y`, and scaled from the middle of its
/// lower edge.
struct Pose {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    light: i32,
}

impl Pose {
    const REST: Self = Self { x: 0, y: 0, width: ONE, height: ONE, light: ONE };
}

/// How much of `length` has passed after `millis`, from 0 to 1.
fn progress(millis: i32, length: i32) -> i32 {
    (millis.clamp(0, length) << 16) / length
}

/// Swings from 1 to 0 with `speed` radians per second, and rests at 0 after
/// `length`.
fn swing(millis: i32, length: i32, speed: i32) -> i32 {
    let rest = ONE - progress(millis, length);
    mul(mul(rest, square(rest)), math::cos(millis.min(length) * speed / 1000))
}

fn square(x: i32) -> i32 {
    mul(x, x)
}

impl Entrance {
    pub fn from_id(id: u8) -> Self {
        const ALL: [Entrance; 7] = [
            Entrance::None,
            Entrance::Drop,
            Entrance::Spring,
            Entrance::Flip,
            Entrance::Slam,
            Entrance::Swarm,
            Entrance::Dissolve,
        ];
        ALL.get(usize::from(id)).copied().unwrap_or(Entrance::None)
    }

    fn enter(self, millis: i32) -> Pose {
        const FALL: i32 = 260;
        const BOUNCE: i32 = 240;
        const HIT: i32 = 160;
        match self {
            Self::Drop if millis < FALL => {
                let way = ONE - square(progress(millis, FALL));
                Pose { y: -12 * way, height: ONE + way / 5, ..Pose::REST }
            }
            Self::Drop => {
                let after = millis - FALL;
                let arc = ONE - square(2 * progress(after, BOUNCE) - ONE);
                let squash = ONE - progress(after, 130);
                Pose { y: -3 * arc, height: ONE - squash * 2 / 5, width: ONE + squash / 4, ..Pose::REST }
            }
            Self::Spring => Pose {
                y: 9 * swing(millis, 650, const { fixed(10.0) }),
                light: progress(millis, 90),
                ..Pose::REST
            },
            Self::Flip => Pose { width: ONE - swing(millis, 650, const { fixed(9.0) }), ..Pose::REST },
            Self::Slam if millis < HIT => {
                let way = progress(millis, HIT);
                let scale = 3 * ONE - 2 * square(way);
                Pose { y: ONE - way, width: scale, height: scale, light: square(way) / 2, ..Pose::REST }
            }
            Self::Slam => Pose { x: swing(millis - HIT, 260, const { fixed(70.0) }), ..Pose::REST },
            _ => Pose::REST,
        }
    }

    fn leave(self, millis: i32) -> Pose {
        let way = progress(millis, LETTER_LEAVE_MILLIS);
        match self {
            Self::Drop => Pose { y: 13 * square(way), ..Pose::REST },
            // A little down first, like bending the knees before a jump.
            Self::Spring => Pose { y: -mul(square(way), 34 * way - 20 * ONE), ..Pose::REST },
            Self::Flip => Pose { width: ONE - square(way), ..Pose::REST },
            Self::Slam => Pose { height: ONE - square(way), ..Pose::REST },
            _ => Pose::REST,
        }
    }

    /// Draws `picture` on the empty canvas.
    pub fn draw(self, picture: &Levels, phase: Phase, canvas: &mut Canvas) {
        match (self, phase) {
            (Self::None, _) | (_, Phase::Resting) => canvas.columns = *picture,
            (Self::Swarm | Self::Dissolve, _) => self.draw_pixels(picture, phase, canvas),
            _ => self.draw_letters(picture, phase, canvas),
        }
    }

    fn draw_letters(self, picture: &Levels, phase: Phase, canvas: &mut Canvas) {
        let lit: [bool; WIDTH] = core::array::from_fn(|x| picture[x].iter().any(|&level| level > 0));
        let is_start = |x: usize| lit[x] && (x == 0 || !lit[x - 1]);
        let count = (0..WIDTH).filter(|&x| is_start(x)).count().max(1) as i32;
        for (number, start) in (0..WIDTH).filter(|&x| is_start(x)).enumerate() {
            let end = (start..WIDTH).find(|&x| !lit[x]).unwrap_or(WIDTH);
            let number = number as i32;
            let pose = match phase {
                Phase::Entering(millis) => {
                    let millis = millis as i32 - number * LETTER_DELAY.min(MAX_TOTAL_DELAY / count);
                    if millis < 0 {
                        continue;
                    }
                    self.enter(millis)
                }
                Phase::Leaving(millis) => {
                    self.leave(millis as i32 - number * LEAVE_LETTER_DELAY.min(MAX_TOTAL_LEAVE_DELAY / count))
                }
                Phase::Resting => Pose::REST,
            };
            draw_letter(&picture[start..end], start, &pose, canvas);
        }
    }

    #[inline(never)]
    fn draw_pixels(self, picture: &Levels, phase: Phase, canvas: &mut Canvas) {
        for (x, column) in picture.iter().enumerate() {
            for (y, &level) in column.iter().enumerate().filter(|(_, level)| **level > 0) {
                self.draw_pixel(x, y, level, phase, canvas);
            }
        }
    }

    fn draw_pixel(self, x: usize, y: usize, level: u8, phase: Phase, canvas: &mut Canvas) {
        let hash = math::hash((x * HEIGHT + y) as u32 + 1);
        let random = |shift: u32| (hash >> shift & 0xff) as i32 * 257;
        let (home_x, home_y) = (fixed_pixel(x), fixed_pixel(y));
        let light = u32::from(level) * u32::from(level);
        match (self, phase) {
            (Self::Swarm, Phase::Entering(millis)) => {
                let delay = x as i32 * 6 + (hash >> 24) as i32 * 200 / 256;
                let rest = ONE - progress(millis as i32 - delay, 600);
                let rest = mul(rest, square(rest));
                let curve = mul(math::sin(rest * 3), 5 * (random(0) - ONE / 2));
                let from_x = WIDTH as i32 * random(8) - home_x;
                let from_y = 2 * HEIGHT as i32 * (random(16) - ONE / 2);
                let light = light / if millis as i32 > delay { 1 } else { 8 };
                canvas.splat(home_x + mul(from_x, rest) + curve, home_y + mul(from_y, rest) + curve, light);
            }
            (Self::Swarm, Phase::Leaving(millis)) => {
                // Pixels are thrown up and outwards and then fall. `time` is
                // roughly in seconds.
                let time = (millis as i32) << 6;
                let push = (home_x - fixed_pixel(WIDTH / 2)) + 20 * (random(8) - ONE / 2);
                let rise = 30 * random(16);
                let fall = 90 * square(time);
                let light = scale_light(light, (ONE - progress(millis as i32, 500)) as u32 >> 8);
                canvas.splat(home_x + mul(push, time), home_y - mul(rise, time) + fall, light);
            }
            (_, Phase::Entering(millis)) if millis > hash % 800 => canvas.columns[x][y] = level,
            (_, Phase::Leaving(millis)) if millis < hash % 400 => canvas.columns[x][y] = level,
            _ => {}
        }
    }
}

fn fixed_pixel(position: usize) -> i32 {
    (position as i32) << 16
}

/// Finds for every pixel of the panel the place in the letter that it shows.
#[inline(never)]
fn draw_letter(letter: &[[u8; HEIGHT]], start: usize, pose: &Pose, canvas: &mut Canvas) {
    const HALF: i32 = ONE / 2;
    const FOOT: i32 = (HEIGHT as i32) << 16;
    let (width, height) = (pose.width.max(ONE / 16), pose.height.max(ONE / 16));
    let middle = fixed_pixel(letter.len()) / 2;
    let center = fixed_pixel(start) + middle + pose.x;
    let foot = FOOT + pose.y;
    let (step_x, step_y) = (math::div(ONE, width), math::div(ONE, height));
    let reach = mul(middle, width) + ONE;
    let columns = ((center - reach) >> 16).max(0)..((center + reach) >> 16).min(WIDTH as i32 - 1) + 1;
    for x in columns {
        let from_x = middle + mul((x << 16) + HALF - center, step_x) - HALF;
        for y in 0..HEIGHT as i32 {
            let from_y = FOOT - mul(foot - (y << 16) - HALF, step_y) - HALF;
            canvas.add_light(x, y, scale_light(sample_light(letter, from_x, from_y), pose.light as u32 >> 8));
        }
    }
}
