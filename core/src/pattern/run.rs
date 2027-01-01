//! Runs the operators of a formula. `firmware/board/badge.ld` puts the whole
//! module into the RAM, because the badge spends most of its time here.

use core::cell::Cell;
use core::cmp::Ordering::{Equal, Greater, Less};

use super::{INPUTS, Instruction, MAX_CONSTANTS, MAX_STACK, Op, Pattern, VARIABLES};
use crate::canvas::{Canvas, FULL, HEIGHT, Levels, WIDTH};
use crate::font;
use crate::math::{self, ONE, whole};

/// The places of the values. Below `COLUMNS`, a place holds one number for the whole
/// column. From there on, a value takes `HEIGHT` places.
pub(super) const X: usize = 1;
pub(super) const CONSTANTS: usize = VARIABLES.len();
/// What is only calculated once for each picture.
pub(super) const FRAME: usize = CONSTANTS + MAX_CONSTANTS;
pub(super) const NUMBERS: usize = FRAME + 18;
pub(super) const COLUMNS: usize = NUMBERS + MAX_STACK;
pub(super) const Y: usize = COLUMNS + MAX_STACK * HEIGHT;
pub(super) const I: usize = Y + HEIGHT;
/// Columns that are only calculated once for each picture, because they do not depend on `x`.
pub(super) const ROWS: usize = I + HEIGHT;
pub(super) const ROWS_END: usize = ROWS + 3 * HEIGHT;
/// Where numbers are repeated for an operator that calculates a whole column.
const REPEATED: usize = ROWS_END;
const PLACES: usize = REPEATED + 2 * HEIGHT;

/// What a formula can read besides its variables.
pub(super) struct Sources<'a> {
    pub last: &'a Levels,
    pub name: &'a Levels,
    pub inputs: &'a [i32; INPUTS],
}

/// Cells, because an operator may write to a place that it also reads.
pub(super) type Values = [Cell<i32>; PLACES];

#[inline(always)]
pub(super) fn no_values() -> Values {
    [const { Cell::new(0) }; PLACES]
}

/// Calculates one picture. The values are outside, because a machine is copied on the
/// stack when it is made.
pub(super) struct Machine<'a> {
    pattern: &'a Pattern,
    sources: Sources<'a>,
    values: &'a Values,
    /// The number that `num` wrote last, and what it looks like.
    number: Cell<Option<i32>>,
    digits: Cell<[u8; WIDTH]>,
}

impl<'a> Machine<'a> {
    pub fn new(
        pattern: &'a Pattern,
        variables: [i32; VARIABLES.len()],
        sources: Sources<'a>,
        values: &'a Values,
    ) -> Self {
        let machine =
            Self { pattern, sources, values, number: Cell::new(None), digits: Cell::new([0; WIDTH]) };
        for (value, &number) in machine.values.iter().zip(variables.iter().chain(&pattern.constants)) {
            value.set(number);
        }
        for (y, value) in machine.values[Y..I].iter().enumerate() {
            value.set(whole(y));
        }
        machine.run(pattern.frame_ops());
        machine
    }

    /// Returns the result of the formula for one column.
    pub fn column(&self, x: usize) -> &[Cell<i32>] {
        self.values[X].set(whole(x));
        for (y, value) in self.values[I..ROWS].iter().enumerate() {
            value.set(whole(y * WIDTH + x));
        }
        self.run(self.pattern.column_ops());
        self.rows(self.pattern.result, HEIGHT, REPEATED)
    }

    #[inline(always)]
    fn rows(&self, place: u8, rows: usize, repeated: usize) -> &[Cell<i32>] {
        let place = usize::from(place);
        if rows == 1 || place >= COLUMNS {
            return &self.values[place..][..rows];
        }
        let value = self.values[place].get();
        let copies = &self.values[repeated..repeated + HEIGHT];
        copies.iter().for_each(|copy| copy.set(value));
        copies
    }

    fn run(&self, ops: &[Instruction]) {
        let mut condition = 0;
        let mut at = 0;
        while let Some(&Instruction { op, to, a, b }) = ops.get(at) {
            at += 1;
            let rows = if usize::from(to) < COLUMNS { 1 } else { HEIGHT };
            let result = &self.values[usize::from(to)..][..rows];
            if let Op::JumpIfFalse | Op::JumpIfTrue = op {
                if result.iter().all(|value| (value.get() != 0) == (op == Op::JumpIfTrue)) {
                    at = usize::from(b);
                }
            } else if op == Op::Condition {
                condition = a;
            } else {
                let a = self.rows(a, rows, REPEATED);
                let b = self.rows(b, rows, REPEATED + HEIGHT);
                if op == Op::Select {
                    for (y, result) in result.iter().enumerate() {
                        let row = if usize::from(condition) < COLUMNS { 0 } else { y };
                        let chosen = if self.values[usize::from(condition) + row].get() == 0 { b } else { a };
                        result.set(chosen[y].get());
                    }
                } else {
                    self.apply(op, result, a, b);
                }
            }
        }
    }

