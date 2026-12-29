use core::num::NonZeroU8;

use mayoli_core::{
    ASK_BABY_NAME, ASK_REPEAT_UNCLEAR, ASK_WHICH_NAME, BRIEF_INSTRUCTIONS, BatchRejection,
    Capability, Command, ConfigError, Core, DECLINE_ACK, Difficulty, DrawStrategy, Effect, Event,
    HintPolicy, ListeningIndicator, MicState, OFFER_GAME, PhaseKind, QUESTION_CAT, QUESTION_COW,
    QUESTION_DOG, QUESTION_DUCK, QUESTION_HEN, QUESTION_HORSE, QUESTION_LION, QUESTION_PIG,
    QUESTION_RABBIT, QUESTION_SHEEP, QuestionId, QuizConfig, Reaction, RequestAttempt,
    SpokenPrompt, StartError, StepNotice, TargetCapabilities, TurnStageKind, Verdict,
    WAKE_INVITATION, ask_question, confirm_correct, give_hint, reply_text, reveal_after_errors,
    reveal_skipped,
};

use crate::{SimulatedTarget, proposal};

#[test]
fn complete_five_question_quiz_and_replay_with_fresh_animals() {
    let mut target = SimulatedTarget::v1_robot();

    assert_eq!(target.snapshot().phase, PhaseKind::Booting);
    assert_eq!(target.snapshot().mic, MicState::Off);
    assert_eq!(target.snapshot().indicator, ListeningIndicator::MicOff);

    let ready_out = target.dispatch(Event::Ready);
    assert_eq!(target.spoken, vec![SpokenPrompt::Reply(WAKE_INVITATION)]);
    assert_eq!(
        reply_text(WAKE_INVITATION),
        Some("Touche-moi la tête pour jouer")
    );
    assert_eq!(target.snapshot().mic, MicState::Off);
    assert!(ready_out.notice.is_none());

    target.settle_adapter();
    assert_eq!(target.snapshot().phase, PhaseKind::Resting);
    assert_eq!(target.snapshot().mic, MicState::Off);
    assert!(target.snapshot().wake_invitation_spoken);

    let second_ready = target.dispatch(Event::Ready);
    assert!(second_ready.actions.is_empty());
    assert_eq!(target.spoken.len(), 1);

    target.step(Event::WakeGesture);
    assert_eq!(target.snapshot().phase, PhaseKind::OfferPlay);
    assert_eq!(target.snapshot().stage, TurnStageKind::Speaking);
    assert_eq!(target.snapshot().mic, MicState::Off);
    assert_eq!(target.spoken.last(), Some(&SpokenPrompt::Reply(OFFER_GAME)));
    assert_eq!(reply_text(OFFER_GAME), Some("On joue aux bébés animaux ?"));

    target.settle_adapter();
    assert_eq!(target.snapshot().stage, TurnStageKind::Listening);
    assert_eq!(target.snapshot().mic, MicState::Open);
    assert_eq!(target.snapshot().indicator, ListeningIndicator::Attentive);

    target.submit_turn(Verdict::AcceptPlay, &[Effect::StartGame]);
    assert!(
        target
            .spoken
            .contains(&SpokenPrompt::Reply(BRIEF_INSTRUCTIONS))
    );
    assert_eq!(
        target.spoken.last(),
        Some(&SpokenPrompt::Reply(ask_question(QUESTION_CAT)))
    );
    assert_eq!(target.snapshot().phase, PhaseKind::InQuestion);
    assert_eq!(target.snapshot().current_question, Some(QUESTION_CAT));
    assert_eq!(target.snapshot().question_index, 0);
    assert_eq!(target.snapshot().total_questions, 5);
    assert_eq!(target.snapshot().attempts_remaining, 2);
    assert_eq!(target.snapshot().hints_remaining, 1);
    assert_eq!(target.snapshot().score, 0);

    target.submit_turn(
        Verdict::WrongAnswer,
        &[
            Effect::ConsumeAttempt { count: 1 },
            Effect::ConsumeHint { count: 1 },
            Effect::Speak {
                reply: give_hint(QUESTION_CAT),
            },
            Effect::Express(Reaction::Encouragement),
        ],
    );
    assert_eq!(target.snapshot().current_question, Some(QUESTION_CAT));
    assert_eq!(target.snapshot().attempts_used, 1);
    assert_eq!(target.snapshot().attempts_remaining, 1);
    assert_eq!(target.snapshot().hints_used, 1);
    assert_eq!(target.snapshot().hints_remaining, 0);
    assert_eq!(target.snapshot().score, 0);

    target.submit_turn(
        Verdict::AskClarification,
        &[Effect::Speak {
            reply: ASK_WHICH_NAME,
        }],
    );
    target.submit_turn(
        Verdict::AskClarification,
        &[Effect::Speak {
            reply: ASK_BABY_NAME,
        }],
    );
    target.submit_turn(
        Verdict::AskRepeatUnclear,
        &[
            Effect::SetAwaitingConfirmation(true),
            Effect::Speak {
                reply: ASK_REPEAT_UNCLEAR,
            },
        ],
    );
    assert!(target.snapshot().awaiting_confirmation);
    target.submit_turn(
        Verdict::OffTopic,
        &[Effect::Speak {
            reply: ask_question(QUESTION_CAT),
        }],
    );
    assert_eq!(target.snapshot().current_question, Some(QUESTION_CAT));
    assert_eq!(target.snapshot().attempts_used, 1);
    assert_eq!(target.snapshot().hints_used, 1);
    assert_eq!(target.snapshot().score, 0);

    target.submit_turn(
        Verdict::CorrectAnswer,
        &[
            Effect::ConsumeAttempt { count: 1 },
            Effect::AwardPoints { points: 1 },
            Effect::Speak {
                reply: confirm_correct(QUESTION_CAT),
            },
            Effect::Express(Reaction::Joy),
            Effect::AdvanceQuestion,
        ],
    );
    assert_eq!(target.snapshot().score, 1);
    assert_eq!(target.snapshot().current_question, Some(QUESTION_DOG));
    assert_eq!(target.snapshot().question_index, 1);
    assert_eq!(target.snapshot().attempts_used, 0);
    assert_eq!(target.snapshot().hints_used, 0);
    assert!(!target.snapshot().awaiting_confirmation);

    target.submit_turn(
        Verdict::CorrectAnswer,
        &[
            Effect::ConsumeAttempt { count: 1 },
            Effect::AwardPoints { points: 1 },
            Effect::Speak {
                reply: confirm_correct(QUESTION_DOG),
            },
            Effect::AdvanceQuestion,
        ],
    );
    assert_eq!(target.snapshot().score, 2);
    assert_eq!(target.snapshot().current_question, Some(QUESTION_COW));
    assert_eq!(target.snapshot().question_index, 2);

    target.submit_turn(
        Verdict::Command(Command::Skip),
        &[
            Effect::Speak {
                reply: reveal_skipped(QUESTION_COW),
            },
            Effect::AdvanceQuestion,
        ],
    );
    assert_eq!(target.snapshot().score, 2);
    assert_eq!(target.snapshot().current_question, Some(QUESTION_HORSE));
    assert_eq!(target.snapshot().question_index, 3);

    target.submit_turn(
        Verdict::WrongAnswer,
        &[
            Effect::ConsumeAttempt { count: 1 },
            Effect::ConsumeHint { count: 1 },
            Effect::Speak {
                reply: give_hint(QUESTION_HORSE),
            },
        ],
    );
    assert_eq!(target.snapshot().current_question, Some(QUESTION_HORSE));
    assert_eq!(target.snapshot().attempts_used, 1);
    assert_eq!(target.snapshot().hints_used, 1);

    target.submit_turn(
        Verdict::WrongAnswer,
        &[
            Effect::ConsumeAttempt { count: 1 },
            Effect::Speak {
                reply: reveal_after_errors(QUESTION_HORSE),
            },
            Effect::AdvanceQuestion,
        ],
    );
    assert_eq!(target.snapshot().score, 2);
    assert_eq!(target.snapshot().current_question, Some(QUESTION_SHEEP));
    assert_eq!(target.snapshot().question_index, 4);

    target.submit_turn(
        Verdict::CorrectAnswer,
        &[
            Effect::ConsumeAttempt { count: 1 },
            Effect::AwardPoints { points: 1 },
            Effect::Speak {
                reply: confirm_correct(QUESTION_SHEEP),
            },
            Effect::AdvanceQuestion,
        ],
    );

    assert_eq!(target.snapshot().phase, PhaseKind::OfferReplay);
    assert_eq!(target.snapshot().stage, TurnStageKind::Listening);
    assert_eq!(target.snapshot().score, 3);
    assert_eq!(target.snapshot().games_completed, 1);
    assert_eq!(
        target.spoken.last(),
        Some(&SpokenPrompt::ScoreAndOfferReplay { score: 3, total: 5 })
    );

    let spoken_before_replay = target.spoken.len();
    target.submit_turn(
        Verdict::AcceptReplay,
        &[Effect::RestartGameWithoutInstructions],
    );

    let replay_prompts = &target.spoken[spoken_before_replay..];
    assert!(
        !replay_prompts.contains(&SpokenPrompt::Reply(BRIEF_INSTRUCTIONS)),
        "replay must skip brief instructions"
    );
    assert_eq!(target.snapshot().phase, PhaseKind::InQuestion);
    assert_eq!(target.snapshot().score, 0);
    assert_eq!(target.snapshot().question_index, 0);
    assert_eq!(target.snapshot().attempts_used, 0);
    assert_eq!(target.snapshot().hints_used, 0);

    let expected_round2 = [
        QUESTION_HEN,
        QUESTION_PIG,
        QUESTION_DUCK,
        QUESTION_RABBIT,
        QUESTION_LION,
    ];
    let round1 = [
        QUESTION_CAT,
        QUESTION_DOG,
        QUESTION_COW,
        QUESTION_HORSE,
        QUESTION_SHEEP,
    ];
    let mut observed_round2 = Vec::new();
    for expected in expected_round2 {
        let current = target.snapshot().current_question.expect("active question");
        assert_eq!(current, expected);
        assert!(!round1.contains(&current));
        observed_round2.push(current);
        target.submit_turn(
            Verdict::Command(Command::Skip),
            &[
                Effect::Speak {
                    reply: reveal_skipped(current),
                },
                Effect::AdvanceQuestion,
            ],
        );
    }
    assert_eq!(observed_round2, expected_round2);
    assert_eq!(target.snapshot().phase, PhaseKind::OfferReplay);
    assert_eq!(target.snapshot().score, 0);
    assert_eq!(target.snapshot().games_completed, 2);

    let spoken_before_decline = target.spoken.len();
    target.submit_turn(
        Verdict::DeclineReplay,
        &[Effect::Speak { reply: DECLINE_ACK }, Effect::FinishToRest],
    );
    assert_eq!(target.snapshot().phase, PhaseKind::Resting);
    assert_eq!(target.snapshot().mic, MicState::Off);
    assert!(
        !target.spoken[spoken_before_decline..].contains(&SpokenPrompt::Reply(WAKE_INVITATION))
    );
}

