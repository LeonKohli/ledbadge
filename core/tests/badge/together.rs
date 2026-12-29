use crate::rig::Rig;
use badge_core::{Button, Levels, RadioMode, protocol::Command};

const FRAME_MILLIS: u32 = 20;
/// The position of the app in the menu.
const TOGETHER: u8 = 10;

/// Badges that hear each other. Their own clocks do not agree.
struct Crowd {
    rigs: Vec<Rig>,
}

impl Crowd {
    /// Opens the app on one badge after the other, a second apart.
    fn of(badges: u32) -> Self {
        let mut crowd = Self { rigs: Vec::new() };
        for i in 0..badges {
            let mut rig = Rig::new();
            rig.wait(777 * i * i);
            rig.usb(Command::Open, &[TOGETHER]);
            crowd.rigs.push(rig);
            crowd.wait(1000);
        }
        crowd
    }

    fn frame(&mut self) -> Vec<Levels> {
        let frames = self.rigs.iter_mut().map(|rig| rig.frame(rig.now() + FRAME_MILLIS)).collect();
        let beacons: Vec<_> = self.rigs.iter().map(|rig| rig.board.beacon.unwrap()).collect();
        for (to, rig) in self.rigs.iter_mut().enumerate() {
            for (from, beacon) in beacons.iter().enumerate().filter(|(from, _)| *from != to) {
                rig.badge.heard_beacon([from as u8; 6], *beacon);
            }
        }
        frames
    }

    fn wait(&mut self, millis: u32) {
        for _ in 0..millis / FRAME_MILLIS {
            self.frame();
        }
    }
}

/// The order in which a wave from one badge reaches them all. `prepare` gets the
/// badges before.
fn order_of_wave(from: usize, prepare: impl Fn(&mut Crowd)) -> Vec<usize> {
    let [mut still, mut waving] = [(), ()].map(|()| {
        let mut crowd = Crowd::of(3);
        prepare(&mut crowd);
        crowd.wait(8000);
        crowd
    });
    waving.rigs[from].press(Button::Top);
    let mut reached = Vec::new();
    for _ in 0..200 {
        for (i, (still, waving)) in still.frame().iter().zip(waving.frame()).enumerate() {
            if *still != waving && !reached.contains(&i) {
                reached.push(i);
            }
        }
    }
    reached
}

#[test]
fn badges_line_up_in_the_order_in_which_they_joined() {
    assert_eq!(order_of_wave(0, |_| {}), [0, 1, 2]);
    assert_eq!(order_of_wave(2, |_| {}), [2, 1, 0]);
}

#[test]
fn the_side_button_moves_a_badge_to_the_right_end() {
    assert_eq!(order_of_wave(1, |crowd| crowd.rigs[0].press(Button::Side)), [1, 2, 0]);
}

#[test]
fn badges_agree_on_the_time_of_the_one_that_was_there_first() {
    let mut crowd = Crowd::of(3);
    assert_eq!(crowd.rigs[0].board.radio, RadioMode::Together);
    crowd.wait(1000);
    let times = crowd.rigs.iter().map(|rig| rig.board.beacon.unwrap().time);
    // The first one opened the app four seconds ago, and drew its first frame then.
    assert_eq!(times.collect::<Vec<_>>(), [4000; 3]);
}
