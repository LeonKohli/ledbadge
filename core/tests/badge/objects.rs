use crate::rig::{LIT_COLUMN, Rig, name};
use badge_core::protocol::{Command, Status};
use badge_core::storage::Object;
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
fn a_damaged_transfer_is_refused() {
    let mut rig = Rig::new();
    let wrong_crc = 1;
    assert_eq!(rig.upload_with_crc(Link::Usb, Object::Name, b"x>3", wrong_crc), Status::Invalid);
    assert_eq!(rig.read(Object::Name), []);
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
        b"txyihms0123456789..+-*/%^&|!~<>=?:(),sincosabsfloorsqrtrandomhypotatan2minmax\n";
    const COMMANDS: u32 = 14;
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
