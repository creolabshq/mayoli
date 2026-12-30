use mayoli_core::{
    ASK_WHICH_NAME, Action, Command, Effect, Event, GameVisibility, HOST_DISCONNECTED,
    HostProposal, LinkFailure, ListenId, ListeningIndicator, MicState, PAUSED_PROMPT, PhaseKind,
    QUESTION_CAT, QUESTION_DOG, RESUME_ACK, RESUME_GESTURE, RequestAttempt, SpokenPrompt,
    StepNotice, TargetCapabilities, TurnStageKind, Verdict, VoiceLink, WRONG_TRY_AGAIN, reply_text,
};

use crate::{CONTROLLER, LAN, SimulatedTarget, TAILSCALE, ask, confirm, hint, proposal};

fn chaton(source: VoiceLink, listen_id: ListenId) -> Event {
    Event::HostProposal(HostProposal {
        source,
        ..proposal(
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
        )
    })
}

fn disconnect(link: VoiceLink) -> Event {
    Event::LinkLost {
        link,
        cause: LinkFailure::Disconnected,
    }
}

#[test]
fn the_same_host_and_route_resume_before_or_after_the_chaton_point_exactly_once() {
    for (link, other) in [(LAN, TAILSCALE), (TAILSCALE, LAN)] {
        for awarded in [false, true] {
            for seconds in [59, 60] {
                let mut target = SimulatedTarget::unpaired(TargetCapabilities::full_robot());
                target.connect(link);
                target.step(target.grant(CONTROLLER, other));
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
                let old = target.active_listen_id();
                let verdict = chaton(link, old);
                assert_eq!(
                    target.dispatch(chaton(other, old)).notice,
                    Some(StepNotice::AccessDenied)
                );
                if awarded {
                    target.step(verdict);
                }
                target.step(Event::TimeAdvanced { now_ms: 10_000 });
                let cut = target.dispatch(disconnect(link));
                assert!(cut.actions.contains(&Action::StopSending));
                if !awarded {
                    assert!(cut.actions.contains(&Action::CloseMic {
                        listen_id: Some(old)
                    }));
                    assert!(cut.actions.contains(&Action::ClearExchange {
                        listen_id: Some(old)
                    }));
                }
                assert_eq!(target.snapshot().mic, MicState::Off);
                assert_eq!(target.snapshot().indicator, ListeningIndicator::MicOff);
                assert_eq!(target.snapshot().active_listen_id, None);
                assert_eq!(
                    target.spoken.last(),
                    Some(&SpokenPrompt::Reply(HOST_DISCONNECTED))
                );
                assert!(target.dispatch(disconnect(link)).actions.is_empty());
                assert_eq!(
                    target.dispatch(Event::HostReady(other)).notice,
                    Some(StepNotice::AccessDenied)
                );
                target.settle_adapter();
                target.step(Event::TimeAdvanced {
                    now_ms: 10_000 + seconds * 1000,
                });
                target.step(Event::HostReady(link));
                assert_eq!(target.snapshot().mic, MicState::Off);
                if seconds == 60 {
                    assert_eq!(
                        target.spoken.last(),
                        Some(&SpokenPrompt::Reply(RESUME_GESTURE))
                    );
                    target.settle_adapter();
                    assert_eq!(target.snapshot().mic, MicState::Off);
                    target.step(Event::WakeGesture);
                } else {
                    assert_eq!(target.spoken.last(), Some(&SpokenPrompt::Reply(RESUME_ACK)));
                }
                target.settle_adapter();
                assert_ne!(target.active_listen_id(), old);
                assert_eq!(
                    target.dispatch(verdict).notice,
                    Some(StepNotice::IgnoredStaleListenId(old))
                );
                if awarded {
                    assert!(target.spoken.ends_with(&[
                        SpokenPrompt::Reply(confirm(QUESTION_CAT)),
                        SpokenPrompt::Reply(ask(QUESTION_DOG)),
                    ]));
                } else {
                    assert_eq!(
                        target.spoken.last(),
                        Some(&SpokenPrompt::Reply(ask(QUESTION_CAT)))
                    );
                    assert_eq!(target.snapshot().attempts_used, 1);
                    assert_eq!(target.snapshot().hints_used, 1);
                    assert_eq!(target.snapshot().score, 0);
                    target.step(chaton(link, target.active_listen_id()));
                }
                assert_eq!(target.snapshot().score, 1);
                assert_eq!(target.snapshot().current_question, Some(QUESTION_DOG));
            }
        }
    }
}

