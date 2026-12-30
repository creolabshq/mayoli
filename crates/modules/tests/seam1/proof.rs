use mayoli_core::{Event, MicState, ReplyId, SpokenPrompt, StepOutput};
use mayoli_modules::{Answer, Error, Game, Package, Slot};
use sha2::{Digest, Sha256};
use std::{env, fs, path::Path};

use super::{
    Result,
    support::{ADULT, capture, echo_slot, settle},
};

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
    let mut slot = echo_slot()?;
    slot.install(ADULT, &a, |_, _| Ok(()))?;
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
            assert_eq!(wake(&mut slot)?, Some(30));
            assert_eq!(say(&mut slot, first)?, Some(31));
            assert_eq!(say(&mut slot, second)?, None);
            assert_eq!(slot.snapshot().mic, MicState::Off);
        }
    }
    assert_eq!(slot.snapshot().games_completed, 4);
    slot.install(ADULT, &b, |_, _| Ok(()))?;
    for (index, first) in animals.into_iter().enumerate() {
        let other = animals[1 - index];
        for second in animals {
            for third in animals {
                assert_eq!(wake(&mut slot)?, Some(32));
                assert_eq!(
                    say(&mut slot, first)?,
                    Some(if index == 0 { 31 } else { 30 })
                );
                assert_eq!(say(&mut slot, second)?, Some(33));
                let result = say(&mut slot, third)?;
                if second == other && third == first {
                    assert_eq!(result, None);
                } else {
                    assert_eq!(result, Some(34));
                    assert_eq!(say(&mut slot, other)?, Some(33));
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
    let request = capture(slot)?;
    let Game::Dialogue { words, .. } = &slot.active().ok_or(Error::Launch)?.manifest().game else {
        return Err(Error::Manifest);
    };
    assert_eq!(words, &["chat", "chien"]);
    let choice = words
        .iter()
        .position(|w| w == word)
        .ok_or(Error::Manifest)?;
    let output = slot
        .answer(
            request.destination,
            request.listen_id,
            request.attempt,
            Answer::Word(choice as u8),
        )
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
