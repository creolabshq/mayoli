use std::time::Duration;

use mayoli_desktop::ear::{Ear, Hearing};
use mayoli_desktop::sound::Voice;

const RATE: usize = 48_000;

fn tone(ms: usize, level: f32) -> Vec<f32> {
    (0..RATE * ms / 1_000)
        .map(|i| level * (i as f32 * 220.0 * std::f32::consts::TAU / RATE as f32).sin())
        .collect()
}

#[test]
fn speech_ends_after_a_short_silence_and_leaves_as_mono_16_khz() {
    let mut ear = Ear::new(RATE);
    assert_eq!(ear.hear(tone(2_000, 0.001)), None);
    assert_eq!(ear.hear(tone(1_000, 0.3)), None);
    assert_eq!(ear.hear(tone(500, 0.0)), None);
    assert_eq!(ear.hear(tone(1_000, 0.0)), Some(Hearing::Speech));
    assert_eq!(ear.hear(tone(2_000, 0.3)), None);
    let (samples, clipped) = ear.into_capture().for_host().unwrap();
    assert!((16 * 2_000..16 * 2_500).contains(&samples.len()));
    assert!(samples.iter().any(|&s| s > 8_000));
    assert!(!clipped);
}

#[test]
fn a_quiet_room_counts_as_no_answer() {
    let mut ear = Ear::new(RATE);
    assert_eq!(ear.hear(tone(7_900, 0.002)), None);
    assert_eq!(ear.hear(tone(200, 0.002)), Some(Hearing::Silence));
}

#[test]
fn steady_noise_neither_counts_as_speech_nor_prolongs_an_answer() {
    let mut ear = Ear::new(RATE);
    assert_eq!(ear.hear(tone(8_100, 0.015)), Some(Hearing::Silence));
    assert_eq!(ear.hear(tone(600, 0.3)), None);
    assert_eq!(ear.hear(tone(800, 0.015)), None);
    assert_eq!(ear.hear(tone(200, 0.015)), Some(Hearing::Speech));
}

#[test]
fn saturated_or_endless_speech_is_flagged_as_incomplete() {
    let mut loud = Ear::new(RATE);
    loud.hear(tone(500, 1.5));
    assert!(loud.into_capture().for_host().unwrap().1);
    let mut endless = Ear::new(RATE);
    let syllable = [tone(150, 0.3), tone(50, 0.005)].concat();
    assert_eq!(endless.hear(syllable.repeat(155)), Some(Hearing::Speech));
    let (samples, clipped) = endless.into_capture().for_host().unwrap();
    assert!(samples.len() <= 16_000 * 30);
    assert!(clipped);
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
