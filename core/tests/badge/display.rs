use crate::rig::{DARK_COLUMN, LIT_COLUMN, Rig, name};
use badge_core::protocol::{CHUNK, Command, Status};
use badge_core::storage::Object;
use badge_core::{Button, EFFECTS, FRAME_BYTES, HEIGHT, Levels, Link, WIDTH};
use badge_film::{Settings, encode_to_fit};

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
    let picture = |lit: usize| [vec![255; lit * HEIGHT], vec![0; (WIDTH - lit) * HEIGHT]].concat();
    let settings = Settings { picture_millis: 100, max: 1, blends: false };
    let film = encode_to_fit(&[picture(1), picture(2), picture(2)].concat(), &settings, 1000);
    rig.store(Object::Film, &film);
    let lit_columns = [0, 100, 200, 300].map(|now| rig.lit(now) / HEIGHT);
    assert_eq!(lit_columns, [1, 2, 2, 1]);

    rig.store(Object::Name, &name(&[LIT_COLUMN], 0, 5));
    rig.set_backdrop(FILM);
    assert_eq!(rig.lit(1000), 2 * HEIGHT);
}

#[test]
fn a_film_blends_from_its_last_picture_into_the_first() {
    let mut rig = Rig::new();
    let settings = Settings { picture_millis: 100, max: 1, blends: true };
    rig.store(Object::Film, &encode_to_fit(&[255; WIDTH * HEIGHT], &settings, 1000));
    assert_eq!([0, 100, 200].map(|now| rig.lit(now)), [0, WIDTH * HEIGHT, WIDTH * HEIGHT]);
}

#[test]
fn a_film_goes_dark_while_another_one_replaces_it() {
    let mut rig = Rig::new();
    let settings = Settings { picture_millis: 100, max: 1, blends: false };
    let film = |lit: usize| {
        let picture = [vec![255; lit * HEIGHT], vec![0; (WIDTH - lit) * HEIGHT]].concat();
        encode_to_fit(&picture, &settings, 1000)
    };
    rig.store(Object::Film, &film(1));
    assert_eq!(rig.lit(0), HEIGHT);
    assert_eq!(rig.begin(Link::Usb, Object::Film, 100), Status::Ok);
    assert_eq!(rig.write(Link::Usb, 0, &[100, 1, 1, 0]), Status::Ok);
    assert_eq!([100, 200, 300].map(|now| rig.lit(now)), [0; 3]);
    rig.store(Object::Film, &film(2));
    assert_eq!(rig.lit(400), 2 * HEIGHT);
}

