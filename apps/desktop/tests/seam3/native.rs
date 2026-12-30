use std::path::Path;

use mayoli_core::{PhaseKind, TurnStageKind};
use mayoli_desktop::engines::load;
use mayoli_desktop::target::{INTEGRATED, Input};

use crate::game::Game;
use crate::line::{Computer, choose, visible};

const TARGET: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target");

fn say(game: &mut Game, words: &str) {
    game.until(|state| state.stage == TurnStageKind::Listening);
    let voice = std::fs::read(format!("{TARGET}/voices/Thomas-{words}.pcm")).unwrap();
    game.target.devices().voice = voice
        .as_chunks()
        .0
        .iter()
        .map(|&sample| f32::from(i16::from_le_bytes(sample)) / f32::from(i16::MAX))
        .collect();
    game.speak();
}

#[test]
fn a_synthetic_voice_plays_offline_with_the_integrated_engines() {
    let target = Path::new(TARGET);
    let engines = load(&target.join("debug"), &target.join("models")).unwrap();
    let computer = Computer::new(INTEGRATED, engines);
    let mut game = visible();
    let _news = choose(&mut game, computer.dial());
    game.until(|state| state.connected.is_some());
    game.inputs.send(Input::Tap).unwrap();
    say(&mut game, "oui");
    game.until(|state| state.phase == PhaseKind::InQuestion);
    say(&mut game, "chaton");
    let first = game.state().active_listen_id;
    game.until(|state| state.stage == TurnStageKind::Listening && state.active_listen_id != first);
    assert_eq!(game.state().connected, Some(INTEGRATED));
    assert_eq!(game.state().attempts_used, 0);
}
