use std::cell::Cell;
use std::net::Ipv4Addr;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

use mayoli_core::{
    Action, ActionFailure, ActionId, Command, CoreSnapshot, CriticalIncident, DrawStrategy, Effect,
    Event, GameVisibility, HostProposal, HostTurnRequest, LinkFailure, ListenId,
    ListeningIndicator, MicState, PAUSED_PROMPT, PhaseKind, QUESTION_CAT, QuizConfig, ReplyId,
    StepOutput, TargetCapabilities, TurnStageKind, Verdict,
};
use mayoli_desktop::library::{GAME, Library, RECALLS};
use mayoli_desktop::line::{Dial, Line, Trouble};
use mayoli_desktop::target::{Change, Devices, INTEGRATED, Input, Target};
use mayoli_host::Error;
use mayoli_host::line::Place;
use mayoli_host::link::{HostLink, PublicKey, Recording, StaticSecret, TargetLink};
use mayoli_host::sound::{Ear, Hearing, RATE, Speech};
use mayoli_modules::{Package, Shelf, quiz};

use crate::shelf::{Home, QUIZ, game as signed};
use crate::support::{REFERENCE_QUIZ, SimulatedTarget, ask, confirm, effects};

type Trace = Vec<(CoreSnapshot, Vec<Action>)>;

pub struct Simulated {
    pub inputs: Sender<Input>,
    pub clock: Rc<Cell<u64>>,
    pub holds_speech: bool,
    pub closes_on_sign: bool,
    pub sign: Option<ListeningIndicator>,
    pub speaking: Option<ActionId>,
    pub played: Vec<Vec<u8>>,
    pub silenced: usize,
    pub mic: Option<ListenId>,
    pub mic_broken: bool,
    pub mic_action: Option<ActionId>,
    pub mic_losses: usize,
    pub voice: Vec<i16>,
    pub asked: Vec<(Action, Arc<Recording>)>,
    pub hung_up: usize,
    pub line: Option<Line>,
    pub health: Option<Sender<Result<(), Trouble>>>,
    pub state: Option<CoreSnapshot>,
    pub actions: Vec<Action>,
    pub changes: Vec<Result<(), mayoli_modules::Error>>,
    pub dialled: Vec<[u8; 32]>,
    pub rehearsed: Vec<bool>,
}

impl Simulated {
    fn done(&mut self, action_id: ActionId) {
        self.inputs
            .send(Input::Done {
                action_id,
                failure: None,
            })
            .unwrap();
    }
}

impl Devices for Simulated {
    fn now_ms(&self) -> u64 {
        self.clock.get()
    }

    fn show(&mut self, action_id: ActionId, indicator: ListeningIndicator) {
        self.sign = Some(indicator);
        if self.closes_on_sign {
            let closed = Input::Visibility(GameVisibility::Closed);
            self.inputs.send(closed).unwrap();
        }
        self.done(action_id);
    }

    fn play(&mut self, action_id: ActionId, clips: &[&[u8]]) {
        assert_eq!(self.mic, None);
        self.played.push(clips.concat());
        self.speaking = Some(action_id);
        if !self.holds_speech {
            self.done(action_id);
        }
    }

    fn silence(&mut self) {
        self.silenced += 1;
        self.speaking = None;
    }

    fn spoken(&mut self, action_id: ActionId) {
        self.speaking.take_if(|speaking| *speaking == action_id);
    }

    fn open_mic(&mut self, action_id: ActionId, listen_id: ListenId) -> bool {
        assert!(matches!(
            self.sign,
            Some(ListeningIndicator::Attentive | ListeningIndicator::PausedListening)
        ));
        self.mic = (!self.mic_broken).then_some(listen_id);
        self.mic_action = Some(action_id);
        self.mic.is_some()
    }

    fn lose_mic(&mut self) {
        self.mic = None;
        self.mic_losses += 1;
    }

    fn close_mic(&mut self) -> Option<Speech> {
        self.mic.take()?;
        let mut ear = Ear::new(RATE).unwrap();
        ear.hear(self.voice.iter().copied());
        Some(ear.into_speech())
    }

