use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use mayoli_core::{Action, ActionId, CoreSnapshot, ListenId, ListeningIndicator, StepOutput};
use mayoli_host::line::Games;
use mayoli_host::link::Recording;
use mayoli_host::sound::Speech;
use mayoli_modules::{Error, Shelf};
use mayoli_setup::Installed;
use rune::AppHandle;
use rune::privacy::{Permission, PermissionStatus, status};

use crate::app::Mayoli;
use crate::library::Library;
use crate::line::{Dial, Line, Trouble};
use crate::sound::Sound;
use crate::target::{Devices, Input, Target};

const TICK: Duration = Duration::from_millis(250);

struct Computer {
    app: AppHandle<Mayoli>,
    inputs: Sender<Input>,
    sound: Sound,
    library: Arc<Library>,
    line: Option<Line>,
    started: Instant,
    published: Option<CoreSnapshot>,
}

#[expect(
    clippy::disallowed_methods,
    reason = "the desktop adapter owns the monotonic clock"
)]
fn now() -> Instant {
    Instant::now()
}

impl Devices for Computer {
    fn now_ms(&self) -> u64 {
        let elapsed = now().saturating_duration_since(self.started);
        u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
    }

    fn show(&mut self, action_id: ActionId, indicator: ListeningIndicator) {
        self.app
            .update(move |s, tx| s.show(action_id, indicator, tx));
    }

    fn play(&mut self, action_id: ActionId, clips: &[&[u8]]) {
        let open = self.sound.play(action_id, clips);
        self.app.update_if(move |s, _| s.speaker_opened(open));
    }

    fn silence(&mut self) {
        self.sound.silence();
    }

    fn spoken(&mut self, action_id: ActionId) {
        self.sound.spoken(action_id);
    }

    fn open_mic(&mut self, action_id: ActionId, listen_id: ListenId) -> bool {
        let allowed = matches!(
            status(Permission::Microphone),
            PermissionStatus::Granted | PermissionStatus::Unsupported
        );
        let open = allowed && self.sound.open_mic(action_id, listen_id);
        self.app.update_if(move |s, _| s.mic_opened(open));
        open
    }

    fn lose_mic(&mut self) {
        drop(self.sound.close_mic());
        self.app.update_if(|s, _| s.mic_opened(false));
    }

    fn close_mic(&mut self) -> Option<Speech> {
        self.sound.close_mic()
    }

    fn leave_host(&mut self) {
        self.line = None;
    }

    fn dial(&mut self, dial: Dial, game: [u8; 32]) {
        let app = self.app.clone();
        self.line = Some(Line::open(dial, game, self.inputs.clone(), move |health| {
            app.update_if(move |s, _| s.host_heard(health));
        }));
    }

    fn rehearse(&mut self, dial: Option<(Dial, [u8; 32])>) {
        let Some((dial, game)) = dial else {
            let busy = Err(Trouble::Host(mayoli_host::Error::Busy));
            self.app.update(move |s, _| s.rehearsed(busy));
            return;
        };
        let (app, inputs) = (self.app.clone(), self.inputs.clone());
        let library = self.library.clone();
        thread::spawn(move || {
            let result = match library.find(&game) {
                Some(package) => dial.rehearse(&package),
                None => Err(Trouble::Host(mayoli_host::Error::Game)),
            };
            drop(inputs.send(Input::Rehearsed));
            app.update(move |s, _| s.rehearsed(result));
        });
    }

    fn ask(&mut self, action: Action, computed: String, recording: Arc<Recording>) {
        if let Some(line) = &self.line {
            line.ask(action, computed, recording);
        }
    }

    fn hang_up(&mut self) {
        if let Some(line) = &self.line {
            line.release();
        }
    }

    fn publish(&mut self, state: CoreSnapshot, _: &StepOutput) {
        if self.published.replace(state) != Some(state) {
            self.app.update_if(move |s, _| s.follow(state));
        }
    }

    fn shelved(&mut self, shelf: &Shelf<'static>, change: Option<Result<(), Error>>) {
        let kept = change.is_none() || self.library.keep(shelf).is_ok();
        let change = change.unwrap_or(Ok(()));
        let games = shelf.slots().filter_map(Installed::of).collect();
        let next = shelf.next().to_owned();
        self.app
            .update(move |s, _| s.shelved(games, next, change, kept));
    }
}

pub fn start(
    app: AppHandle<Mayoli>,
    inputs: Sender<Input>,
    inbox: Receiver<Input>,
    library: Arc<Library>,
    shelf: Shelf<'static>,
) -> JoinHandle<()> {
    thread::spawn(move || {
        let computer = Computer {
            app,
            sound: Sound::new(inputs.clone()),
            library,
            inputs,
            line: None,
            started: now(),
            published: None,
        };
        let mut target = Target::new(computer, inbox, shelf);
        while target.step(TICK) {}
    })
}
