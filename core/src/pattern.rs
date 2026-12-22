//! Patterns are formulas in the style of tixy.land: the badge calculates the
//! formula for every pixel, and the result from 0 to 1 is its brightness.
//!
//! The variables are `t` for the seconds, `x` for the column, `y` for the row,
//! `i` for the number of the pixel, and `h`, `m` and `s` for the time of day.
//! `last(x,y)` is a pixel of the last frame, `near(x,y)` the sum of its eight
//! neighbours, and `name(x,y)` a pixel of the name. A title can come first, as in
//! `Fire: y/10`.
//!
//! The parser turns a formula into operators for a stack machine, which `run.rs`
//! runs on a whole column at once.

mod run;

/// The longest formula, including its title.
pub const MAX_SOURCE_BYTES: usize = 160;
const MAX_OPS: usize = 128;
const MAX_CONSTANTS: usize = 24;
const MAX_STACK: usize = 12;
/// Keeps the recursion of the parser within the small stack.
const MAX_NESTING: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Error {
    /// The byte at which the formula is wrong.
    Unexpected(usize),
    /// Too many operators or constants, or too deeply nested.
    TooLong,
}

#[derive(Clone, Copy, PartialEq)]
enum Op {
    /// Holds an index into `Pattern::constants`.
    Const(u8),
    /// Holds an index into `VARIABLES`.
    Var(u8),
    Neg,
    Not,
    Invert,
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Shl,
    Shr,
    BitAnd,
    BitOr,
    BitXor,
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
    LogicalAnd,
    LogicalOr,
    /// `a ? b : c`.
    Select,
    /// Jumps to an operator if the condition is false in the whole column. What it
    /// skips would not change the result.
    JumpIfFalse(u8),
    JumpIfTrue(u8),
    /// Stands between `b` and `c` of a `Select`, and jumps over `c` if the whole
    /// column takes `b`.
    JumpOverElse(u8),
    Sin,
    Cos,
    Abs,
    Floor,
    Sqrt,
    Random,
    Hypot,
    Atan2,
    Min,
    Max,
    Last,
    Near,
    Name,
}

const SIGNS: [(&str, Op); 3] = [("-", Op::Neg), ("!", Op::Not), ("~", Op::Invert)];

/// The precedence of `a ? b : c`, below every operator.
const CONDITIONAL: u8 = 0;
/// The precedence of a sign, above every operator.
const SIGN: u8 = 11;

/// Each operator with its precedence, as in JavaScript. The first match counts,
/// so `<=` has to come before `<`.
const BINARY: [(&str, u8, Op); 18] = [
    ("||", 1, Op::LogicalOr),
    ("&&", 2, Op::LogicalAnd),
    ("==", 6, Op::Eq),
    ("!=", 6, Op::Ne),
    ("<<", 8, Op::Shl),
    (">>", 8, Op::Shr),
    ("<=", 7, Op::Le),
    (">=", 7, Op::Ge),
    ("|", 3, Op::BitOr),
    ("^", 4, Op::BitXor),
    ("&", 5, Op::BitAnd),
    ("<", 7, Op::Lt),
    (">", 7, Op::Gt),
    ("+", 9, Op::Add),
    ("-", 9, Op::Sub),
    ("*", 10, Op::Mul),
    ("/", 10, Op::Div),
    ("%", 10, Op::Rem),
];

/// Each function with the number of its arguments.
const FUNCTIONS: [(&str, usize, Op); 13] = [
    ("sin", 1, Op::Sin),
    ("cos", 1, Op::Cos),
    ("abs", 1, Op::Abs),
    ("floor", 1, Op::Floor),
    ("sqrt", 1, Op::Sqrt),
    ("random", 1, Op::Random),
    ("hypot", 2, Op::Hypot),
    ("atan2", 2, Op::Atan2),
    ("min", 2, Op::Min),
    ("max", 2, Op::Max),
    ("last", 2, Op::Last),
    ("near", 2, Op::Near),
    ("name", 2, Op::Name),
];

const VARIABLES: [&str; 7] = ["t", "x", "y", "i", "h", "m", "s"];

pub struct Pattern {
    ops: [Op; MAX_OPS],
    len: usize,
    constants: [i32; MAX_CONSTANTS],
    constants_len: usize,
}

/// Returns the title of a formula, if it has one, and where the formula itself
/// starts. A `:` after a `?` belongs to the formula.
pub fn title(line: &str) -> (Option<&str>, usize) {
    match line.split_once(':') {
        Some((title, _)) if !title.contains('?') => (Some(title), title.len() + 1),
        _ => (None, 0),
    }
}

impl Pattern {
    /// An empty pattern, which draws nothing.
    pub const fn new() -> Self {
        Self { ops: [Op::Const(0); MAX_OPS], len: 0, constants: [0; MAX_CONSTANTS], constants_len: 0 }
    }

