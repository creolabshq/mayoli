use mayoli_core::{
    BatchRejection, Command, Difficulty, DrawStrategy, Effect, Event, HintPolicy,
    ListeningIndicator, MicState, OFFER_GAME, OFFER_SKIP, PAUSED_PROMPT, PhaseKind, QUESTION_CAT,
    QUESTION_COW, QUESTION_DOG, QUESTION_HORSE, QuizConfig, RESUME_ACK, RequestAttempt,
    SILENCE_REPROMPT, STOP_ACK, SpokenPrompt, StepNotice, TargetCapabilities, TurnStageKind,
    Verdict, WAKE_INVITATION, WRONG_TRY_AGAIN,
};

use crate::{SimulatedTarget, ask, confirm, hint, proposal, reveal_skip};

#[test]
fn repeat_command_replays_question_without_losing_attempt() {
    let mut target = SimulatedTarget::v1_robot();
    target.boot_and_start_quiz();

    target.submit_turn(
        Verdict::WrongAnswer,
        &[
            Effect::ConsumeAttempt { count: 1 },
            Effect::ConsumeHint { count: 1 },
            Effect::Speak {
                reply: hint(QUESTION_CAT),
            },
        ],
    );
    assert_eq!(target.snapshot().attempts_used, 1);
    assert_eq!(target.snapshot().hints_used, 1);

    target.submit_turn(
        Verdict::Command(Command::Repeat),
        &[Effect::Speak {
            reply: ask(QUESTION_CAT),
        }],
    );

    assert_eq!(target.snapshot().current_question, Some(QUESTION_CAT));
    assert_eq!(target.snapshot().attempts_used, 1);
    assert_eq!(target.snapshot().attempts_remaining, 1);
    assert_eq!(target.snapshot().hints_used, 1);
    assert_eq!(target.snapshot().score, 0);
    assert_eq!(
        target.spoken.last(),
        Some(&SpokenPrompt::Reply(ask(QUESTION_CAT)))
    );
}

#[test]
fn skip_command_reveals_answer_awards_zero_points_and_advances() {
    let mut target = SimulatedTarget::v1_robot();
    target.boot_and_start_quiz();

    target.submit_turn(
        Verdict::CorrectAnswer,
        &[
            Effect::ConsumeAttempt { count: 1 },
            Effect::AwardPoints { points: 1 },
            Effect::Speak {
                reply: confirm(QUESTION_CAT),
            },
            Effect::AdvanceQuestion,
        ],
    );
    target.submit_turn(
        Verdict::CorrectAnswer,
        &[
            Effect::ConsumeAttempt { count: 1 },
            Effect::AwardPoints { points: 1 },
            Effect::Speak {
                reply: confirm(QUESTION_DOG),
            },
            Effect::AdvanceQuestion,
        ],
    );
    assert_eq!(target.snapshot().current_question, Some(QUESTION_COW));
    assert_eq!(target.snapshot().score, 2);

    target.submit_turn(
        Verdict::Command(Command::Skip),
        &[
            Effect::Speak {
                reply: reveal_skip(QUESTION_COW),
            },
            Effect::AdvanceQuestion,
        ],
    );

    assert!(
        target
            .spoken
            .contains(&SpokenPrompt::Reply(reveal_skip(QUESTION_COW)))
    );
    assert_eq!(target.snapshot().score, 2);
    assert_eq!(target.snapshot().current_question, Some(QUESTION_HORSE));
    assert_eq!(target.snapshot().question_index, 3);
}

