use mayoli_core::{
    Action, BatchRejection, Capability, DrawStrategy, Effect, Event, HeadMotion,
    ListeningIndicator, MicState, PhaseKind, QUESTION_CAT, QUESTION_DOG, QuizConfig, ReplyId,
    RequestAttempt, SpokenPrompt, StepNotice, TRY_AGAIN_AFTER_FAILURE, TargetCapabilities,
    TurnStageKind, Verdict, reply_text,
};

use crate::{SimulatedTarget, ask, confirm, hint, proposal, reveal_err, reveal_skip};

#[test]
fn two_points_for_chaton_rejected_atomically_single_distinguished_retry_then_applied_once() {
    let mut target = SimulatedTarget::v1_robot();
    target.boot_and_start_quiz();

    let listen_id = target.active_listen_id();
    let captured = target.dispatch(Event::SpeechCaptured { listen_id });
    assert!(captured.actions.iter().any(|action| {
        matches!(
            action,
            Action::RequestHostTurn(request)
                if request.listen_id == listen_id
                    && request.attempt == RequestAttempt::Initial
                    && request.previous_rejection.is_none()
        )
    }));
    let initial_request = *target.host_requests.last().expect("initial host request");
    let state_before_rejection = target.snapshot();

    let bad_output = target.dispatch(Event::HostProposal(proposal(
        listen_id,
        RequestAttempt::Initial,
        Verdict::CorrectAnswer,
        &[
            Effect::ConsumeAttempt { count: 1 },
            Effect::AwardPoints { points: 2 },
            Effect::Speak {
                reply: confirm(QUESTION_CAT),
            },
            Effect::HeadMotion(HeadMotion::Nod),
            Effect::AdvanceQuestion,
        ],
    )));

    assert_eq!(
        bad_output.notice,
        Some(StepNotice::BatchRejected {
            listen_id,
            attempt: RequestAttempt::Initial,
            reason: BatchRejection::PointsOutOfBounds {
                proposed: 2,
                max_allowed: 1,
            },
        })
    );
    assert_eq!(target.snapshot().phase, state_before_rejection.phase);
    assert_eq!(
        target.snapshot().current_question,
        state_before_rejection.current_question
    );
    assert_eq!(target.snapshot().attempts_used, 0);
    assert_eq!(target.snapshot().hints_used, 0);
    assert_eq!(target.snapshot().score, 0);
    assert_eq!(target.snapshot().active_listen_id, Some(listen_id));
    assert_eq!(target.snapshot().mic, MicState::Off);

    assert_eq!(bad_output.actions.len(), 1);
    let retry_request = match bad_output.actions.get(0) {
        Some(Action::RequestHostTurn(req)) => *req,
        other => panic!("expected distinguished retry request, got {other:?}"),
    };
    assert_eq!(retry_request.listen_id, initial_request.listen_id);
    assert_eq!(retry_request.attempt, RequestAttempt::Retry);
    assert_eq!(retry_request.context, initial_request.context);
    assert_eq!(
        retry_request.previous_rejection,
        Some(BatchRejection::PointsOutOfBounds {
            proposed: 2,
            max_allowed: 1,
        })
    );

    let duplicate_initial = target.dispatch(Event::HostProposal(proposal(
        listen_id,
        RequestAttempt::Initial,
        Verdict::CorrectAnswer,
        &[
            Effect::ConsumeAttempt { count: 1 },
            Effect::AwardPoints { points: 1 },
            Effect::Speak {
                reply: confirm(QUESTION_CAT),
            },
            Effect::AdvanceQuestion,
        ],
    )));
    assert!(duplicate_initial.actions.is_empty());
    assert_eq!(
        duplicate_initial.notice,
        Some(StepNotice::IgnoredStaleAttempt {
            listen_id,
            got: RequestAttempt::Initial,
            expected: RequestAttempt::Retry,
        })
    );
    assert_eq!(target.snapshot().score, 0);

    let ok_output = target.dispatch(Event::HostProposal(proposal(
        listen_id,
        RequestAttempt::Retry,
        Verdict::CorrectAnswer,
        &[
            Effect::ConsumeAttempt { count: 1 },
            Effect::AwardPoints { points: 1 },
            Effect::Speak {
                reply: confirm(QUESTION_CAT),
            },
            Effect::HeadMotion(HeadMotion::Nod),
            Effect::AdvanceQuestion,
        ],
    )));
    assert!(ok_output.notice.is_none());
    assert!(ok_output.actions.contains(&Action::ClearExchange {
        listen_id: Some(listen_id)
    }));
    target.settle_adapter();

    assert_eq!(target.snapshot().score, 1);
    assert_eq!(target.snapshot().current_question, Some(QUESTION_DOG));

    let duplicate_retry = target.dispatch(Event::HostProposal(proposal(
        listen_id,
        RequestAttempt::Retry,
        Verdict::CorrectAnswer,
        &[
            Effect::ConsumeAttempt { count: 1 },
            Effect::AwardPoints { points: 1 },
            Effect::Speak {
                reply: confirm(QUESTION_CAT),
            },
            Effect::AdvanceQuestion,
        ],
    )));
    assert!(duplicate_retry.actions.is_empty());
    assert_eq!(
        duplicate_retry.notice,
        Some(StepNotice::IgnoredStaleListenId(listen_id))
    );
    assert_eq!(target.snapshot().score, 1);
    assert_eq!(target.snapshot().current_question, Some(QUESTION_DOG));
}

