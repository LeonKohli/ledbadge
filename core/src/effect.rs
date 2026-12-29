//! Scenes that a formula cannot draw, because they need memory between frames or
//! many steps for each pixel. The first seven change the name in the canvas, the
//! others draw a picture of their own.

use crate::canvas::{Canvas, HEIGHT, Levels, WIDTH, sample_light, scale_light};
use crate::math::{self, ONE, TAU, cos, fixed, mul, sin};

const PIXELS: usize = WIDTH * HEIGHT;
const HALF: i32 = ONE / 2;
const MIDDLE_X: i32 = WIDTH as i32 * HALF;
const MIDDLE_Y: i32 = HEIGHT as i32 * HALF;
/// The light of a fully lit pixel.
const BRIGHT: u32 = 255 * 255;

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
    pub fn draw(&mut self, canvas: &mut Canvas, now: u32) {
        let now = now.wrapping_sub(*self.began_at.get_or_insert_with(|| {
            canvas.effect_memory.as_flattened_mut().fill(0);
            now
        }));
        match self.kind {
            Kind::Ink => ink(canvas, now),
            Kind::Spin => spin(canvas, now),
            Kind::Swarm => swarm(canvas, now),
            Kind::Sand => self.sand(canvas, now),
            Kind::Water => self.water(canvas, now),
            Kind::Coral => self.coral(canvas, now),
            Kind::Flag => flag(canvas, now),
            Kind::Donut => donut(canvas, now),
            Kind::Tesseract => tesseract(canvas, now),
            Kind::Lava => lava(canvas, now),
            Kind::Julia => julia(canvas, now),
            Kind::Tunnel => tunnel(canvas, now),
            Kind::Chaos => chaos(canvas),
        }
    }

    /// How many steps of `millis` have to be calculated, at most 2 so that the
    /// effect does not catch up after a pause.
    fn steps_due(&mut self, now: u32, millis: u32) -> u32 {
        let steps = (now / millis).wrapping_sub(self.steps).min(2);
        self.steps = now / millis;
        steps
    }

    /// The letters crumble, and every grain of sand returns to its place.
    ///
    /// The memory holds for each pixel the index of the grain's own place, or
    /// `EMPTY`.
    fn sand(&mut self, canvas: &mut Canvas, now: u32) {
        const PERIOD: u32 = 9000;
        const FALLING: u32 = 1800;
        const RETURNING: u32 = 5600;
        const FLIGHT: i32 = 900;
        const EMPTY: i16 = -1;
        let time = now % PERIOD;
        let [grains, _] = &mut canvas.effect_memory;
        if time < FALLING {
            for (i, grain) in grains.iter_mut().enumerate() {
                *grain = if is_lit(&canvas.columns, i) { i as i16 } else { EMPTY };
            }
            return;
        }
        let steps = self.steps_due(now, 40);
        if time < RETURNING {
            for _ in 0..steps {
                for y in (0..HEIGHT - 1).rev() {
                    for x in 0..WIDTH {
                        let from = x * HEIGHT + y;
                        let random = math::hash((from as u32) << 16 ^ self.steps);
                        // The lower grains break loose sooner.
                        let delay = (HEIGHT - y) as u32 * 90 + random % 400;
                        if grains[from] == EMPTY || (grains[from] == from as i16 && time < FALLING + delay) {
                            continue;
                        }
                        let side = if random >> 16 & 1 == 0 { 1 } else { -1 };
                        let free = [0, side, -side].into_iter().find_map(|dx| {
                            let x = x.checked_add_signed(dx).filter(|&x| x < WIDTH)?;
                            Some(x * HEIGHT + y + 1).filter(|&to| grains[to] == EMPTY)
                        });
                        if let Some(to) = free {
                            grains.swap(from, to);
                        }
                    }
                }
            }
        }
        canvas.clear();
        for at in 0..PIXELS {
            let Ok(home) = usize::try_from(canvas.effect_memory[0][at]) else { continue };
            let delay = (home / HEIGHT) as i32 * 24;
            let progress = ease((time as i32 - RETURNING as i32 - delay) * ONE / FLIGHT);
            let level = u32::from(canvas.name[home / HEIGHT][home % HEIGHT]).max(96);
            let between =
                |from: usize, to: usize| ((from as i32) << 16) + (to as i32 - from as i32) * progress;
            let (x, y) = (between(at / HEIGHT, home / HEIGHT), between(at % HEIGHT, home % HEIGHT));
            canvas.splat(x, y, level * level);
        }
    }

    /// Drops fall on the name, and their waves bend it. The memory holds the height
    /// of the water now and one step before.
    fn water(&mut self, canvas: &mut Canvas, now: u32) {
        let [heights, before] = &mut canvas.effect_memory;
        for _ in 0..self.steps_due(now, 25) {
            let random = math::hash(self.steps);
            if random.is_multiple_of(64) {
                let (x, y) = ((random >> 8) as usize % WIDTH, (random >> 20) as usize % HEIGHT);
                for (dx, dy, depth) in [(0, 0, 2600), (1, 0, 1700), (0, 1, 1700), (1, 1, 1000)] {
                    if let Some(height) =
                        heights.get_mut((x + dx).min(WIDTH - 1) * HEIGHT + (y + dy).min(HEIGHT - 1))
                    {
                        *height -= depth;
                    }
                }
            }
            spread_waves(heights, before);
        }
        for (x, column) in canvas.columns.iter_mut().enumerate() {
            for (y, level) in column.iter_mut().enumerate() {
                let height = |x: usize, y: usize| i32::from(heights[x * HEIGHT + y]);
                let slope_x = height((x + 1).min(WIDTH - 1), y) - height(x.saturating_sub(1), y);
                let slope_y = height(x, (y + 1).min(HEIGHT - 1)) - height(x, y.saturating_sub(1));
                let light = sample_light(
                    &canvas.name,
                    ((x as i32) << 16) + slope_x * 50,
                    ((y as i32) << 16) + slope_y * 50,
                );
                let glint = (slope_x + slope_y - 150).clamp(0, 2000) as u32;
                *level = level_of(light + glint * 9);
            }
        }
    }

    /// A coral grows out of the letters. This is the Gray-Scott model of two
    /// substances, which are the two halves of the memory.
    fn coral(&mut self, canvas: &mut Canvas, now: u32) {
        const PERIOD: u32 = 11_000;
        const GROWING: u32 = 2200;
        let time = now % PERIOD;
        let [food, growth] = &mut canvas.effect_memory;
        if time < GROWING {
            for (i, (food, growth)) in food.iter_mut().zip(growth).enumerate() {
                (*food, *growth) = if is_lit(&canvas.columns, i) { (2048, 1300) } else { (4096, 0) };
            }
            return;
        }
        for _ in 0..self.steps_due(now, 20) * 3 {
            react(food, growth);
        }
        let coral = ease((time - GROWING) as i32 * (ONE / 1000)) - ease((time as i32 - 9500) * (ONE / 1000));
        let coral = (coral >> 8).clamp(0, 256) as u32;
        for (level, &growth) in canvas.columns.as_flattened_mut().iter_mut().zip(&*growth) {
            let grown = ((i32::from(growth) - 700) * 90).clamp(0, BRIGHT as i32) as u32;
            let name = u32::from(*level) * u32::from(*level);
            *level = level_of(scale_light(grown, coral) + scale_light(name, 256 - coral));
        }
    }
}

