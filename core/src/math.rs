//! Fixed-point arithmetic: `i32` with 16 fractional bits. The chip has no FPU.

pub const ONE: i32 = 1 << 16;
pub const TAU: i32 = 411_775;

/// For constants only, because the chip would calculate with floats in software.
pub const fn fixed(value: f64) -> i32 {
    (value * ONE as f64) as i32
}

pub fn mul(a: i32, b: i32) -> i32 {
    ((i64::from(a) * i64::from(b)) >> 16) as i32
}

/// Returns 0 for a division by 0, so that no pattern can stop the badge.
///
/// The chip can divide 32 bits, but 64 bits only in slow software. A whole `b`
/// needs one short division. A `b` below 256 needs three of them, a long division
/// with 8 bits at a time.
pub fn div(a: i32, b: i32) -> i32 {
    let (ua, ub) = (a.unsigned_abs(), b.unsigned_abs());
    let quotient = if b == 0 {
        0
    } else if ub & 0xffff == 0 {
        ua / (ub >> 16)
    } else if ub < 1 << 24 {
        let first = (ua % ub) << 8;
        let second = (first % ub) << 8;
        ((ua / ub) << 16) + ((first / ub) << 8) + second / ub
    } else {
        ((u64::from(ua) << 16) / u64::from(ub)) as u32
    };
    if (a < 0) == (b < 0) { quotient as i32 } else { (quotient as i32).wrapping_neg() }
}

const STEPS: usize = 256;

static SINE: [i32; STEPS + 1] = {
    let mut table = [0; STEPS + 1];
    let mut i = 0;
    while i <= STEPS {
        let x = i as f64 * core::f64::consts::TAU / STEPS as f64;
        let x = if i > STEPS / 2 { x - core::f64::consts::TAU } else { x };
        let (mut term, mut sum, mut n) = (x, x, 1);
        while n < 14 {
            term *= -x * x / ((2 * n) * (2 * n + 1)) as f64;
            sum += term;
            n += 1;
        }
        table[i] = (sum * ONE as f64) as i32;
        i += 1;
    }
    table
};

pub fn sin(x: i32) -> i32 {
    // Steps of the table per 1.0, with 24 more fractional bits.
    const SCALE: u64 = ((STEPS as u64) << 40) / TAU as u64;
    let position = ((x.rem_euclid(TAU) as u64 * SCALE) >> 24) as u32;
    let (i, part) = ((position >> 16) as usize, (position & 0xffff) as i32);
    SINE[i] + (((SINE[i + 1] - SINE[i]) * part) >> 16)
}

pub fn cos(x: i32) -> i32 {
    sin(x.wrapping_add(TAU / 4))
}

/// The square root of a whole number. The upper 16 bits are exact.
fn root(x: u64) -> i32 {
    if x == 0 {
        return 0;
    }
    // An even number of bits, so that the first or second bit of `part` is set.
    let shift = (33 - x.leading_zeros() as i32) >> 1;
    let part = if shift < 0 { (x as u32) << (-2 * shift) } else { (x >> (2 * shift)) as u32 };
    // A line that is at most 3 % off, made exact by two steps of Newton's method.
    let mut root = 22_500 + (part >> 16) * 44 / 64;
    root = (root + part / root) / 2;
    root = (root + part / root) / 2;
    if root > 0xffff || root * root > part {
        root -= 1;
    }
    if shift < 0 { (root >> -shift) as i32 } else { (root << shift) as i32 }
}

pub fn sqrt(x: i32) -> i32 {
    if x <= 0 { 0 } else { root((x as u64) << 16) }
}

pub fn hypot(x: i32, y: i32) -> i32 {
    if x == 0 || y == 0 {
        return x.wrapping_abs() | y.wrapping_abs();
    }
    let square = |v: i32| {
        let v = u64::from(v.unsigned_abs());
        v * v
    };
    root(square(x) + square(y))
}

/// Accurate to about 0.005 radians.
pub fn atan2(y: i32, x: i32) -> i32 {
    const PI_4: i32 = TAU / 8;
    let (ax, ay) = (x.saturating_abs(), y.saturating_abs());
    if ax == 0 && ay == 0 {
        return 0;
    }
    let z = div(ax.min(ay), ax.max(ay));
    let mut angle = mul(z, PI_4 + mul(ONE - z, 16_035 + mul(z, 4_345)));
    if ay > ax {
        angle = TAU / 4 - angle;
    }
    if x < 0 {
        angle = TAU / 2 - angle;
    }
    if y < 0 { -angle } else { angle }
}

/// Maps a number to a repeatable random one.
pub fn hash(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x045d_9f3b);
    x ^= x >> 16;
    x = x.wrapping_mul(0x045d_9f3b);
    x ^ x >> 16
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(actual: i32, expected: f64, tolerance: f64) {
        let actual = f64::from(actual) / f64::from(ONE);
        assert!((actual - expected).abs() < tolerance, "{actual} is not {expected}");
    }

    #[test]
    fn matches_floating_point() {
        for i in -400..400 {
            let x = f64::from(i) / 17.0;
            let fixed = (x * f64::from(ONE)) as i32;
            close(sin(fixed), x.sin(), 0.001);
            close(cos(fixed), x.cos(), 0.001);
            close(sqrt(fixed), x.max(0.0).sqrt(), 0.001);
            for y in [-3.0, -0.5, 0.25, 9.0] {
                let y_fixed = (y * f64::from(ONE)) as i32;
                close(atan2(y_fixed, fixed), y.atan2(x), 0.006);
                close(hypot(y_fixed, fixed), y.hypot(x), 0.001);
                close(div(fixed, y_fixed), x / y, 0.001);
            }
        }
    }

    #[test]
    fn roots_are_exact() {
        let whole = |x: u64| root(x) as u64;
        for x in (0..70_000).chain((1 << 32) - 70_000..1 << 32) {
            assert_eq!(whole(x), x.isqrt(), "{x}");
        }
        for x in (0..1 << 32).step_by(65_521) {
            assert_eq!(whole(x), x.isqrt(), "{x}");
            assert_eq!(whole(x << 20) >> 10, x.isqrt(), "{x}");
        }
    }
}