    fn leave_host(&mut self) {
        self.line = None;
    }

    fn dial(&mut self, dial: Dial, game: [u8; 32]) {
        self.dialled.push(game);
        self.line = self.health.clone().map(|health| {
            Line::open(dial, game, self.inputs.clone(), move |state| {
                health.send(state).unwrap_or_default();
            })
        });
    }

    fn rehearse(&mut self, dial: Option<(Dial, [u8; 32])>) {
        self.rehearsed.push(dial.is_some());
    }

    fn shelved(&mut self, _: &Shelf<'static>, change: Option<Result<(), mayoli_modules::Error>>) {
        self.changes.extend(change);
    }

    fn ask(&mut self, action: Action, computed: String, recording: Arc<Recording>) {
        assert_eq!(self.mic, None);
        if let Some(line) = &self.line {
            line.ask(action, computed, recording.clone());
        }
        self.asked.push((action, recording));
    }

    fn hang_up(&mut self) {
        self.hung_up += 1;
        if let Some(line) = &self.line {
            line.release();
        }
    }

    fn publish(&mut self, state: CoreSnapshot, step: &StepOutput) {
        self.state = Some(state);
        self.actions.extend(step.actions.iter().copied());
    }
}

pub struct Game {
    pub target: Target<Simulated>,
    pub inputs: Sender<Input>,
    pub clock: Rc<Cell<u64>>,
    pub home: Home,
    trace: Trace,
}

impl Game {
    pub fn closed(draw: DrawStrategy) -> Self {
        let (inputs, inbox) = channel();
        let clock = Rc::new(Cell::new(0));
        let devices = Simulated {
            inputs: inputs.clone(),
            clock: clock.clone(),
            holds_speech: false,
            closes_on_sign: false,
            sign: None,
            speaking: None,
            played: Vec::new(),
            silenced: 0,
            mic: None,
            mic_broken: false,
            mic_action: None,
            mic_losses: 0,
            voice: vec![16_000; 320],
            asked: Vec::new(),
            hung_up: 0,
            line: None,
            health: None,
            state: None,
            actions: Vec::new(),
            changes: Vec::new(),
            dialled: Vec::new(),
            rehearsed: Vec::new(),
        };
        let home = Home::default();
        Self {
            target: Target::new(devices, inbox, home.library.shelf(draw).unwrap()),
            inputs,
            clock,
            home,
            trace: Vec::new(),
        }
    }

    pub fn open() -> Self {
        let mut game = Self::closed(DrawStrategy::CatalogOrder);
        game.connect();
        game.send(Input::Visibility(GameVisibility::Visible));
        game
    }

    fn connect(&mut self) {
        self.send(Input::HostChosen(nowhere()));
        self.send(Input::Authenticated(INTEGRATED));
        self.send(Input::Host(Event::HostReady(INTEGRATED)));
    }

    pub fn send(&mut self, input: Input) {
        self.inputs.send(input).unwrap();
        for _ in 0..24 {
            self.target.step(Duration::ZERO);
            let actions = std::mem::take(&mut self.target.devices().actions);
            self.trace.push((self.target.snapshot(), actions));
        }
    }

    pub fn wait(&mut self, ms: u64) {
        self.clock.set(self.clock.get() + ms);
        self.target.step(Duration::ZERO);
    }

    pub fn until(&mut self, reached: impl Fn(&CoreSnapshot) -> bool) {
        for _ in 0..6_000 {
            self.target.step(Duration::from_millis(10));
            if reached(&self.state()) {
                return;
            }
        }
        panic!("never reached from {:?}", self.state());
    }

    pub fn speak(&mut self) {
        let listen_id = self.state().active_listen_id.unwrap();
        self.inputs
            .send(Input::Heard(listen_id, Hearing::Speech))
            .unwrap();
    }

    pub fn state(&self) -> CoreSnapshot {
        self.target.snapshot()
    }

