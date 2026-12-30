use core::fmt;

use crate::access::{AccessEvent, VoiceLink};
use crate::collections::FixedList;
use crate::ids::{ActionId, ListenId, QuestionId, ReplyId};
use crate::quiz::ConfigError;
use crate::replies::SpokenPrompt;

pub const MAX_EFFECTS_PER_BATCH: usize = 8;
pub const MAX_STEP_ACTIONS: usize = 8;

pub type EffectBatch = FixedList<Effect, MAX_EFFECTS_PER_BATCH>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Capability {
    VoiceOutput,
    VoiceInput,
    ListeningIndicator,
    HeadMotion,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TargetCapabilities {
    pub voice_output: bool,
    pub voice_input: bool,
    pub listening_indicator: bool,
    pub head_motion: bool,
    pub requires_visible_window: bool,
}

impl TargetCapabilities {
    #[must_use]
    pub const fn full_robot() -> Self {
        Self {
            voice_output: true,
            voice_input: true,
            listening_indicator: true,
            head_motion: true,
            requires_visible_window: false,
        }
    }

    #[must_use]
    pub const fn desktop() -> Self {
        Self {
            voice_output: true,
            voice_input: true,
            listening_indicator: true,
            head_motion: false,
            requires_visible_window: true,
        }
    }

    #[must_use]
    pub const fn supports(self, capability: Capability) -> bool {
        match capability {
            Capability::VoiceOutput => self.voice_output,
            Capability::VoiceInput => self.voice_input,
            Capability::ListeningIndicator => self.listening_indicator,
            Capability::HeadMotion => self.head_motion,
        }
    }

    #[must_use]
    pub const fn missing_essential(self) -> Option<Capability> {
        if !self.voice_output {
            return Some(Capability::VoiceOutput);
        }
        if !self.voice_input {
            return Some(Capability::VoiceInput);
        }
        if !self.listening_indicator {
            return Some(Capability::ListeningIndicator);
        }
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartError {
    MissingEssentialCapability(Capability),
    InvalidConfig(ConfigError),
}

impl fmt::Display for StartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingEssentialCapability(capability) => {
                write!(f, "missing essential capability: {capability:?}")
            }
            Self::InvalidConfig(error) => fmt::Display::fmt(error, f),
        }
    }
}