    /// Replaces this pattern by the formula, or by the empty pattern if the
    /// formula is wrong. It works in place because the stack is too small for
    /// copies.
    pub fn parse(&mut self, source: &str) -> Result<(), Error> {
        (self.len, self.constants_len) = (0, 0);
        let mut parser = Parser { source, at: title(source).1, depth: 0, nesting: 0, out: self };
        let result = parser.formula();
        if result.is_err() {
            self.len = 0;
        }
        result
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn uses_name(&self) -> bool {
        self.ops[..self.len].contains(&Op::Name)
    }
}

struct Parser<'a> {
    source: &'a str,
    at: usize,
    /// How many values the operators so far leave on the stack.
    depth: usize,
    nesting: usize,
    out: &'a mut Pattern,
}

impl Parser<'_> {
    fn rest(&self) -> &str {
        self.source.get(self.at..).unwrap_or("")
    }

    fn skip_space(&mut self) {
        self.at += self.rest().len() - self.rest().trim_start().len();
    }

    fn take(&mut self, token: &str) -> bool {
        self.skip_space();
        let found = self.rest().starts_with(token);
        if found {
            self.at += token.len();
        }
        found
    }

    fn expect(&mut self, token: &str) -> Result<(), Error> {
        if self.take(token) { Ok(()) } else { Err(Error::Unexpected(self.at)) }
    }

    fn emit(&mut self, op: Op) -> Result<(), Error> {
        self.depth = self.depth + 1 - op.arguments();
        if self.out.len == MAX_OPS || self.depth > MAX_STACK {
            return Err(Error::TooLong);
        }
        self.out.ops[self.out.len] = op;
        self.out.len += 1;
        Ok(())
    }

    /// Emits a jump and returns its index for `patch_jump`.
    fn emit_jump(&mut self, op: fn(u8) -> Op) -> Result<usize, Error> {
        self.emit(op(0))?;
        Ok(self.out.len - 1)
    }

    /// Lets the jump at `index` go to the operator that is emitted next.
    fn patch_jump(&mut self, index: usize) {
        if let Op::JumpIfFalse(target) | Op::JumpIfTrue(target) | Op::JumpOverElse(target) =
            &mut self.out.ops[index]
        {
            *target = self.out.len as u8;
        }
    }

    /// Returns the index of a constant, and stores it if it is new.
    fn constant(&mut self, value: i32) -> Result<u8, Error> {
        let used = self.out.constants_len;
        let index = self.out.constants[..used].iter().position(|&known| known == value).unwrap_or(used);
        *self.out.constants.get_mut(index).ok_or(Error::TooLong)? = value;
        self.out.constants_len = used.max(index + 1);
        Ok(index as u8)
    }

    fn formula(&mut self) -> Result<(), Error> {
        self.expression(CONDITIONAL)?;
        self.skip_space();
        if self.at < self.source.len() { Err(Error::Unexpected(self.at)) } else { Ok(()) }
    }

    /// Parses up to an operator with a precedence below `lowest` (precedence
    /// climbing). `operator` and `operand` are not inlined here, or their
    /// variables would take up stack at every level of the recursion.
    fn expression(&mut self, lowest: u8) -> Result<(), Error> {
        self.nesting += 1;
        if self.nesting > MAX_NESTING {
            return Err(Error::TooLong);
        }
        if let Some(&(_, sign)) = SIGNS.iter().find(|(token, _)| self.take(token)) {
            self.expression(SIGN)?;
            self.emit(sign)?;
        } else if let Some((arguments, function)) = self.operand()? {
            for argument in 0..arguments {
                self.expect(if argument == 0 { "(" } else { "," })?;
                self.expression(CONDITIONAL)?;
            }
            self.expect(")")?;
            if let Some(op) = function {
                self.emit(op)?;
            }
        }
        while let Some((precedence, op)) = self.operator(lowest) {
            let jump = match op {
                Op::LogicalAnd => Some(self.emit_jump(Op::JumpIfFalse)?),
                Op::LogicalOr => Some(self.emit_jump(Op::JumpIfTrue)?),
                _ => None,
            };
            self.expression(precedence + 1)?;
            if let Some(jump) = jump {
                self.patch_jump(jump);
            }
            self.emit(op)?;
        }
        if lowest == CONDITIONAL && self.take("?") {
            let to_else = self.emit_jump(Op::JumpIfFalse)?;
            self.expression(CONDITIONAL)?;
            self.expect(":")?;
            let to_end = self.emit_jump(Op::JumpOverElse)?;
            self.patch_jump(to_else);
            self.expression(CONDITIONAL)?;
            self.patch_jump(to_end);
            self.emit(Op::Select)?;
        }
        self.nesting -= 1;
        Ok(())
    }

    #[inline(never)]
    fn operator(&mut self, lowest: u8) -> Option<(u8, Op)> {
        self.skip_space();
        let rest = self.rest();
        let &(token, precedence, op) = BINARY.iter().find(|(token, ..)| rest.starts_with(token))?;
        if precedence < lowest {
            return None;
        }
        self.at += token.len();
        Some((precedence, op))
    }

    /// Emits a number or a variable. In front of a bracket it returns how many
    /// expressions the brackets hold, and the function they belong to, if any.
    #[inline(never)]
    fn operand(&mut self) -> Result<Option<(usize, Option<Op>)>, Error> {
        self.skip_space();
        if self.rest().starts_with('(') {
            return Ok(Some((1, None)));
        }
        let start = self.at;
        let word = |c: char| c.is_ascii_alphanumeric() || c == '.';
        let end = self.rest().find(|c| !word(c)).unwrap_or(self.rest().len());
        let token = self.source.get(start..start + end).unwrap_or("");
        self.at += end;
        if let Some(value) = number(token) {
            let index = self.constant(value)?;
            self.emit(Op::Const(index))?;
        } else if let Some(index) = VARIABLES.iter().position(|&name| name == token) {
            self.emit(Op::Var(index as u8))?;
        } else if let Some(&(_, arguments, op)) = FUNCTIONS.iter().find(|(name, ..)| *name == token) {
            return Ok(Some((arguments, Some(op))));
        } else {
            return Err(Error::Unexpected(start));
        }
        Ok(None)
    }
}