    pub fn say(&mut self) -> HostTurnRequest {
        let listen_id = self.state().active_listen_id.unwrap();
        self.send(Input::Heard(listen_id, Hearing::Speech));
        match self.target.devices().asked.last().unwrap().0 {
            Action::RequestHostTurn(request) => request,
            other => panic!("unexpected request {other:?}"),
        }
    }

    fn answer(&mut self, verdict: Verdict, items: &[Effect]) {
        let request = self.say();
        self.send(Input::Host(Event::HostProposal(HostProposal {
            source: request.destination,
            listen_id: request.listen_id,
            attempt: request.attempt,
            verdict,
            effects: effects(items),
        })));
    }

    pub fn start_quiz(&mut self) {
        self.send(Input::Tap);
        self.answer(Verdict::AcceptPlay, &[Effect::StartGame]);
        assert_eq!(self.state().phase, PhaseKind::InQuestion);
        assert_eq!(self.state().stage, TurnStageKind::Listening);
    }
}

pub fn nowhere() -> Dial {
    Dial {
        place: Place::ThisComputer((Ipv4Addr::LOCALHOST, 0).into()),
        link: INTEGRATED,
        secret: StaticSecret::random(),
        host: PublicKey::from(&StaticSecret::random()),
    }
}

fn changes(trace: Trace) -> Trace {
    let mut changes = Trace::new();
    for (state, actions) in trace {
        if !actions.is_empty() || changes.last().is_none_or(|(last, _)| *last != state) {
            changes.push((state, actions));
        }
    }
    changes
}

#[test]
fn the_mini_app_and_the_core_produce_identical_states_and_actions() {
    let mut core = SimulatedTarget::new(
        QuizConfig::v1_preset(),
        TargetCapabilities::desktop(),
        DrawStrategy::Seeded(42),
    );
    core.step(Event::Ready);
    core.settle_adapter();
    let mut game = Game::closed(DrawStrategy::Seeded(42));
    game.connect();
    game.send(Input::Visibility(GameVisibility::Visible));
    core.trace.clear();
    game.trace.clear();
    core.step(Event::WakeGesture);
    core.settle_adapter();
    core.submit_turn(Verdict::AcceptPlay, &[Effect::StartGame]);
    game.start_quiz();
    let mut finals = Vec::new();
    for (verdict, effects) in REFERENCE_QUIZ {
        let question = core.snapshot().current_question;
        core.submit_turn(verdict, &effects(question));
        game.answer(verdict, &effects(question));
        finals.push(game.state().score);
    }
    let expected = core
        .trace
        .iter()
        .map(|(state, step)| (*state, step.actions.iter().copied().collect()))
        .collect();
    let (expected, actual) = (changes(expected), changes(game.trace));
    for (step, (expected, actual)) in expected.iter().zip(&actual).enumerate() {
        assert_eq!(expected, actual, "diverged at step {step}");
    }
    assert_eq!(expected.len(), actual.len());
    assert_eq!(finals, [0, 1, 2, 2, 2, 2, 3, 0]);
}

fn encrypted_link() -> TargetLink {
    let (host, target) = (StaticSecret::random(), StaticSecret::random());
    let (host_key, target_key) = (PublicKey::from(&host), PublicKey::from(&target));
    let here = (Ipv4Addr::LOCALHOST, 50_000).into();
    let (called, hello) = HostLink::initiate(&host, &target_key, INTEGRATED, here).unwrap();
    let (waiting, answer) =
        TargetLink::accept(&target, &host_key, INTEGRATED, here, [0; 32], &hello).unwrap();
    let (_, confirmation) = called.finish(&answer).unwrap();
    waiting.finish(&confirmation).unwrap()
}

fn clip(id: ReplyId) -> Vec<u8> {
    Package::verify(GAME).unwrap().clip(id).unwrap().to_vec()
}

