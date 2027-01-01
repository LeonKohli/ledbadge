//! Fixed-point arithmetic: `i32` with 16 fractional bits. The chip has no FPU.

pub const ONE: i32 = 1 << 16;
pub const HALF: i32 = ONE / 2;
pub const TAU: i32 = 411_775;

/// For constants only, because the chip would calculate with floats in software.
pub const fn fixed(value: f64) -> i32 {
    (value * ONE as f64) as i32
}

pub const fn whole(value: usize) -> i32 {
    (value as i32) << 16
}

pub fn mul(a: i32, b: i32) -> i32 {
    ((i64::from(a) * i64::from(b)) >> 16) as i32
}

/// Returns 0 for a division by 0, so that no pattern can stop the badge.
///
/// The chip can divide 32 bits, but 64 bits only in slow software. An `a` below 1 needs
/// one short division, and so does a whole `b`. If both are below 256, a long division
/// with 8 bits at a time needs two of them.
pub fn div(a: i32, b: i32) -> i32 {
    let (ua, ub) = (a.unsigned_abs(), b.unsigned_abs());
    let quotient = if b == 0 {
        0
    } else if ua < 1 << 16 {
        (ua << 16) / ub
    } else if ub & 0xffff == 0 {
        ua / (ub >> 16)
    } else if ua < 1 << 24 && ub < 1 << 24 {
        let first = ua << 8;
        let second = (first % ub) << 8;
        ((first / ub) << 8) + second / ub
    } else if ub < 1 << 24 {
        let first = (ua % ub) << 8;
        let second = (first % ub) << 8;
        ((ua / ub) << 16) + ((first / ub) << 8) + second / ub
    } else {
        ((u64::from(ua) << 16) / u64::from(ub)) as u32
    };
    if (a < 0) == (b < 0) { quotient as i32 } else { (quotient as i32).wrapping_neg() }
}

/// For `div_by`. `b` has to be greater than `ONE`, or the result does not fit.
pub const fn reciprocal(b: i32) -> u32 {
    (1_u64 << 48).div_ceil(b as u64) as u32
}

/// `div` without a division. At most, the last bit is too high, but never for a whole result.
pub fn div_by(a: i32, reciprocal: u32) -> i32 {
    let quotient = ((u64::from(a.unsigned_abs()) * u64::from(reciprocal)) >> 32) as i32;
    if a < 0 { -quotient } else { quotient }
}

/// Half a turn of the sine, as the other half only differs in the sign.
const STEPS: usize = 128;

static SINE: [u16; STEPS + 1] = {
    let mut table = [0; STEPS + 1];
    let mut i = 0;
    while i <= STEPS {
        let x = i as f64 * core::f64::consts::PI / STEPS as f64;
        let (mut term, mut sum, mut n) = (x, x, 1);
        while n < 14 {
            term *= -x * x / ((2 * n) * (2 * n + 1)) as f64;
            sum += term;
            n += 1;
        }
        // 1 does not fit into 16 bits, and saturates.
        table[i] = (sum * ONE as f64) as u16;
        i += 1;
    }
    table
};

pub fn sin(x: i32) -> i32 {
    // Steps of the table per 1.0, with 24 more fractional bits. Whole turns fall off
    // at the top.
    const SCALE: i64 = ((STEPS as i64) << 41) / TAU as i64;
    let position = ((i64::from(x) * SCALE) >> 24) as u32;
    let (i, part) = ((position >> 16) as usize % STEPS, (position & 0xffff) as i32);
    let (from, to) = (i32::from(SINE[i]), i32::from(SINE[i + 1]));
    let half = from + (((to - from) * part) >> 16);
    if position >> 16 & STEPS as u32 == 0 { half } else { -half }
}

pub fn cos(x: i32) -> i32 {
    sin(x.wrapping_add(TAU / 4))
}

/// The square roots of `i + 1/2` times 256, so that the middle of a step is exact.
static ROOTS: [u16; 256] = {
    let mut roots = [0; 256];
    let mut i = 0;
    while i < 256 {
        roots[i] = ((i as u32 * 2 + 1) << 15).isqrt() as u16;
        i += 1;
    }
    roots
};

/// The square root of a number below 65,536.
pub fn small_root(x: u32) -> u32 {
    let near = |shift: u32| u32::from(ROOTS[(x >> shift & 0xff) as usize]);
    let root = match x {
        0x1000.. => near(8) >> 4,
        0x100.. => near(4) >> 6,
        _ => near(0) >> 8,
    };
    match () {
        () if root * root > x => root - 1,
        () if (root + 1) * (root + 1) <= x => root + 1,
        () => root,
    }
}

/// The square root of a whole number. The upper 16 bits are exact.
fn root(x: u64) -> i32 {
    let (high, low) = ((x >> 32) as u32, x as u32);
    let mut part = if high == 0 { low } else { high };
    if part == 0 {
        return 0;
    }
    // Moves the first or second bit to the top, as an even shift halves for the root.
    // The chip has no instruction that counts zeros.
    let mut shift = 0;
    if part < 1 << 16 {
        (part, shift) = (part << 16, 16);
    }
    if part < 1 << 24 {
        (part, shift) = (part << 8, shift | 8);
    }
    if part < 1 << 28 {
        (part, shift) = (part << 4, shift | 4);
    }
    if part < 1 << 30 {
        (part, shift) = (part << 2, shift | 2);
    }
    if high != 0 && shift != 0 {
        part |= low.wrapping_shr(32 - shift);
    }
    // One step of Newton's method is at most 1 off.
    let mut root = u32::from(ROOTS[(part >> 24) as usize]) << 4;
    root = (root + part / root) / 2;
    if root > 0xffff || root * root > part {
        root -= 1;
    }
    if high == 0 { root.wrapping_shr(shift / 2) as i32 } else { root.wrapping_shl(16 - shift / 2) as i32 }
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
    let (ax, ay) = (x.unsigned_abs(), y.unsigned_abs());
    let (mut shorter, mut longer) = (ax.min(ay), ax.max(ay));
    if longer == 0 {
        return 0;
    }
    // Then one short division is enough.
    while longer >= 1 << 16 {
        (shorter, longer) = (shorter >> 4, longer >> 4);
    }
    let z = ((shorter << 16) / longer) as i32;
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
