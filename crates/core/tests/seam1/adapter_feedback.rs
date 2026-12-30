use mayoli_core::{
    Action, ActionFailure, ActionId, Command, Core, Effect, Event, ListeningIndicator, MicState,
    PhaseKind, QUESTION_CAT, ReplyId, RequestAttempt, STOP_ACK, SpokenPrompt, StepNotice,
    StepOutput, TRY_AGAIN_AFTER_FAILURE, TurnStageKind, Verdict,
};

use crate::{SimulatedTarget, ask, confirm, proposal};

fn mic_off_action(output: &StepOutput) -> ActionId {
    output
        .actions
        .iter()
        .find_map(|action| match action {
            Action::SetIndicator {
                action_id,
                indicator: ListeningIndicator::MicOff,
            } => Some(*action_id),
            _ => None,
        })
        .expect("mic off indicator")
}

fn acknowledge_mic_off(core: &mut Core, output: &StepOutput) {
    let action_id = mic_off_action(output);
    let done = core.handle(Event::ActionCompleted { action_id });
    assert!(done.notice.is_none());
    assert!(done.actions.is_empty());
}

#[test]
fn dialogue_arms_listening_after_its_prompt() {
    let mut target = SimulatedTarget::v1_robot();
    let output = target.core.start_dialogue(ReplyId(30));
    target.observe(output);
    assert_eq!(target.snapshot().mic, MicState::Off);
    target.settle_adapter();
    assert_eq!(target.spoken, [SpokenPrompt::Reply(ReplyId(30))]);
    assert_eq!(target.snapshot().phase, PhaseKind::Dialogue);
    assert_eq!(target.snapshot().stage, TurnStageKind::Listening);
}

#[test]
fn mic_opens_only_after_speech_and_listening_indicator_both_complete() {
    let mut core = SimulatedTarget::v1_robot().core;

    let ready_out = core.handle(Event::Ready);
    acknowledge_mic_off(&mut core, &ready_out);
    let wake_speech = ready_out
        .actions
        .iter()
        .find_map(|action| match *action {
            Action::Speak { action_id, .. } => Some(action_id),
            _ => None,
        })
        .expect("wake invitation speech");
    let wake_done = core.handle(Event::ActionCompleted {
        action_id: wake_speech,
    });
    assert!(wake_done.notice.is_none());
    assert_eq!(core.snapshot().mic, MicState::Off);

    let wake_out = core.handle(Event::WakeGesture);
    acknowledge_mic_off(&mut core, &wake_out);
    let offer_speech = wake_out
        .actions
        .iter()
        .find_map(|action| match *action {
            Action::Speak { action_id, .. } => Some(action_id),
            _ => None,
        })
        .expect("offer speech");
    assert_eq!(core.snapshot().mic, MicState::Off);
    assert!(
        !wake_out
            .actions
            .iter()
            .any(|action| matches!(action, Action::OpenMic { .. }))
    );

    let after_speech = core.handle(Event::ActionCompleted {
        action_id: offer_speech,
    });
    let indicator_action = after_speech
        .actions
        .iter()
        .find_map(|action| match *action {
            Action::SetIndicator {
                action_id,
                indicator: ListeningIndicator::Attentive,
            } => Some(action_id),
            _ => None,
        })
        .expect("attentive indicator action");
    assert_eq!(core.snapshot().stage, TurnStageKind::ArmingListening);
    assert_eq!(core.snapshot().mic, MicState::Off);
    assert!(
        !after_speech
            .actions
            .iter()
            .any(|action| matches!(action, Action::OpenMic { .. }))
    );

    let after_indicator = core.handle(Event::ActionCompleted {
        action_id: indicator_action,
    });
    assert!(
        after_indicator
            .actions
            .iter()
            .any(|action| matches!(action, Action::OpenMic { .. }))
    );
    assert_eq!(core.snapshot().stage, TurnStageKind::Listening);
    assert_eq!(core.snapshot().mic, MicState::Open);
    assert_eq!(core.snapshot().indicator, ListeningIndicator::Attentive);
}