#[test]
fn a_gesture_on_the_character_wakes_and_resumes_with_adapted_replies() {
    let mut game = Game::open();
    assert_eq!(game.target.devices().played, [clip(quiz::CHARACTER_WAKE)]);
    assert_eq!(game.target.devices().speaking, None);
    assert_eq!(game.state().phase, PhaseKind::Resting);
    game.start_quiz();
    game.answer(
        Verdict::Command(Command::Pause),
        &[
            Effect::Speak {
                reply: PAUSED_PROMPT,
            },
            Effect::EnterPause,
        ],
    );
    assert_eq!(
        game.target.devices().played.last(),
        Some(&clip(quiz::CHARACTER_PAUSE))
    );
    assert_eq!(game.state().indicator, ListeningIndicator::PausedListening);
    assert_eq!(game.state().mic, MicState::Open);
    game.wait(30_000);
    assert_eq!(game.target.devices().mic, None);
    assert_eq!(game.state().indicator, ListeningIndicator::MicOff);
    game.send(Input::Tap);
    assert_eq!(game.state().phase, PhaseKind::InQuestion);
    assert!(game.target.devices().mic.is_some());
}

#[test]
fn stopping_works_offline_at_every_stage_of_a_turn() {
    let speaking = |game: &mut Game| {
        game.target.devices().holds_speech = true;
        game.send(Input::Tap);
        assert_eq!(game.state().stage, TurnStageKind::Speaking);
    };
    let listening = |game: &mut Game| game.start_quiz();
    let deciding = |game: &mut Game| {
        game.start_quiz();
        game.say();
        assert_eq!(game.state().stage, TurnStageKind::AwaitingHost);
    };
    let disconnected = |game: &mut Game| {
        game.start_quiz();
        game.send(Input::Host(Event::LinkLost {
            link: INTEGRATED,
            cause: LinkFailure::Disconnected,
        }));
        assert_eq!(game.state().connected, None);
    };
    let stages: [fn(&mut Game); 4] = [speaking, listening, deciding, disconnected];
    for reach in stages {
        let mut game = Game::open();
        reach(&mut game);
        game.target.devices().holds_speech = false;
        game.send(Input::Stop);
        assert_eq!(game.state().phase, PhaseKind::Resting);
        assert_eq!(game.state().mic, MicState::Off);
        assert_eq!(game.target.devices().mic, None);
        assert_eq!(game.target.devices().sign, Some(ListeningIndicator::MicOff));
    }
}

#[test]
fn hiding_minimizing_or_locking_cuts_the_mic_and_requires_a_gesture() {
    for away in [
        GameVisibility::Hidden,
        GameVisibility::Minimized,
        GameVisibility::Locked,
    ] {
        let mut game = Game::open();
        game.start_quiz();
        game.send(Input::Visibility(away));
        assert_eq!(game.target.devices().mic, None);
        assert_eq!(game.state().mic, MicState::Off);
        game.send(Input::Tap);
        game.send(Input::Visibility(GameVisibility::Visible));
        game.send(Input::Host(Event::HostReady(INTEGRATED)));
        assert_eq!(game.target.devices().mic, None);
        assert_eq!(game.state().current_question, Some(QUESTION_CAT));
        game.send(Input::Tap);
        assert_eq!(
            game.target.devices().played.last(),
            Some(&clip(ask(QUESTION_CAT)))
        );
        assert!(game.target.devices().mic.is_some());
    }
}

#[test]
fn leaving_while_the_host_decides_erases_the_recording_and_ignores_the_late_answer() {
    let mut game = Game::open();
    game.start_quiz();
    let request = game.say();
    let (action, recording) = game.target.devices().asked.pop().unwrap();
    assert_eq!(Arc::strong_count(&recording), 2);
    game.send(Input::Visibility(GameVisibility::Hidden));
    assert_eq!(Arc::strong_count(&recording), 1);
    let sent = encrypted_link().send(action, "", &recording, Vec::new());
    assert_eq!(sent, Err(Error::Interrupted));
    assert_eq!(game.target.devices().hung_up, 1);
    game.send(Input::Host(Event::HostProposal(HostProposal {
        source: request.destination,
        listen_id: request.listen_id,
        attempt: request.attempt,
        verdict: Verdict::CorrectAnswer,
        effects: effects(&[
            Effect::ConsumeAttempt { count: 1 },
            Effect::AwardPoints { points: 2 },
            Effect::Speak {
                reply: confirm(QUESTION_CAT),
            },
            Effect::AdvanceQuestion,
        ]),
    })));
    assert_eq!(game.state().score, 0);
    assert_eq!(game.state().current_question, Some(QUESTION_CAT));
}