    #[inline(always)]
    fn apply(&self, op: Op, result: &[Cell<i32>], a: &[Cell<i32>], b: &[Cell<i32>]) {
        let each = Each { result, a, b };
        let Sources { last, name, inputs } = self.sources;
        match op {
            Op::Neg => each.set(|a, _| a.wrapping_neg()),
            Op::Not => each.set(|a, _| if a == 0 { ONE } else { 0 }),
            Op::Invert => each.set_bits(|a, _| !a),
            Op::Add => each.set(i32::wrapping_add),
            Op::Sub => each.set(i32::wrapping_sub),
            Op::Mul => each.set(math::mul),
            Op::Div => each.set(math::div),
            Op::DivBy => each.set(|a, reciprocal| math::div_by(a, reciprocal.cast_unsigned())),
            Op::Rem => each.set(|a, b| a.checked_rem(b).unwrap_or(0)),
            Op::Shl => each.set_bits(|a, b| a.wrapping_shl(b as u32)),
            Op::Shr => each.set_bits(|a, b| a.wrapping_shr(b as u32)),
            Op::BitAnd => each.set_bits(|a, b| a & b),
            Op::BitOr => each.set_bits(|a, b| a | b),
            Op::BitXor => each.set_bits(|a, b| a ^ b),
            // A single loop for all comparisons saves RAM.
            Op::Lt | Op::Le | Op::Gt | Op::Ge | Op::Eq | Op::Ne => {
                let is_true = match op {
                    Op::Lt => [Less; 2],
                    Op::Le => [Less, Equal],
                    Op::Gt => [Greater; 2],
                    Op::Ge => [Greater, Equal],
                    Op::Eq => [Equal; 2],
                    _ => [Less, Greater],
                };
                each.set(|a, b| if is_true.contains(&a.cmp(&b)) { ONE } else { 0 });
            }
            Op::LogicalAnd => each.set(|a, b| if a == 0 { 0 } else { b }),
            Op::LogicalOr => each.set(|a, b| if a == 0 { b } else { a }),
            Op::Sin => each.set(|a, _| math::sin(a)),
            Op::Cos => each.set(|a, _| math::cos(a)),
            Op::Abs => each.set(|a, _| a.wrapping_abs()),
            Op::Floor => each.set(|a, _| a & !0xffff),
            Op::Sqrt => each.set(|a, _| math::sqrt(a)),
            Op::Random => each.set(|a, _| (math::hash(a as u32) & 0xffff) as i32),
            Op::Input => each.set(|n, _| inputs.get((n >> 16) as usize).copied().unwrap_or(0)),
            Op::Hypot => each.set(math::hypot),
            Op::Atan2 => each.set(math::atan2),
            Op::Min => each.set(i32::min),
            Op::Max => each.set(i32::max),
            Op::Near => each.set(|x, y| neighbours(last, x, y)),
            Op::Last | Op::Name => {
                let picture = if op == Op::Last { last } else { name };
                // Mostly, all rows read the same column.
                let mut at = nearest(a[0].get());
                let mut column = picture.get(at as usize);
                each.set(|x, y| {
                    if nearest(x) != at {
                        at = nearest(x);
                        column = picture.get(at as usize);
                    }
                    column.and_then(|column| column.get(nearest(y) as usize)).map_or(0, |&level| value(level))
                });
            }
            Op::Number => {
                let number = a[0].get() >> 16;
                if self.number.replace(Some(number)) != Some(number) {
                    self.digits.set(font::number_columns(number));
                }
                let x = (self.values[X].get() >> 16) as usize;
                let pixels = u32::from(self.digits.as_array_of_cells()[x].get()) << 2;
                for (y, result) in result.iter().enumerate() {
                    result.set(if pixels >> y & 1 == 1 { ONE } else { 0 });
                }
            }
            Op::Select | Op::Condition | Op::JumpIfFalse | Op::JumpIfTrue => {}
        }
    }
}

struct Each<'a> {
    result: &'a [Cell<i32>],
    a: &'a [Cell<i32>],
    b: &'a [Cell<i32>],
}

impl Each<'_> {
    #[inline(always)]
    fn set(&self, mut f: impl FnMut(i32, i32) -> i32) {
        for ((result, a), b) in self.result.iter().zip(self.a).zip(self.b) {
            result.set(f(a.get(), b.get()));
        }
    }

    #[inline(always)]
    fn set_bits(&self, f: impl Fn(i32, i32) -> i32) {
        self.set(|a, b| f(a >> 16, b >> 16) << 16);
    }
}

impl Pattern {
    /// Replaces the picture on the canvas. `clock` is as in `Platform::clock`.
    #[inline(never)]
    pub fn draw(&self, canvas: &mut Canvas, millis: u32, clock: Option<u64>, inputs: &[i32; INPUTS]) {
        let sources = Sources { last: &canvas.last, name: &canvas.name, inputs };
        let values = no_values();
        let machine = Machine::new(self, self.variables(millis, clock), sources, &values);
        for (x, column) in canvas.columns.iter_mut().enumerate() {
            for (level, value) in column.iter_mut().zip(machine.column(x)) {
                *level = ((value.get().clamp(0, ONE) * i32::from(FULL) + ONE / 2) >> 16) as u8;
            }
        }
        canvas.last = canvas.columns;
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

/// The whole number closest to a value.
fn nearest(value: i32) -> i32 {
    value.wrapping_add(ONE / 2) >> 16
}

/// The sum of the eight pixels around the one closest to a position.
fn neighbours(picture: &Levels, x: i32, y: i32) -> i32 {
    let (x, y) = (nearest(x), nearest(y));
    let range = |middle: i32, end: usize| {
        let limit = |at: i32| at.clamp(0, end as i32) as usize;
        limit(middle - 1)..limit(middle + 2)
    };
    let rows = range(y, HEIGHT);
    let columns = picture[range(x, WIDTH)].iter();
    let sum: i32 = columns.flat_map(|column| &column[rows.clone()]).map(|&level| value(level)).sum();
    sum - pixel(picture, x, y)
}