fn number(token: &str) -> Option<i32> {
    let (whole, part) = token.split_once('.').unwrap_or((token, ""));
    if whole.is_empty() && part.is_empty() {
        return None;
    }
    let whole = if whole.is_empty() { 0 } else { whole.parse::<u16>().ok()? };
    let (mut fraction, mut scale) = (0u64, 1u64);
    for digit in part.bytes().take(6) {
        fraction = fraction * 10 + u64::from((digit as char).to_digit(10)?);
        scale *= 10;
    }
    let value = (u64::from(whole) << 16) + (fraction << 16) / scale;
    i32::try_from(value).ok()
}

#[cfg(test)]
mod tests {
    use super::run::{Pictures, Values};
    use super::*;
    use crate::canvas::{FULL, HEIGHT, WIDTH};
    use crate::math::ONE;

    fn value(source: &str) -> f64 {
        let vars = [2, 3, 4, 5, 6, 7, 8].map(|v| Values::uniform(v << 16));
        let mut last = [[0; HEIGHT]; WIDTH];
        last[3][4] = FULL;
        last[4][4] = FULL;
        let pictures = Pictures { last: &last, name: &last };
        let mut stack = [Values::uniform(0); MAX_STACK + 1];
        let mut pattern = Pattern::new();
        pattern.parse(source).unwrap();
        f64::from(pattern.run(&vars, &pictures, &mut stack)[0]) / f64::from(ONE)
    }

    #[test]
    fn evaluates_like_javascript() {
        for (source, expected) in [
            ("1+2*3", 7.0),
            ("(1+2)*3", 9.0),
            ("10-3-2", 5.0),
            ("-x*2", -6.0),
            ("1.5/.5", 3.0),
            ("7%4", 3.0),
            ("x>2&&y<5", 1.0),
            ("x==3?y:t", 4.0),
            ("x==4?y:x==3?9:t", 9.0),
            ("5&3|8", 9.0),
            ("1<<3", 8.0),
            ("!x", 0.0),
            ("min(x,y)+max(t,i)", 8.0),
            ("floor(-1.5)", -2.0),
            ("hypot(x,y)", 5.0),
            ("1/0", 0.0),
            ("last(x,y)+last(x-9,y)", 1.0),
            ("near(x,y)", 1.0),
            ("name(x+.6,y-.4)", 1.0),
            ("Title: x==3?y:t", 4.0),
        ] {
            assert_eq!(value(source), expected, "{source}");
        }
    }

    #[test]
    fn reports_where_a_formula_is_wrong() {
        for (source, at) in [("", 0), ("1+", 2), ("sin(x", 5), ("foo(1)", 0), ("1 2", 2), ("ü", 0)] {
            assert_eq!(Pattern::new().parse(source), Err(Error::Unexpected(at)), "{source}");
        }
    }

    #[test]
    fn a_sign_works_on_a_full_stack() {
        assert_eq!(value("1||1&&1|1^1&1==1<1<<1+1*(1==-1)"), 1.0);
    }

    #[test]
    fn refuses_what_would_not_fit() {
        let deep = "(".repeat(40) + "1" + &")".repeat(40);
        let chain = "0?1:".repeat(20) + "1";
        let long = "1+".repeat(70) + "1";
        for source in [deep, chain, long] {
            assert_eq!(Pattern::new().parse(&source), Err(Error::TooLong));
        }
    }
}
