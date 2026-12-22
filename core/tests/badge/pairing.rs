use crate::rig::Rig;
use badge_core::{Button, RadioMode};

const FRAME_MILLIS: u32 = 20;

fn open_phone_screen(rig: &mut Rig) {
    for button in [Button::TopLong, Button::Top, Button::Side] {
        rig.press(button);
    }
    rig.wait(FRAME_MILLIS);
}

#[test]
fn a_new_phone_needs_the_phone_screen_and_the_side_button() {
    let mut rig = Rig::new();
    rig.wait(FRAME_MILLIS);
    assert_eq!(rig.board.radio, RadioMode::Paired);
    for (button, answer) in [(Button::Top, false), (Button::Side, true)] {
        open_phone_screen(&mut rig);
        assert_eq!(rig.board.radio, RadioMode::Pairing);
        rig.board.pairing_code = Some(1234);
        rig.wait(FRAME_MILLIS);
        assert_eq!(rig.board.pairing_answer, None);
        rig.press(button);
        assert_eq!(rig.board.pairing_answer.take(), Some(answer));
    }
    rig.board.pairing_code = None;
    rig.phone_connected(true);
    rig.wait(FRAME_MILLIS);
    assert_eq!(rig.board.radio, RadioMode::Paired);
}

#[test]
fn bluetooth_stays_off_after_a_restart() {
    let mut rig = Rig::new();
    open_phone_screen(&mut rig);
    rig.press(Button::Side);
    rig.press(Button::TopLong);
    for _ in 0..200 {
        rig.wait(FRAME_MILLIS);
    }
    assert_eq!(rig.board.radio, RadioMode::Off);
    rig.restart();
    rig.wait(FRAME_MILLIS);
    assert_eq!(rig.board.radio, RadioMode::Off);
}