/// The Lorenz attractor. The memory keeps the point where it has got to.
fn chaos(canvas: &mut Canvas) {
    let mut point = [0, 1, 2].map(|i| canvas.effect_memory[0][i]).map(|v| i32::from(v) << 9);
    if point == [0; 3] {
        point = [ONE, ONE, 20 * ONE];
    }
    canvas.columns = canvas.last;
    for level in canvas.columns.as_flattened_mut() {
        *level = level.saturating_sub(level.div_ceil(24));
    }
    for _ in 0..40 {
        let [x, y, z] = point;
        const STEP: i32 = 72;
        point = [
            x + mul(10 * (y - x), STEP),
            y + mul(mul(x, 28 * ONE - z) - y, STEP),
            z + mul(mul(x, y) - z / 3 * 8, STEP),
        ];
        canvas.splat(
            MIDDLE_X - HALF + point[0],
            MIDDLE_Y * 2 - HALF - mul(point[2], const { fixed(0.225) }),
            5200,
        );
    }
    canvas.effect_memory[0][..3].copy_from_slice(&point.map(|v| (v >> 9) as i16));
    canvas.last = canvas.columns;
}

fn is_lit(name: &Levels, i: usize) -> bool {
    name.as_flattened()[i] > 100
}

/// Smooths a movement from 0 to 1 at both ends.
fn ease(progress: i32) -> i32 {
    let x = progress.clamp(0, ONE);
    mul(mul(x, x), 3 * ONE - 2 * x)
}

