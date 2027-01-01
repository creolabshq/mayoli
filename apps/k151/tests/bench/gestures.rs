use mayoli_core::ListeningIndicator;
use mayoli_k151::display::{HEIGHT, Page, Place, WIDTH, render_page_row, render_row};
use mayoli_k151::gestures::{
    Controls,
    Gesture::{self, *},
    Gestures,
};

use crate::house::{BOTH, HEAD, SCREEN};

const NONE: Controls = Controls {
    head: false,
    screen: false,
};

type Touches = &'static [(Controls, u64)];

fn recognized(touches: Touches) -> Vec<Gesture> {
    let mut gestures = Gestures::default();
    let mut now = 0;
    let mut seen = Vec::new();
    for &(controls, milliseconds) in touches {
        for _ in 0..milliseconds / 10 {
            let gesture = gestures.update(now, controls);
            if gesture == Some(AskReset) {
                gestures.ask(now);
            }
            seen.extend(gesture);
            now += 10;
        }
    }
    seen
}

#[test]
fn each_gesture_has_one_meaning_whatever_finger_comes_first() {
    const REST: (Controls, u64) = (NONE, 100);
    let cases: &[(Touches, &[Gesture])] = &[
        (&[(HEAD, 30), REST], &[]),
        (&[(HEAD, 200), REST], &[Wake]),
        (&[(HEAD, 1_500), REST], &[Stop]),
        (&[(SCREEN, 1_500), REST], &[]),
        (&[(SCREEN, 2_500), REST], &[Withdraw]),
        (&[(HEAD, 100), (BOTH, 400), (SCREEN, 50), REST], &[Pair]),
        (&[(SCREEN, 100), (BOTH, 400), (HEAD, 50), REST], &[Pair]),
        (&[(BOTH, 2_000), REST], &[Stop]),
        (
            &[(BOTH, 10_500), REST, (BOTH, 3_500), REST],
            &[Stop, AskReset, ConfirmReset],
        ),
        (
            &[(BOTH, 10_500), REST, (BOTH, 1_000), REST],
            &[Stop, AskReset, CancelReset],
        ),
        (&[(BOTH, 25_000), REST], &[Stop, AskReset, CancelReset]),
        (
            &[(BOTH, 10_500), (NONE, 11_000)],
            &[Stop, AskReset, CancelReset],
        ),
        (
            &[(BOTH, 10_500), (NONE, 8_000), (BOTH, 3_500), REST],
            &[Stop, AskReset, CancelReset],
        ),
    ];
    for (touches, expected) in cases {
        assert_eq!(recognized(touches), *expected, "{touches:?}");
    }
}

#[test]
fn a_finger_lifted_while_nobody_looked_never_withdraws_the_voice_or_asks_for_a_reset() {
    for (touched, milliseconds, expected) in [(SCREEN, 2_500, None), (BOTH, 10_500, Some(Stop))] {
        let mut gestures = Gestures::default();
        assert_eq!(gestures.update(0, touched), None);
        assert_eq!(gestures.update(milliseconds, NONE), expected);
    }
}

fn drawn(render: impl Fn(usize, &mut [u16; WIDTH])) -> Vec<[u16; WIDTH]> {
    let row = |y| {
        let mut row = [0; WIDTH];
        render(y, &mut row);
        row
    };
    (0..HEIGHT).map(row).collect()
}

#[test]
fn every_page_is_readable_and_keeps_the_sign_of_a_closed_microphone() {
    let code = |place| Page::Code {
        code: "123456".to_owned(),
        place,
    };
    let hotspot = |name: &str, password: &str| {
        code(Some(Place::Hotspot {
            name: name.to_owned(),
            password: password.to_owned(),
        }))
    };
    let home = |address: &str| code(Some(Place::Home(address.to_owned())));
    let pages = [
        hotspot("Mayoli-0123", "4567890123"),
        hotspot("Mayoli-4567", "8901234567"),
        home("192.168.100.200"),
        code(None),
        Page::Withdrawn,
        Page::Reset,
    ];
    let sign = drawn(|y, row| render_row(ListeningIndicator::MicOff, y, row));
    let pictures: Vec<_> = pages
        .iter()
        .map(|page| {
            let lines = page.lines();
            drawn(|y, row| render_page_row(&lines, y, row))
        })
        .collect();
    for (index, picture) in pictures.iter().enumerate() {
        for (small, full) in picture[2..62].iter().zip(sign.iter().step_by(4)) {
            assert!(full[16..].iter().step_by(4).eq(&small[240..316]));
        }
        assert!(pictures[index + 1..].iter().all(|other| other != picture));
    }
}