#[test]
fn pause_preserves_question_attempts_hints_and_score_across_voice_and_gesture_resume() {
    let mut target = SimulatedTarget::v1_robot();
    target.boot_and_start_quiz();

    target.submit_turn(
        Verdict::CorrectAnswer,
        &[
            Effect::ConsumeAttempt { count: 1 },
            Effect::AwardPoints { points: 1 },
            Effect::Speak {
                reply: confirm(QUESTION_CAT),
            },
            Effect::AdvanceQuestion,
        ],
    );
    target.submit_turn(
        Verdict::WrongAnswer,
        &[
            Effect::ConsumeAttempt { count: 1 },
            Effect::ConsumeHint { count: 1 },
            Effect::Speak {
                reply: hint(QUESTION_DOG),
            },
        ],
    );

    target.submit_turn(
        Verdict::Command(Command::Pause),
        &[
            Effect::EnterPause,
            Effect::Speak {
                reply: PAUSED_PROMPT,
            },
        ],
    );

    assert_eq!(target.snapshot().phase, PhaseKind::Paused);
    assert_eq!(target.snapshot().stage, TurnStageKind::Listening);
    assert_eq!(
        target.snapshot().indicator,
        ListeningIndicator::PausedListening
    );
    assert_eq!(target.snapshot().current_question, Some(QUESTION_DOG));
    assert_eq!(target.snapshot().attempts_used, 1);
    assert_eq!(target.snapshot().hints_used, 1);
    assert_eq!(target.snapshot().score, 1);

    let pause_listen = target.active_listen_id();
    target.step(Event::SpeechCaptured {
        listen_id: pause_listen,
    });
    let rejected = target.dispatch(Event::HostProposal(proposal(
        pause_listen,
        RequestAttempt::Initial,
        Verdict::CorrectAnswer,
        &[
            Effect::ConsumeAttempt { count: 1 },
            Effect::AwardPoints { points: 1 },
            Effect::Speak {
                reply: confirm(QUESTION_DOG),
            },
            Effect::AdvanceQuestion,
        ],
    )));
    assert_eq!(
        rejected.notice,
        Some(StepNotice::BatchRejected {
            listen_id: pause_listen,
            attempt: RequestAttempt::Initial,
            reason: BatchRejection::InvalidForPhase,
        })
    );

    target.step(Event::HostProposal(proposal(
        pause_listen,
        RequestAttempt::Retry,
        Verdict::Command(Command::Resume),
        &[Effect::ResumeFromPause, Effect::Speak { reply: RESUME_ACK }],
    )));
    target.settle_adapter();

    assert_eq!(target.snapshot().phase, PhaseKind::InQuestion);
    assert_eq!(target.snapshot().current_question, Some(QUESTION_DOG));
    assert_eq!(target.snapshot().attempts_used, 1);
    assert_eq!(target.snapshot().hints_used, 1);
    assert_eq!(target.snapshot().score, 1);
    assert_eq!(
        target.spoken.last(),
        Some(&SpokenPrompt::Reply(ask(QUESTION_DOG)))
    );

    target.submit_turn(
        Verdict::Command(Command::Pause),
        &[
            Effect::EnterPause,
            Effect::Speak {
                reply: PAUSED_PROMPT,
            },
        ],
    );
    target.step(Event::TimeAdvanced { now_ms: 30_000 });

    assert_eq!(target.snapshot().phase, PhaseKind::Paused);
    assert_eq!(target.snapshot().stage, TurnStageKind::PausedMicOff);
    assert_eq!(target.snapshot().mic, MicState::Off);
    assert_eq!(target.snapshot().indicator, ListeningIndicator::MicOff);
    assert_eq!(target.snapshot().current_question, Some(QUESTION_DOG));
    assert_eq!(target.snapshot().attempts_used, 1);
    assert_eq!(target.snapshot().hints_used, 1);
    assert_eq!(target.snapshot().score, 1);

    target.step(Event::WakeGesture);
    target.settle_adapter();
    assert_eq!(target.snapshot().phase, PhaseKind::InQuestion);
    assert_eq!(target.snapshot().stage, TurnStageKind::Listening);
    assert_eq!(target.snapshot().current_question, Some(QUESTION_DOG));
    assert_eq!(target.snapshot().attempts_used, 1);
    assert_eq!(target.snapshot().hints_used, 1);
    assert_eq!(target.snapshot().score, 1);
}