#[test]
fn silent_loss_counts_from_last_confirmed_presence_not_detection() {
    assert_eq!(
        reply_text(RESUME_GESTURE),
        Some("Je suis là. Touche ma tête pour continuer.")
    );
    assert_eq!(reply_text(RESUME_ACK), Some("On reprend !"));
    for link in [LAN, TAILSCALE] {
        for seconds in [59, 60] {
            let mut target = SimulatedTarget::unpaired(TargetCapabilities::full_robot());
            target.connect(link);
            target.boot_and_start_quiz();
            target.step(Event::TimeAdvanced { now_ms: 42_000 });
            target.step(Event::HostReady(link));
            target.step(Event::TimeAdvanced { now_ms: 55_000 });
            target.step(Event::LinkLost {
                link,
                cause: LinkFailure::PresenceExpired,
            });
            target.settle_adapter();
            target.step(Event::TimeAdvanced {
                now_ms: 42_000 + seconds * 1000,
            });
            target.step(Event::HostReady(link));
            target.settle_adapter();
            assert_eq!(
                target.snapshot().mic,
                if seconds == 59 {
                    MicState::Open
                } else {
                    MicState::Off
                }
            );
        }
    }
}

#[test]
fn an_outage_never_restarts_a_pause_timer_and_stop_wins_offline() {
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
    target.step(Event::TimeAdvanced { now_ms: 15_000 });
    target.step(Event::LinkLost {
        link: LAN,
        cause: LinkFailure::HostOutOfMemory,
    });
    target.settle_adapter();
    target.step(Event::TimeAdvanced { now_ms: 29_000 });
    target.step(Event::HostReady(LAN));
    target.settle_adapter();
    assert_eq!(target.snapshot().phase, PhaseKind::Paused);
    assert_eq!(
        target.snapshot().indicator,
        ListeningIndicator::PausedListening
    );
    target.step(Event::TimeAdvanced { now_ms: 30_000 });
    target.settle_adapter();
    assert_eq!(target.snapshot().stage, TurnStageKind::PausedMicOff);
    target.step(disconnect(LAN));
    target.step(Event::StopGesture);
    target.step(Event::HostReady(LAN));
    assert_eq!(target.snapshot().mic, MicState::Off);
    assert_eq!(target.snapshot().phase, PhaseKind::Resting);
    assert_eq!(target.snapshot().current_question, None);
}

#[test]
fn desktop_requires_a_fresh_wake_after_the_first_visible_report() {
    let mut target = SimulatedTarget::unpaired(TargetCapabilities::desktop());
    target.connect(LAN);
    target.step(Event::Ready);
    target.step(Event::WakeGesture);
    target.settle_adapter();
    assert_eq!(target.snapshot().mic, MicState::Off);
    target.step(Event::GameVisibility(GameVisibility::Visible));
    target.settle_adapter();
    assert_eq!(target.snapshot().mic, MicState::Off);
    target.step(Event::WakeGesture);
    target.settle_adapter();
    assert_eq!(target.snapshot().mic, MicState::Open);
}

#[test]
fn hiding_minimizing_or_locking_the_game_requires_a_gesture_even_after_reconnection() {
    for visibility in [
        GameVisibility::Hidden,
        GameVisibility::Minimized,
        GameVisibility::Locked,
    ] {
        let mut target = SimulatedTarget::v1_desktop();
        target.boot_and_start_quiz();
        target.step(chaton(LAN, target.active_listen_id()));
        target.settle_adapter();
        let old = target.active_listen_id();
        let hidden = target.dispatch(Event::GameVisibility(visibility));
        assert!(hidden.actions.contains(&Action::CloseMic {
            listen_id: Some(old)
        }));
        assert!(hidden.actions.contains(&Action::ClearExchange {
            listen_id: Some(old)
        }));
        target.settle_adapter();
        target.step(Event::WakeGesture);
        target.step(disconnect(LAN));
        target.step(Event::HostReady(LAN));
        target.step(Event::GameVisibility(GameVisibility::Visible));
        target.settle_adapter();
        assert_eq!(target.snapshot().mic, MicState::Off);
        assert_eq!(target.snapshot().score, 1);
        target.step(Event::WakeGesture);
        target.settle_adapter();
        assert_eq!(target.snapshot().current_question, Some(QUESTION_DOG));
        assert_ne!(target.active_listen_id(), old);
        target.step(Event::GameVisibility(GameVisibility::Closed));
        assert_eq!(target.snapshot().phase, PhaseKind::Resting);
        assert_eq!(target.snapshot().mic, MicState::Off);
        assert_eq!(target.snapshot().current_question, None);
        assert_eq!(target.snapshot().score, 0);
    }
}

#[test]
fn closing_the_game_or_stopping_offline_requires_fresh_host_presence() {
    let close = Event::GameVisibility(GameVisibility::Closed);
    for (end, disconnected) in [(close, false), (close, true), (Event::StopGesture, true)] {
        let mut target = SimulatedTarget::v1_desktop();
        target.step(target.grant(CONTROLLER, TAILSCALE));
        target.boot_and_start_quiz();
        if disconnected {
            target.step(disconnect(LAN));
        }
        assert_eq!(
            target.dispatch(Event::HostReady(TAILSCALE)).notice,
            Some(StepNotice::AccessDenied)
        );
        target.step(end);
        assert_eq!(target.snapshot().connected, None);
        target.step(Event::GameVisibility(GameVisibility::Visible));
        target.step(Event::WakeGesture);
        target.settle_adapter();
        assert_eq!(target.snapshot().mic, MicState::Off);
        target.step(Event::HostReady(TAILSCALE));
        target.settle_adapter();
        assert_eq!(target.snapshot().connected, Some(TAILSCALE));
        assert_eq!(target.snapshot().phase, PhaseKind::OfferPlay);
        assert_eq!(target.snapshot().mic, MicState::Open);
        assert!(target.core.access().allows(LAN));
    }
}

