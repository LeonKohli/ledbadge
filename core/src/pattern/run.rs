//! Runs the operators of a formula. `firmware/board/badge.ld` puts the whole
//! module into the RAM, because the badge spends most of its time here.

use core::cmp::Ordering::{Equal, Greater, Less};

use super::{INPUTS, MAX_STACK, Op, Pattern, VARIABLES};
use crate::canvas::{Canvas, FULL, HEIGHT, Levels, WIDTH};
use crate::font;
use crate::math::{self, ONE};

/// The values of one column. If they are uniform, only the first row is
/// calculated and valid: most formulas have parts that do not depend on `y`.
#[derive(Clone, Copy)]
pub(super) struct Values {
    rows: [i32; HEIGHT],
    is_uniform: bool,
}

impl Values {
    pub const fn uniform(value: i32) -> Self {
        Self { rows: [value; HEIGHT], is_uniform: true }
    }

    pub fn rows(f: impl Fn(usize) -> i32) -> Self {
        Self { rows: core::array::from_fn(f), is_uniform: false }
    }

    pub fn set(&mut self, value: i32) {
        self.rows[0] = value;
        self.is_uniform = true;
    }

    /// Whether the values are true (not 0), or `None` if they are not all alike.
    fn truth(&self) -> Option<bool> {
        let first = self.rows[0] != 0;
        (self.is_uniform || self.rows.iter().all(|&value| (value != 0) == first)).then_some(first)
    }

    /// Fills all rows of uniform values.
    fn expand(&mut self) {
        if self.is_uniform {
            self.rows = [self.rows[0]; HEIGHT];
            self.is_uniform = false;
        }
    }
}

/// What a formula can read besides its variables.
pub(super) struct Sources<'a> {
    pub last: &'a Levels,
    pub name: &'a Levels,
    pub inputs: &'a [i32; INPUTS],
}

pub(super) const fn whole(value: usize) -> i32 {
    (value as i32) << 16
}

impl Pattern {
    /// Replaces the picture on the canvas. `clock` is as in `Platform::clock`.
    #[inline(never)]
    pub fn draw(&self, canvas: &mut Canvas, millis: u32, clock: Option<u64>, inputs: &[i32; INPUTS]) {
        let mut vars = self.variables(millis, clock);
        let sources = Sources { last: &canvas.last, name: &canvas.name, inputs };
        let mut stack = [Values::uniform(0); MAX_STACK + 1];
        for (x, column) in canvas.columns.iter_mut().enumerate() {
            vars[1].set(whole(x));
            vars[3] = Values::rows(|y| whole(y * WIDTH + x));
            let rows = self.run(&vars, &sources, &mut stack);
            for (level, &value) in column.iter_mut().zip(rows) {
                *level = ((value.clamp(0, ONE) * i32::from(FULL) + ONE / 2) >> 16) as u8;
            }
        }
        canvas.last = canvas.columns;
    }

    /// Returns the result for one column.
    ///
    /// The stack has one place more than the parser allows, because an operator
    /// with one argument also gets the place behind it.
    pub(super) fn run<'a>(
        &self,
        vars: &[Values; VARIABLES.len()],
        sources: &Sources,
        stack: &'a mut [Values; MAX_STACK + 1],
    ) -> &'a [i32; HEIGHT] {
        let mut top = 0;
        let mut at = 0;
        while let Some(&op) = self.ops[..self.len].get(at) {
            at += 1;
            let jumps_to = match op {
                Op::Const(index) => {
                    stack[top].set(self.constants[index as usize]);
                    top += 1;
                    continue;
                }
                Op::Var(index) => {
                    let value = &vars[index as usize];
                    if value.is_uniform {
                        stack[top].set(value.rows[0]);
                    } else {
                        stack[top] = *value;
                    }
                    top += 1;
                    continue;
                }
                Op::Number => {
                    let [number, x] = [&stack[top - 1], &vars[1]].map(|values| values.rows[0] >> 16);
                    let pixels = font::number_column(number, x);
                    stack[top - 1] = Values::rows(|y| if pixels >> y & 1 == 1 { ONE } else { 0 });
                    continue;
                }
                Op::JumpIfFalse(target) => (stack[top - 1].truth() == Some(false)).then_some(target),
                Op::JumpIfTrue(target) => (stack[top - 1].truth() == Some(true)).then_some(target),
                Op::JumpOverElse(target) => (stack[top - 2].truth() == Some(true)).then_some(target),
                _ => {
                    let arguments = op.arguments();
                    top -= arguments - 1;
                    let used = &mut stack[top - 1..][..arguments.max(2)];
                    let count = if used[..arguments].iter().all(|values| values.is_uniform) {
                        1
                    } else {
                        used[..arguments].iter_mut().for_each(Values::expand);
                        HEIGHT
                    };
                    if let [condition, yes, no] = used {
                        for ((value, &yes), &no) in
                            condition.rows.iter_mut().zip(&yes.rows).zip(&no.rows).take(count)
                        {
                            *value = if *value == 0 { no } else { yes };
                        }
                    } else if let [a, b] = used {
                        op.apply(&mut a.rows[..count], &b.rows, sources);
                    }
                    continue;
                }
            };
            if let Some(target) = jumps_to {
                // Whatever lies there stands in for the value that was skipped.
                // The operator that follows does not use it.
                stack[top].is_uniform = true;
                top += 1;
                at = usize::from(target);
            }
        }
        stack[0].expand();
        &stack[0].rows
    }
}

/// Maps a level from 0 to 255 to a value from 0 to exactly 1.
fn value(level: u8) -> i32 {
    i32::from(level) * 257 + i32::from(level >> 7)
}

