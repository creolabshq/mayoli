use super::{
    ADULT, Result, manifest,
    support::{connect, dispatch, mayoli_key, registry, settle},
    voice::LAN,
};
use ed25519_dalek::SigningKey;
use mayoli_core::{
    Action, DrawStrategy, Event, HintPolicy, ListenId, PhaseKind, QuizConfig, Reauthenticated,
    TargetCapabilities,
};
use mayoli_modules::{Block, Error, Limits, Package, Shelf, Target, pack, sign_notices};
use serde_json::json;

const QUIZ: &[u8] = include_bytes!("../../../../modules/bebes-animaux/quiz.mayoli");
const QUIZ_ID: &str = "bebes-animaux";

fn game(id: &str, version: u32, key: u8) -> std::result::Result<Vec<u8>, Error> {
    let mut input = manifest();
    input["id"] = json!(id);
    input["version"] = json!(version);
    pack(
        &SigningKey::from_bytes(&[key; 32]),
        &input.to_string(),
        |_| Ok(vec![20; 800]),
    )
}

fn shelf(storage: usize) -> Result<Shelf<'static>> {
    let mut shelf = Shelf::new(
        "echo",
        TargetCapabilities::desktop(),
        DrawStrategy::CatalogOrder,
        Limits {
            file: 3_000_000,
            storage,
            fuel: 0,
        },
        registry(Target::Desktop),
    )?;
    shelf.restore(game("echo", 1, 1)?)?;
    connect(shelf.current_mut())?;
    Ok(shelf)
}

fn wake(shelf: &mut Shelf<'_>) -> Result<ListenId> {
    let step = shelf.handle(Event::WakeGesture).ok_or(Error::Launch)?;
    settle(shelf.current_mut(), step)?;
    dispatch(shelf.current_mut(), Event::HostReady(LAN))?;
    Ok(shelf
        .current()
        .snapshot()
        .active_listen_id
        .ok_or(Error::Launch)?)
}

fn stop(shelf: &mut Shelf<'_>) -> Result {
    let step = shelf.handle(Event::StopGesture).ok_or(Error::Launch)?;
    settle(shelf.current_mut(), step)?;
    Ok(())
}

#[test]
fn the_next_wake_opens_the_chosen_game_with_the_same_access() -> Result {
    let mut shelf = shelf(6_000_000)?;
    assert_eq!(
        shelf.install(Reauthenticated(mayoli_core::DeviceId(9)), QUIZ, |_, _| Ok(
            ()
        )),
        Err(Error::AccessDenied)
    );
    shelf.install(ADULT, QUIZ, |_, _| Ok(()))?;
    assert_eq!(shelf.next(), "echo");
    assert!(shelf.access().can_configure(ADULT));

    let first = wake(&mut shelf)?;
    shelf.choose(QUIZ_ID)?;
    assert_eq!(shelf.next(), QUIZ_ID);
    assert_eq!(shelf.current().id(), "echo");
    assert_eq!(shelf.current().snapshot().active_listen_id, Some(first));
    stop(&mut shelf)?;

    let step = shelf.handle(Event::WakeGesture).ok_or(Error::Launch)?;
    settle(shelf.current_mut(), step)?;
    let state = shelf.current().snapshot();
    assert_eq!((state.connected, state.active_listen_id), (None, None));
    let second = wake(&mut shelf)?;
    assert_eq!(shelf.current().id(), QUIZ_ID);
    assert_eq!(shelf.current().snapshot().phase, PhaseKind::OfferPlay);
    assert!(second > first);
    assert_eq!(shelf.choose("absent"), Err(Error::Identity));
    Ok(())
}

#[test]
fn a_failed_launch_of_another_game_leaves_the_current_one_ready() -> Result {
    let mut shelf = shelf(6_000_000)?;
    let refuse_speech = |package: &Package<'_>, action| match action {
        Action::Speak { .. } if package.manifest().id == "other" => Err(Error::Launch),
        _ => Ok(()),
    };
    assert_eq!(
        shelf.install(ADULT, game("other", 1, 1)?, refuse_speech),
        Err(Error::Launch)
    );
    assert!(shelf.slot("other").is_none());
    assert_eq!(shelf.current().id(), "echo");
    wake(&mut shelf)?;

    let stuck = shelf.install(ADULT, game("other", 1, 1)?, |_, action| match action {
        Action::CloseMic { .. } => Err(Error::Shutdown),
        _ => Ok(()),
    });
    assert_eq!(stuck, Err(Error::Shutdown));
    shelf.install(ADULT, game("other", 1, 1)?, |_, _| Ok(()))?;
    wake(&mut shelf)?;
    assert_eq!(shelf.current().id(), "echo");
    Ok(())
}

