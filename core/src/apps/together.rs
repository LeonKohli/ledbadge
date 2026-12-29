//! Badges side by side show one long picture.
//!
//! Nothing of the picture is sent. All badges draw it from the same clock, and each
//! shows the part at its own place. There is no leader: whoever hears a clock that
//! is ahead takes it over, so the badge that has been here longest sets the time.
//! The places follow the order in which the badges joined, from left to right.

use super::{App, Context, Press, Screen};
use crate::canvas::{Canvas, FULL, HEIGHT, WIDTH, scale_light};
use crate::effect::cycle;
use crate::math::{ONE, fixed, hypot, mul, sin};
use crate::platform::Beacon;

/// From one badge to the next, with the gap between two panels.
const STRIDE: i32 = WIDTH as i32 + 8;
const MAX_OTHERS: usize = 11;
/// Badges whose clocks differ by more are not in one row yet.
const IN_STEP_MILLIS: i32 = 50;
/// Two readings of the same clock can differ by this much, because both are
/// rounded. Following such a difference would make all clocks run too fast.
const ROUNDING_MILLIS: i32 = 1;
const FORGET_MILLIS: u32 = 3000;
const TURN_MILLIS: u32 = 20_000;
/// The light of a fully lit pixel.
const BRIGHT: u32 = FULL as u32 * FULL as u32;

/// What a badge tells about itself, in the time of the common clock.
#[derive(Clone, Copy)]
struct Member {
    joined_at: u32,
    /// When it sent its last wave through the row.
    waved_at: u32,
}

impl Member {
    fn is_left_of(self, other: Self) -> bool {
        self.joined_at.wrapping_sub(other.joined_at).cast_signed() < 0
    }

    fn to_bytes(self) -> [u8; 8] {
        (u64::from(self.waved_at) << 32 | u64::from(self.joined_at)).to_le_bytes()
    }

    fn from_bytes(bytes: [u8; 8]) -> Self {
        let both = u64::from_le_bytes(bytes);
        Self { joined_at: both as u32, waved_at: (both >> 32) as u32 }
    }
}

#[derive(Clone, Copy)]
struct Other {
    address: [u8; 6],
    heard_at: u32,
    member: Member,
}

pub struct Together {
    /// The common clock minus the badge's own.
    ahead: u32,
    /// `None` until the next frame, which gives the badge the place at the right end.
    own: Option<Member>,
    others: [Option<Other>; MAX_OTHERS],
}

impl Together {
    pub fn new(now: u32) -> Self {
        Self { ahead: now.wrapping_neg(), own: None, others: [None; MAX_OTHERS] }
    }

    fn members(&self) -> impl Iterator<Item = Member> {
        self.others.iter().flatten().map(|other| other.member).chain(self.own)
    }

    /// Where the panel of a badge begins in the picture.
    fn left_edge(&self, member: Member) -> i32 {
        self.members().filter(|other| other.is_left_of(member)).count() as i32 * STRIDE
    }
}

impl App for Together {
    fn draw(&mut self, context: &mut Context) {
        // The radio cannot send beacons during a connection.
        if context.settings.is_bluetooth_off || context.is_phone_connected {
            let text = if context.settings.is_bluetooth_off { "BT off" } else { "In use" };
            context.canvas.text_centered(text, 2, FULL);
            return;
        }
        let time = context.now.wrapping_add(self.ahead);
        for other in &mut self.others {
            other.take_if(|other| context.now.wrapping_sub(other.heard_at) > FORGET_MILLIS);
        }
        let own = *self.own.get_or_insert_with(|| {
            // Badges that hear the same beacon can join in the same frame.
            let joined_at = time.wrapping_add((context.platform.random() >> 8) % 20);
            Member { joined_at, waved_at: time }
        });
        context.platform.set_beacon(Beacon { time, data: own.to_bytes() });

        let badges = self.members().count() as i32;
        let left = self.left_edge(own);
        let canvas = &mut *context.canvas;
        match time / TURN_MILLIS % 3 {
            0 => comet(canvas, time, left, badges),
            1 => train(canvas, time, left, badges),
            _ => sea(canvas, time, left),
        }
        for member in self.members() {
            wave(canvas, time.wrapping_sub(member.waved_at), self.left_edge(member) - left);
        }
    }

    /// Top: send a wave through the row. Side: go to its right end.
    fn press(&mut self, context: &mut Context, press: Press) -> Option<Screen> {
        if press == Press::Side {
            self.own = None;
        } else if let Some(own) = &mut self.own {
            own.waved_at = context.now.wrapping_add(self.ahead);
        }
        None
    }

    fn heard_beacon(&mut self, now: u32, address: [u8; 6], beacon: Beacon) {
        let difference = beacon.time.wrapping_sub(now.wrapping_add(self.ahead)).cast_signed();
        if difference < -IN_STEP_MILLIS {
            // The other badge will take over the clock of this one.
            return;
        }
        if difference > ROUNDING_MILLIS {
            self.ahead = self.ahead.wrapping_add_signed(difference);
        }
        let member = Member::from_bytes(beacon.data);
        if difference > IN_STEP_MILLIS {
            (self.own, self.others) = (None, [None; MAX_OTHERS]);
        } else if self.own.is_some_and(|own| own.joined_at == member.joined_at) {
            self.own = None;
        }
        let place = |wanted: Option<[u8; 6]>| {
            self.others.iter().position(|other| other.map(|other| other.address) == wanted)
        };
        if let Some(place) = place(Some(address)).or_else(|| place(None)) {
            self.others[place] = Some(Other { address, heard_at: now, member });
        }
    }
}

