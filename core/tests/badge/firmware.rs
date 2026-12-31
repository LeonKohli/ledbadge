use crate::rig::Rig;
use badge_core::protocol::Status;
use badge_core::storage::{Object, STAGING};
use badge_core::{Link, Platform};

const FRAME_MILLIS: u32 = 20;

fn image() -> Vec<u8> {
    [&[0; 4][..], b"LEDB", &312_u32.to_le_bytes(), &[0x55; 300]].concat()
}

#[test]
fn an_image_for_another_device_or_with_a_part_missing_is_refused() {
    for image in [&[0; 300][..], &[], &image()[..200], &image()[..8]] {
        let mut rig = Rig::new();
        // What an older image leaves there, which does not contain its length.
        rig.board.flash_write(STAGING, b"\0\0\0\0LEDB\0\0\0\0");
        assert_eq!(rig.upload(Link::Usb, Object::Firmware, image), Status::Invalid);
        rig.wait(FRAME_MILLIS);
        assert_eq!(rig.board.installed, None);
    }
}

/// The badge installs what lies in the staging area without checking it again.
#[test]
fn nothing_replaces_a_checked_image_before_it_is_installed() {
    for link in [Link::Usb, Link::Bluetooth] {
        let mut rig = Rig::new();
        assert_eq!(rig.upload(link, Object::Firmware, &image()), Status::Ok);
        assert_eq!(rig.begin(Link::Usb, Object::Firmware, 4096), Status::Invalid);
        assert_eq!(rig.write(Link::Usb, 0, &[9; 4]), Status::Invalid);
        rig.wait(FRAME_MILLIS);
        assert_eq!(rig.board.installed, Some(312));
        let mut staged = vec![0; 312];
        rig.board.flash_read(STAGING, &mut staged);
        assert_eq!(staged, image());
    }
}

#[test]
fn an_almost_empty_battery_refuses_a_firmware() {
    let mut rig = Rig::new();
    rig.board.millivolts = 3400;
    rig.wait(FRAME_MILLIS);
    assert_eq!(rig.begin(Link::Usb, Object::Firmware, 4096), Status::Invalid);
    assert_eq!(rig.begin(Link::Usb, Object::Name, 4096), Status::Ok);
}
