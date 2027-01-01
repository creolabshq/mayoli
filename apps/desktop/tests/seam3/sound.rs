use std::time::Duration;

use mayoli_desktop::sound::{Voice, for_host};
use mayoli_host::sound::{Ear, Hearing};

const RATE: usize = 48_000;

fn tone(ms: usize, level: f32) -> Vec<i16> {
    let wave = |i| level * (i as f32 * 220.0 * std::f32::consts::TAU / RATE as f32).sin();
    (0..RATE * ms / 1_000)
        .map(|i| (wave(i) * f32::from(i16::MAX)) as i16)
        .collect()
}

#[test]
fn speech_ends_after_a_short_silence_and_leaves_as_mono_16_khz() {
    let mut ear = Ear::new(RATE).unwrap();
    assert_eq!(ear.hear(tone(2_000, 0.001)), None);
    assert_eq!(ear.hear(tone(1_000, 0.3)), None);
    assert_eq!(ear.hear(tone(500, 0.0)), None);
    assert_eq!(ear.hear(tone(1_000, 0.0)), Some(Hearing::Speech));
    assert_eq!(ear.hear(tone(2_000, 0.3)), None);
    let speech = for_host(ear.into_speech()).unwrap();
    assert!((16 * 2_000..16 * 2_500).contains(&speech.samples.len()));
    assert!(speech.samples.iter().any(|&s| s > 8_000));
    assert!(!speech.clipped);
}

#[test]
fn a_quiet_room_counts_as_no_answer() {
    let mut ear = Ear::new(RATE).unwrap();
    assert_eq!(ear.hear(tone(7_900, 0.002)), None);
    assert_eq!(ear.hear(tone(200, 0.002)), Some(Hearing::Silence));
}

#[test]
fn short_noises_never_keep_the_microphone_open() {
    let mut ear = Ear::new(RATE).unwrap();
    let room = [tone(960, 0.002), tone(40, 0.3)].concat();
    assert_eq!(ear.hear(room.repeat(8)), None);
    assert_eq!(ear.hear(tone(100, 0.002)), Some(Hearing::Silence));
}

#[test]
fn steady_noise_neither_counts_as_speech_nor_prolongs_an_answer() {
    let mut ear = Ear::new(RATE).unwrap();
    assert_eq!(ear.hear(tone(8_100, 0.015)), Some(Hearing::Silence));
    assert_eq!(ear.hear(tone(600, 0.3)), None);
    assert_eq!(ear.hear(tone(800, 0.015)), None);
    assert_eq!(ear.hear(tone(200, 0.015)), Some(Hearing::Speech));
}

#[test]
fn saturated_or_endless_speech_is_flagged_as_incomplete() {
    let mut loud = Ear::new(RATE).unwrap();
    loud.hear(tone(500, 1.5));
    assert!(for_host(loud.into_speech()).unwrap().clipped);
    let mut endless = Ear::new(RATE).unwrap();
    let syllable = [tone(150, 0.3), tone(50, 0.005)].concat();
    assert_eq!(endless.hear(syllable.repeat(155)), Some(Hearing::Speech));
    let speech = for_host(endless.into_speech()).unwrap();
    assert!(speech.samples.len() <= 16_000 * 30);
    assert!(speech.clipped);
}

#[test]
fn speech_is_finished_only_once_its_last_sample_was_heard() {
    let clip = vec![160; 800];
    let mut voice = Voice::new(&[&clip, &clip], RATE).unwrap();
    let mut played = Vec::new();
    let delay = Duration::from_millis(50);
    let mut calls = 0;
    let mut output = [0.0; 960];
    while !voice.fill(&mut output, 2, delay) {
        played.extend(output);
        calls += 1;
    }
    assert!((25..=27).contains(&calls), "{calls}");
    assert!(played.chunks(2).all(|frame| frame[0] == frame[1]));
    assert!(played.iter().any(|&s| (0.2..0.3).contains(&s)));
}

#[test]
fn a_loudspeaker_with_whole_number_samples_plays_the_same_voice() {
    let loudest = [255; 800];
    let voice = || Voice::new(&[&loudest], 8_000).unwrap();
    let (mut exact, mut short, mut long) = ([0.0; 800], [0_i16; 800], [0_i32; 800]);
    voice().fill(&mut exact, 1, Duration::ZERO);
    voice().fill(&mut short, 1, Duration::ZERO);
    voice().fill(&mut long, 1, Duration::ZERO);
    assert_eq!(exact, [0.992_187_5; 800]);
    assert_eq!(short, [32_512; 800]);
    assert_eq!(long, [2_130_706_432; 800]);
}