#[test]
fn stop_returns_to_rest_without_recap_during_question_and_during_pause() {
    let mut target = SimulatedTarget::v1_robot();
    target.boot_and_start_quiz();

    target.submit_turn(
        Verdict::CorrectAnswer,
        &[
            Effect::ConsumeAttempt { count: 1 },
            Effect::AwardPoints { points: 1 },
            Effect::Speak {
                reply: confirm(QUESTION_CAT),
            },
            Effect::AdvanceQuestion,
        ],
    );

    let spoken_before_stop = target.spoken.len();
    target.submit_turn(
        Verdict::Command(Command::Stop),
        &[Effect::Speak { reply: STOP_ACK }, Effect::FinishToRest],
    );

    assert_eq!(target.snapshot().phase, PhaseKind::Resting);
    assert_eq!(target.snapshot().mic, MicState::Off);
    assert_eq!(target.snapshot().indicator, ListeningIndicator::MicOff);
    assert_eq!(target.snapshot().score, 0);
    assert!(
        target.spoken[spoken_before_stop..]
            .iter()
            .all(|prompt| !matches!(prompt, SpokenPrompt::ScoreAndOfferReplay { .. }))
    );

    target.step(Event::WakeGesture);
    target.settle_adapter();
    assert_eq!(target.spoken.last(), Some(&SpokenPrompt::Reply(OFFER_GAME)));
    assert_eq!(
        target
            .spoken
            .iter()
            .filter(|prompt| **prompt == SpokenPrompt::Reply(WAKE_INVITATION))
            .count(),
        1
    );

    target.submit_turn(Verdict::AcceptPlay, &[Effect::StartGame]);
    target.submit_turn(
        Verdict::Command(Command::Pause),
        &[
            Effect::EnterPause,
            Effect::Speak {
                reply: PAUSED_PROMPT,
            },
        ],
    );

    let spoken_before_pause_stop = target.spoken.len();
    target.submit_turn(
        Verdict::Command(Command::Stop),
        &[Effect::Speak { reply: STOP_ACK }, Effect::FinishToRest],
    );
    assert_eq!(target.snapshot().phase, PhaseKind::Resting);
    assert_eq!(target.snapshot().mic, MicState::Off);
    assert!(
        target.spoken[spoken_before_pause_stop..]
            .iter()
            .all(|prompt| !matches!(prompt, SpokenPrompt::ScoreAndOfferReplay { .. }))
    );

    target.step(Event::WakeGesture);
    target.settle_adapter();
    target.submit_turn(Verdict::AcceptPlay, &[Effect::StartGame]);
    target.submit_turn(
        Verdict::Command(Command::Pause),
        &[
            Effect::EnterPause,
            Effect::Speak {
                reply: PAUSED_PROMPT,
            },
        ],
    );
    target.step(Event::TimeAdvanced { now_ms: 30_000 });

    target.step(Event::StopGesture);
    assert_eq!(target.snapshot().phase, PhaseKind::Resting);
    assert_eq!(target.snapshot().mic, MicState::Off);
    assert_eq!(target.snapshot().indicator, ListeningIndicator::MicOff);
}

#[test]
fn dont_know_uses_available_hint_or_offers_skip_without_consuming_attempt() {
    let mut target = SimulatedTarget::v1_robot();
    target.boot_and_start_quiz();

    target.submit_turn(
        Verdict::Command(Command::DontKnow),
        &[
            Effect::ConsumeHint { count: 1 },
            Effect::Speak {
                reply: hint(QUESTION_CAT),
            },
        ],
    );

    assert_eq!(target.snapshot().attempts_used, 0);
    assert_eq!(target.snapshot().attempts_remaining, 2);
    assert_eq!(target.snapshot().hints_used, 1);
    assert_eq!(target.snapshot().hints_remaining, 0);
    assert_eq!(
        target.spoken.last(),
        Some(&SpokenPrompt::Reply(hint(QUESTION_CAT)))
    );

    let listen_id = target.active_listen_id();
    target.step(Event::SpeechCaptured { listen_id });
    let rejected = target.dispatch(Event::HostProposal(proposal(
        listen_id,
        RequestAttempt::Initial,
        Verdict::Command(Command::DontKnow),
        &[
            Effect::ConsumeHint { count: 1 },
            Effect::Speak {
                reply: hint(QUESTION_CAT),
            },
        ],
    )));
    assert_eq!(
        rejected.notice,
        Some(StepNotice::BatchRejected {
            listen_id,
            attempt: RequestAttempt::Initial,
            reason: BatchRejection::NoHintsRemaining,
        })
    );

    target.step(Event::HostProposal(proposal(
        listen_id,
        RequestAttempt::Retry,
        Verdict::Command(Command::DontKnow),
        &[Effect::Speak { reply: OFFER_SKIP }],
    )));
    target.settle_adapter();

    assert_eq!(target.snapshot().attempts_used, 0);
    assert_eq!(target.snapshot().hints_used, 1);
    assert_eq!(target.spoken.last(), Some(&SpokenPrompt::Reply(OFFER_SKIP)));

    target.submit_turn(
        Verdict::WrongAnswer,
        &[
            Effect::ConsumeAttempt { count: 1 },
            Effect::Speak {
                reply: WRONG_TRY_AGAIN,
            },
        ],
    );
    assert_eq!(target.snapshot().attempts_used, 1);
    assert_eq!(target.snapshot().hints_used, 1);
    assert_eq!(
        target.spoken.last(),
        Some(&SpokenPrompt::Reply(WRONG_TRY_AGAIN))
    );

    let no_hints_config = QuizConfig::new(2, Difficulty::Easy, 2, 1, HintPolicy::Disabled)
        .expect("valid no-hints config");
    let mut no_hints = SimulatedTarget::new(
        no_hints_config,
        TargetCapabilities::desktop(),
        DrawStrategy::CatalogOrder,
    );
    no_hints.boot_and_start_quiz();
    no_hints.submit_turn(
        Verdict::Command(Command::DontKnow),
        &[Effect::Speak { reply: OFFER_SKIP }],
    );
    assert_eq!(no_hints.snapshot().attempts_used, 0);
    assert_eq!(no_hints.snapshot().hints_used, 0);
    assert_eq!(
        no_hints.spoken.last(),
        Some(&SpokenPrompt::Reply(OFFER_SKIP))
    );

    no_hints.submit_turn(
        Verdict::WrongAnswer,
        &[
            Effect::ConsumeAttempt { count: 1 },
            Effect::Speak {
                reply: WRONG_TRY_AGAIN,
            },
        ],
    );
    assert_eq!(no_hints.snapshot().attempts_used, 1);
    assert_eq!(no_hints.snapshot().hints_used, 0);
    assert_eq!(
        no_hints.spoken.last(),
        Some(&SpokenPrompt::Reply(WRONG_TRY_AGAIN))
    );
}