#[test]
fn a_connected_host_that_never_decides_waits_for_a_gesture() {
    let mut game = Game::open();
    game.start_quiz();
    let request = game.say();
    let malformed = Event::HostMalformed {
        source: request.destination,
        listen_id: request.listen_id,
        attempt: request.attempt,
    };
    game.send(Input::Host(malformed));
    let (action, recording) = game.target.devices().asked.pop().unwrap();
    game.send(Input::Host(malformed));
    game.wait(59_999);
    assert_eq!(game.state().stage, TurnStageKind::AwaitingHost);
    game.wait(1);
    assert_eq!(game.target.devices().hung_up, 1);
    let sent = encrypted_link().send(action, "", &recording, Vec::new());
    assert_eq!(sent, Err(Error::Interrupted));
    for _ in 0..3 {
        game.send(Input::Host(Event::HostReady(INTEGRATED)));
        assert_eq!(game.state().stage, TurnStageKind::WaitingForRetryGesture);
        assert_eq!(game.target.devices().mic, None);
    }
    assert_eq!(game.state().attempts_used, 0);
    game.send(Input::Tap);
    assert_eq!(game.state().stage, TurnStageKind::Listening);
    assert_eq!(game.state().current_question, Some(QUESTION_CAT));
}

#[test]
fn late_news_from_the_previous_host_never_reaches_the_new_one() {
    let mut game = Game::open();
    let late = [
        Input::HostChosen(nowhere()),
        Input::Authenticated(INTEGRATED),
        Input::Host(Event::HostReady(INTEGRATED)),
        Input::Host(Event::CriticalIncident(CriticalIncident::HostIdentity(
            INTEGRATED,
        ))),
    ];
    for input in late {
        game.inputs.send(input).unwrap();
    }
    game.send(Input::Tap);
    assert_eq!(game.state().incident, None);
    assert_eq!(game.state().connected, None);
    game.connect();
    assert_eq!(game.state().connected, Some(INTEGRATED));
}

#[test]
fn closing_the_game_erases_its_state_and_ends_the_session() {
    let mut game = Game::open();
    game.start_quiz();
    game.inputs
        .send(Input::Visibility(GameVisibility::Closed))
        .unwrap();
    assert!(!game.target.step(Duration::ZERO));
    let state = game.state();
    assert_eq!(game.target.devices().mic, None);
    assert_eq!(state.phase, PhaseKind::Resting);
    assert_eq!(state.current_question, None);
    assert_eq!(state.total_questions, 0);
    assert_eq!(state.connected, None);
}

#[test]
fn leaving_during_the_first_invitation_silences_it_and_a_gesture_still_starts_the_game() {
    for interruption in [
        Input::Stop,
        Input::Visibility(GameVisibility::Hidden),
        Input::Visibility(GameVisibility::Locked),
    ] {
        let mut game = Game::closed(DrawStrategy::CatalogOrder);
        game.connect();
        game.target.devices().holds_speech = true;
        game.send(Input::Visibility(GameVisibility::Visible));
        assert_eq!(game.state().stage, TurnStageKind::Speaking);
        game.send(interruption);
        assert_eq!(game.target.devices().silenced, 1);
        assert_eq!(game.state().stage, TurnStageKind::Idle);
        game.target.devices().holds_speech = false;
        game.send(Input::Visibility(GameVisibility::Visible));
        assert_eq!(game.target.devices().played.len(), 1);
        game.start_quiz();
    }
}

