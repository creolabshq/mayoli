use std::num::NonZeroU64;

use mayoli_core::{
    Action, BatchRejection as Reject, Capability, Command, DialogueAnswer, Effect, EffectBatch,
    Event, HeadMotion, HostProposal, HostTurnRequest, ListenId, PhaseKind, QuestionId, Reaction,
    ReplyId, RequestAttempt, TargetCapabilities, TurnContext, Verdict, VoiceLink,
};
use mayoli_modules::MAX_COMPUTED_BYTES;

use super::{Error, Fingerprint, HEADER, MAX_SAMPLES, Recording};

const _: () = assert!(HEADER >= 11 + 3 * mayoli_core::MAX_EFFECTS_PER_BATCH);
const MALFORMED: u8 = u8::MAX;
const OUT_OF_MEMORY: u8 = u8::MAX - 1;
const DIALOGUE: u8 = u8::MAX - 2;

const PHASES: &[PhaseKind] = &[
    PhaseKind::OfferPlay,
    PhaseKind::InQuestion,
    PhaseKind::Paused,
    PhaseKind::OfferReplay,
    PhaseKind::Dialogue,
];
const VERDICTS: &[Verdict] = &[
    Verdict::AcceptPlay,
    Verdict::DeclinePlay,
    Verdict::CorrectAnswer,
    Verdict::WrongAnswer,
    Verdict::AskClarification,
    Verdict::AskRepeatUnclear,
    Verdict::OffTopic,
    Verdict::AcceptReplay,
    Verdict::DeclineReplay,
    Verdict::Command(Command::Repeat),
    Verdict::Command(Command::Skip),
    Verdict::Command(Command::Pause),
    Verdict::Command(Command::Resume),
    Verdict::Command(Command::Stop),
    Verdict::Command(Command::DontKnow),
];
const REACTIONS: &[Reaction] = &[
    Reaction::Attentive,
    Reaction::Joy,
    Reaction::Doubt,
    Reaction::Encouragement,
    Reaction::Neutral,
];
const MOTIONS: &[HeadMotion] = &[HeadMotion::Nod, HeadMotion::Tilt, HeadMotion::Center];
const CAPABILITIES: &[Capability] = &[
    Capability::VoiceOutput,
    Capability::VoiceInput,
    Capability::ListeningIndicator,
    Capability::HeadMotion,
];
const UNREADY: &[Error] = &[
    Error::Busy,
    Error::InvalidModel,
    Error::OutOfMemory,
    Error::Engine,
];

fn tag<T: PartialEq>(items: &[T], value: T) -> Result<u8, Error> {
    items
        .iter()
        .position(|v| *v == value)
        .map(|i| i as u8)
        .ok_or(Error::InvalidInput)
}

fn item<T: Copy>(items: &[T], code: u8) -> Result<T, Error> {
    items.get(usize::from(code)).copied().ok_or(Error::Link)
}

fn flag(value: u8) -> Result<bool, Error> {
    item(&[false, true], value)
}

fn write_envelope(
    buf: &mut [u8; HEADER],
    link: VoiceLink,
    action: Action,
) -> Result<(ListenId, RequestAttempt), Error> {
    let (destination, listen_id, attempt) = match action {
        Action::RequestHostTurn(r) if r.context.phase != PhaseKind::Paused => {
            (r.destination, r.listen_id, r.attempt)
        }
        Action::RequestPauseCommand {
            destination,
            listen_id,
            attempt,
        } => (destination, listen_id, attempt),
        _ => return Err(Error::InvalidInput),
    };
    if destination != link {
        return Err(Error::InvalidInput);
    }
    buf[..8].copy_from_slice(&listen_id.get().to_le_bytes());
    buf[8] = u8::from(attempt == RequestAttempt::Retry);
    Ok((listen_id, attempt))
}

fn envelope(buf: &[u8; HEADER]) -> Result<(ListenId, RequestAttempt), Error> {
    let raw = u64::from_le_bytes(buf[..8].try_into().map_err(|_| Error::Link)?);
    let id = ListenId::new(NonZeroU64::new(raw).ok_or(Error::Link)?);
    let attempt = item(&[RequestAttempt::Initial, RequestAttempt::Retry], buf[8])?;
    Ok((id, attempt))
}