/// Is 0 for the first 40 % of each period, when the name can be read, then goes
/// up to 1 and back.
fn come_and_go(now: u32, period: u32) -> i32 {
    let time = (now % period) as i32;
    let rest = period as i32 * 2 / 5;
    let ramp = |from: i32| ease((time - from) * (ONE / 1500));
    ramp(rest) - ramp(period as i32 - 1500)
}

/// An angle that goes around once in `period` milliseconds, at most 10 000.
pub fn cycle(now: u32, period: u32) -> i32 {
    ((now % period) * TAU as u32 / period) as i32
}

fn level_of(light: u32) -> u8 {
    crate::canvas::level_of(light.min(BRIGHT))
}

/// Sets every pixel to the light at its position, which is limited to `BRIGHT`.
#[inline(always)]
fn paint(columns: &mut Levels, light: impl Fn(i32, i32) -> u32) {
    for (x, column) in columns.iter_mut().enumerate() {
        for (y, level) in column.iter_mut().enumerate() {
            *level = level_of(light((x as i32) << 16, (y as i32) << 16));
        }
    }
}

fn ink(canvas: &mut Canvas, now: u32) {
    let strength = come_and_go(now, 10_000);
    if strength == 0 {
        return;
    }
    let phase = cycle(now, 9000);
    let phases = [phase, 2 * phase + ONE, phase + 3 * ONE];
    paint(&mut canvas.columns, |x, y| {
        let (x, y) = warp(x, y, strength, phases);
        sample_light(&canvas.name, x, y)
    });
}

/// Shears the picture three times in both directions. Shears keep all areas as
/// large as they are, as stirring does with ink.
#[inline(never)]
fn warp(mut x: i32, mut y: i32, strength: i32, phases: [i32; 3]) -> (i32, i32) {
    for (phase, size) in phases.into_iter().zip([4, 3, 2]) {
        x += mul(strength, sin(y / 2 + phase) * size);
        y += mul(strength, sin(x / 5 - phase) * size / 2);
    }
    (x, y)
}

/// The letters are thick blocks that turn around the vertical axis. They are not
/// mirrored when seen from behind.
fn spin(canvas: &mut Canvas, now: u32) {
    const LAYERS: i32 = 5;
    let turn = cycle(now, 8000);
    // They turn more slowly while they face the front.
    let angle = turn - sin(2 * turn) / 2;
    let (cos, sin) = (cos(angle), sin(angle));
    let facing = if cos < 0 { -1 } else { 1 };
    let stretch = math::div(ONE, cos.abs().max(ONE / 40));
    canvas.clear();
    for layer in 0..LAYERS {
        let shift = (2 * layer + 1 - LAYERS) * sin / 2 * facing;
        let is_front = layer == LAYERS - 1;
        let shade = if is_front { 40 + (cos.abs() >> 8) as u32 * 216 / 256 } else { 9 };
        for (x, column) in canvas.columns.iter_mut().enumerate() {
            let across =
                (i64::from(((x as i32) << 16) - MIDDLE_X + HALF - shift * facing) * i64::from(stretch)) >> 16;
            let from = across as i32 + MIDDLE_X - HALF;
            if !(-ONE..WIDTH as i32 * ONE).contains(&from) {
                continue;
            }
            for (y, level) in column.iter_mut().enumerate() {
                let cover = sample_light(&canvas.name, from, (y as i32) << 16) >> 8;
                if cover > 0 {
                    let covered = u32::from(*level) * u32::from(*level);
                    *level = level_of(
                        scale_light(scale_light(BRIGHT, shade), cover)
                            + scale_light(covered, 256 - cover.min(256)),
                    );
                }
            }
        }
    }
}

