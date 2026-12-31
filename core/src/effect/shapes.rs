//! Bodies in three and four dimensions.

use super::{HALF, MIDDLE_X, MIDDLE_Y, cycle, paint};
use crate::canvas::{BRIGHT, Canvas};
use crate::math::{self, ONE, cos, fixed, mul, sin};

/// A ring, drawn by sphere tracing: from each pixel a ray goes ahead by its
/// distance to the ring until it hits it. The radius of the ring is 1.
#[inline(never)]
pub(super) fn donut(canvas: &mut Canvas, now: u32) {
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
#[inline(never)]
pub(super) fn tesseract(canvas: &mut Canvas, now: u32) {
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