pub(super) fn write_presence(game: Result<Fingerprint, Error>) -> Result<[u8; HEADER], Error> {
    let mut buf = [0; HEADER];
    match game {
        Ok(game) => buf[9..41].copy_from_slice(&game),
        Err(error) => buf[8] = tag(UNREADY, error)? + 1,
    }
    Ok(buf)
}

pub(super) fn presence(buf: &[u8; HEADER]) -> Result<Option<Result<Fingerprint, Error>>, Error> {
    if buf[..8] != [0; 8] {
        return Ok(None);
    }
    if buf[41..].iter().any(|byte| *byte != 0) {
        return Err(Error::Link);
    }
    Ok(Some(match buf[8] {
        0 => Ok(buf[9..41].try_into().map_err(|_| Error::Link)?),
        code => Err(item(UNREADY, code - 1)?),
    }))
}

pub(super) fn write_request(
    buf: &mut [u8; HEADER],
    link: VoiceLink,
    action: Action,
    computed: &str,
    recording: &Recording,
    samples: u32,
) -> Result<(), Error> {
    let (listen_id, _) = write_envelope(buf, link, action)?;
    if recording.destination != link
        || recording.listen_id != listen_id
        || computed.len() > MAX_COMPUTED_BYTES
    {
        return Err(Error::InvalidInput);
    }
    buf[9..13].copy_from_slice(&samples.to_le_bytes());
    buf[13] = u8::from(recording.clipped);
    let Action::RequestHostTurn(request) = action else {
        if !computed.is_empty() {
            return Err(Error::InvalidInput);
        }
        buf[14] = tag(PHASES, PhaseKind::Paused)?;
        return Ok(());
    };
    let c = request.context;
    let caps = c.capabilities;
    buf[14] = tag(PHASES, c.phase)?;
    buf[15] = u8::from(c.current_question.is_some());
    buf[16..18].copy_from_slice(&c.current_question.map_or(0, QuestionId::raw).to_le_bytes());
    buf[18..20].copy_from_slice(&c.score.to_le_bytes());
    buf[20..32].copy_from_slice(&[
        c.question_index,
        c.total_questions,
        c.attempts_used,
        c.attempts_remaining,
        c.hints_used,
        c.hints_remaining,
        c.max_points_this_question,
        u8::from(c.awaiting_confirmation),
        u8::from(caps.voice_input),
        u8::from(caps.voice_output),
        u8::from(caps.listening_indicator),
        u8::from(caps.head_motion),
    ]);
    let (kind, a, b, d) = match request.previous_rejection {
        None => (0, 0, 0, 0),
        Some(Reject::EmptyBatch) => (1, 0, 0, 0),
        Some(Reject::DuplicateEffect) => (2, 0, 0, 0),
        Some(Reject::InvalidForPhase) => (3, 0, 0, 0),
        Some(Reject::UnknownReply(id)) => (4, id.raw(), 0, 0),
        Some(Reject::ReplyQuestionMismatch {
            reply,
            expected,
            got,
        }) => (5, reply.raw(), expected.raw(), got.raw()),
        Some(Reject::ReplyNotAllowedForVerdict(id)) => (6, id.raw(), 0, 0),
        Some(Reject::MissingCapability(cap)) => (7, u16::from(tag(CAPABILITIES, cap)?), 0, 0),
        Some(Reject::InvalidCounterDelta) => (8, 0, 0, 0),
        Some(Reject::AttemptsExhausted) => (9, 0, 0, 0),
        Some(Reject::NoHintsRemaining) => (10, 0, 0, 0),
        Some(Reject::PointsOutOfBounds {
            proposed,
            max_allowed,
        }) => (11, u16::from_le_bytes([proposed, max_allowed]), 0, 0),
        Some(Reject::PointsNotAllowedForVerdict) => (12, 0, 0, 0),
        Some(Reject::MissingRequiredEffect) => (13, 0, 0, 0),
        Some(Reject::ForbiddenEffectForVerdict) => (14, 0, 0, 0),
        Some(Reject::MalformedProposal) => (15, 0, 0, 0),
    };
    buf[32] = kind;
    buf[33..35].copy_from_slice(&a.to_le_bytes());
    buf[35..37].copy_from_slice(&b.to_le_bytes());
    buf[37..39].copy_from_slice(&d.to_le_bytes());
    buf[39] = u8::from(caps.requires_visible_window);
    if (c.phase == PhaseKind::Dialogue) != c.dialogue_turn.is_some() {
        return Err(Error::InvalidInput);
    }
    buf[40] = c.dialogue_turn.unwrap_or(0);
    buf[41..43].copy_from_slice(&(computed.len() as u16).to_le_bytes());
    Ok(())
}

