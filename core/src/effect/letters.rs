//! Effects that move the pixels of the name.

use super::{HALF, MIDDLE_X, MIDDLE_Y, PIXELS, cycle, ease, paint};
use crate::canvas::{BRIGHT, Canvas, HEIGHT, WIDTH, level_of, light_of, sample_light, scale_light};
use crate::math::{self, ONE, cos, fixed, mul, sin};

#[inline(never)]
pub(super) fn ink(canvas: &mut Canvas, now: u32) {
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
#[inline(never)]
pub(super) fn spin(canvas: &mut Canvas, now: u32) {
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
                    *level = level_of(
                        scale_light(scale_light(BRIGHT, shade), cover)
                            + scale_light(light_of(*level), 256 - cover.min(256)),
                    );
                }
            }
        }
    }
}

/// The pixels fly off together and return to their places.
#[inline(never)]
pub(super) fn swarm(canvas: &mut Canvas, now: u32) {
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
        canvas.splat(place.0, place.1, light_of(level));
    }
}

#[inline(never)]
pub(super) fn flag(canvas: &mut Canvas, now: u32) {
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

/// Is 0 for the first 40 % of each period, when the name can be read, then goes
/// up to 1 and back.
fn come_and_go(now: u32, period: u32) -> i32 {
    let time = (now % period) as i32;
    let rest = period as i32 * 2 / 5;
    let ramp = |from: i32| ease((time - from) * (ONE / 1500));
    ramp(rest) - ramp(period as i32 - 1500)
}