#[test]
fn atomic_rejection_checks_unknown_reply_question_scope_capabilities_and_phase() {
    let mut target = SimulatedTarget::new(
        QuizConfig::v1_preset(),
        TargetCapabilities::desktop(),
        DrawStrategy::CatalogOrder,
    );
    target.step(Event::Ready);
    target.settle_adapter();
    target.step(Event::WakeGesture);
    target.settle_adapter();

    let offer_listen = target.active_listen_id();
    target.step(Event::SpeechCaptured {
        listen_id: offer_listen,
    });
    let wrong_phase = target.dispatch(Event::HostProposal(proposal(
        offer_listen,
        RequestAttempt::Initial,
        Verdict::CorrectAnswer,
        &[
            Effect::ConsumeAttempt { count: 1 },
            Effect::AwardPoints { points: 1 },
            Effect::Speak {
                reply: confirm(QUESTION_CAT),
            },
            Effect::AdvanceQuestion,
        ],
    )));
    assert_eq!(
        wrong_phase.notice,
        Some(StepNotice::BatchRejected {
            listen_id: offer_listen,
            attempt: RequestAttempt::Initial,
            reason: BatchRejection::InvalidForPhase,
        })
    );

    target.step(Event::HostProposal(proposal(
        offer_listen,
        RequestAttempt::Retry,
        Verdict::AcceptPlay,
        &[Effect::StartGame],
    )));
    target.settle_adapter();

    let q_listen = target.active_listen_id();
    target.step(Event::SpeechCaptured {
        listen_id: q_listen,
    });
    let unknown_reply = target.dispatch(Event::HostProposal(proposal(
        q_listen,
        RequestAttempt::Initial,
        Verdict::CorrectAnswer,
        &[
            Effect::ConsumeAttempt { count: 1 },
            Effect::AwardPoints { points: 1 },
            Effect::Speak {
                reply: ReplyId(9999),
            },
            Effect::AdvanceQuestion,
        ],
    )));
    assert_eq!(
        unknown_reply.notice,
        Some(StepNotice::BatchRejected {
            listen_id: q_listen,
            attempt: RequestAttempt::Initial,
            reason: BatchRejection::UnknownReply(ReplyId(9999)),
        })
    );

    let wrong_question_reply = target.dispatch(Event::HostProposal(proposal(
        q_listen,
        RequestAttempt::Retry,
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
        wrong_question_reply.notice,
        Some(StepNotice::BatchRejected {
            listen_id: q_listen,
            attempt: RequestAttempt::Retry,
            reason: BatchRejection::ReplyQuestionMismatch {
                reply: confirm(QUESTION_DOG),
                expected: QUESTION_CAT,
                got: QUESTION_DOG,
            },
        })
    );
    target.settle_adapter();
    assert_eq!(
        target.snapshot().stage,
        TurnStageKind::WaitingForRetryGesture
    );
    assert_eq!(target.snapshot().score, 0);
    assert_eq!(target.snapshot().attempts_used, 0);

    target.step(Event::WakeGesture);
    target.settle_adapter();

    let cap_listen = target.active_listen_id();
    target.step(Event::SpeechCaptured {
        listen_id: cap_listen,
    });
    let missing_head_motion = target.dispatch(Event::HostProposal(proposal(
        cap_listen,
        RequestAttempt::Initial,
        Verdict::CorrectAnswer,
        &[
            Effect::ConsumeAttempt { count: 1 },
            Effect::AwardPoints { points: 1 },
            Effect::Speak {
                reply: confirm(QUESTION_CAT),
            },
            Effect::HeadMotion(HeadMotion::Nod),
            Effect::AdvanceQuestion,
        ],
    )));
    assert_eq!(
        missing_head_motion.notice,
        Some(StepNotice::BatchRejected {
            listen_id: cap_listen,
            attempt: RequestAttempt::Initial,
            reason: BatchRejection::MissingCapability(Capability::HeadMotion),
        })
    );
    assert_eq!(target.snapshot().score, 0);
    assert_eq!(target.snapshot().attempts_used, 0);
}

#[test]
fn two_rejections_cut_mic_clear_exchange_speak_failure_and_wait_without_penalty() {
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

    let listen_id = target.active_listen_id();
    target.step(Event::SpeechCaptured { listen_id });

    let first_fail = target.dispatch(Event::HostMalformed {
        source: crate::LAN,
        listen_id,
        attempt: RequestAttempt::Initial,
    });
    assert_eq!(
        first_fail.notice,
        Some(StepNotice::BatchRejected {
            listen_id,
            attempt: RequestAttempt::Initial,
            reason: BatchRejection::MalformedProposal,
        })
    );
    assert_eq!(first_fail.actions.len(), 1);

    let second_fail = target.dispatch(Event::HostProposal(proposal(
        listen_id,
        RequestAttempt::Retry,
        Verdict::CorrectAnswer,
        &[
            Effect::ConsumeAttempt { count: 1 },
            Effect::AwardPoints { points: 5 },
            Effect::Speak {
                reply: confirm(QUESTION_CAT),
            },
            Effect::AdvanceQuestion,
        ],
    )));

    assert!(second_fail.actions.contains(&Action::ClearExchange {
        listen_id: Some(listen_id)
    }));
    assert!(second_fail.actions.iter().any(|action| matches!(
        action,
        Action::Speak {
            prompt: SpokenPrompt::Reply(TRY_AGAIN_AFTER_FAILURE),
            ..
        }
    )));
    assert!(
        !second_fail
            .actions
            .iter()
            .any(|action| matches!(action, Action::RequestHostTurn(_)))
    );
    assert_eq!(
        reply_text(TRY_AGAIN_AFTER_FAILURE),
        Some("Je n’ai pas réussi. Touche-moi pour réessayer")
    );

    target.settle_adapter();
    assert_eq!(target.snapshot().phase, PhaseKind::InQuestion);
    assert_eq!(
        target.snapshot().stage,
        TurnStageKind::WaitingForRetryGesture
    );
    assert_eq!(target.snapshot().mic, MicState::Off);
    assert_eq!(target.snapshot().indicator, ListeningIndicator::MicOff);
    assert_eq!(target.snapshot().current_question, Some(QUESTION_CAT));
    assert_eq!(target.snapshot().attempts_used, 1);
    assert_eq!(target.snapshot().hints_used, 1);
    assert_eq!(target.snapshot().score, 0);

    let late_proposal = target.dispatch(Event::HostProposal(proposal(
        listen_id,
        RequestAttempt::Retry,
        Verdict::CorrectAnswer,
        &[
            Effect::ConsumeAttempt { count: 1 },
            Effect::AwardPoints { points: 1 },
            Effect::Speak {
                reply: confirm(QUESTION_CAT),
            },
            Effect::AdvanceQuestion,
        ],
    )));
    assert!(late_proposal.actions.is_empty());
    assert_eq!(
        late_proposal.notice,
        Some(StepNotice::IgnoredStaleListenId(listen_id))
    );

    target.step(Event::WakeGesture);
    target.settle_adapter();
    assert_eq!(target.snapshot().stage, TurnStageKind::Listening);
    assert_eq!(target.snapshot().current_question, Some(QUESTION_CAT));
    assert_eq!(target.snapshot().attempts_used, 1);
    assert_eq!(target.snapshot().hints_used, 1);
    assert_eq!(target.snapshot().score, 0);
    assert_eq!(
        target.spoken.last(),
        Some(&SpokenPrompt::Reply(ask(QUESTION_CAT)))
    );
}

#[test]
fn host_timeout_cuts_mic_clears_exchange_and_waits_for_gesture_without_penalty() {
    let mut target = SimulatedTarget::v1_robot();
    target.boot_and_start_quiz();

    let listen_id = target.active_listen_id();
    let timeout_out = target.dispatch(Event::HostTimeout {
        listen_id,
        attempt: RequestAttempt::Initial,
    });

    assert!(timeout_out.actions.contains(&Action::CloseMic {
        listen_id: Some(listen_id)
    }));
    assert!(timeout_out.actions.contains(&Action::ClearExchange {
        listen_id: Some(listen_id)
    }));
    assert!(timeout_out.actions.iter().any(|action| matches!(
        action,
        Action::Speak {
            prompt: SpokenPrompt::Reply(TRY_AGAIN_AFTER_FAILURE),
            ..
        }
    )));

    target.settle_adapter();
    assert_eq!(
        target.snapshot().stage,
        TurnStageKind::WaitingForRetryGesture
    );
    assert_eq!(target.snapshot().mic, MicState::Off);
    assert_eq!(target.snapshot().indicator, ListeningIndicator::MicOff);
    assert_eq!(target.snapshot().current_question, Some(QUESTION_CAT));
    assert_eq!(target.snapshot().attempts_used, 0);
    assert_eq!(target.snapshot().hints_used, 0);
    assert_eq!(target.snapshot().score, 0);

    let late = target.dispatch(Event::HostProposal(proposal(
        listen_id,
        RequestAttempt::Initial,
        Verdict::CorrectAnswer,
        &[
            Effect::ConsumeAttempt { count: 1 },
            Effect::AwardPoints { points: 1 },
            Effect::Speak {
                reply: confirm(QUESTION_CAT),
            },
            Effect::AdvanceQuestion,
        ],
    )));
    assert!(late.actions.is_empty());
    assert_eq!(
        late.notice,
        Some(StepNotice::IgnoredStaleListenId(listen_id))
    );

    target.step(Event::WakeGesture);
    target.settle_adapter();
    assert_eq!(target.snapshot().stage, TurnStageKind::Listening);
    assert_eq!(target.snapshot().mic, MicState::Open);
    assert_ne!(target.active_listen_id(), listen_id);

    let stale_capture = target.dispatch(Event::SpeechCaptured { listen_id });
    assert!(stale_capture.actions.is_empty());
    assert_eq!(
        stale_capture.notice,
        Some(StepNotice::IgnoredStaleListenId(listen_id))
    );

    let stale_silence = target.dispatch(Event::SilenceTimeout { listen_id });
    assert!(stale_silence.actions.is_empty());
    assert_eq!(
        stale_silence.notice,
        Some(StepNotice::IgnoredStaleListenId(listen_id))
    );

    let stale_timeout = target.dispatch(Event::HostTimeout {
        listen_id,
        attempt: RequestAttempt::Initial,
    });
    assert!(stale_timeout.actions.is_empty());
    assert_eq!(
        stale_timeout.notice,
        Some(StepNotice::IgnoredStaleListenId(listen_id))
    );

    let active_listen = target.active_listen_id();
    target.step(Event::SpeechCaptured {
        listen_id: active_listen,
    });
    let awaiting_timeout = target.dispatch(Event::HostTimeout {
        listen_id: active_listen,
        attempt: RequestAttempt::Initial,
    });
    assert!(
        !awaiting_timeout
            .actions
            .iter()
            .any(|action| matches!(action, Action::CloseMic { .. }))
    );
    assert!(awaiting_timeout.actions.contains(&Action::ClearExchange {
        listen_id: Some(active_listen)
    }));
    assert!(awaiting_timeout.actions.iter().any(|action| matches!(
        action,
        Action::Speak {
            prompt: SpokenPrompt::Reply(TRY_AGAIN_AFTER_FAILURE),
            ..
        }
    )));
}

#[test]
fn counter_and_conflicting_effect_violations_are_rejected_atomically() {
    use mayoli_core::{ASK_REPEAT_UNCLEAR, ASK_WHICH_NAME, Command, WRONG_TRY_AGAIN};

    let cases: &[(&str, Verdict, &[Effect], BatchRejection)] = &[
        (
            "zero attempt delta",
            Verdict::CorrectAnswer,
            &[
                Effect::ConsumeAttempt { count: 0 },
                Effect::AwardPoints { points: 1 },
                Effect::Speak {
                    reply: confirm(QUESTION_CAT),
                },
                Effect::AdvanceQuestion,
            ],
            BatchRejection::InvalidCounterDelta,
        ),
        (
            "excessive attempt delta",
            Verdict::CorrectAnswer,
            &[
                Effect::ConsumeAttempt { count: 2 },
                Effect::AwardPoints { points: 1 },
                Effect::Speak {
                    reply: confirm(QUESTION_CAT),
                },
                Effect::AdvanceQuestion,
            ],
            BatchRejection::InvalidCounterDelta,
        ),
        (
            "duplicate award points",
            Verdict::CorrectAnswer,
            &[
                Effect::ConsumeAttempt { count: 1 },
                Effect::AwardPoints { points: 1 },
                Effect::AwardPoints { points: 1 },
                Effect::Speak {
                    reply: confirm(QUESTION_CAT),
                },
                Effect::AdvanceQuestion,
            ],
            BatchRejection::DuplicateEffect,
        ),
        (
            "premature advance on first error",
            Verdict::WrongAnswer,
            &[
                Effect::ConsumeAttempt { count: 1 },
                Effect::Speak {
                    reply: hint(QUESTION_CAT),
                },
                Effect::AdvanceQuestion,
            ],
            BatchRejection::ForbiddenEffectForVerdict,
        ),
        (
            "attempt consumed on clarification",
            Verdict::AskClarification,
            &[
                Effect::ConsumeAttempt { count: 1 },
                Effect::Speak {
                    reply: ASK_WHICH_NAME,
                },
            ],
            BatchRejection::ForbiddenEffectForVerdict,
        ),
        (
            "points awarded on skip",
            Verdict::Command(Command::Skip),
            &[
                Effect::AwardPoints { points: 1 },
                Effect::Speak {
                    reply: reveal_skip(QUESTION_CAT),
                },
                Effect::AdvanceQuestion,
            ],
            BatchRejection::PointsNotAllowedForVerdict,
        ),
        (
            "skip speaking question instead of reveal",
            Verdict::Command(Command::Skip),
            &[
                Effect::Speak {
                    reply: ask(QUESTION_CAT),
                },
                Effect::AdvanceQuestion,
            ],
            BatchRejection::ReplyNotAllowedForVerdict(ask(QUESTION_CAT)),
        ),
        (
            "wrong answer speaking confirm reply",
            Verdict::WrongAnswer,
            &[
                Effect::ConsumeAttempt { count: 1 },
                Effect::Speak {
                    reply: confirm(QUESTION_CAT),
                },
            ],
            BatchRejection::ReplyNotAllowedForVerdict(confirm(QUESTION_CAT)),
        ),
        (
            "wrong answer speaking hint without consuming hint",
            Verdict::WrongAnswer,
            &[
                Effect::ConsumeAttempt { count: 1 },
                Effect::Speak {
                    reply: hint(QUESTION_CAT),
                },
            ],
            BatchRejection::ReplyNotAllowedForVerdict(hint(QUESTION_CAT)),
        ),
        (
            "wrong answer consuming hint without speaking hint",
            Verdict::WrongAnswer,
            &[
                Effect::ConsumeAttempt { count: 1 },
                Effect::ConsumeHint { count: 1 },
                Effect::Speak {
                    reply: WRONG_TRY_AGAIN,
                },
            ],
            BatchRejection::ReplyNotAllowedForVerdict(WRONG_TRY_AGAIN),
        ),
        (
            "wrong answer omitting first-error hint when available",
            Verdict::WrongAnswer,
            &[
                Effect::ConsumeAttempt { count: 1 },
                Effect::Speak {
                    reply: WRONG_TRY_AGAIN,
                },
            ],
            BatchRejection::MissingRequiredEffect,
        ),
        (
            "speak combined with repeat prompt",
            Verdict::Command(Command::Repeat),
            &[
                Effect::Speak {
                    reply: ASK_REPEAT_UNCLEAR,
                },
                Effect::RepeatPrompt,
            ],
            BatchRejection::DuplicateEffect,
        ),
        (
            "set awaiting confirmation on correct answer",
            Verdict::CorrectAnswer,
            &[
                Effect::ConsumeAttempt { count: 1 },
                Effect::AwardPoints { points: 1 },
                Effect::SetAwaitingConfirmation(true),
                Effect::Speak {
                    reply: confirm(QUESTION_CAT),
                },
                Effect::AdvanceQuestion,
            ],
            BatchRejection::ForbiddenEffectForVerdict,
        ),
        (
            "set awaiting confirmation on dont know",
            Verdict::Command(Command::DontKnow),
            &[
                Effect::ConsumeHint { count: 1 },
                Effect::SetAwaitingConfirmation(true),
                Effect::Speak {
                    reply: hint(QUESTION_CAT),
                },
            ],
            BatchRejection::ForbiddenEffectForVerdict,
        ),
    ];

    for (label, verdict, batch, expected) in cases {
        let mut target = SimulatedTarget::v1_robot();
        target.boot_and_start_quiz();
        let listen_id = target.active_listen_id();
        target.step(Event::SpeechCaptured { listen_id });
        let out = target.dispatch(Event::HostProposal(proposal(
            listen_id,
            RequestAttempt::Initial,
            *verdict,
            batch,
        )));
        assert_eq!(
            out.notice,
            Some(StepNotice::BatchRejected {
                listen_id,
                attempt: RequestAttempt::Initial,
                reason: *expected,
            }),
            "case failed: {label}"
        );
        assert_eq!(target.snapshot().score, 0, "score mutated in {label}");
        assert_eq!(
            target.snapshot().attempts_used,
            0,
            "attempts mutated in {label}"
        );
        assert_eq!(target.snapshot().hints_used, 0, "hints mutated in {label}");
        assert_eq!(
            target.snapshot().current_question,
            Some(QUESTION_CAT),
            "question mutated in {label}"
        );
    }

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
    let listen_id = target.active_listen_id();
    target.step(Event::SpeechCaptured { listen_id });
    let missing_advance = target.dispatch(Event::HostProposal(proposal(
        listen_id,
        RequestAttempt::Initial,
        Verdict::WrongAnswer,
        &[
            Effect::ConsumeAttempt { count: 1 },
            Effect::Speak {
                reply: reveal_err(QUESTION_CAT),
            },
        ],
    )));
    assert_eq!(
        missing_advance.notice,
        Some(StepNotice::BatchRejected {
            listen_id,
            attempt: RequestAttempt::Initial,
            reason: BatchRejection::MissingRequiredEffect,
        })
    );
    assert_eq!(target.snapshot().attempts_used, 1);
    assert_eq!(target.snapshot().current_question, Some(QUESTION_CAT));
}