pub(super) struct Request {
    pub action: Action,
    pub computed: usize,
    pub samples: usize,
    pub clipped: bool,
}

pub(super) fn request(buf: &[u8; HEADER], destination: VoiceLink) -> Result<Request, Error> {
    let (listen_id, attempt) = envelope(buf)?;
    let samples = u32::from_le_bytes(buf[9..13].try_into().map_err(|_| Error::Link)?) as usize;
    let computed = usize::from(u16::from_le_bytes([buf[41], buf[42]]));
    if !(1..=MAX_SAMPLES).contains(&samples) || computed > MAX_COMPUTED_BYTES {
        return Err(Error::Link);
    }
    let clipped = flag(buf[13])?;
    let phase = item(PHASES, buf[14])?;
    if phase == PhaseKind::Paused {
        if buf[15..].iter().any(|byte| *byte != 0) {
            return Err(Error::Link);
        }
        return Ok(Request {
            action: Action::RequestPauseCommand {
                destination,
                listen_id,
                attempt,
            },
            computed,
            samples,
            clipped,
        });
    }
    let context = TurnContext {
        phase,
        dialogue_turn: (phase == PhaseKind::Dialogue).then_some(buf[40]),
        current_question: flag(buf[15])?
            .then_some(QuestionId(u16::from_le_bytes([buf[16], buf[17]]))),
        score: u16::from_le_bytes([buf[18], buf[19]]),
        question_index: buf[20],
        total_questions: buf[21],
        attempts_used: buf[22],
        attempts_remaining: buf[23],
        hints_used: buf[24],
        hints_remaining: buf[25],
        max_points_this_question: buf[26],
        awaiting_confirmation: flag(buf[27])?,
        capabilities: TargetCapabilities {
            voice_input: flag(buf[28])?,
            voice_output: flag(buf[29])?,
            listening_indicator: flag(buf[30])?,
            head_motion: flag(buf[31])?,
            requires_visible_window: flag(buf[39])?,
        },
    };
    let reply = ReplyId(u16::from_le_bytes([buf[33], buf[34]]));
    let previous_rejection = match buf[32] {
        0 => None,
        1 => Some(Reject::EmptyBatch),
        2 => Some(Reject::DuplicateEffect),
        3 => Some(Reject::InvalidForPhase),
        4 => Some(Reject::UnknownReply(reply)),
        5 => Some(Reject::ReplyQuestionMismatch {
            reply,
            expected: QuestionId(u16::from_le_bytes([buf[35], buf[36]])),
            got: QuestionId(u16::from_le_bytes([buf[37], buf[38]])),
        }),
        6 => Some(Reject::ReplyNotAllowedForVerdict(reply)),
        7 => Some(Reject::MissingCapability(item(CAPABILITIES, buf[33])?)),
        8 => Some(Reject::InvalidCounterDelta),
        9 => Some(Reject::AttemptsExhausted),
        10 => Some(Reject::NoHintsRemaining),
        11 => Some(Reject::PointsOutOfBounds {
            proposed: buf[33],
            max_allowed: buf[34],
        }),
        12 => Some(Reject::PointsNotAllowedForVerdict),
        13 => Some(Reject::MissingRequiredEffect),
        14 => Some(Reject::ForbiddenEffectForVerdict),
        15 => Some(Reject::MalformedProposal),
        _ => return Err(Error::Link),
    };
    if previous_rejection.is_some() != (attempt == RequestAttempt::Retry) {
        return Err(Error::Link);
    }
    Ok(Request {
        action: Action::RequestHostTurn(HostTurnRequest {
            destination,
            listen_id,
            attempt,
            context,
            previous_rejection,
        }),
        computed,
        samples,
        clipped,
    })
}

