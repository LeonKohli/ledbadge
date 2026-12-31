use crate::rig::{LIT_COLUMN, Rig, name};
use badge_core::protocol::{Command, Status};
use badge_core::storage::{self, Object};
use badge_core::{Button, HEIGHT, Link, Platform};

#[test]
fn shows_an_uploaded_name_after_a_restart() {
    let mut rig = Rig::new();
    let name = name(&[LIT_COLUMN; 2], 0, 5);
    rig.store(Object::Name, &name);
    assert_eq!(rig.lit(100), 2 * HEIGHT);

    rig.restart();
    assert_eq!(rig.lit(200), 2 * HEIGHT);
    assert_eq!(rig.read(Object::Name), name);
}

#[test]
fn settings_survive_a_restart() {
    let mut rig = Rig::new();
    let before = rig.usb(Command::GetSettings, &[]);
    rig.press(Button::SideLong);
    for now in (0..5000).step_by(20) {
        rig.frame(now);
    }
    rig.restart();
    assert_ne!(before, rig.usb(Command::GetSettings, &[]));
}

#[test]
fn settings_of_an_older_firmware_with_fewer_of_them_are_kept() {
    let mut rig = Rig::new();
    storage::store(&mut rig.board, Object::Settings, &[1, 205, 42, 3]);
    rig.restart();
    assert_eq!(rig.usb(Command::GetSettings, &[]), [1, 205, 42, 3, 0, 0, 0, 0]);
}

#[test]
fn a_chosen_scene_comes_back_when_the_badge_is_switched_on_or_the_menu_closes() {
    let mut rig = Rig::new();
    rig.store(Object::Name, &name(&[LIT_COLUMN; 2], 0, 5));
    // Lights the left column, where the name is dark.
    rig.store(Object::Patterns, b"x==0");
    rig.usb(Command::Scene, &[1]);
    assert_eq!(rig.lit(1000), HEIGHT);
    rig.press(Button::Side);
    rig.wait(20);

    rig.press(Button::TopLong);
    assert_ne!(rig.lit(1020), HEIGHT);
    assert_eq!(rig.lit(60_000), HEIGHT);

    rig.press(Button::Off);
    rig.wait(20);
    rig.restart();
    assert_eq!(rig.lit(100), HEIGHT);

    // Holding the button twice goes to the name, for good.
    rig.press(Button::TopLong);
    rig.press(Button::TopLong);
    rig.wait(20);
    rig.press(Button::Off);
    rig.wait(20);
    rig.restart();
    assert_eq!(rig.lit(200), 2 * HEIGHT);
}

/// The scene that the badge starts with after these requests and presses.
fn start_scene_after(requests: &[(Command, &[u8])], buttons: &[Button]) -> u8 {
    let mut rig = Rig::new();
    for &(command, body) in requests {
        rig.usb(command, body);
        rig.wait(20);
    }
    for &button in buttons {
        rig.press(button);
        rig.wait(20);
    }
    rig.usb(Command::GetSettings, &[])[5]
}

#[test]
fn only_the_side_button_makes_a_scene_the_first_after_the_start() {
    const TESSERACT: u8 = 208;
    const BAD_APPLE: u8 = 254;
    const BAD_APPLE_ENTRY: u8 = 9;
    const APPS_ENTRY: u8 = 8;
    for (request, scene) in
        [((Command::Scene, &[TESSERACT][..]), TESSERACT), ((Command::Open, &[BAD_APPLE_ENTRY]), BAD_APPLE)]
    {
        assert_eq!(start_scene_after(&[request], &[]), 0);
        assert_eq!(start_scene_after(&[request], &[Button::Side]), scene);
        assert_eq!(start_scene_after(&[request], &[Button::Side; 2]), 0);
    }
    // A formula that is tried does not make the scene after it the first either.
    assert_eq!(start_scene_after(&[(Command::Try, b"\0x")], &[Button::Top]), 0);
    // There, the side button only opens an app.
    assert_eq!(start_scene_after(&[(Command::Open, &[APPS_ENTRY])], &[Button::Side]), 0);
}

#[test]
fn starts_with_the_name_if_the_chosen_scene_is_gone() {
    const FILM: u8 = 255;
    let replace_patterns = |rig: &mut Rig| rig.store(Object::Patterns, b"x==1\nx==0");
    let break_film = |rig: &mut Rig| {
        assert_eq!(rig.begin(Link::Usb, Object::Film, 100), Status::Ok);
        assert_eq!(rig.write(Link::Usb, 0, &[40, 1, 1, 0]), Status::Ok);
    };
    for (scene, lose) in [(1, &replace_patterns as &dyn Fn(&mut Rig)), (FILM, &break_film)] {
        let mut rig = Rig::new();
        rig.store(Object::Name, &name(&[LIT_COLUMN; 2], 0, 5));
        rig.store(Object::Patterns, b"x==0");
        rig.store(Object::Film, &[40, 1, 1, 0, 0, 0, 0, 0]);
        rig.usb(Command::Scene, &[scene]);
        rig.wait(20);
        rig.press(Button::Side);
        rig.wait(20);
        rig.press(Button::Off);
        rig.wait(20);
        lose(&mut rig);
        rig.press(Button::Off);
        rig.wait(20);
        rig.restart();
        assert_eq!(rig.lit(100), 2 * HEIGHT, "scene {scene}");
    }
}