#[test]
fn all_scenes_take_turns_behind_the_name() {
    const ALL_IN_TURN: u8 = 100;
    const TURN_MILLIS: u32 = 15_020;
    let mut rig = Rig::new();
    rig.store(Object::Patterns, b"1\n0");
    rig.store(Object::Name, &name(&[LIT_COLUMN], 0, 250));
    rig.set_backdrop(ALL_IN_TURN);
    let mut lit_after = |turns: u32| {
        (0..=turns).for_each(|turn| rig.wait(if turn == 0 { 20 } else { TURN_MILLIS }));
        // By then, the scene has faded in.
        rig.lit(rig.now() + 500)
    };
    // Every pixel but the dark ones on both sides of the name.
    let all = (WIDTH - 2) * HEIGHT;
    // Bad Apple comes after the effects.
    let effects = EFFECTS.len() as u32 + 1;
    assert_eq!([lit_after(effects), lit_after(1), lit_after(effects + 1)], [all, HEIGHT, all]);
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
fn a_streamed_frame_replaces_the_last_one_as_a_whole() {
    let mut rig = Rig::new();
    let send = |rig: &mut Rig, byte, parts| {
        for (i, piece) in [byte; FRAME_BYTES].chunks(CHUNK).enumerate().take(parts) {
            rig.usb(Command::Show, &[&[(i * CHUNK) as u8], piece].concat());
        }
    };
    send(&mut rig, 0xff, 5);
    assert_eq!(rig.lit(20), WIDTH * HEIGHT);
    send(&mut rig, 0, 4);
    assert_eq!(rig.lit(40), WIDTH * HEIGHT);
    send(&mut rig, 0, 5);
    assert_eq!(rig.lit(60), 0);
}

#[test]
fn a_message_covers_the_name_once() {
    let mut rig = Rig::new();
    rig.store(Object::Name, &name(&[LIT_COLUMN], 0, 200));
    for (text, visible_at) in [("Hi", 1000), ("Longer than the panel", 1500)] {
        rig.usb(Command::Say, text.as_bytes());
        let start = rig.now();
        assert!(![0, HEIGHT].contains(&rig.lit(start + visible_at)), "{text}");
        assert_eq!(rig.lit(start + 10_000), HEIGHT);
    }
    rig.usb(Command::Say, b"Hi");
    rig.press(Button::Top);
    assert_eq!(rig.lit(rig.now() + 20), HEIGHT);
}

#[test]
fn a_formula_reads_inputs_until_they_expire() {
    let mut rig = Rig::new();
    rig.usb(Command::Try, b"\0x<in(1)");
    let numbers = [9 << 16, 5 << 16].map(i32::to_le_bytes);
    rig.usb(Command::Input, &[&[2], numbers.as_flattened()].concat());
    assert_eq!([1900, 2100].map(|now| rig.lit(now) / HEIGHT), [5, 0]);
}

#[test]
fn patterns_run_in_step_on_badges_whose_clocks_agree() {
    let [early, late] = [0, 7000].map(|started| {
        let mut rig = Rig::new();
        rig.frame(started);
        rig.usb(Command::SetTime, &220_000_000_000_u64.to_le_bytes());
        rig.usb(Command::Try, b"\0x==t%9");
        rig.frame(started + 1000)
    });
    assert_eq!(early, late);
}

#[test]
fn a_fast_formula_still_moves_after_hours() {
    let mut rig = Rig::new();
    rig.usb(Command::Try, b"\0x==floor(t*30)%44");
    assert!((20_000_000..20_002_000).step_by(FRAME_MILLIS).all(|now| rig.lit(now) == HEIGHT));
}

#[test]
fn every_screen_draws_and_the_menu_is_always_reachable() {
    const OFF: u8 = 11;
    const MORE: u8 = 12;
    let mut rig = Rig::new();
    rig.usb(Command::SetTime, &220_000_000_000_u64.to_le_bytes());
    let mut now = 0;
    rig.press(Button::TopLong);
    let menu = rig.frame(now);
    for entry in (0..=MORE).filter(|&entry| entry != OFF) {
        rig.usb(Command::Open, &[entry]);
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
        rig.usb(Command::Open, &[entry]);
        rig.press(Button::TopLong);
        assert_eq!(rig.frame(now), menu, "entry {entry}");
    }
}

#[test]
fn previews_a_formula_and_says_where_it_is_wrong() {
    let mut rig = Rig::new();
    rig.usb(Command::Try, b"\0x==3");
    assert_eq!(rig.lit(20), HEIGHT);
    assert_eq!(rig.send(Link::Usb, Command::Try, b"\0x=3"), (Status::Invalid, vec![1, 0]));
}

#[test]
fn without_patterns_the_scenes_start_over_after_the_last_one() {
    const BAD_APPLE: u8 = 254;
    let mut rig = Rig::new();
    rig.store(Object::Patterns, b"");
    rig.set_backdrop(BAD_APPLE);
    rig.usb(Command::Try, &[0]);
    rig.press(Button::Side);
    assert_eq!(rig.usb(Command::GetSettings, &[])[1], 0);
}

#[test]
fn the_snake_takes_two_quick_turns_one_after_the_other() {
    const SNAKE: u8 = 5;
    const STEP_MILLIS: u32 = 220;
    let mut rig = Rig::new();
    rig.usb(Command::Open, &[SNAKE]);
    rig.frame(0);
    // The food blinks and is darker than the head now.
    let before = rig.frame(200);
    let head = before.as_flattened().iter().position(|&level| level == 255).unwrap();
    let (x, y) = (head / HEIGHT, head % HEIGHT);
    assert_eq!(before[x - 1][y + 1], 0);
    rig.press(Button::Side);
    rig.press(Button::Side);
    rig.wait(STEP_MILLIS);
    rig.wait(STEP_MILLIS);
    let after = rig.frame(200 + 2 * STEP_MILLIS);
    assert!(after[x - 1][y + 1] > 0, "down, then back to the left");
}

#[test]
fn an_app_gets_the_buttons_and_starts_afresh() {
    const APPS: u8 = 8;
    let mut rig = Rig::new();
    // The bar is as long as the top button was pressed, less the side button.
    rig.store(Object::Patterns, b"1\nBar: x<a-b\n1\nOther: x<9+a");
    rig.usb(Command::Open, &[APPS]);
    rig.frame(0);
    // After its title, the first app waits to be chosen.
    assert_eq!(rig.lit(1000), 0);
    let start = |rig: &mut Rig, now| {
        rig.press(Button::Side);
        rig.frame(now);
        rig.wait(1000);
    };
    start(&mut rig, 1020);
    for button in [Button::Top, Button::Top, Button::Top, Button::Side] {
        rig.press(button);
    }
    assert_eq!(rig.lit(2100), 2 * HEIGHT);

    rig.usb(Command::Open, &[APPS]);
    rig.press(Button::Top);
    start(&mut rig, 3000);
    assert_eq!(rig.lit(4100), 9 * HEIGHT);

    rig.store(Object::Patterns, b"1");
    rig.usb(Command::Open, &[APPS]);
    rig.press(Button::Top);
    rig.frame(5000);
    assert!(rig.lit(6000) > 0, "a question mark");
}

#[test]
fn the_scenes_leave_out_apps() {
    let mut rig = Rig::new();
    rig.store(Object::Patterns, b"x<a\n1\nx<b\nx<p");
    rig.set_backdrop(FILM);
    rig.usb(Command::Try, &[0]);
    let after_press = |rig: &mut Rig| {
        rig.press(Button::Side);
        rig.usb(Command::GetSettings, &[])[1]
    };
    // The first press switches the film off.
    assert_eq!([(); 3].map(|()| after_press(&mut rig)), [0, 2, 0]);
}

#[test]
fn a_low_battery_never_makes_the_display_brighter() {
    const LOW_MILLIVOLTS: u16 = 3600;
    for step in 0..4 {
        let [full, low] = [4000, LOW_MILLIVOLTS].map(|millivolts| {
            let mut rig = Rig::new();
            rig.board.millivolts = millivolts;
            rig.usb(Command::SetSettings, &[step, 0, 0, 0, 0, 0, 0, 0]);
            rig.badge.tick(&mut rig.board, 0).1
        });
        assert!(low <= full, "step {step}: {low} instead of {full}");
    }
}

#[test]
fn after_a_pause_the_side_button_gives_the_plain_name_back() {
    let mut rig = Rig::new();
    rig.set_backdrop(FIRST_EFFECT);
    let after_press = |rig: &mut Rig| {
        rig.press(Button::Side);
        rig.wait(20);
        rig.usb(Command::GetSettings, &[])[1]
    };
    rig.wait(20);
    assert_eq!(after_press(&mut rig), 0);
    assert_eq!(after_press(&mut rig), FIRST_EFFECT + 1);
    assert_eq!(after_press(&mut rig), FIRST_EFFECT + 2);
    rig.wait(10_000);
    assert_eq!(after_press(&mut rig), 0);
}

#[test]
fn the_top_button_opens_the_menu_if_there_is_no_other_page() {
    let after_press = |button| {
        let mut rig = Rig::new();
        rig.store(Object::Name, &name(&[LIT_COLUMN], 0, 200));
        rig.press(button);
        rig.frame(20)
    };
    assert_eq!(after_press(Button::Top), after_press(Button::TopLong));
}

#[test]
fn the_menu_opens_where_it_was_left_until_the_name_is_shown() {
    const PRESSES_TO_MORE: usize = 6;
    let mut rig = Rig::new();
    let mut after = |buttons: &[Button]| {
        for &button in buttons {
            rig.press(button);
            rig.wait(20);
        }
        rig.frame(rig.now())
    };
    let name = after(&[Button::TopLong]);
    let more = after(&[Button::Top; PRESSES_TO_MORE]);
    let second = after(&[Button::Side, Button::Top]);
    assert!(more != name && second != more);

    // Out of the app, to the menu that it was opened from.
    assert!(after(&[Button::Side, Button::TopLong]) == second);
    // Holding the button goes back one menu, and from there to the name.
    assert!(after(&[Button::TopLong]) == more);
    assert!(after(&[Button::TopLong, Button::TopLong]) == name);
}

#[test]
fn the_menu_starts_over_once_something_else_has_taken_its_place() {
    const PRESSES_TO_MORE: usize = 6;
    const DONUT: u8 = FIRST_EFFECT + 7;
    let mut rig = Rig::new();
    rig.usb(Command::Scene, &[DONUT]);
    rig.wait(20);
    let menu_after = |rig: &mut Rig, wait| {
        rig.wait(wait);
        rig.press(Button::TopLong);
        rig.frame(rig.now() + 20)
    };
    let first = menu_after(&mut rig, 20);
    let open_clock = |rig: &mut Rig, buttons: usize| {
        let to_clock =
            [&[Button::Top; PRESSES_TO_MORE][..], &[Button::Side, Button::Top, Button::Side]].concat();
        for &button in &to_clock[..buttons] {
            rig.press(button);
            rig.wait(20);
        }
    };
    // The second menu closes by itself.
    open_clock(&mut rig, PRESSES_TO_MORE + 2);
    assert!(menu_after(&mut rig, 16_000) == first);
    // A computer shows a scene in place of an app from the second menu.
    open_clock(&mut rig, PRESSES_TO_MORE + 3);
    rig.usb(Command::Scene, &[DONUT]);
    assert!(menu_after(&mut rig, 20) == first);
}

#[test]
fn the_side_button_makes_it_darker_and_then_brighter_without_a_jump() {
    let mut rig = Rig::new();
    let steps = [(); 7].map(|()| {
        rig.press(Button::SideLong);
        rig.usb(Command::GetSettings, &[])[0]
    });
    assert_eq!(steps, [1, 0, 1, 2, 3, 2, 1]);
}

#[test]
fn the_effects_in_the_menu_never_show_the_name() {
    const EFFECTS_ENTRY: u8 = 2;
    // Also after the side button has kept one of them.
    for is_kept in [false, true] {
        let [narrow, wide] = [1, 30].map(|width| {
            let mut rig = Rig::new();
            rig.store(Object::Patterns, b"n\nx/44");
            rig.store(Object::Name, &name(&vec![LIT_COLUMN; width], 0, 200));
            rig.usb(Command::Open, &[EFFECTS_ENTRY]);
            if is_kept {
                rig.press(Button::Side);
            }
            // More than one round through all scenes.
            [(); 20].map(|()| {
                rig.wait(20);
                rig.wait(1000);
                let frame = rig.frame(rig.now() + 20);
                rig.press(Button::Top);
                frame
            })
        });
        assert!(narrow == wide, "is_kept: {is_kept}");
    }
}