#[test]
fn late_speech_or_indicator_completion_after_stop_never_reopens_mic() {
    let mut core = SimulatedTarget::v1_robot().core;

    let wake_out = core.handle(Event::WakeGesture);
    acknowledge_mic_off(&mut core, &wake_out);
    let offer_speech = wake_out
        .actions
        .iter()
        .find_map(|action| match *action {
            Action::Speak { action_id, .. } => Some(action_id),
            _ => None,
        })
        .expect("offer speech");
    let after_offer = core.handle(Event::ActionCompleted {
        action_id: offer_speech,
    });
    let offer_indicator = after_offer
        .actions
        .iter()
        .find_map(|action| match *action {
            Action::SetIndicator {
                action_id,
                indicator: ListeningIndicator::Attentive,
            } => Some(action_id),
            _ => None,
        })
        .expect("offer indicator");
    let open_out = core.handle(Event::ActionCompleted {
        action_id: offer_indicator,
    });
    assert!(open_out.notice.is_none());
    let listen_id = core.snapshot().active_listen_id.expect("offer listen");
    let accept_out = core.handle(Event::HostProposal(proposal(
        listen_id,
        RequestAttempt::Initial,
        Verdict::AcceptPlay,
        &[Effect::StartGame],
    )));
    acknowledge_mic_off(&mut core, &accept_out);
    let instructions_speech = accept_out
        .actions
        .iter()
        .find_map(|action| match *action {
            Action::Speak { action_id, .. } => Some(action_id),
            _ => None,
        })
        .expect("instructions speech");

    let stop_out = core.handle(Event::StopGesture);
    acknowledge_mic_off(&mut core, &stop_out);
    assert!(stop_out.actions.contains(&Action::StopSpeech));
    assert_eq!(core.snapshot().phase, PhaseKind::Resting);
    assert_eq!(core.snapshot().mic, MicState::Off);

    let late_instructions = core.handle(Event::ActionCompleted {
        action_id: instructions_speech,
    });
    assert!(late_instructions.actions.is_empty());
    assert_eq!(
        late_instructions.notice,
        Some(StepNotice::IgnoredStaleActionId(instructions_speech))
    );
    assert_eq!(core.snapshot().phase, PhaseKind::Resting);
    assert_eq!(core.snapshot().mic, MicState::Off);

    let second_wake = core.handle(Event::WakeGesture);
    acknowledge_mic_off(&mut core, &second_wake);
    let second_offer_speech = second_wake
        .actions
        .iter()
        .find_map(|action| match *action {
            Action::Speak { action_id, .. } => Some(action_id),
            _ => None,
        })
        .expect("second offer speech");

    let stale_offer = core.handle(Event::ActionCompleted {
        action_id: offer_speech,
    });
    assert!(stale_offer.actions.is_empty());
    assert_eq!(core.snapshot().stage, TurnStageKind::Speaking);
    assert_eq!(core.snapshot().mic, MicState::Off);

    let arm_out = core.handle(Event::ActionCompleted {
        action_id: second_offer_speech,
    });
    let arm_indicator = arm_out
        .actions
        .iter()
        .find_map(|action| match *action {
            Action::SetIndicator {
                action_id,
                indicator: ListeningIndicator::Attentive,
            } => Some(action_id),
            _ => None,
        })
        .expect("arm indicator");

    let stop_arm = core.handle(Event::StopGesture);
    assert!(stop_arm.notice.is_none());
    assert_eq!(core.snapshot().phase, PhaseKind::Resting);

    let late_indicator = core.handle(Event::ActionCompleted {
        action_id: arm_indicator,
    });
    assert!(late_indicator.actions.is_empty());
    assert_eq!(
        late_indicator.notice,
        Some(StepNotice::IgnoredStaleActionId(arm_indicator))
    );
    assert_eq!(core.snapshot().phase, PhaseKind::Resting);
    assert_eq!(core.snapshot().mic, MicState::Off);
}

#[test]
fn vocal_stop_ack_completion_never_reopens_mic() {
    let mut target = SimulatedTarget::v1_robot();
    target.boot_and_start_quiz();

    let listen_id = target.active_listen_id();
    target.step(Event::SpeechCaptured { listen_id });
    let stop_out = target.dispatch(Event::HostProposal(proposal(
        listen_id,
        RequestAttempt::Initial,
        Verdict::Command(Command::Stop),
        &[Effect::Speak { reply: STOP_ACK }, Effect::FinishToRest],
    )));
    let ack_action = stop_out
        .actions
        .iter()
        .find_map(|action| match *action {
            Action::Speak { action_id, .. } => Some(action_id),
            _ => None,
        })
        .expect("stop ack speech");

    let after_ack = target.dispatch(Event::ActionCompleted {
        action_id: ack_action,
    });
    assert!(after_ack.actions.is_empty());
    assert!(after_ack.notice.is_none());
    assert_eq!(target.snapshot().phase, PhaseKind::Resting);
    assert_eq!(target.snapshot().stage, TurnStageKind::Idle);
    assert_eq!(target.snapshot().mic, MicState::Off);

    let duplicate_ack = target.dispatch(Event::ActionCompleted {
        action_id: ack_action,
    });
    assert!(duplicate_ack.actions.is_empty());
    assert_eq!(
        duplicate_ack.notice,
        Some(StepNotice::IgnoredStaleActionId(ack_action))
    );
    assert_eq!(target.snapshot().mic, MicState::Off);
}