#[test]
fn a_failed_microphone_or_loudspeaker_never_leaves_the_mic_open() {
    let mut game = Game::open();
    game.target.devices().mic_broken = true;
    game.send(Input::Tap);
    assert_eq!(game.state().stage, TurnStageKind::WaitingForRetryGesture);
    assert_eq!(game.state().mic, MicState::Off);

    let mut game = Game::open();
    game.target.devices().holds_speech = true;
    game.send(Input::Tap);
    let action_id = game.target.devices().speaking.unwrap();
    game.target.devices().holds_speech = false;
    game.send(Input::Done {
        action_id,
        failure: Some(ActionFailure::SpeechPlayback),
    });
    assert_eq!(game.target.devices().mic, None);
    assert_eq!(game.state().mic, MicState::Off);
}

#[test]
fn a_new_game_waits_for_the_window_then_plays_at_the_next_wake_and_survives_a_restart() {
    let mut game = Game::open();
    game.start_quiz();
    let quiz = Package::verify(GAME).unwrap().fingerprint();
    let (first, second) = (signed("autre", 1, 1), signed("autre", 2, 1));
    game.send(Input::Visibility(GameVisibility::Hidden));
    assert!(game.target.devices().changes.is_empty());
    game.send(Input::Manage(Change::Install(first.clone())));
    assert!(game.target.shelf().slot("autre").is_none());
    assert_eq!(game.state().phase, PhaseKind::Resting);

    game.send(Input::Visibility(GameVisibility::Visible));
    game.send(Input::Manage(Change::PlayNext("autre".to_owned())));
    let installed = Package::verify(first.clone()).unwrap().fingerprint();
    assert!(game.target.devices().changes.iter().all(Result::is_ok));
    assert_eq!(game.target.shelf().current().id(), "autre");
    assert_eq!(game.target.devices().dialled, [quiz, installed]);

    game.send(Input::Manage(Change::Install(second)));
    let settings = quiz::Settings {
        questions: 1,
        ..QuizConfig::v1_preset().into()
    };
    let configure = Change::Configure("autre".to_owned(), settings);
    game.send(Input::Manage(configure));
    let changes = &mut game.target.devices().changes;
    assert!(changes.drain(..).all(|change| change.is_ok()));
    game.send(Input::Manage(Change::Install(first)));
    let refused = Err(mayoli_modules::Error::Version);
    assert!(game.target.devices().changes.contains(&refused));

    let library = &game.home.library;
    let package = Package::verify(signed("autre", 2, 1)).unwrap();
    library.add(Arc::new(package)).unwrap();
    library.keep(game.target.shelf()).unwrap();
    let folder = game.home.folder.path().to_owned();
    let again = Library::open(folder, RECALLS).unwrap();
    let shelf = again.shelf(DrawStrategy::CatalogOrder).unwrap();
    assert_eq!(shelf.next(), "autre");
    let slot = shelf.slot("autre").unwrap();
    assert_eq!(slot.active().unwrap().manifest().version, 2);
    assert_eq!(slot.settings().unwrap().question_count(), 1);

    game.send(Input::Manage(Change::Remove("autre".to_owned())));
    assert_eq!(game.target.shelf().current().id(), QUIZ);
    assert_eq!(game.target.devices().dialled.last(), Some(&quiz));
}

#[test]
fn a_launch_interrupted_by_the_window_keeps_the_previous_games() {
    let mut game = Game::open();
    game.target.devices().holds_speech = true;
    for input in [
        Input::Manage(Change::Install(signed("autre", 1, 1))),
        Input::Visibility(GameVisibility::Hidden),
    ] {
        game.inputs.send(input).unwrap();
    }
    game.target.devices().changes.clear();
    game.target.step(Duration::ZERO);
    let failed = Err(mayoli_modules::Error::Launch);
    assert_eq!(game.target.devices().changes, [failed]);
    assert_eq!(game.target.devices().speaking, None);
    game.target.devices().holds_speech = false;
    game.send(Input::Visibility(GameVisibility::Visible));
    assert_eq!(game.target.shelf().next(), QUIZ);
    game.send(Input::Host(Event::HostReady(INTEGRATED)));
    game.start_quiz();
}

