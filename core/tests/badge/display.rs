use crate::rig::{DARK_COLUMN, LIT_COLUMN, Rig, name};
use badge_core::protocol::{CHUNK, Command, Status};
use badge_core::storage::Object;
use badge_core::{Button, EFFECTS, FRAME_BYTES, HEIGHT, Levels, Link};

const FRAME_MILLIS: usize = 20;
const FIRST_EFFECT: u8 = 200;
const FILM: u8 = 255;

#[test]
fn letters_rest_while_they_are_read() {
    // Of the sixteen values the format has room for, the last nine are unknown.
    for entrance in 0..16 {
        let mut rig = Rig::new();
        let columns: [_; 9] = std::array::from_fn(|x| if x % 4 == 3 { DARK_COLUMN } else { LIT_COLUMN });
        rig.store(Object::Name, &name(&columns, entrance, 3));
        let mut read: Vec<Levels> = (0..4000).step_by(FRAME_MILLIS).map(|now| rig.frame(now)).collect();
        // The entrance ends after 1.1 seconds.
        read.drain(..60);
        assert!(read.iter().all(|frame| *frame == read[0]), "entrance {entrance}");
        assert_eq!(read[0].as_flattened().iter().filter(|&&level| level > 0).count(), 7 * HEIGHT);
    }
}

#[test]
fn a_name_wider_than_the_panel_enters_and_is_shown_to_its_end() {
    // The last of the three letters lies beyond the panel.
    let mut columns = [DARK_COLUMN; 60];
    for x in [0..8, 10..14, 50..60] {
        columns[x].fill(LIT_COLUMN);
    }
    let lit_after = |entrance| {
        let mut rig = Rig::new();
        rig.store(Object::Name, &name(&columns, entrance, 1));
        [100, 1000, 2900].map(|now| rig.lit(now) / HEIGHT)
    };
    assert_eq!(lit_after(0), [12, 12, 10]);
    assert!(lit_after(1)[0] < 12, "the letters fall in one after the other");
}

#[test]
fn a_film_runs_alone_and_behind_the_name() {
    let mut rig = Rig::new();
    // One column lights up, then the next one, then nothing changes.
    let column = [15; HEIGHT];
    let end_of_picture = [0, 15];
    let skip_a_column = [0, HEIGHT as u8 - 1];
    let nibbles =
        [&column[..], &end_of_picture, &skip_a_column, &column, &end_of_picture, &end_of_picture].concat();
    let mut film = vec![100, 0, 3, 0, 0, 0, 0, 0];
    film.extend(nibbles.chunks(2).map(|pair| pair[0] | pair[1] << 4));
    rig.store(Object::Film, &film);
    let lit_columns = [0, 100, 200, 300].map(|now| rig.lit(now) / HEIGHT);
    assert_eq!(lit_columns, [1, 2, 2, 1]);

    rig.store(Object::Name, &name(&[LIT_COLUMN], 0, 5));
    rig.set_backdrop(FILM);
    assert_eq!(rig.lit(1000), 2 * HEIGHT);
}

#[test]
fn every_effect_draws_and_gives_the_name_back() {
    const READABLE_LEVEL: u8 = 62;
    for number in 0..EFFECTS.len() as u8 {
        let mut rig = Rig::new();
        rig.store(Object::Name, &name(&[LIT_COLUMN; 20], 0, 200));
        rig.set_backdrop(FIRST_EFFECT + number);
        let readable = (0..12_000).step_by(FRAME_MILLIS).filter(|&now| {
            let frame = rig.frame(now);
            // The name without its edge, which may move a little.
            frame[12..32].iter().all(|column| column[1..10].iter().all(|&level| level >= READABLE_LEVEL))
        });
        assert!(readable.count() > 30, "effect {number}");
        rig.usb(Command::Scene, &[FIRST_EFFECT + number]);
        assert!((12_000..14_000).step_by(FRAME_MILLIS).any(|now| rig.lit(now) > 0), "effect {number}");
    }
}

#[test]
fn a_name_comes_back_after_minutes_of_something_else() {
    for entrance in 0..7 {
        let mut rig = Rig::new();
        rig.store(Object::Name, &name(&[LIT_COLUMN; 20], entrance, 3));
        rig.frame(1000);
        for (i, piece) in [0; FRAME_BYTES].chunks(CHUNK).enumerate() {
            rig.usb(Command::Show, &[&[(i * CHUNK) as u8], piece].concat());
        }
        rig.frame(300_000);
        assert!((300_020..310_000).step_by(FRAME_MILLIS).any(|now| rig.lit(now) > 0), "entrance {entrance}");
    }
}

#[test]
fn every_screen_draws_and_the_menu_is_always_reachable() {
    /// All entries of the menu but the last, which switches the badge off.
    const SCREENS: u32 = 8;
    let mut rig = Rig::new();
    rig.usb(Command::SetTime, &220_000_000_000_u64.to_le_bytes());
    let mut now = 0;
    for entry in 0..SCREENS {
        rig.press(Button::TopLong);
        for _ in 0..entry {
            rig.press(Button::Top);
        }
        rig.press(Button::Side);
        let mut most_lit = 0;
        for _ in 0..200 {
            now += FRAME_MILLIS as u32;
            most_lit = most_lit.max(rig.lit(now));
            if now % 700 == 0 {
                rig.press(Button::Side);
                rig.press(Button::Top);
            }
        }
        assert!(most_lit > 0, "entry {entry} stays dark");
    }
}

#[test]
fn previews_a_formula_and_says_where_it_is_wrong() {
    let mut rig = Rig::new();
    rig.usb(Command::Try, b"\0x==3");
    assert_eq!(rig.lit(20), HEIGHT);
    assert_eq!(rig.send(Link::Usb, Command::Try, b"\0x=3"), (Status::Invalid, vec![1, 0]));
}
