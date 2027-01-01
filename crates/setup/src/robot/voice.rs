use std::sync::Arc;

use mayoli_core::{Action, Event, ListenId, RequestAttempt};
use mayoli_host::link::Recording;
use mayoli_modules::Slot;
use zeroize::Zeroizing;

use super::{Board, Robot};
use crate::Trouble;

pub struct Heard {
    pub samples: Zeroizing<Vec<i16>>,
    pub clipped: bool,
}

pub struct Turn {
    pub action: Action,
    pub listen_id: ListenId,
    pub attempt: RequestAttempt,
    pub computed: String,
    pub recording: Arc<Recording>,
}

#[derive(Default)]
pub(super) struct Voice {
    recording: Option<Arc<Recording>>,
    turn: Option<Turn>,
}

impl Voice {
    pub fn follow(&mut self, action: &Action) {
        let recording = self.recording.take_if(|recording| {
            recording.follow([action]);
            recording.interrupted()
        });
        if recording.is_some() {
            self.turn = None;
        }
    }
}

impl<B: Board> Robot<B> {
    pub fn ask(&mut self, action: Action, heard: Option<Heard>) -> Result<(), Trouble> {
        let (source, listen_id, attempt) = match action {
            Action::RequestHostTurn(turn) => (turn.destination, turn.listen_id, turn.attempt),
            Action::RequestPauseCommand {
                destination,
                listen_id,
                attempt,
            } => (destination, listen_id, attempt),
            _ => return Ok(()),
        };
        let slot = self.playing_slot();
        let computed = match (action, slot) {
            (Action::RequestHostTurn(turn), Some(slot)) => slot.compute(&turn.context),
            _ => Ok(String::new()),
        };
        if let Some(Heard { samples, clipped }) = heard {
            let core = slot.and_then(Slot::active_core);
            let recording =
                core.and_then(|core| Recording::new(core, listen_id, samples, clipped).ok());
            self.voice.recording = recording.map(Arc::new);
        }
        let Some(recording) = self.voice.recording.clone() else {
            return self.event(Event::HostMalformed {
                source,
                listen_id,
                attempt,
            });
        };
        self.voice.turn = Some(Turn {
            action,
            listen_id,
            attempt,
            computed: computed.unwrap_or_default(),
            recording,
        });
        Ok(())
    }

    pub fn take_turn(&mut self) -> Option<Turn> {
        self.voice.turn.take()
    }
}