#[test]
fn changes_within_three_seconds_are_saved_together() {
    let mut rig = Rig::new();
    let before = rig.usb(Command::GetSettings, &[]);
    for now in (0..5000).step_by(20) {
        if now % 1200 == 0 {
            rig.press(Button::SideLong);
        }
        rig.frame(now);
    }
    rig.restart();
    assert_eq!(before, rig.usb(Command::GetSettings, &[]));
}

#[test]
fn a_broken_upload_leaves_what_was_there() {
    for object in [Object::Name, Object::Patterns] {
        let mut rig = Rig::new();
        // Each upload has to find room while the one before is kept.
        for stored in [b"x==1", b"x==2", b"x==3"] {
            rig.store(object, stored);
            let wrong_crc = 1;
            assert_eq!(rig.upload_with_crc(Link::Usb, object, b"y==1", wrong_crc), Status::Invalid);
            assert_eq!(rig.read(object), stored);

            rig.begin(Link::Usb, object, 8);
            rig.write(Link::Usb, 0, b"y==2");
            assert_eq!(rig.read(object), stored);
            rig.restart();
            assert_eq!(rig.read(object), stored);
        }
    }
}

#[test]
fn a_power_failure_leaves_an_object_whole() {
    // Longer than half a block, so that an erase that is cut short damages it.
    let [old, new] = [b"x==1\n".repeat(600), b"y==2\n".repeat(700)];
    for object in [Object::Name, Object::Patterns, Object::Film] {
        // The old one can be in either place.
        for uploads_before in 1..=2 {
            let mut accesses = 0;
            loop {
                accesses += 1;
                let mut rig = Rig::new();
                for _ in 0..uploads_before {
                    rig.store(object, &old);
                }
                rig.board.power_fails_after = Some(accesses);
                rig.upload(Link::Usb, object, &new);
                let is_done = rig.board.power_fails_after != Some(0);
                rig.board.power_fails_after = None;
                rig.restart();
                let stored = rig.read(object);
                let is_empty_film = object == Object::Film && stored.is_empty();
                assert!(stored == old || stored == new || is_empty_film, "after {accesses} accesses");
                if is_done {
                    break;
                }
            }
        }
    }
}

#[test]
fn a_write_that_the_flash_does_not_take_leaves_the_old_or_the_new_object() {
    for object in [Object::Name, Object::Patterns] {
        for lost in 0..5 {
            let mut rig = Rig::new();
            rig.store(object, b"x==1");
            rig.board.lost_write = Some(lost);
            rig.upload(Link::Usb, object, b"y==2");
            let stored = rig.read(object);
            assert!(stored == b"x==1" || stored == b"y==2", "without write {lost}: {stored:?}");
        }
    }
}

#[test]
fn a_leaving_phone_does_not_abort_an_upload_over_usb() {
    let mut rig = Rig::new();
    rig.phone_connected(true);
    assert_eq!(rig.begin(Link::Usb, Object::Patterns, 8), Status::Ok);
    assert_eq!(rig.write(Link::Usb, 0, b"x==1"), Status::Ok);
    rig.phone_connected(false);
    assert_eq!(rig.write(Link::Usb, 4, b"||y>"), Status::Ok);
}

#[test]
fn no_packet_stops_the_badge() {
    const FORMULA_BYTES: &[u8] =
        b"txyihms0123456789..+-*/%^&|!~<>=?:(),sincosabsfloorsqrtrandomhypotatan2minmaxin\n";
    const COMMANDS: u32 = 16;
    let mut rig = Rig::new();
    for round in 0..60_000_u32 {
        let mut body = [0; 61];
        let kind = rig.board.random() % 4;
        for byte in &mut body {
            let random = rig.board.random();
            *byte = match kind {
                0 => random as u8,
                1 => FORMULA_BYTES[random as usize % FORMULA_BYTES.len()],
                2 => 0xff,
                _ => (random % 3) as u8,
            };
        }
        if kind % 2 == 1 {
            body[0] %= 4;
        }
        let command = (rig.board.random() % COMMANDS) as u8;
        let len = rig.board.random() as usize % body.len();
        let packet = [&[len as u8 + 2, 0, command], &body[..len]].concat();
        rig.badge.request(&mut rig.board, Link::Usb, &packet);
        if round % 8 == 0 {
            rig.frame(round.wrapping_mul(71_993));
        }
    }
}
