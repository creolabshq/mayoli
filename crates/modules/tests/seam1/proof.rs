use mayoli_core::{
    Action, DrawStrategy, Event, MicState, ReplyId, SpokenPrompt, StepOutput, TargetCapabilities,
};
use mayoli_modules::{Answer, Error, Game, Limits, Package, Slot};
use sha2::{Digest, Sha256};
use std::{env, fs, path::Path};

use super::{Result, settle};

fn binaries() -> std::io::Result<[[u8; 32]; 2]> {
    let runner = env::current_exe()?;
    let tool = Path::new(env!("CARGO_BIN_EXE_mayoli-module"));
    Ok([
        Sha256::digest(fs::read(runner)?).into(),
        Sha256::digest(fs::read(tool)?).into(),
    ])
}

#[test]
fn same_binaries_and_sounds_new_rules() -> Result {
    let before = binaries()?;
    let a = fs::read("tests/echo/a.mayoli")?;
    let b = fs::read("tests/echo/b.mayoli")?;
    let mut slot = Slot::new(
        "echo",
        TargetCapabilities::desktop(),
        DrawStrategy::CatalogOrder,
        Limits {
            file: 256_000,
            storage: 512_000,
        },
    )?;
    slot.install(&a, |_, _| Ok(()))?;
    let old = slot.active().ok_or(Error::Launch)?;
    let new = Package::verify(&b)?;
    assert_ne!(old.manifest().rules, new.manifest().rules);
    assert_eq!(old.manifest().replies.len(), new.manifest().replies.len());
    for reply in &old.manifest().replies {
        let id = ReplyId(reply.id);
        assert_eq!(old.clip(id), new.clip(id));
    }
    let animals = ["chat", "chien"];
    for first in animals {
        for second in animals {
            assert_eq!(wake(&mut slot)?, Some(16));
            assert_eq!(say(&mut slot, first)?, Some(17));
            assert_eq!(say(&mut slot, second)?, None);
            assert_eq!(slot.snapshot().mic, MicState::Off);
        }
    }
    assert_eq!(slot.snapshot().games_completed, 4);
    slot.install(&b, |_, _| Ok(()))?;
    for (index, first) in animals.into_iter().enumerate() {
        let other = animals[1 - index];
        for second in animals {
            for third in animals {
                assert_eq!(wake(&mut slot)?, Some(18));
                assert_eq!(
                    say(&mut slot, first)?,
                    Some(if index == 0 { 17 } else { 16 })
                );
                assert_eq!(say(&mut slot, second)?, Some(19));
                let result = say(&mut slot, third)?;
                if second == other && third == first {
                    assert_eq!(result, None);
                } else {
                    assert_eq!(result, Some(20));
                    assert_eq!(say(&mut slot, other)?, Some(19));
                    assert_eq!(say(&mut slot, first)?, None);
                }
                assert_eq!(slot.snapshot().mic, MicState::Off);
            }
        }
    }
    assert_eq!(slot.snapshot().games_completed, 8);
    let after = binaries()?;
    assert_eq!(before, after);
    for (name, hash) in ["seam1", "mayoli-module"].into_iter().zip(after) {
        print!("{name} SHA-256 (A = B) ");
        for byte in hash {
            print!("{byte:02x}");
        }
        println!();
    }
    Ok(())
}

fn wake(slot: &mut Slot<'_>) -> std::result::Result<Option<u16>, Error> {
    let output = slot.handle(Event::WakeGesture).ok_or(Error::Launch)?;
    play(slot, output)
}

fn say(slot: &mut Slot<'_>, word: &str) -> std::result::Result<Option<u16>, Error> {
    let listen_id = slot.snapshot().active_listen_id.ok_or(Error::Launch)?;
    let closing = slot
        .handle(Event::SpeechCaptured { listen_id })
        .ok_or(Error::Launch)?;
    assert_eq!(
        closing.actions.get(0),
        Some(&Action::CloseMic {
            listen_id: Some(listen_id)
        })
    );
    let captured = slot.mic_closed(listen_id).ok_or(Error::Shutdown)?;
    assert!(slot.mic_closed(listen_id).is_none());
    let request = captured
        .actions
        .iter()
        .find_map(|a| match a {
            Action::RequestHostTurn(r) => Some(*r),
            _ => None,
        })
        .ok_or(Error::Launch)?;
    assert_eq!(request.context.dialogue_turn, slot.snapshot().dialogue_turn);
    settle(slot, captured)?;
    let Game::Dialogue { words, .. } = &slot.active().ok_or(Error::Launch)?.manifest().game else {
        return Err(Error::Manifest);
    };
    assert_eq!(words, &["chat", "chien"]);
    let choice = words
        .iter()
        .position(|w| w == word)
        .ok_or(Error::Manifest)?;
    let output = slot
        .answer(listen_id, request.attempt, Answer::Word(choice as u8))
        .ok_or(Error::Launch)?;
    play(slot, output)
}

fn play(slot: &mut Slot<'_>, step: StepOutput) -> std::result::Result<Option<u16>, Error> {
    match settle(slot, step)?.as_slice() {
        [] => Ok(None),
        [SpokenPrompt::Reply(reply)] => Ok(Some(reply.raw())),
        _ => Err(Error::Launch),
    }
}