#[test]
fn removing_the_current_game_opens_another_and_keeps_its_author() -> Result {
    let mut shelf = shelf(6_000_000)?;
    shelf.install(ADULT, QUIZ, |_, _| Ok(()))?;
    wake(&mut shelf)?;
    shelf.remove(ADULT, "echo", |_, _| Ok(()))?;
    assert_eq!(shelf.current().id(), QUIZ_ID);
    assert_eq!(
        shelf.install(ADULT, game("echo", 9, 2)?, |_, _| Ok(())),
        Err(Error::Author)
    );
    shelf.install(ADULT, game("echo", 1, 1)?, |_, _| Ok(()))?;
    shelf.remove(ADULT, QUIZ_ID, |_, _| Ok(()))?;
    shelf.remove(ADULT, "echo", |_, _| Ok(()))?;
    assert!(shelf.slots().all(|slot| slot.active().is_none()));
    assert!(shelf.access().can_configure(ADULT));
    shelf.install(ADULT, QUIZ, |_, _| Ok(()))?;
    wake(&mut shelf)?;
    assert_eq!(shelf.current().id(), QUIZ_ID);
    Ok(())
}

#[test]
fn adult_settings_wait_for_the_next_wake_and_survive_an_update() -> Result {
    let mut shelf = shelf(6_000_000)?;
    shelf.install(ADULT, QUIZ, |_, _| Ok(()))?;
    let signed = shelf.slot(QUIZ_ID).ok_or(Error::Launch)?.settings();
    assert_eq!(signed, Some(QuizConfig::v1_preset()));
    let chosen = QuizConfig::new(
        3,
        QuizConfig::v1_preset().difficulty(),
        1,
        1,
        HintPolicy::Disabled,
    )?;
    assert_eq!(shelf.configure("echo", chosen), Err(Error::Identity));

    shelf.choose(QUIZ_ID)?;
    wake(&mut shelf)?;
    shelf.configure(QUIZ_ID, chosen)?;
    let playing = shelf.current().active_core().ok_or(Error::Launch)?.config();
    assert_eq!(playing, QuizConfig::v1_preset());
    stop(&mut shelf)?;
    wake(&mut shelf)?;
    let playing = shelf.current().active_core().ok_or(Error::Launch)?.config();
    assert_eq!(playing, chosen);
    shelf.remove(ADULT, QUIZ_ID, |_, _| Ok(()))?;
    shelf.install(ADULT, QUIZ, |_, _| Ok(()))?;
    let slot = shelf.slot(QUIZ_ID).ok_or(Error::Launch)?;
    assert_eq!(slot.settings(), Some(QuizConfig::v1_preset()));
    Ok(())
}

#[test]
fn every_game_counts_against_the_same_storage_and_recall_list() -> Result {
    let echo = game("echo", 1, 1)?;
    let mut shelf = shelf(echo.len() * 5 / 2)?;
    let other = game("other", 1, 1)?;
    shelf.install(ADULT, other.clone(), |_, _| Ok(()))?;
    assert_eq!(
        shelf.install(ADULT, game("third", 1, 1)?, |_, _| Ok(())),
        Err(Error::Space)
    );
    assert_eq!(
        shelf.install(ADULT, game("other", 2, 1)?, |_, _| Ok(())),
        Err(Error::Space)
    );
    let hex: String = Package::verify(&other)?
        .fingerprint()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let list = json!({
        "revision": 1, "incompatibilities": [],
        "recalls": [{"fingerprint": hex, "reason": "Consigne dangereuse"}]
    });
    let list = sign_notices(&mayoli_key(), &list.to_string())?;
    let registry = registry(Target::Desktop).apply(&list)?;
    shelf.enforce(&registry, |_, _| Err(Error::Shutdown))?;
    let blocked = shelf.slot("other").ok_or(Error::Launch)?.block();
    assert!(matches!(blocked, Some(Block::Recalled { .. })));
    assert_eq!(
        shelf.install(ADULT, other, |_, _| Ok(())),
        Err(Error::Recalled)
    );
    wake(&mut shelf)?;
    Ok(())
}