#[test]
fn k151_and_desktop_produce_identical_snapshots_and_actions_before_adaptation() {
    let mut robot = SimulatedTarget::new(
        QuizConfig::v1_preset(),
        TargetCapabilities::full_robot(),
        DrawStrategy::Seeded(42),
    );
    let mut desktop = SimulatedTarget::new(
        QuizConfig::v1_preset(),
        TargetCapabilities::desktop(),
        DrawStrategy::Seeded(42),
    );

    for target in [&mut robot, &mut desktop] {
        target.boot_and_start_quiz();
        let q0 = target.snapshot().current_question.expect("q0");
        target.submit_turn(
            Verdict::WrongAnswer,
            &[
                Effect::ConsumeAttempt { count: 1 },
                Effect::ConsumeHint { count: 1 },
                Effect::Speak {
                    reply: give_hint(q0),
                },
            ],
        );
        target.submit_turn(
            Verdict::CorrectAnswer,
            &[
                Effect::ConsumeAttempt { count: 1 },
                Effect::AwardPoints { points: 1 },
                Effect::Speak {
                    reply: confirm_correct(q0),
                },
                Effect::Express(Reaction::Joy),
                Effect::AdvanceQuestion,
            ],
        );
        let q1 = target.snapshot().current_question.expect("q1");
        target.submit_turn(
            Verdict::CorrectAnswer,
            &[
                Effect::ConsumeAttempt { count: 1 },
                Effect::AwardPoints { points: 1 },
                Effect::Speak {
                    reply: confirm_correct(q1),
                },
                Effect::AdvanceQuestion,
            ],
        );
        let q2 = target.snapshot().current_question.expect("q2");
        target.submit_turn(
            Verdict::Command(Command::Skip),
            &[
                Effect::Speak {
                    reply: reveal_skipped(q2),
                },
                Effect::AdvanceQuestion,
            ],
        );
        let q3 = target.snapshot().current_question.expect("q3");
        target.submit_turn(
            Verdict::WrongAnswer,
            &[
                Effect::ConsumeAttempt { count: 1 },
                Effect::ConsumeHint { count: 1 },
                Effect::Speak {
                    reply: give_hint(q3),
                },
            ],
        );
        target.submit_turn(
            Verdict::WrongAnswer,
            &[
                Effect::ConsumeAttempt { count: 1 },
                Effect::Speak {
                    reply: reveal_after_errors(q3),
                },
                Effect::AdvanceQuestion,
            ],
        );
        let q4 = target.snapshot().current_question.expect("q4");
        target.submit_turn(
            Verdict::CorrectAnswer,
            &[
                Effect::ConsumeAttempt { count: 1 },
                Effect::AwardPoints { points: 1 },
                Effect::Speak {
                    reply: confirm_correct(q4),
                },
                Effect::AdvanceQuestion,
            ],
        );
        target.submit_turn(
            Verdict::AcceptReplay,
            &[Effect::RestartGameWithoutInstructions],
        );
    }

    assert_eq!(robot.trace.len(), desktop.trace.len());
    for (step, ((robot_snap, robot_out), (desk_snap, desk_out))) in
        robot.trace.iter().zip(desktop.trace.iter()).enumerate()
    {
        assert_eq!(robot_snap, desk_snap, "snapshot diverged at step {step}");
        assert_eq!(
            robot_out.actions.len(),
            desk_out.actions.len(),
            "action count diverged at step {step}"
        );
        for (a, b) in robot_out.actions.iter().zip(desk_out.actions.iter()) {
            match (a, b) {
                (
                    mayoli_core::Action::RequestHostTurn(ra),
                    mayoli_core::Action::RequestHostTurn(rb),
                ) => {
                    assert_eq!(ra.listen_id, rb.listen_id);
                    assert_eq!(ra.attempt, rb.attempt);
                    assert_eq!(ra.previous_rejection, rb.previous_rejection);
                    assert_eq!(ra.context.phase, rb.context.phase);
                    assert_eq!(ra.context.current_question, rb.context.current_question);
                    assert_eq!(ra.context.attempts_used, rb.context.attempts_used);
                    assert_eq!(ra.context.hints_used, rb.context.hints_used);
                    assert_eq!(ra.context.score, rb.context.score);
                    assert_eq!(
                        ra.context.max_points_this_question,
                        rb.context.max_points_this_question
                    );
                }
                _ => assert_eq!(a, b, "action diverged at step {step}"),
            }
        }
    }
}