/// Flies from one end of the row to the other and back.
fn comet(canvas: &mut Canvas, time: u32, left: i32, badges: i32) {
    const COLUMN_MILLIS: i32 = 12;
    const TAIL: u32 = 48;
    let way = ((badges - 1) * STRIDE + WIDTH as i32 - 1) * COLUMN_MILLIS;
    for i in (0..TAIL).rev() {
        let time = time.wrapping_sub(i * 10);
        let gone = (time % (2 * way) as u32) as i32;
        let x = gone.min(2 * way - gone) * (ONE / COLUMN_MILLIS) - left * ONE;
        let y = 5 * ONE + sin(cycle(time, 1700)) * 4;
        canvas.splat(x, y, BRIGHT / 5 * (TAIL - i) / TAIL);
        if i == 0 {
            for (dx, dy) in [(0, 0), (ONE, 0), (-ONE, 0), (0, ONE), (0, -ONE)] {
                canvas.splat(x + dx, y + dy, BRIGHT / 2);
            }
        }
    }
}

const CAR: usize = 18;
/// `#` is bright and `+` dim.
type Car = [&'static [u8; CAR]; 9];
static ENGINE: Car = [
    b"............###...",
    b"#######......#....",
    b".#...#..##...#....",
    b".#...#.####.###...",
    b".################.",
    b".#################",
    b".#################",
    b"+#################",
    b"..+##+..+##+.+##+.",
];
static WAGON: Car = [
    b"..................",
    b"..................",
    b".################.",
    b".#..##..##..##..#.",
    b".#..##..##..##..#.",
    b".################.",
    b".################.",
    b"+################+",
    b"..+##+......+##+..",
];

/// Passes through the row with a wagon for each badge.
fn train(canvas: &mut Canvas, time: u32, left: i32, badges: i32) {
    const COLUMN_MILLIS: u32 = 20;
    /// Columns behind the front of the engine.
    const CHIMNEY: i32 = 4;
    const PUFFS: i32 = 7;
    const PUFF_DISTANCE: i32 = 9;
    const SMOKE: i32 = PUFFS * PUFF_DISTANCE;
    let length = (badges + 1) * CAR as i32;
    let way = badges * STRIDE + length + 20;
    let gone = (time / COLUMN_MILLIS % way as u32) as i32;
    let front = gone - left;
    for x in 0..WIDTH as i32 {
        let is_sleeper = (x + left) % 4 == 0;
        canvas.set(x, HEIGHT as i32 - 1, if is_sleeper { 130 } else { 60 });
        let behind = front - x;
        if !(0..length).contains(&behind) {
            continue;
        }
        let (car, behind) = (behind as usize / CAR, behind as usize % CAR);
        for (y, row) in (if car == 0 { &ENGINE } else { &WAGON }).iter().enumerate() {
            let level = match row[CAR - 1 - behind] {
                b'#' => 220,
                b'+' => 110,
                _ => 0,
            };
            canvas.set(x, y as i32 + 1, level);
        }
    }
    for i in 0..PUFFS {
        // A puff stays where the chimney was.
        let age = gone % PUFF_DISTANCE + i * PUFF_DISTANCE;
        let light = BRIGHT / 3 * (SMOKE - age) as u32 / SMOKE as u32;
        for dx in 0..=age / 16 {
            canvas.splat((front - CHIMNEY - age + dx) * ONE, ONE - age * (ONE / 40), light);
        }
    }
}

/// Water that rolls on from badge to badge.
fn sea(canvas: &mut Canvas, time: u32, left: i32) {
    for (x, column) in canvas.columns.iter_mut().enumerate() {
        let x = (x as i32 + left) * ONE;
        let surface = const { fixed(4.8) }
            + mul(sin(x / 9 - cycle(time, 2600)), const { fixed(2.6) })
            + mul(sin(x / 4 - cycle(time, 1900)), const { fixed(1.1) });
        for (y, level) in column.iter_mut().enumerate() {
            let depth = y as i32 * ONE - surface;
            let foam = (depth.clamp(0, ONE) * i32::from(FULL)) >> 16;
            let shade = (depth - ONE).max(0) / (ONE / 100);
            *level = foam.min((i32::from(FULL) - shade).max(45)) as u8;
        }
    }
}

/// A ring that grows from the middle of the panel that begins at `left`. It turns
/// light into dark and dark into light, so that it shows on every picture.
fn wave(canvas: &mut Canvas, age: u32, left: i32) {
    const COLUMN_MILLIS: i32 = 12;
    const HALF_WIDTH: i32 = 3 * ONE;
    const FARTHEST: i32 = STRIDE * (MAX_OTHERS as i32 + 1);
    if age > (FARTHEST * COLUMN_MILLIS) as u32 {
        return;
    }
    let radius = age as i32 * (ONE / COLUMN_MILLIS);
    for (x, column) in canvas.columns.iter_mut().enumerate() {
        let across = (x as i32 - left) * ONE - const { fixed(WIDTH as f64 / 2.0 - 0.5) };
        // The ring is not in this column, whatever the row.
        if (across.abs() - radius).abs() > HALF_WIDTH + HEIGHT as i32 / 2 * ONE {
            continue;
        }
        for (y, level) in column.iter_mut().enumerate() {
            let distance = hypot(across, (y as i32 - HEIGHT as i32 / 2) * ONE) - radius;
            let share = (HALF_WIDTH - distance.abs()).max(0) / (HALF_WIDTH / 256);
            let share = share.min(256) as u32;
            let level_before = u32::from(*level);
            let inverted = u32::from(FULL) - level_before;
            *level = (scale_light(inverted, share) + scale_light(level_before, 256 - share)) as u8;
        }
    }
}