#[test]
fn silence_reprompts_once_then_enters_pause_preserving_progress() {
    let mut target = SimulatedTarget::v1_robot();
    target.boot_and_start_quiz();

    target.submit_turn(
        Verdict::WrongAnswer,
        &[
            Effect::ConsumeAttempt { count: 1 },
            Effect::ConsumeHint { count: 1 },
            Effect::Speak {
                reply: hint(QUESTION_CAT),
            },
        ],
    );

    let first_listen = target.active_listen_id();
    target.step(Event::SilenceTimeout {
        listen_id: first_listen,
    });
    target.settle_adapter();

    assert_eq!(target.snapshot().phase, PhaseKind::InQuestion);
    assert_eq!(target.snapshot().attempts_used, 1);
    assert_eq!(target.snapshot().hints_used, 1);
    assert!(
        target
            .spoken
            .contains(&SpokenPrompt::Reply(SILENCE_REPROMPT))
    );
    assert_eq!(
        target.spoken.last(),
        Some(&SpokenPrompt::Reply(ask(QUESTION_CAT)))
    );

    let second_listen = target.active_listen_id();
    target.step(Event::SilenceTimeout {
        listen_id: second_listen,
    });
    target.settle_adapter();

    assert_eq!(target.snapshot().phase, PhaseKind::Paused);
    assert_eq!(
        target.snapshot().indicator,
        ListeningIndicator::PausedListening
    );
    assert_eq!(target.snapshot().current_question, Some(QUESTION_CAT));
    assert_eq!(target.snapshot().attempts_used, 1);
    assert_eq!(target.snapshot().hints_used, 1);
    assert_eq!(
        target.spoken.last(),
        Some(&SpokenPrompt::Reply(PAUSED_PROMPT))
    );
}