#[test]
fn desktop_stop_cancels_an_in_flight_answer_even_offline() {
    let mut target = SimulatedTarget::v1_desktop();
    target.boot_and_start_quiz();
    let listen_id = target.active_listen_id();
    target.step(Event::SpeechCaptured { listen_id });
    let lost = target.dispatch(disconnect(LAN));
    assert!(lost.actions.contains(&Action::ClearExchange {
        listen_id: Some(listen_id)
    }));
    target.step(Event::StopGesture);
    target.step(Event::HostReady(LAN));
    target.settle_adapter();
    let late = target.dispatch(chaton(LAN, listen_id));
    assert_eq!(
        late.notice,
        Some(StepNotice::IgnoredStaleListenId(listen_id))
    );
    assert_eq!(target.snapshot().phase, PhaseKind::Resting);
    assert_eq!(target.snapshot().mic, MicState::Off);
    assert_eq!(target.snapshot().score, 0);
}

#[test]
fn a_confirmed_answer_updates_presence_and_a_second_interruption_cancels_the_resume_prompt() {
    let mut target = SimulatedTarget::v1_robot();
    target.boot_and_start_quiz();
    target.step(Event::TimeAdvanced { now_ms: 20_000 });
    target.step(chaton(LAN, target.active_listen_id()));
    target.settle_adapter();
    target.step(Event::TimeAdvanced { now_ms: 30_000 });
    target.step(Event::LinkLost {
        link: LAN,
        cause: LinkFailure::PresenceExpired,
    });
    target.step(Event::TimeAdvanced { now_ms: 79_999 });
    target.step(Event::HostReady(LAN));
    assert_eq!(target.spoken.last(), Some(&SpokenPrompt::Reply(RESUME_ACK)));
    let action_id = target.pending_speech.expect("resume announcement");
    target.step(disconnect(LAN));
    let late = target.dispatch(Event::ActionCompleted { action_id });
    assert_eq!(
        late.notice,
        Some(StepNotice::IgnoredStaleActionId(action_id))
    );
    assert!(late.actions.is_empty());
    assert_eq!(target.snapshot().mic, MicState::Off);
    assert_eq!(target.snapshot().score, 1);
}

#[test]
fn interrupted_feedback_replays_without_reapplying_the_verdict() {
    let mut target = SimulatedTarget::v1_robot();
    target.boot_and_start_quiz();
    for (verdict, effect, reply) in [
        (
            Verdict::Command(Command::DontKnow),
            Effect::ConsumeHint { count: 1 },
            hint(QUESTION_CAT),
        ),
        (
            Verdict::WrongAnswer,
            Effect::ConsumeAttempt { count: 1 },
            WRONG_TRY_AGAIN,
        ),
        (
            Verdict::AskClarification,
            Effect::SetAwaitingConfirmation(true),
            ASK_WHICH_NAME,
        ),
    ] {
        target.step(Event::HostProposal(proposal(
            target.active_listen_id(),
            RequestAttempt::Initial,
            verdict,
            &[effect, Effect::Speak { reply }],
        )));
        target.step(disconnect(LAN));
        target.step(Event::HostReady(LAN));
        target.settle_adapter();
        assert!(
            target.spoken.ends_with(&[
                SpokenPrompt::Reply(RESUME_ACK),
                SpokenPrompt::Reply(reply),
                SpokenPrompt::Reply(ask(QUESTION_CAT)),
            ]),
            "{verdict:?}"
        );
    }
    assert_eq!(target.snapshot().hints_used, 1);
    assert_eq!(target.snapshot().attempts_used, 1);
    assert!(target.snapshot().awaiting_confirmation);
}

#[test]
fn a_long_outage_after_the_pause_deadline_announces_the_required_gesture() {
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
    target.step(Event::TimeAdvanced { now_ms: 30_000 });
    target.step(disconnect(LAN));
    target.settle_adapter();
    target.step(Event::TimeAdvanced { now_ms: 90_000 });
    target.step(Event::HostReady(LAN));
    target.settle_adapter();
    assert_eq!(
        target.spoken.last(),
        Some(&SpokenPrompt::Reply(RESUME_GESTURE))
    );
    assert_eq!(target.snapshot().phase, PhaseKind::Paused);
    assert_eq!(target.snapshot().mic, MicState::Off);
}