/// Pixels outside the picture are dark.
fn pixel(picture: &Levels, x: i32, y: i32) -> i32 {
    let level = picture.get(x as usize).and_then(|column| column.get(y as usize));
    level.map_or(0, |&level| value(level))
}

/// The pixel closest to a position.
fn nearest(picture: &Levels, x: i32, y: i32) -> i32 {
    pixel(picture, x.wrapping_add(ONE / 2) >> 16, y.wrapping_add(ONE / 2) >> 16)
}

/// The sum of the eight pixels around the one closest to a position.
fn neighbours(picture: &Levels, x: i32, y: i32) -> i32 {
    let (x, y) = (x.wrapping_add(ONE / 2) >> 16, y.wrapping_add(ONE / 2) >> 16);
    let range = |middle: i32, end: usize| {
        let limit = |at: i32| at.clamp(0, end as i32) as usize;
        limit(middle - 1)..limit(middle + 2)
    };
    let rows = range(y, HEIGHT);
    let columns = picture[range(x, WIDTH)].iter();
    let sum: i32 = columns.flat_map(|column| &column[rows.clone()]).map(|&level| value(level)).sum();
    sum - pixel(picture, x, y)
}

impl Op {
    /// How many values the operator takes from the stack. A jump leaves the
    /// stack as it is, which counts as taking one and returning one.
    pub(super) fn arguments(self) -> usize {
        match self {
            Op::Const(_) | Op::Var(_) => 0,
            Op::Neg
            | Op::Not
            | Op::Invert
            | Op::Sin
            | Op::Cos
            | Op::Abs
            | Op::Floor
            | Op::Sqrt
            | Op::Random
            | Op::Number
            | Op::Input
            | Op::JumpIfFalse(_)
            | Op::JumpIfTrue(_)
            | Op::JumpOverElse(_) => 1,
            Op::Select => 3,
            _ => 2,
        }
    }

    /// Applies the operator to each row of `a` and `b`, and leaves the results in
    /// `a`.
    fn apply(self, a: &mut [i32], b: &[i32; HEIGHT], sources: &Sources) {
        fn each(a: &mut [i32], b: &[i32; HEIGHT], f: impl Fn(i32, i32) -> i32) {
            for (a, &b) in a.iter_mut().zip(b) {
                *a = f(*a, b);
            }
        }
        fn bits(a: &mut [i32], b: &[i32; HEIGHT], f: impl Fn(i32, i32) -> i32) {
            each(a, b, |a, b| f(a >> 16, b >> 16) << 16);
        }
        match self {
            Op::Neg => each(a, b, |a, _| a.wrapping_neg()),
            Op::Not => each(a, b, |a, _| if a == 0 { ONE } else { 0 }),
            Op::Invert => bits(a, b, |a, _| !a),
            Op::Add => each(a, b, i32::wrapping_add),
            Op::Sub => each(a, b, i32::wrapping_sub),
            Op::Mul => each(a, b, math::mul),
            Op::Div => each(a, b, math::div),
            Op::Rem => each(a, b, |a, b| a.checked_rem(b).unwrap_or(0)),
            Op::Shl => bits(a, b, |a, b| a.wrapping_shl(b as u32)),
            Op::Shr => bits(a, b, |a, b| a.wrapping_shr(b as u32)),
            Op::BitAnd => bits(a, b, |a, b| a & b),
            Op::BitOr => bits(a, b, |a, b| a | b),
            Op::BitXor => bits(a, b, |a, b| a ^ b),
            // A single loop for all comparisons saves RAM.
            Op::Lt | Op::Le | Op::Gt | Op::Ge | Op::Eq | Op::Ne => {
                let is_true = match self {
                    Op::Lt => [Less; 2],
                    Op::Le => [Less, Equal],
                    Op::Gt => [Greater; 2],
                    Op::Ge => [Greater, Equal],
                    Op::Eq => [Equal; 2],
                    _ => [Less, Greater],
                };
                each(a, b, |a, b| if is_true.contains(&a.cmp(&b)) { ONE } else { 0 });
            }
            Op::LogicalAnd => each(a, b, |a, b| if a == 0 { 0 } else { b }),
            Op::LogicalOr => each(a, b, |a, b| if a == 0 { b } else { a }),
            Op::Sin => each(a, b, |a, _| math::sin(a)),
            Op::Cos => each(a, b, |a, _| math::cos(a)),
            Op::Abs => each(a, b, |a, _| a.wrapping_abs()),
            Op::Floor => each(a, b, |a, _| a & !0xffff),
            Op::Sqrt => each(a, b, |a, _| math::sqrt(a)),
            Op::Random => each(a, b, |a, _| (math::hash(a as u32) & 0xffff) as i32),
            Op::Input => each(a, b, |n, _| sources.inputs.get((n >> 16) as usize).copied().unwrap_or(0)),
            Op::Hypot => each(a, b, math::hypot),
            Op::Atan2 => each(a, b, math::atan2),
            Op::Min => each(a, b, i32::min),
            Op::Max => each(a, b, i32::max),
            Op::Near => each(a, b, |x, y| neighbours(sources.last, x, y)),
            Op::Last | Op::Name => {
                let picture = if self == Op::Last { sources.last } else { sources.name };
                each(a, b, |x, y| nearest(picture, x, y));
            }
            Op::Const(_)
            | Op::Var(_)
            | Op::JumpIfFalse(_)
            | Op::JumpIfTrue(_)
            | Op::JumpOverElse(_)
            | Op::Number
            | Op::Select => {}
        }
    }
}