/// The pixels fly off together and return to their places.
fn swarm(canvas: &mut Canvas, now: u32) {
    const PERIOD: u32 = 9000;
    let time = (now % PERIOD) as i32;
    let turn = cycle(now, PERIOD);
    canvas.clear();
    for i in 0..PIXELS {
        let level = canvas.name.as_flattened()[i];
        if level <= 24 {
            continue;
        }
        let random = math::hash(i as u32 + 1);
        let offset = (random & 0xffff) as i32 * 6;
        let delay = (random >> 16 & 0x3ff) as i32;
        let away = ease((time - 2600 - delay) * (ONE / 1700)) - ease((time - 6000 - delay) * (ONE / 1700));
        let (home_x, home_y) = (((i / HEIGHT) as i32) << 16, ((i % HEIGHT) as i32) << 16);
        let mut place = (home_x, home_y);
        if away > 0 {
            let x = MIDDLE_X + 17 * sin(2 * turn + offset / 3) + 4 * cos(3 * turn + offset);
            let y = MIDDLE_Y - HALF + 7 * sin(4 * turn + offset / 2) / 2 + 2 * sin(5 * turn + offset);
            place = (home_x + mul(x - home_x, away), home_y + mul(y - home_y, away));
        }
        canvas.splat(place.0, place.1, u32::from(level) * u32::from(level));
    }
}

fn flag(canvas: &mut Canvas, now: u32) {
    let time = cycle(now, 2500);
    for (x, column) in canvas.columns.iter_mut().enumerate() {
        let phase = x as i32 * const { fixed(0.24) } - time;
        let lift = sin(phase) + sin(2 * phase + ONE) / 4;
        let slope = cos(phase);
        let shade = (205 + (slope >> 9)).clamp(0, 256) as u32;
        for (y, level) in column.iter_mut().enumerate() {
            *level = level_of(scale_light(
                sample_light(&canvas.name, ((x as i32) << 16) + slope / 2, ((y as i32) << 16) + lift),
                shade,
            ));
        }
    }
}

/// A ring, drawn by sphere tracing: from each pixel a ray goes ahead by its
/// distance to the ring until it hits it. The radius of the ring is 1.
fn donut(canvas: &mut Canvas, now: u32) {
    const TUBE_RADIUS: i32 = fixed(0.48);
    const PIXEL_SIZE: i32 = fixed(1.0 / 5.2);
    let (a, b) = (cycle(now, 7000), cycle(now, 9000) + ONE);
    let (cos_a, sin_a, cos_b, sin_b) = (cos(a), sin(a), cos(b), sin(b));
    let turned = |[x, y, z]: [i32; 3]| {
        let (y1, z1) = (mul(y, cos_b) - mul(z, sin_b), mul(y, sin_b) + mul(z, cos_b));
        [mul(x, cos_a) - mul(z1, sin_a), y1, mul(x, sin_a) + mul(z1, cos_a)]
    };
    let ahead = turned([0, 0, ONE]);
    let sun = turned([const { fixed(-0.45) }, const { fixed(-0.6) }, const { fixed(-0.66) }]);
    paint(&mut canvas.columns, |x, y| {
        let (u, v) = (mul(x - MIDDLE_X + HALF, PIXEL_SIZE), mul(y - MIDDLE_Y + HALF, PIXEL_SIZE));
        if mul(u, u) + mul(v, v) > const { fixed(2.3) } {
            return 0;
        }
        let mut place = turned([u, v, const { fixed(-1.5) }]);
        let mut nearest = ONE;
        for _ in 0..10 {
            let [x, y, z] = place;
            let ring = math::hypot(x, y).max(1);
            let distance = math::hypot(ring - ONE, z);
            let gap = distance - TUBE_RADIUS;
            if gap < ONE / 24 {
                let out = ONE - math::div(ONE, ring);
                let slope = mul(mul(x, sun[0]) + mul(y, sun[1]), out) + mul(z, sun[2]);
                let lit = slope.max(0);
                return (1000 + 2 * mul(lit, lit)) as u32;
            }
            if gap > nearest + ONE / 8 {
                break;
            }
            nearest = nearest.min(gap);
            for (axis, ahead) in place.iter_mut().zip(ahead) {
                *axis += mul(ahead, gap);
            }
        }
        0
    });
}

