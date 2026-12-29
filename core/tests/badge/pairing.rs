use crate::rig::Rig;
use badge_core::{Button, RadioMode};

const FRAME_MILLIS: u32 = 20;

fn open_phone_screen(rig: &mut Rig) {
    // Holding the button twice goes to the name, where the menu starts over.
    for button in [Button::TopLong, Button::TopLong, Button::TopLong, Button::Top, Button::Side] {
        rig.press(button);
        rig.wait(FRAME_MILLIS);
    }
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
        // Too early to be an answer to the digits.
        rig.press(button);
        assert_eq!(rig.board.pairing_answer, None);
        rig.wait(2000);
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
    // One press too many opens the screen and must not switch Bluetooth off.
    rig.press(Button::Side);
    rig.wait(FRAME_MILLIS);
    assert_eq!(rig.board.radio, RadioMode::Pairing);
    rig.wait(6000);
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