#[test]
fn action_failures_keep_mic_closed_and_preserve_progress() {
    let mut core = SimulatedTarget::v1_robot().core;

    let wake_out = core.handle(Event::WakeGesture);
    acknowledge_mic_off(&mut core, &wake_out);
    let offer_speech = wake_out
        .actions
        .iter()
        .find_map(|action| match *action {
            Action::Speak { action_id, .. } => Some(action_id),
            _ => None,
        })
        .expect("offer speech");
    let arm_out = core.handle(Event::ActionCompleted {
        action_id: offer_speech,
    });
    let indicator_action = arm_out
        .actions
        .iter()
        .find_map(|action| match *action {
            Action::SetIndicator {
                action_id,
                indicator: ListeningIndicator::Attentive,
            } => Some(action_id),
            _ => None,
        })
        .expect("indicator action");

    let failed_indicator = core.handle(Event::ActionFailed {
        action_id: indicator_action,
        reason: ActionFailure::IndicatorDisplay,
    });
    assert_eq!(
        failed_indicator.notice,
        Some(StepNotice::ListeningIndicatorFailed(indicator_action))
    );
    assert!(failed_indicator.actions.contains(&Action::AlertAdult(
        mayoli_core::CriticalIncident::ListeningIndicator
    )));
    assert!(failed_indicator.actions.contains(&Action::StopSending));
    assert!(!core.access().allows(crate::LAN));
    assert_eq!(core.snapshot().phase, PhaseKind::Resting);
    assert_eq!(core.snapshot().mic, MicState::Off);

    let mut speech_fail_core = SimulatedTarget::v1_desktop().core;
    let wake2 = speech_fail_core.handle(Event::WakeGesture);
    let offer_speech2 = wake2
        .actions
        .iter()
        .find_map(|action| match *action {
            Action::Speak { action_id, .. } => Some(action_id),
            _ => None,
        })
        .expect("offer speech 2");
    let speech_failed = speech_fail_core.handle(Event::ActionFailed {
        action_id: offer_speech2,
        reason: ActionFailure::SpeechPlayback,
    });
    assert!(speech_failed.notice.is_none());
    assert_eq!(
        speech_fail_core.snapshot().stage,
        TurnStageKind::WaitingForRetryGesture
    );
    assert_eq!(speech_fail_core.snapshot().mic, MicState::Off);

    let mut mic_fail = SimulatedTarget::v1_desktop().core;
    let w = mic_fail.handle(Event::WakeGesture);
    acknowledge_mic_off(&mut mic_fail, &w);
    let s = w
        .actions
        .iter()
        .find_map(|a| match *a {
            Action::Speak { action_id, .. } => Some(action_id),
            _ => None,
        })
        .expect("s");
    let i = mic_fail
        .handle(Event::ActionCompleted { action_id: s })
        .actions
        .iter()
        .find_map(|a| match *a {
            Action::SetIndicator {
                action_id,
                indicator: ListeningIndicator::Attentive,
            } => Some(action_id),
            _ => None,
        })
        .expect("i");
    let open = mic_fail.handle(Event::ActionCompleted { action_id: i });
    let listen_id = open
        .actions
        .iter()
        .find_map(|a| match *a {
            Action::OpenMic { listen_id, .. } => Some(listen_id),
            _ => None,
        })
        .expect("open mic");
    let accept = mic_fail.handle(Event::HostProposal(proposal(
        listen_id,
        RequestAttempt::Initial,
        Verdict::AcceptPlay,
        &[Effect::StartGame],
    )));
    acknowledge_mic_off(&mut mic_fail, &accept);
    let instr = accept
        .actions
        .iter()
        .find_map(|a| match *a {
            Action::Speak { action_id, .. } => Some(action_id),
            _ => None,
        })
        .expect("instr");
    let q_out = mic_fail.handle(Event::ActionCompleted { action_id: instr });
    let q_speech = q_out
        .actions
        .iter()
        .find_map(|a| match *a {
            Action::Speak { action_id, .. } => Some(action_id),
            _ => None,
        })
        .expect("q_speech");
    let q_ind = mic_fail
        .handle(Event::ActionCompleted {
            action_id: q_speech,
        })
        .actions
        .iter()
        .find_map(|a| match *a {
            Action::SetIndicator {
                action_id,
                indicator: ListeningIndicator::Attentive,
            } => Some(action_id),
            _ => None,
        })
        .expect("q_ind");
    let q_open = mic_fail.handle(Event::ActionCompleted { action_id: q_ind });
    let q_mic_action = q_open
        .actions
        .iter()
        .find_map(|a| match *a {
            Action::OpenMic { action_id, .. } => Some(action_id),
            _ => None,
        })
        .expect("q_mic");
    let mic_err = mic_fail.handle(Event::ActionFailed {
        action_id: q_mic_action,
        reason: ActionFailure::MicrophoneCapture,
    });
    assert!(mic_err.actions.iter().any(|action| matches!(
        action,
        Action::Speak {
            prompt: SpokenPrompt::Reply(TRY_AGAIN_AFTER_FAILURE),
            ..
        }
    )));
    assert_eq!(mic_fail.snapshot().mic, MicState::Off);
    assert_eq!(mic_fail.snapshot().current_question, Some(QUESTION_CAT));
    assert_eq!(mic_fail.snapshot().attempts_used, 0);
    assert_eq!(
        mic_fail.snapshot().stage,
        TurnStageKind::WaitingForRetryGesture
    );
}