#[test]
fn a_game_closed_while_another_one_is_installed_ends_at_once() {
    let mut game = Game::open();
    game.target.devices().closes_on_sign = true;
    game.target.devices().played.clear();
    let install = Change::Install(signed("autre", 1, 1));
    game.inputs.send(Input::Manage(install)).unwrap();
    while game.target.step(Duration::ZERO) {}
    assert!(game.target.devices().played.is_empty());
}

#[test]
fn a_refused_file_never_stops_the_game_in_progress() {
    let mut game = Game::open();
    game.start_quiz();
    let playing = game.state();
    game.send(Input::Manage(Change::Install(signed(QUIZ, 99, 1))));
    let refused = Err(mayoli_modules::Error::Author);
    assert_eq!(game.target.devices().changes, [refused]);
    assert_eq!(game.state(), playing);
}

#[test]
fn the_host_confirms_a_new_game_before_the_mic_opens() {
    let mut game = Game::open();
    game.send(Input::Manage(Change::Install(signed("autre", 1, 1))));
    game.send(Input::Host(Event::HostReady(INTEGRATED)));
    for input in [
        Input::Manage(Change::PlayNext("autre".to_owned())),
        Input::Tap,
        Input::Host(Event::HostReady(INTEGRATED)),
    ] {
        game.inputs.send(input).unwrap();
    }
    game.target.step(Duration::ZERO);
    game.send(Input::Tap);
    assert_eq!(game.target.shelf().current().id(), "autre");
    assert_eq!(game.state().connected, None);
    assert_eq!(game.target.devices().mic, None);
    game.send(Input::Host(Event::HostReady(INTEGRATED)));
    assert!(game.target.devices().mic.is_some());
}

#[test]
fn an_incident_refuses_a_new_game_without_holding_back_other_changes() {
    let mut game = Game::open();
    let incident = CriticalIncident::HostIdentity(INTEGRATED);
    game.send(Input::Host(Event::CriticalIncident(incident)));
    game.send(Input::Manage(Change::Install(signed("autre", 1, 1))));
    game.send(Input::Manage(Change::Remove(QUIZ.to_owned())));
    let refused = Err(mayoli_modules::Error::Launch);
    assert_eq!(game.target.devices().changes, [refused, Ok(())]);
}

#[test]
fn a_test_of_the_host_never_interrupts_a_game() {
    let mut game = Game::open();
    game.send(Input::Rehearse);
    assert_eq!(game.state().connected, None);
    assert_eq!(game.target.devices().dialled.len(), 1);
    game.send(Input::Rehearsed);
    assert_eq!(game.target.devices().dialled.len(), 2);
    game.send(Input::Host(Event::HostReady(INTEGRATED)));
    game.start_quiz();
    let playing = game.state();
    game.send(Input::Rehearse);
    assert_eq!(game.state(), playing);
    assert_eq!(game.target.devices().rehearsed, [true, false]);
}

#[test]
fn a_microphone_lost_while_listening_closes_and_the_next_gesture_opens_another() {
    let mut game = Game::open();
    game.start_quiz();
    let question = game.target.devices().mic_action.unwrap();
    game.send(Input::MicLost(question));
    assert_eq!(game.target.devices().mic, None);
    assert_eq!(game.target.devices().sign, Some(ListeningIndicator::MicOff));
    assert_eq!(game.state().stage, TurnStageKind::WaitingForRetryGesture);
    game.send(Input::Tap);
    game.send(Input::MicLost(question));
    assert!(game.target.devices().mic.is_some());
    assert_eq!(game.state().stage, TurnStageKind::Listening);
    game.answer(
        Verdict::Command(Command::Pause),
        &[
            Effect::Speak {
                reply: PAUSED_PROMPT,
            },
            Effect::EnterPause,
        ],
    );
    assert_eq!(game.state().indicator, ListeningIndicator::PausedListening);
    let pause = game.target.devices().mic_action.unwrap();
    game.send(Input::MicLost(pause));
    assert_eq!(game.target.devices().mic, None);
    assert_eq!(game.target.devices().sign, Some(ListeningIndicator::MicOff));
    assert_eq!(game.target.devices().mic_losses, 2);
}