/// The edges of a cube in four dimensions, which turns through the fourth one.
fn tesseract(canvas: &mut Canvas, now: u32) {
    canvas.clear();
    let (a, b) = (cycle(now, 8000), cycle(now, 10_000));
    let (cos_a, sin_a, cos_b, sin_b) = (cos(a), sin(a), cos(b), sin(b));
    let corners: [(i32, i32, i32); 16] = core::array::from_fn(|i| {
        let side = |bit: usize| if i >> bit & 1 == 1 { 1 } else { -1 };
        let (x, y, z, w) = (side(0), side(1), side(2), side(3));
        let (x, w) = (x * cos_a - w * sin_a, x * sin_a + w * cos_a);
        let (y, z) = (y * cos_b - z * sin_b, y * sin_b + z * cos_b);
        let near = math::div(ONE, const { fixed(2.6) } - w);
        let depth = math::div(near, 3 * ONE - mul(z, near));
        (MIDDLE_X - HALF + 42 * mul(x, depth), MIDDLE_Y - HALF + 15 * mul(y, depth), depth)
    });
    for (i, from) in corners.iter().enumerate() {
        for to in [1, 2, 4, 8].into_iter().filter(|bit| i & bit != 0).map(|bit| corners[i ^ bit]) {
            let (dx, dy) = (to.0 - from.0, to.1 - from.1);
            let steps = (dx.abs().max(dy.abs()) >> 16) + 1;
            let (dx, dy) = (dx / steps, dy / steps);
            // Edges that are far away are almost dark, or all of them would become
            // one bright spot.
            let near = (from.2 + to.2 - const { fixed(0.2) }).max(ONE / 40);
            let light = (3 * mul(mul(near, near), ONE)).min(BRIGHT as i32) as u32;
            for step in 0..steps {
                canvas.splat(from.0 + dx * step, from.1 + dy * step, light);
            }
        }
    }
}

fn lava(canvas: &mut Canvas, now: u32) {
    let (slow, fast) = (cycle(now, 9000), cycle(now, 5000));
    // The middle of each drop in sixteenths of a pixel, and its size.
    let drops: [(i32, i32, i32); 7] = core::array::from_fn(|i| {
        let offset = i as i32 * const { fixed(2.4) };
        let x = 4 * ONE + i as i32 * 6 * ONE + 4 * sin(slow + 2 * offset);
        let y = MIDDLE_Y - HALF + 6 * sin(if i % 2 == 0 { slow } else { fast } + offset);
        (x >> 12, y >> 12, [90, 130, 160, 110, 150, 100, 140][i] << 12)
    });
    paint(&mut canvas.columns, |x, y| {
        let heat = heat_at(&drops, x >> 12, y >> 12);
        // The edge of a drop is where the heat goes from 190 to 254.
        let edge = ((heat - 190) * 4).clamp(0, 256) as u32;
        scale_light(18_000 + 40 * heat.min(1000) as u32, edge)
    });
}

#[inline(never)]
fn heat_at(drops: &[(i32, i32, i32); 7], x: i32, y: i32) -> i32 {
    drops
        .iter()
        .map(|&(drop_x, drop_y, size)| {
            let (dx, dy) = (x - drop_x, y - drop_y);
            size / (dx * dx + dy * dy + 256)
        })
        .sum()
}

fn julia(canvas: &mut Canvas, now: u32) {
    let angle = const { fixed(2.35) } + sin(cycle(now, 10_000)) * 4 / 5;
    let (cx, cy) = (mul(const { fixed(0.7885) }, cos(angle)), mul(const { fixed(0.7885) }, sin(angle)));
    paint(&mut canvas.columns, |x, y| {
        let steps = escape((x - MIDDLE_X + HALF) / 13, (y - MIDDLE_Y + HALF) / 13, cx, cy);
        // Points next to the set take the most steps and glow.
        if steps == MAX_STEPS << 8 {
            return 0;
        }
        let light = (steps * 255 / (15 << 8)).pow(2).min(BRIGHT);
        light * light / BRIGHT
    });
}

const MAX_STEPS: u32 = 24;

/// How many steps of the Julia set's formula it takes until the point is further
/// than 2 from the middle, with 8 fractional bits and at most `MAX_STEPS`.
#[inline(never)]
fn escape(mut x: i32, mut y: i32, cx: i32, cy: i32) -> u32 {
    let mut before = 0;
    for step in 0..MAX_STEPS {
        let (xx, yy) = (mul(x, x), mul(y, y));
        let size = xx + yy;
        if size > 4 * ONE {
            let part = math::div(4 * ONE - before, size - before) >> 8;
            return (step << 8) + part.clamp(0, 255) as u32;
        }
        before = size;
        y = 2 * mul(x, y) + cy;
        x = xx - yy + cx;
    }
    MAX_STEPS << 8
}

