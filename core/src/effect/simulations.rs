//! Effects that calculate each step from the last one.

use super::{Effect, PIXELS, ease, is_lit};
use crate::canvas::{BRIGHT, Canvas, HEIGHT, WIDTH, level_of, light_of, sample_light, scale_light};
use crate::math::{self, ONE};

impl Effect {
    /// The letters crumble, and every grain of sand returns to its place.
    ///
    /// The memory holds for each pixel the index of the grain's own place, or
    /// `EMPTY`.
    #[inline(never)]
    pub(super) fn sand(&mut self, canvas: &mut Canvas, now: u32) {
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
            let level = canvas.name[home / HEIGHT][home % HEIGHT].max(96);
            let between =
                |from: usize, to: usize| ((from as i32) << 16) + (to as i32 - from as i32) * progress;
            let (x, y) = (between(at / HEIGHT, home / HEIGHT), between(at % HEIGHT, home % HEIGHT));
            canvas.splat(x, y, light_of(level));
        }
    }

    /// Drops fall on the name, and their waves bend it. The memory holds the height
    /// of the water now and one step before.
    #[inline(never)]
    pub(super) fn water(&mut self, canvas: &mut Canvas, now: u32) {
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
    #[inline(never)]
    pub(super) fn coral(&mut self, canvas: &mut Canvas, now: u32) {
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
            *level = level_of(scale_light(grown, coral) + scale_light(light_of(*level), 256 - coral));
        }
    }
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
    let mut saved = [[[0; HEIGHT]; 2]; 2];
    let mut first = [[0; HEIGHT]; 2];
    let last = (WIDTH - 1) * HEIGHT..;
    for (of, amounts) in [&*food, &*growth].into_iter().enumerate() {
        first[of].copy_from_slice(&amounts[..HEIGHT]);
        saved[1][of].copy_from_slice(&amounts[last.clone()]);
    }
    for x in 0..WIDTH {
        let at = x * HEIGHT;
        saved[x % 2][0].copy_from_slice(&food[at..at + HEIGHT]);
        saved[x % 2][1].copy_from_slice(&growth[at..at + HEIGHT]);
        let (here, left) = (&saved[x % 2], &saved[(x + 1) % 2]);
        for y in 0..HEIGHT {
            let (above, below) =
                (if y == 0 { HEIGHT - 1 } else { y - 1 }, if y == HEIGHT - 1 { 0 } else { y + 1 });
            let spread = |of: usize, amounts: &[i16; PIXELS]| {
                let right = *amounts.get(at + HEIGHT + y).unwrap_or(&first[of][y]);
                let here = &here[of];
                i32::from(left[of][y]) + i32::from(right) + i32::from(here[above]) + i32::from(here[below])
                    - 4 * i32::from(here[y])
            };
            let (a, b) = (i32::from(here[0][y]), i32::from(here[1][y]));
            let eaten = (((a * b) >> 12) * b) >> 12;
            let (spread_a, spread_b) = (spread(0, food), spread(1, growth));
            food[at + y] =
                (a + spread_a * FOOD_SPREAD / 4096 - eaten + (4096 - a) * FEED / 4096).clamp(0, 4096) as i16;
            growth[at + y] = (b + spread_b * GROWTH_SPREAD / 4096 + eaten - b * (FEED + KILL) / 4096)
                .clamp(0, 4096) as i16;
        }
    }
}