#[test]
fn seeded_replay_prioritizes_unseen_animals_even_when_pool_is_less_than_double() {
    let config = QuizConfig::new(
        7,
        Difficulty::Easy,
        2,
        1,
        HintPolicy::Enabled {
            max_hints_per_question: NonZeroU8::MIN,
            points_after_hint: 1,
        },
    )
    .expect("valid 7-question easy config");

    let mut target = SimulatedTarget::new(
        config,
        TargetCapabilities::desktop(),
        DrawStrategy::Seeded(1337),
    );
    target.boot_and_start_quiz();

    let mut round1: Vec<QuestionId> = Vec::new();
    for _ in 0..7 {
        let q = target.snapshot().current_question.expect("round1 question");
        round1.push(q);
        target.submit_turn(
            Verdict::Command(Command::Skip),
            &[
                Effect::Speak {
                    reply: reveal_skipped(q),
                },
                Effect::AdvanceQuestion,
            ],
        );
    }

    target.submit_turn(
        Verdict::AcceptReplay,
        &[Effect::RestartGameWithoutInstructions],
    );

    let mut round2: Vec<QuestionId> = Vec::new();
    for _ in 0..7 {
        let q = target.snapshot().current_question.expect("round2 question");
        round2.push(q);
        target.submit_turn(
            Verdict::Command(Command::Skip),
            &[
                Effect::Speak {
                    reply: reveal_skipped(q),
                },
                Effect::AdvanceQuestion,
            ],
        );
    }

    for unseen_slot in &round2[..3] {
        assert!(
            !round1.contains(unseen_slot),
            "first 3 questions of round 2 must be the 3 unseen easy animals"
        );
    }
}