fn tunnel(canvas: &mut Canvas, now: u32) {
    let sway = cycle(now, 7000);
    let (middle_x, middle_y) = (MIDDLE_X - HALF + 5 * sin(sway), MIDDLE_Y - HALF + 3 * cos(sway) / 2);
    let (flight, spin) = (cycle(now, 1000), cycle(now, 8000));
    paint(&mut canvas.columns, |x, y| {
        let (dx, dy) = (x - middle_x, (y - middle_y) * 8 / 5);
        let radius = math::hypot(dx, dy);
        let rings = sin(math::div(40 * ONE, radius + ONE / 2) + flight);
        let sectors = sin(4 * math::atan2(dy, dx) + spin);
        // Steep edges, but not so steep that they flicker, and more dark than lit.
        let lit = (mul(rings, sectors) * 3 - HALF / 2).clamp(0, ONE - 1);
        mul(lit, (radius / 13).min(ONE - 1)) as u32
    });
}

/// One step of the wave equation, in place: `before` becomes the next state, and
/// then both change places.
#[inline(never)]
fn spread_waves(now: &mut [i16; PIXELS], before: &mut [i16; PIXELS]) {
    for x in 0..WIDTH {
        let (left, right) = (x.saturating_sub(1) * HEIGHT, (x + 1).min(WIDTH - 1) * HEIGHT);
        for y in 0..HEIGHT {
            let at = |i: usize| i32::from(now[i]);
            let i = x * HEIGHT + y;
            let (above, below) = (x * HEIGHT + y.saturating_sub(1), x * HEIGHT + (y + 1).min(HEIGHT - 1));
            let around = at(left + y) + at(right + y) + at(above) + at(below) - 4 * at(i);
            let next = 2 * at(i) - i32::from(before[i]) + around / 8;
            before[i] = (next - next / 40).clamp(-8000, 8000) as i16;
        }
    }
    now.swap_with_slice(before);
}

// The rates of the Gray-Scott model, where 4096 is 1.
const FOOD_SPREAD: i32 = 225;
const GROWTH_SPREAD: i32 = 113;
const FEED: i32 = 205;
const KILL: i32 = 254;

/// One step of the Gray-Scott model. The amounts go from 0 to 4096, and opposite
/// edges of the panel are neighbours.
#[inline(never)]
fn react(food: &mut [i16; PIXELS], growth: &mut [i16; PIXELS]) {
    // Copies of the columns that are overwritten before their neighbours need
    // them.
    let column =
        |of: &[i16; PIXELS], x: usize| -> [i16; HEIGHT] { core::array::from_fn(|y| of[x * HEIGHT + y]) };
    let first = [column(food, 0), column(growth, 0)];
    let mut left = [column(food, WIDTH - 1), column(growth, WIDTH - 1)];
    for x in 0..WIDTH {
        let here = [column(food, x), column(growth, x)];
        let right = if x + 1 < WIDTH { [column(food, x + 1), column(growth, x + 1)] } else { first };
        for y in 0..HEIGHT {
            let (above, below) =
                (if y == 0 { HEIGHT - 1 } else { y - 1 }, if y == HEIGHT - 1 { 0 } else { y + 1 });
            let spread = |of: usize| {
                let at = |column: &[[i16; HEIGHT]; 2], y: usize| i32::from(column[of][y]);
                at(&left, y) + at(&right, y) + at(&here, above) + at(&here, below) - 4 * at(&here, y)
            };
            let (a, b) = (i32::from(here[0][y]), i32::from(here[1][y]));
            let eaten = (((a * b) >> 12) * b) >> 12;
            let i = x * HEIGHT + y;
            food[i] =
                (a + spread(0) * FOOD_SPREAD / 4096 - eaten + (4096 - a) * FEED / 4096).clamp(0, 4096) as i16;
            growth[i] = (b + spread(1) * GROWTH_SPREAD / 4096 + eaten - b * (FEED + KILL) / 4096)
                .clamp(0, 4096) as i16;
        }
        left = here;
    }
}