#[test]
fn head_motion_completion_and_failure_never_open_mic_or_penalize_child() {
    use mayoli_core::HeadMotion;

    let mut target = SimulatedTarget::v1_robot();
    target.boot_and_start_quiz();

    let listen_id = target.active_listen_id();
    target.step(Event::SpeechCaptured { listen_id });
    let out = target.dispatch(Event::HostProposal(proposal(
        listen_id,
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

    let motion_action = out
        .actions
        .iter()
        .find_map(|action| match *action {
            Action::HeadMotion { action_id, .. } => Some(action_id),
            _ => None,
        })
        .expect("head motion action");

    let failed_motion = target.dispatch(Event::ActionFailed {
        action_id: motion_action,
        reason: ActionFailure::HeadActuator,
    });
    assert!(failed_motion.actions.is_empty());
    assert!(failed_motion.notice.is_none());
    assert_eq!(target.snapshot().mic, MicState::Off);
    assert_eq!(target.snapshot().score, 1);
    assert_eq!(
        target.snapshot().current_question,
        Some(mayoli_core::QUESTION_DOG)
    );

    target.settle_adapter();
    assert_eq!(target.snapshot().stage, TurnStageKind::Listening);
    assert_eq!(target.snapshot().mic, MicState::Open);
    assert_eq!(target.snapshot().score, 1);
}

#[test]
fn failed_brief_instructions_retry_replays_instructions_before_first_question() {
    use mayoli_core::BRIEF_INSTRUCTIONS;

    let mut core = SimulatedTarget::v1_desktop().core;

    let wake = core.handle(Event::WakeGesture);
    acknowledge_mic_off(&mut core, &wake);
    let offer_speech = wake
        .actions
        .iter()
        .find_map(|a| match *a {
            Action::Speak { action_id, .. } => Some(action_id),
            _ => None,
        })
        .expect("offer speech");
    let arm = core.handle(Event::ActionCompleted {
        action_id: offer_speech,
    });
    let ind = arm
        .actions
        .iter()
        .find_map(|a| match *a {
            Action::SetIndicator {
                action_id,
                indicator: ListeningIndicator::Attentive,
            } => Some(action_id),
            _ => None,
        })
        .expect("ind");
    let open = core.handle(Event::ActionCompleted { action_id: ind });
    let listen_id = open
        .actions
        .iter()
        .find_map(|a| match *a {
            Action::OpenMic { listen_id, .. } => Some(listen_id),
            _ => None,
        })
        .expect("listen");

    let accept = core.handle(Event::HostProposal(proposal(
        listen_id,
        RequestAttempt::Initial,
        Verdict::AcceptPlay,
        &[Effect::StartGame],
    )));
    let instr_action = accept
        .actions
        .iter()
        .find_map(|a| match *a {
            Action::Speak {
                action_id,
                prompt: SpokenPrompt::Reply(BRIEF_INSTRUCTIONS),
            } => Some(action_id),
            _ => None,
        })
        .expect("instructions speech");

    let failed = core.handle(Event::ActionFailed {
        action_id: instr_action,
        reason: ActionFailure::SpeechPlayback,
    });
    assert!(failed.notice.is_none());
    assert_eq!(core.snapshot().phase, PhaseKind::ExplainingRules);
    assert_eq!(core.snapshot().stage, TurnStageKind::WaitingForRetryGesture);
    assert_eq!(core.snapshot().mic, MicState::Off);

    let retry = core.handle(Event::WakeGesture);
    let retry_instr = retry
        .actions
        .iter()
        .find_map(|a| match *a {
            Action::Speak {
                action_id,
                prompt: SpokenPrompt::Reply(BRIEF_INSTRUCTIONS),
            } => Some(action_id),
            _ => None,
        })
        .expect("retried instructions speech");
    assert_eq!(core.snapshot().phase, PhaseKind::ExplainingRules);

    let after_instr = core.handle(Event::ActionCompleted {
        action_id: retry_instr,
    });
    assert!(after_instr.actions.iter().any(|a| matches!(
        a,
        Action::Speak {
            prompt: SpokenPrompt::Reply(reply),
            ..
        } if *reply == ask(QUESTION_CAT)
    )));
    assert_eq!(core.snapshot().phase, PhaseKind::InQuestion);
}

#[test]
fn failed_wake_invitation_can_retry_and_paused_retry_rearms_pause_listening() {
    use mayoli_core::{PAUSED_PROMPT, WAKE_INVITATION};

    let mut core = SimulatedTarget::v1_desktop().core;

    let first_ready = core.handle(Event::Ready);
    let wake_speech = first_ready
        .actions
        .iter()
        .find_map(|a| match *a {
            Action::Speak {
                action_id,
                prompt: SpokenPrompt::Reply(WAKE_INVITATION),
            } => Some(action_id),
            _ => None,
        })
        .expect("wake speech");
    assert!(!core.snapshot().wake_invitation_spoken);

    let failed = core.handle(Event::ActionFailed {
        action_id: wake_speech,
        reason: ActionFailure::SpeechPlayback,
    });
    assert!(failed.notice.is_none());
    assert_eq!(core.snapshot().phase, PhaseKind::Booting);
    assert!(!core.snapshot().wake_invitation_spoken);

    let retry_ready = core.handle(Event::Ready);
    let retry_speech = retry_ready
        .actions
        .iter()
        .find_map(|a| match *a {
            Action::Speak {
                action_id,
                prompt: SpokenPrompt::Reply(WAKE_INVITATION),
            } => Some(action_id),
            _ => None,
        })
        .expect("retried wake speech");
    let done = core.handle(Event::ActionCompleted {
        action_id: retry_speech,
    });
    assert!(done.notice.is_none());
    assert_eq!(core.snapshot().phase, PhaseKind::Resting);
    assert!(core.snapshot().wake_invitation_spoken);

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
    let pause_listen = target.active_listen_id();
    target.step(Event::HostTimeout {
        listen_id: pause_listen,
        attempt: RequestAttempt::Initial,
    });
    target.settle_adapter();
    assert_eq!(target.snapshot().phase, PhaseKind::Paused);
    assert_eq!(
        target.snapshot().stage,
        TurnStageKind::WaitingForRetryGesture
    );

    target.step(Event::WakeGesture);
    target.settle_adapter();
    assert_eq!(target.snapshot().phase, PhaseKind::Paused);
    assert_eq!(target.snapshot().stage, TurnStageKind::Listening);
    assert_eq!(
        target.snapshot().indicator,
        ListeningIndicator::PausedListening
    );
}

#[test]
fn finishing_speech_first_still_requires_a_successful_mic_off_indicator() {
    for succeeds in [true, false] {
        let mut target = SimulatedTarget::v1_robot();
        let wake = target.dispatch(Event::WakeGesture);
        let off = mic_off_action(&wake);
        let speech = target.pending_speech.expect("offer");
        let done = target.dispatch(Event::ActionCompleted { action_id: speech });
        assert!(done.actions.is_empty());
        assert_eq!(target.snapshot().mic, MicState::Off);
        if succeeds {
            target.settle_adapter();
            assert_eq!(target.snapshot().mic, MicState::Open);
        } else {
            let failed = target.dispatch(Event::ActionFailed {
                action_id: off,
                reason: ActionFailure::IndicatorDisplay,
            });
            assert_eq!(
                failed.notice,
                Some(StepNotice::ListeningIndicatorFailed(off))
            );
            target.settle_adapter();
            assert_eq!(target.snapshot().mic, MicState::Off);
            assert!(!target.core.access().allows(crate::LAN));
        }
    }
}