pub(super) fn write_reply(
    buf: &mut [u8; HEADER],
    link: VoiceLink,
    action: Action,
    decision: Result<HostProposal, Error>,
) -> Result<(), Error> {
    let (listen_id, attempt) = write_envelope(buf, link, action)?;
    let p = match decision {
        Ok(p) if p.source == link && p.listen_id == listen_id && p.attempt == attempt => p,
        Ok(_) => return Err(Error::InvalidInput),
        Err(Error::Malformed) => {
            buf[9] = MALFORMED;
            return Ok(());
        }
        Err(Error::OutOfMemory) => {
            buf[9] = OUT_OF_MEMORY;
            return Ok(());
        }
        Err(e) => return Err(e),
    };
    if matches!(action, Action::RequestPauseCommand { .. })
        && !matches!(p.verdict, Verdict::Command(Command::Resume | Command::Stop))
    {
        return Err(Error::InvalidInput);
    }
    if let Action::RequestHostTurn(request) = action {
        if request.context.phase == PhaseKind::Dialogue {
            let Verdict::Dialogue(answer) = p.verdict else {
                return Err(Error::InvalidInput);
            };
            if !p.effects.is_empty() {
                return Err(Error::InvalidInput);
            }
            buf[9] = DIALOGUE;
            buf[10] = match answer {
                DialogueAnswer::Unclear => 0,
                DialogueAnswer::Stop => 1,
                DialogueAnswer::Word(index) => index.checked_add(2).ok_or(Error::InvalidInput)?,
            };
            return Ok(());
        }
    }
    buf[9] = tag(VERDICTS, p.verdict)?;
    buf[10] = p.effects.len() as u8;
    for (dst, effect) in buf[11..].chunks_exact_mut(3).zip(&p.effects) {
        use Effect::*;
        let raw = match *effect {
            ConsumeAttempt { count } => [0, count, 0],
            ConsumeHint { count } => [1, count, 0],
            AwardPoints { points } => [2, points, 0],
            SetAwaitingConfirmation(v) => [3, u8::from(v), 0],
            Speak { reply } => {
                let [lo, hi] = reply.raw().to_le_bytes();
                [4, lo, hi]
            }
            RepeatPrompt => [5, 0, 0],
            Express(v) => [6, tag(REACTIONS, v)?, 0],
            HeadMotion(v) => [7, tag(MOTIONS, v)?, 0],
            AdvanceQuestion => [8, 0, 0],
            EnterPause => [9, 0, 0],
            ResumeFromPause => [10, 0, 0],
            FinishToRest => [11, 0, 0],
            StartGame => [12, 0, 0],
            RestartGameWithoutInstructions => [13, 0, 0],
        };
        dst.copy_from_slice(&raw);
    }
    Ok(())
}

pub(super) fn reply(buf: &[u8; HEADER], source: VoiceLink) -> Result<Event, Error> {
    use Effect::*;
    let (listen_id, attempt) = envelope(buf)?;
    if buf[9] == OUT_OF_MEMORY {
        return Ok(Event::HostOutOfMemory {
            source,
            listen_id,
            attempt,
        });
    }
    if buf[9] == MALFORMED {
        return Ok(Event::HostMalformed {
            source,
            listen_id,
            attempt,
        });
    }
    if buf[9] == DIALOGUE {
        if buf[11..].iter().any(|byte| *byte != 0) {
            return Err(Error::Link);
        }
        let answer = match buf[10] {
            0 => DialogueAnswer::Unclear,
            1 => DialogueAnswer::Stop,
            word => DialogueAnswer::Word(word - 2),
        };
        return Ok(Event::HostProposal(HostProposal {
            source,
            listen_id,
            attempt,
            verdict: Verdict::Dialogue(answer),
            effects: EffectBatch::new(),
        }));
    }
    let verdict = item(VERDICTS, buf[9])?;
    let mut effects = EffectBatch::new();
    for raw in buf[11..].chunks_exact(3).take(usize::from(buf[10])) {
        let effect = match raw[0] {
            0 => ConsumeAttempt { count: raw[1] },
            1 => ConsumeHint { count: raw[1] },
            2 => AwardPoints { points: raw[1] },
            3 => SetAwaitingConfirmation(flag(raw[1])?),
            4 => Speak {
                reply: ReplyId(u16::from_le_bytes([raw[1], raw[2]])),
            },
            5 => RepeatPrompt,
            6 => Express(item(REACTIONS, raw[1])?),
            7 => HeadMotion(item(MOTIONS, raw[1])?),
            8 => AdvanceQuestion,
            9 => EnterPause,
            10 => ResumeFromPause,
            11 => FinishToRest,
            12 => StartGame,
            13 => RestartGameWithoutInstructions,
            _ => return Err(Error::Link),
        };
        effects.push(effect).map_err(|_| Error::Link)?;
    }
    Ok(Event::HostProposal(HostProposal {
        source,
        listen_id,
        attempt,
        verdict,
        effects,
    }))
}