#[test]
fn configurable_quiz_settings_and_capability_guards_are_enforced() {
    assert_eq!(
        QuizConfig::new(0, Difficulty::Easy, 2, 1, HintPolicy::Disabled),
        Err(ConfigError::ZeroQuestions)
    );
    assert_eq!(
        QuizConfig::new(3, Difficulty::Easy, 0, 1, HintPolicy::Disabled),
        Err(ConfigError::ZeroAttempts)
    );
    assert_eq!(
        QuizConfig::new(3, Difficulty::Easy, 2, 0, HintPolicy::Disabled),
        Err(ConfigError::ZeroPointsPerAnswer)
    );
    assert_eq!(
        QuizConfig::new(
            3,
            Difficulty::Easy,
            2,
            1,
            HintPolicy::Enabled {
                max_hints_per_question: NonZeroU8::MIN,
                points_after_hint: 2,
            },
        ),
        Err(ConfigError::PointsAfterHintExceedsBase {
            points_after_hint: 2,
            base_points: 1,
        })
    );
    assert_eq!(
        QuizConfig::new(11, Difficulty::Easy, 2, 1, HintPolicy::Disabled),
        Err(ConfigError::NotEnoughQuestionsForDifficulty {
            difficulty: Difficulty::Easy,
            requested: 11,
            available: 10,
        })
    );

    let no_voice_in = TargetCapabilities {
        voice_input: false,
        ..TargetCapabilities::desktop()
    };
    assert_eq!(
        Core::new(
            QuizConfig::v1_preset(),
            no_voice_in,
            DrawStrategy::CatalogOrder,
        )
        .err(),
        Some(StartError::MissingEssentialCapability(
            Capability::VoiceInput
        ))
    );

    let no_indicator = TargetCapabilities {
        listening_indicator: false,
        ..TargetCapabilities::desktop()
    };
    assert_eq!(
        Core::new(
            QuizConfig::v1_preset(),
            no_indicator,
            DrawStrategy::CatalogOrder,
        )
        .err(),
        Some(StartError::MissingEssentialCapability(
            Capability::ListeningIndicator
        ))
    );

    let zero_after_hint = QuizConfig::new(
        2,
        Difficulty::Medium,
        3,
        1,
        HintPolicy::Enabled {
            max_hints_per_question: NonZeroU8::MIN,
            points_after_hint: 0,
        },
    )
    .expect("valid custom config");

    let mut target = SimulatedTarget::new(
        zero_after_hint,
        TargetCapabilities::desktop(),
        DrawStrategy::CatalogOrder,
    );
    target.boot_and_start_quiz();

    let q0 = target.snapshot().current_question.expect("q0");
    assert_eq!(target.snapshot().attempts_remaining, 3);

    target.submit_turn(
        Verdict::WrongAnswer,
        &[
            Effect::ConsumeAttempt { count: 1 },
            Effect::ConsumeHint { count: 1 },
            Effect::Speak {
                reply: give_hint(q0),
            },
        ],
    );
    assert_eq!(target.snapshot().hints_used, 1);

    let listen_id = target.active_listen_id();
    target.step(Event::SpeechCaptured { listen_id });
    let rejected = target.dispatch(Event::HostProposal(proposal(
        listen_id,
        RequestAttempt::Initial,
        Verdict::CorrectAnswer,
        &[
            Effect::ConsumeAttempt { count: 1 },
            Effect::AwardPoints { points: 1 },
            Effect::Speak {
                reply: confirm_correct(q0),
            },
            Effect::AdvanceQuestion,
        ],
    )));
    assert_eq!(
        rejected.notice,
        Some(StepNotice::BatchRejected {
            listen_id,
            attempt: RequestAttempt::Initial,
            reason: BatchRejection::PointsOutOfBounds {
                proposed: 1,
                max_allowed: 0,
            },
        })
    );

    target.step(Event::HostProposal(proposal(
        listen_id,
        RequestAttempt::Retry,
        Verdict::CorrectAnswer,
        &[
            Effect::ConsumeAttempt { count: 1 },
            Effect::AwardPoints { points: 0 },
            Effect::Speak {
                reply: confirm_correct(q0),
            },
            Effect::AdvanceQuestion,
        ],
    )));
    target.settle_adapter();
    assert_eq!(target.snapshot().score, 0);
    assert_eq!(target.snapshot().question_index, 1);

    let q1 = target.snapshot().current_question.expect("q1");
    target.submit_turn(
        Verdict::CorrectAnswer,
        &[
            Effect::ConsumeAttempt { count: 1 },
            Effect::AwardPoints { points: 1 },
            Effect::Speak {
                reply: confirm_correct(q1),
            },
            Effect::AdvanceQuestion,
        ],
    );
    assert_eq!(target.snapshot().phase, PhaseKind::OfferReplay);
    assert_eq!(target.snapshot().score, 1);

    let high_points = QuizConfig::new(2, Difficulty::Easy, 1, 200, HintPolicy::Disabled)
        .expect("valid high-point config");
    assert_eq!(high_points.max_possible_score(), 400);
    let mut high_target = SimulatedTarget::new(
        high_points,
        TargetCapabilities::desktop(),
        DrawStrategy::CatalogOrder,
    );
    high_target.boot_and_start_quiz();

    let h0 = high_target.snapshot().current_question.expect("h0");
    let underpay_listen = high_target.active_listen_id();
    high_target.step(Event::SpeechCaptured {
        listen_id: underpay_listen,
    });
    let underpaid = high_target.dispatch(Event::HostProposal(proposal(
        underpay_listen,
        RequestAttempt::Initial,
        Verdict::CorrectAnswer,
        &[
            Effect::ConsumeAttempt { count: 1 },
            Effect::AwardPoints { points: 1 },
            Effect::Speak {
                reply: confirm_correct(h0),
            },
            Effect::AdvanceQuestion,
        ],
    )));
    assert_eq!(
        underpaid.notice,
        Some(StepNotice::BatchRejected {
            listen_id: underpay_listen,
            attempt: RequestAttempt::Initial,
            reason: BatchRejection::PointsOutOfBounds {
                proposed: 1,
                max_allowed: 200,
            },
        })
    );
    high_target.step(Event::HostProposal(proposal(
        underpay_listen,
        RequestAttempt::Retry,
        Verdict::CorrectAnswer,
        &[
            Effect::ConsumeAttempt { count: 1 },
            Effect::AwardPoints { points: 200 },
            Effect::Speak {
                reply: confirm_correct(h0),
            },
            Effect::AdvanceQuestion,
        ],
    )));
    high_target.settle_adapter();
    let h1 = high_target.snapshot().current_question.expect("h1");
    high_target.submit_turn(
        Verdict::CorrectAnswer,
        &[
            Effect::ConsumeAttempt { count: 1 },
            Effect::AwardPoints { points: 200 },
            Effect::Speak {
                reply: confirm_correct(h1),
            },
            Effect::AdvanceQuestion,
        ],
    );
    assert_eq!(high_target.snapshot().score, 400);
    assert_eq!(
        high_target.spoken.last(),
        Some(&SpokenPrompt::ScoreAndOfferReplay {
            score: 400,
            total: 2,
        })
    );
}
