use mayoli_core::{
    AccessEvent, CodeId, Command, Configuration, CriticalIncident, DeviceId, Effect, EffectBatch,
    Event, HeadMotion, HostProposal, HostTurnRequest, LinkFailure, ListenId, PAUSED_PROMPT,
    PhaseKind, Reauthenticated, RequestAttempt, Route, Verdict, VoiceLink,
};

use crate::{Audio, Bench, Board, Fault};

const SIMULATED: VoiceLink = VoiceLink {
    host: DeviceId(1),
    route: Route::Lan,
};

impl Bench {
    pub fn connect_simulated_host(&mut self, board: &mut impl Board) -> Result<(), Fault> {
        if self.access().controllers().is_empty() {
            let code = CodeId(1);
            let device = SIMULATED.host;
            let configure = |change| {
                Event::Access(AccessEvent::Configure {
                    by: Reauthenticated(device),
                    change,
                })
            };
            self.input(board, Event::Access(AccessEvent::PairingGesture(code)))?;
            self.input(
                board,
                Event::Access(AccessEvent::PairController {
                    device,
                    code,
                    approved_by: None,
                }),
            )?;
            self.input(board, configure(Configuration::SelectHost(device)))?;
            self.input(
                board,
                configure(Configuration::Authorize {
                    link: SIMULATED,
                    revision: self.access().revision(),
                }),
            )?;
        }
        self.input(board, Event::HostReady(SIMULATED))
    }

    pub fn link_lost(&mut self, board: &mut impl Board, cause: LinkFailure) -> Result<(), Fault> {
        self.input(
            board,
            Event::LinkLost {
                link: SIMULATED,
                cause,
            },
        )
    }

    pub fn critical_incident(
        &mut self,
        board: &mut impl Board,
        incident: CriticalIncident,
    ) -> Result<(), Fault> {
        self.input(board, Event::CriticalIncident(incident))
    }

    pub(super) fn can_send_to(&self, destination: VoiceLink) -> bool {
        destination == SIMULATED
            && self.snapshot().connected == Some(destination)
            && self.access().allows(destination)
    }

    pub fn pause_command(&mut self, board: &mut impl Board, command: Command) -> Result<(), Fault> {
        let Audio::Capturing {
            listen_id,
            capture_until: None,
        } = self.audio
        else {
            return Ok(());
        };
        if !matches!(command, Command::Resume | Command::Stop) {
            return Ok(());
        }
        self.pending_command = Some((listen_id, command));
        self.input(board, Event::SpeechCaptured { listen_id })
    }

    pub(super) fn synthetic_pause(
        &mut self,
        destination: VoiceLink,
        listen_id: ListenId,
        attempt: RequestAttempt,
    ) -> Result<Event, Fault> {
        let (captured, command) = self.pending_command.take().ok_or(Fault::Protocol)?;
        if captured != listen_id || !self.can_send_to(destination) {
            return Err(Fault::Protocol);
        }
        let effect = match command {
            Command::Resume => Effect::ResumeFromPause,
            Command::Stop => Effect::FinishToRest,
            _ => return Err(Fault::Protocol),
        };
        let mut effects = EffectBatch::new();
        effects.push(effect).map_err(|_| Fault::Protocol)?;
        Ok(Event::HostProposal(HostProposal {
            source: SIMULATED,
            listen_id,
            attempt,
            verdict: Verdict::Command(command),
            effects,
        }))
    }

    pub(super) fn synthetic_turn(&self, request: HostTurnRequest) -> Result<Event, Fault> {
        if !self.can_send_to(request.destination) {
            return Err(Fault::Protocol);
        }
        let mut effects = EffectBatch::new();
        let mut push = |effect| effects.push(effect).map_err(|_| Fault::Protocol);
        let verdict = match request.context.phase {
            PhaseKind::OfferPlay => {
                if request.context.capabilities.head_motion {
                    push(Effect::HeadMotion(HeadMotion::Nod))?;
                }
                push(Effect::StartGame)?;
                Verdict::AcceptPlay
            }
            PhaseKind::InQuestion => {
                if request.context.capabilities.head_motion {
                    push(Effect::HeadMotion(HeadMotion::Tilt))?;
                }
                push(Effect::Speak {
                    reply: PAUSED_PROMPT,
                })?;
                push(Effect::EnterPause)?;
                Verdict::Command(Command::Pause)
            }
            _ => return Err(Fault::Protocol),
        };
        Ok(Event::HostProposal(HostProposal {
            source: SIMULATED,
            listen_id: request.listen_id,
            attempt: request.attempt,
            verdict,
            effects,
        }))
    }
}