#[test]
fn repeat_in_offer_replay_repeats_score_without_starting_new_round() {
    let config = QuizConfig::new(1, Difficulty::Easy, 2, 1, HintPolicy::Disabled)
        .expect("valid single-question config");
    let mut target = SimulatedTarget::new(
        config,
        TargetCapabilities::desktop(),
        DrawStrategy::CatalogOrder,
    );
    target.boot_and_start_quiz();

    target.submit_turn(
        Verdict::CorrectAnswer,
        &[
            Effect::ConsumeAttempt { count: 1 },
            Effect::AwardPoints { points: 1 },
            Effect::Speak {
                reply: confirm(QUESTION_CAT),
            },
            Effect::AdvanceQuestion,
        ],
    );
    assert_eq!(target.snapshot().phase, PhaseKind::OfferReplay);

    let count_before = target
        .spoken
        .iter()
        .filter(|prompt| **prompt == SpokenPrompt::ScoreAndOfferReplay { score: 1, total: 1 })
        .count();
    assert_eq!(count_before, 1);

    target.submit_turn(Verdict::Command(Command::Repeat), &[Effect::RepeatPrompt]);
    assert_eq!(target.snapshot().phase, PhaseKind::OfferReplay);
    assert_eq!(target.snapshot().score, 1);
    let count_after = target
        .spoken
        .iter()
        .filter(|prompt| **prompt == SpokenPrompt::ScoreAndOfferReplay { score: 1, total: 1 })
        .count();
    assert_eq!(count_after, 2);
}

#[test]
fn command_listening_expires_at_thirty_seconds_for_both_kinds_of_pause() {
    for voluntary in [true, false] {
        let mut target = SimulatedTarget::v1_robot();
        target.boot_and_start_quiz();
        target.step(Event::TimeAdvanced { now_ms: 42_500 });
        if voluntary {
            target.submit_turn(
                Verdict::Command(Command::Pause),
                &[
                    Effect::EnterPause,
                    Effect::Speak {
                        reply: PAUSED_PROMPT,
                    },
                ],
            );
        } else {
            for _ in 0..2 {
                target.step(Event::SilenceTimeout {
                    listen_id: target.active_listen_id(),
                });
                target.settle_adapter();
            }
        }
        let listen_id = target.active_listen_id();
        let requests = target.host_requests.len();
        target.step(Event::TimeAdvanced { now_ms: 71_500 });
        assert_eq!(
            target.snapshot().indicator,
            ListeningIndicator::PausedListening
        );
        assert_eq!(target.snapshot().mic, MicState::Open);
        assert_eq!(target.host_requests.len(), requests);

        let out = target.dispatch(Event::TimeAdvanced { now_ms: 72_500 });
        assert!(out.actions.contains(&mayoli_core::Action::CloseMic {
            listen_id: Some(listen_id)
        }));
        target.settle_adapter();
        assert_eq!(target.snapshot().stage, TurnStageKind::PausedMicOff);
        assert_eq!(target.snapshot().active_listen_id, None);
        assert_eq!(target.snapshot().score, 0);
        target.step(Event::WakeGesture);
        target.settle_adapter();
        assert_eq!(target.snapshot().current_question, Some(QUESTION_CAT));
        assert_eq!(target.snapshot().mic, MicState::Open);
    }
}

#[test]
fn a_pending_pause_command_cannot_extend_the_deadline_or_restart_listening() {
    let mut target = SimulatedTarget::v1_robot();
    target.boot_and_start_quiz();
    target.submit_turn(
        Verdict::Command(Command::Pause),
        &[
            Effect::EnterPause,
            Effect::Speak {
                reply: PAUSED_PROMPT,
            },
        ],
    );
    let listen_id = target.active_listen_id();
    target.step(Event::TimeAdvanced { now_ms: 29_999 });
    let requests = target.host_requests.len();
    let capture = target.dispatch(Event::SpeechCaptured { listen_id });
    assert!(
        capture
            .actions
            .contains(&mayoli_core::Action::RequestPauseCommand {
                destination: crate::LAN,
                listen_id,
                attempt: RequestAttempt::Initial,
            })
    );
    target.settle_adapter();
    assert_eq!(target.host_requests.len(), requests);
    let expired = target.dispatch(Event::TimeAdvanced { now_ms: 30_000 });
    assert!(expired.actions.contains(&mayoli_core::Action::StopSending));
    let late = target.dispatch(Event::HostProposal(proposal(
        listen_id,
        RequestAttempt::Initial,
        Verdict::Command(Command::Resume),
        &[Effect::ResumeFromPause],
    )));
    assert_eq!(
        late.notice,
        Some(StepNotice::IgnoredStaleListenId(listen_id))
    );
    assert_eq!(target.snapshot().stage, TurnStageKind::PausedMicOff);
    assert_eq!(target.snapshot().mic, MicState::Off);
    assert_eq!(target.cleared_exchanges.last(), Some(&Some(listen_id)));
}