impl core::error::Error for StartError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PhaseKind {
    Booting,
    Resting,
    OfferPlay,
    ExplainingRules,
    InQuestion,
    Dialogue,
    Paused,
    OfferReplay,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TurnStageKind {
    Idle,
    Speaking,
    ArmingListening,
    Listening,
    AwaitingHost,
    PausedMicOff,
    WaitingForHost,
    WaitingForResumeGesture,
    WaitingForRetryGesture,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ListeningIndicator {
    MicOff,
    Attentive,
    PausedListening,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MicState {
    Off,
    Open,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ListenMode {
    OfferPlay,
    QuizAnswer,
    Dialogue,
    PauseCommandsOnly,
    OfferReplay,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RequestAttempt {
    Initial,
    Retry,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Reaction {
    Attentive,
    Joy,
    Doubt,
    Encouragement,
    Neutral,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HeadMotion {
    Nod,
    Tilt,
    Center,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Command {
    Repeat,
    Skip,
    Pause,
    Resume,
    Stop,
    DontKnow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DialogueAnswer {
    Word(u8),
    Unclear,
    Stop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Verdict {
    AcceptPlay,
    DeclinePlay,
    CorrectAnswer,
    WrongAnswer,
    AskClarification,
    AskRepeatUnclear,
    OffTopic,
    AcceptReplay,
    DeclineReplay,
    Command(Command),
    Dialogue(DialogueAnswer),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Effect {
    ConsumeAttempt { count: u8 },
    ConsumeHint { count: u8 },
    AwardPoints { points: u8 },
    SetAwaitingConfirmation(bool),
    Speak { reply: ReplyId },
    RepeatPrompt,
    Express(Reaction),
    HeadMotion(HeadMotion),
    AdvanceQuestion,
    EnterPause,
    ResumeFromPause,
    FinishToRest,
    StartGame,
    RestartGameWithoutInstructions,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostProposal {
    pub source: VoiceLink,
    pub listen_id: ListenId,
    pub attempt: RequestAttempt,
    pub verdict: Verdict,
    pub effects: EffectBatch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TurnContext {
    pub phase: PhaseKind,
    pub dialogue_turn: Option<u8>,
    pub current_question: Option<QuestionId>,
    pub question_index: u8,
    pub total_questions: u8,
    pub attempts_used: u8,
    pub attempts_remaining: u8,
    pub hints_used: u8,
    pub hints_remaining: u8,
    pub score: u16,
    pub max_points_this_question: u8,
    pub awaiting_confirmation: bool,
    pub capabilities: TargetCapabilities,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostTurnRequest {
    pub destination: VoiceLink,
    pub listen_id: ListenId,
    pub attempt: RequestAttempt,
    pub context: TurnContext,
    pub previous_rejection: Option<BatchRejection>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ActionFailure {
    SpeechPlayback,
    IndicatorDisplay,
    MicrophoneCapture,
    HeadActuator,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CriticalIncident {
    ListeningIndicator,
    HostIdentity(VoiceLink),
    UnexpectedCopy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkFailure {
    Disconnected,
    PresenceExpired,
    HostOutOfMemory,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameVisibility {
    Visible,
    Hidden,
    Minimized,
    Locked,
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Ready,
    TimeAdvanced {
        now_ms: u64,
    },
    Access(AccessEvent),
    HostReady(VoiceLink),
    CriticalIncident(CriticalIncident),
    ProtectionRestored,
    LinkLost {
        link: VoiceLink,
        cause: LinkFailure,
    },
    GameVisibility(GameVisibility),
    WakeGesture,
    StopGesture,
    ActionCompleted {
        action_id: ActionId,
    },
    ActionFailed {
        action_id: ActionId,
        reason: ActionFailure,
    },
    SpeechCaptured {
        listen_id: ListenId,
    },
    SilenceTimeout {
        listen_id: ListenId,
    },
    HostProposal(HostProposal),
    HostMalformed {
        source: VoiceLink,
        listen_id: ListenId,
        attempt: RequestAttempt,
    },
    HostOutOfMemory {
        source: VoiceLink,
        listen_id: ListenId,
        attempt: RequestAttempt,
    },
    HostTimeout {
        listen_id: ListenId,
        attempt: RequestAttempt,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Speak {
        action_id: ActionId,
        prompt: SpokenPrompt,
    },
    StopSpeech,
    StopSending,
    AlertAdult(CriticalIncident),
    SetIndicator {
        action_id: ActionId,
        indicator: ListeningIndicator,
    },
    OpenMic {
        destination: VoiceLink,
        action_id: ActionId,
        listen_id: ListenId,
        mode: ListenMode,
    },
    CloseMic {
        listen_id: Option<ListenId>,
    },
    RequestHostTurn(HostTurnRequest),
    RequestPauseCommand {
        destination: VoiceLink,
        listen_id: ListenId,
        attempt: RequestAttempt,
    },
    ClearExchange {
        listen_id: Option<ListenId>,
    },
    Express(Reaction),
    HeadMotion {
        action_id: ActionId,
        motion: HeadMotion,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatchRejection {
    EmptyBatch,
    DuplicateEffect,
    InvalidForPhase,
    UnknownReply(ReplyId),
    ReplyQuestionMismatch {
        reply: ReplyId,
        expected: QuestionId,
        got: QuestionId,
    },
    ReplyNotAllowedForVerdict(ReplyId),
    MissingCapability(Capability),
    InvalidCounterDelta,
    AttemptsExhausted,
    NoHintsRemaining,
    PointsOutOfBounds {
        proposed: u8,
        max_allowed: u8,
    },
    PointsNotAllowedForVerdict,
    MissingRequiredEffect,
    ForbiddenEffectForVerdict,
    MalformedProposal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepNotice {
    AccessDenied,
    ControllerLimitReached,
    BatchRejected {
        listen_id: ListenId,
        attempt: RequestAttempt,
        reason: BatchRejection,
    },
    IgnoredStaleListenId(ListenId),
    IgnoredStaleAttempt {
        listen_id: ListenId,
        got: RequestAttempt,
        expected: RequestAttempt,
    },
    IgnoredStaleActionId(ActionId),
    ListeningIndicatorFailed(ActionId),
}

#[must_use]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StepOutput {
    pub actions: FixedList<Action, MAX_STEP_ACTIONS>,
    pub notice: Option<StepNotice>,
}

impl StepOutput {
    pub(crate) fn empty() -> Self {
        Self {
            actions: FixedList::new(),
            notice: None,
        }
    }

    pub(crate) fn with_notice(notice: StepNotice) -> Self {
        Self {
            actions: FixedList::new(),
            notice: Some(notice),
        }
    }

    pub(crate) fn push_action(&mut self, action: Action) {
        if self.actions.push(action).is_err() {}
    }
}
