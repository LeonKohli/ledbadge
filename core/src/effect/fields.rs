//! Pictures that are a function of the place, and the Lorenz attractor.

use super::{HALF, MIDDLE_X, MIDDLE_Y, cycle, paint};
use crate::canvas::{BRIGHT, Canvas, HEIGHT, WIDTH, level_of, scale_light};
use crate::math::{self, ONE, cos, fixed, mul, sin};

#[inline(never)]
pub(super) fn lava(canvas: &mut Canvas, now: u32) {
    let (slow, fast) = (cycle(now, 9000), cycle(now, 5000));
    // The middle of each drop in sixteenths of a pixel, and its size.
    let drops: [(i32, i32, u32); 7] = core::array::from_fn(|i| {
        let offset = i as i32 * const { fixed(2.4) };
        let x = 4 * ONE + i as i32 * 6 * ONE + 4 * sin(slow + 2 * offset);
        let y = MIDDLE_Y - HALF + 6 * sin(if i % 2 == 0 { slow } else { fast } + offset);
        (x >> 12, y >> 12, [90, 130, 160, 110, 150, 100, 140][i] << 12)
    });
    for (x, column) in canvas.columns.iter_mut().enumerate() {
        let mut heats = [0; HEIGHT];
        for &(drop_x, drop_y, size) in &drops {
            let dx = ((x as i32) << 4) - drop_x;
            let across = (dx * dx + 256) as u32;
            let mut dy = -drop_y;
            for heat in &mut heats {
                *heat += size / (across + (dy * dy) as u32);
                dy += 16;
            }
        }
        for (level, heat) in column.iter_mut().zip(heats) {
            // The edge of a drop is where the heat goes from 190 to 254.
            let edge = (heat.max(190) - 190).min(64) * 4;
            *level = level_of(scale_light(18_000 + 40 * heat.min(1000), edge));
        }
    }
}

#[inline(never)]
pub(super) fn julia(canvas: &mut Canvas, now: u32) {
    let angle = const { fixed(2.35) } + sin(cycle(now, 10_000)) * 4 / 5;
    let (cx, cy) = (mul(const { fixed(0.7885) }, cos(angle)), mul(const { fixed(0.7885) }, sin(angle)));
    let place = |i: usize, middle: i32| (((i as i32) << 16) - middle + HALF) / 13;
    // A turn by 180 degrees leaves the picture as it is.
    for x in 0..WIDTH / 2 {
        for y in 0..HEIGHT {
            let steps = escape(place(x, MIDDLE_X), place(y, MIDDLE_Y), cx, cy);
            // Points next to the set take the most steps and glow.
            let level = if steps == MAX_STEPS << 8 {
                0
            } else {
                let light = (steps * 255 / (15 << 8)).pow(2).min(BRIGHT);
                level_of(light * light / BRIGHT)
            };
            canvas.columns[x][y] = level;
            canvas.columns[WIDTH - 1 - x][HEIGHT - 1 - y] = level;
        }
    }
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

#[inline(never)]
pub(super) fn tunnel(canvas: &mut Canvas, now: u32) {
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

/// The Lorenz attractor. The memory keeps the point where it has got to.
#[inline(never)]
pub(super) fn chaos(canvas: &mut Canvas, _now: u32) {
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
