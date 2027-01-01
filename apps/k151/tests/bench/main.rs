#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

mod computer;
mod gestures;
mod house;
mod journey;
#[path = "../../../../crates/setup/tests/support/mind.rs"]
pub mod mind;
#[path = "../../../../crates/setup/tests/support/phone.rs"]
pub mod phone;
mod protection;
mod vault;

use mayoli_core::{
    ActionFailure, Command, CriticalIncident, HOST_DISCONNECTED, HOST_NOT_READY, HeadMotion,
    LinkFailure, ListeningIndicator, MicState, PhaseKind, RESUME_ACK, RESUME_GESTURE, Route,
    SpokenPrompt, TurnStageKind, VoiceLink,
};
use mayoli_k151::gestures::Controls;
use mayoli_k151::{Bench, Board, FRAMES, Fault};
use zeroize::Zeroizing;

#[derive(Default)]
struct Rig {
    now: u64,
    setup_ms: u64,
    display_ms: u64,
    opened: u32,
    withdraw_during_setup: bool,
    prompts: Vec<SpokenPrompt>,
    alerts: Vec<CriticalIncident>,
    mic: bool,
    playing: bool,
    fail_audio: bool,
    fail_open: bool,
    fail_stop: bool,
    display_failures: u8,
    head_contact: bool,
    moving: bool,
    motion_pending: bool,
    fail_power_readback: bool,
    fail_disarm: bool,
    shown: Option<ListeningIndicator>,
    motion: Vec<HeadMotion>,
    routes: u8,
}

impl Rig {
    fn tick(
        &mut self,
        bench: &mut Bench,
        now: u64,
        head: bool,
        withdraw: bool,
    ) -> Result<(), Fault> {
        self.now = now;
        bench.tick(self, head, withdraw)
    }
}

impl Board for Rig {
    fn now_ms(&self) -> u64 {
        self.now
    }

    fn controls(&mut self) -> Result<Controls, Fault> {
        Ok(Controls {
            head: false,
            screen: self.withdraw_during_setup,
        })
    }

    fn show(&mut self, indicator: ListeningIndicator) -> Result<(), Fault> {
        assert!(indicator != ListeningIndicator::MicOff || !self.mic);
        assert!(!self.moving || self.fail_disarm);
        self.now += self.display_ms;
        if self.display_failures > 0 {
            self.display_failures -= 1;
            return Err(Fault::Hardware);
        }
        self.shown = Some(indicator);
        Ok(())
    }

    fn play(&mut self, prompt: SpokenPrompt) -> Result<(), Fault> {
        assert!(!self.mic);
        self.prompts.push(prompt);
        self.playing = true;
        Ok(())
    }

    fn playback_finished(&mut self) -> Result<bool, Fault> {
        if self.fail_audio {
            return Err(Fault::Hardware);
        }
        Ok(!self.playing)
    }

    fn prepare_mic(&mut self) -> Result<(), Fault> {
        self.now += self.setup_ms;
        Ok(())
    }

    fn open_mic(&mut self) -> Result<(), Fault> {
        assert!(!self.playing && !self.moving);
        assert!(matches!(
            self.shown,
            Some(ListeningIndicator::Attentive | ListeningIndicator::PausedListening)
        ));
        self.mic = true;
        self.opened += 1;
        if self.fail_open {
            return Err(Fault::Hardware);
        }
        Ok(())
    }

    fn sample(&mut self) -> Result<Zeroizing<[i16; FRAMES]>, Fault> {
        assert!(self.mic);
        Ok(Zeroizing::new([0; FRAMES]))
    }

    fn stop_audio(&mut self) -> Result<(), Fault> {
        if self.mic && self.fail_stop {
            return Err(Fault::Driver(7));
        }
        self.mic = false;
        self.playing = false;
        Ok(())
    }

    fn revoke(&mut self) -> Result<(), Fault> {
        self.routes = 0;
        Ok(())
    }

    fn alert_adult(&mut self, incident: CriticalIncident) {
        self.alerts.push(incident);
    }

    fn start_motion(&mut self, motion: HeadMotion) -> Result<(), Fault> {
        assert!(!self.mic);
        if self.head_contact {
            return Err(Fault::HeadContact);
        }
        self.motion.push(motion);
        self.moving = true;
        if self.fail_power_readback {
            return Err(Fault::Driver(9));
        }
        Ok(())
    }

    fn motion_finished(&mut self) -> Result<bool, Fault> {
        if self.motion_pending {
            return Ok(false);
        }
        self.moving = false;
        Ok(true)
    }

    fn disarm(&mut self) -> Result<(), Fault> {
        self.stop_audio()?;
        if self.fail_disarm {
            return Err(Fault::Driver(11));
        }
        self.moving = false;
        Ok(())
    }
}

fn connected(rig: &mut Rig, motion: bool) -> Result<Bench, Fault> {
    let mut bench = Bench::start(rig, motion)?;
    bench.connect_simulated_host(rig)?;
    Ok(bench)
}

fn wake(bench: &mut Bench, rig: &mut Rig) -> Result<(), Fault> {
    rig.tick(bench, 10, true, false)?;
    rig.tick(bench, 120, false, false)
}

#[test]
fn local_readiness_and_simulated_presence_are_separate() {
    let mut rig = Rig::default();
    let mut bench = Bench::start(&mut rig, false).unwrap();
    assert!(bench.access().controllers().is_empty());
    wake(&mut bench, &mut rig).unwrap();
    assert_eq!(
        rig.prompts.last(),
        Some(&SpokenPrompt::Reply(HOST_NOT_READY))
    );
    rig.playing = false;
    rig.tick(&mut bench, 200, false, false).unwrap();
    assert!(!rig.mic);
    assert_eq!(bench.snapshot().stage, TurnStageKind::WaitingForHost);
    bench.connect_simulated_host(&mut rig).unwrap();
    let link = bench.snapshot().connected.unwrap();
    assert!(bench.access().allows(link));
    assert!(!bench.access().allows(VoiceLink {
        route: Route::Tailscale,
        ..link
    }));
    assert!(rig.playing && !rig.mic);
    rig.playing = false;
    rig.tick(&mut bench, 300, false, false).unwrap();
    assert!(rig.mic);
}

#[test]
fn interrupted_capture_needs_the_same_link_and_a_gesture_after_a_minute() {
    for (cause, reconnect_at, prompt) in [
        (LinkFailure::Disconnected, 60_299, RESUME_ACK),
        (LinkFailure::Disconnected, 60_300, RESUME_GESTURE),
        (LinkFailure::PresenceExpired, 60_000, RESUME_GESTURE),
    ] {
        let mut rig = Rig::default();
        let mut bench = connected(&mut rig, false).unwrap();
        let link = bench.snapshot().connected.unwrap();
        wake(&mut bench, &mut rig).unwrap();
        rig.playing = false;
        rig.tick(&mut bench, 200, false, false).unwrap();
        let old_listen = bench.snapshot().active_listen_id.unwrap();
        rig.now = 300;
        bench.link_lost(&mut rig, cause).unwrap();
        assert_eq!(
            rig.prompts.last(),
            Some(&SpokenPrompt::Reply(HOST_DISCONNECTED))
        );
        assert!(!rig.mic && bench.access().allows(link));
        assert_eq!(bench.snapshot().connected, None);
        rig.now = reconnect_at;
        bench.connect_simulated_host(&mut rig).unwrap();
        assert_eq!(rig.prompts.last(), Some(&SpokenPrompt::Reply(prompt)));
        rig.playing = false;
        rig.tick(&mut bench, reconnect_at + 100, false, false)
            .unwrap();
        if prompt == RESUME_GESTURE {
            assert!(!rig.mic && !rig.playing);
            rig.tick(&mut bench, reconnect_at + 150, true, false)
                .unwrap();
            rig.tick(&mut bench, reconnect_at + 250, false, false)
                .unwrap();
        }
        assert!(rig.playing && !rig.mic);
        rig.playing = false;
        rig.tick(&mut bench, reconnect_at + 400, false, false)
            .unwrap();
        assert!(rig.mic);
        assert_ne!(bench.snapshot().active_listen_id, Some(old_listen));
    }
}

#[test]
fn withdrawal_during_muted_setup_or_while_disconnected_revokes_the_grant() {
    for withdraw_during_setup in [false, true] {
        let mut rig = Rig {
            withdraw_during_setup,
            routes: 3,
            ..Rig::default()
        };
        let mut bench = connected(&mut rig, false).unwrap();
        let link = bench.snapshot().connected.unwrap();
        wake(&mut bench, &mut rig).unwrap();
        if !withdraw_during_setup {
            bench
                .link_lost(&mut rig, LinkFailure::Disconnected)
                .unwrap();
        }
        rig.playing = false;
        assert_eq!(
            rig.tick(&mut bench, 200, false, !withdraw_during_setup),
            Err(Fault::Withdrawn)
        );
        assert!(!bench.access().allows(link));
        assert_eq!(rig.routes, 0);
        assert_eq!(rig.opened, 0);
        assert!(rig.alerts.is_empty());
    }
}

#[test]
fn critical_incident_cancels_the_exchange_and_blocks_reconnection() {
    let mut rig = Rig {
        routes: 3,
        ..Rig::default()
    };
    let mut bench = connected(&mut rig, false).unwrap();
    let link = bench.snapshot().connected.unwrap();
    wake(&mut bench, &mut rig).unwrap();
    rig.playing = false;
    rig.tick(&mut bench, 200, false, false).unwrap();
    let other = VoiceLink {
        route: Route::Tailscale,
        ..link
    };
    bench
        .critical_incident(&mut rig, CriticalIncident::HostIdentity(other))
        .unwrap();
    assert!(rig.mic && rig.alerts.is_empty());
    let incident = CriticalIncident::HostIdentity(link);
    assert_eq!(
        bench.critical_incident(&mut rig, incident),
        Err(Fault::Incident(incident))
    );
    assert!(!rig.mic && !rig.playing);
    assert_eq!(rig.alerts, [incident]);
    assert_eq!(rig.routes, 0);
    assert!(!bench.access().allows(link));
    assert_eq!(bench.snapshot().incident, Some(incident));
    assert_eq!(
        bench.connect_simulated_host(&mut rig),
        Err(Fault::Incident(incident))
    );
}

#[test]
fn awaits_playback_and_display_then_withdraws_both_routes_offline() {
    let mut rig = Rig {
        routes: 3,
        ..Rig::default()
    };
    let mut bench = connected(&mut rig, false).unwrap();
    wake(&mut bench, &mut rig).unwrap();
    let link = bench.snapshot().connected.unwrap();
    rig.tick(&mut bench, 320, false, false).unwrap();
    assert!(rig.playing && !rig.mic);
    rig.playing = false;
    rig.tick(&mut bench, 350, false, false).unwrap();
    assert!(rig.mic);
    assert_eq!(rig.shown, Some(ListeningIndicator::Attentive));
    assert_eq!(rig.tick(&mut bench, 351, true, true), Err(Fault::Withdrawn));
    assert_eq!(rig.routes, 0);
    assert!(!bench.access().allows(link));
    assert_eq!(bench.snapshot().connected, None);
    assert_eq!(
        bench.connect_simulated_host(&mut rig),
        Err(Fault::Withdrawn)
    );
    assert!(!rig.mic);
    assert_eq!(rig.shown, Some(ListeningIndicator::MicOff));
    assert_eq!(bench.snapshot().phase, PhaseKind::Resting);
    assert_eq!(
        rig.tick(&mut bench, 400, false, false),
        Err(Fault::Withdrawn)
    );
}

#[test]
fn mic_off_requires_confirmed_shutdown_even_after_partial_start() {
    for (fail_open, fail_stop) in [(true, false), (true, true), (false, true)] {
        let mut rig = Rig {
            fail_open,
            fail_stop,
            routes: 3,
            ..Rig::default()
        };
        let mut bench = connected(&mut rig, false).unwrap();
        wake(&mut bench, &mut rig).unwrap();
        rig.playing = false;
        let result = rig
            .tick(&mut bench, 200, false, false)
            .and_then(|_| rig.tick(&mut bench, 3200, false, false));
        if fail_stop {
            assert_eq!(result, Err(Fault::Driver(7)));
            assert_eq!(rig.shown, Some(ListeningIndicator::Attentive));
        } else {
            assert_eq!(result, Err(Fault::Action(ActionFailure::MicrophoneCapture)));
            assert_eq!(rig.shown, Some(ListeningIndicator::MicOff));
        }
        assert_eq!(rig.routes, 0);
    }
}

#[test]
fn stopping_the_invitation_requires_a_new_trial_before_another_wake() {
    let mut rig = Rig {
        routes: 3,
        ..Rig::default()
    };
    let mut bench = connected(&mut rig, false).unwrap();
    rig.tick(&mut bench, 100, true, false).unwrap();
    rig.tick(&mut bench, 1100, true, false).unwrap();
    assert!(bench.stopped());
    rig.tick(&mut bench, 1150, false, false).unwrap();
    rig.tick(&mut bench, 1200, true, false).unwrap();
    rig.tick(&mut bench, 1250, false, false).unwrap();
    assert!(!rig.playing && !rig.mic);
    assert_eq!(rig.routes, 3);
}

#[test]
fn capture_time_excludes_setup_and_motor_stop_survives_power_off_failure() {
    let mut rig = Rig {
        setup_ms: 100,
        routes: 3,
        ..Rig::default()
    };
    let mut bench = connected(&mut rig, true).unwrap();
    wake(&mut bench, &mut rig).unwrap();
    rig.playing = false;
    rig.tick(&mut bench, 200, false, false).unwrap();
    rig.tick(&mut bench, 3299, false, false).unwrap();
    assert!(rig.mic);
    rig.tick(&mut bench, 3300, false, false).unwrap();
    assert!(!rig.mic && rig.moving && rig.playing);
    let link = bench.snapshot().connected.unwrap();
    rig.fail_disarm = true;
    assert_eq!(
        rig.tick(&mut bench, 3301, true, false),
        Err(Fault::Driver(11))
    );
    assert!(bench.stopped());
    assert!(!rig.playing);
    assert!(bench.access().allows(link));
    assert_eq!(rig.routes, 3);
}

#[test]
fn disarms_before_redrawing_on_partial_motor_start_or_playback_failure() {
    for fail_power_readback in [true, false] {
        let mut rig = Rig {
            fail_power_readback,
            motion_pending: true,
            ..Rig::default()
        };
        let mut bench = connected(&mut rig, true).unwrap();
        wake(&mut bench, &mut rig).unwrap();
        rig.playing = false;
        rig.tick(&mut bench, 200, false, false).unwrap();
        let start = rig.tick(&mut bench, 3200, false, false);
        if fail_power_readback {
            assert_eq!(start, Err(Fault::Action(ActionFailure::HeadActuator)));
        } else {
            start.unwrap();
            assert!(rig.moving && rig.playing);
            rig.fail_audio = true;
            assert_eq!(
                rig.tick(&mut bench, 3300, false, false),
                Err(Fault::Action(ActionFailure::SpeechPlayback))
            );
        }
        assert!(bench.stopped());
        assert!(!rig.moving && !rig.playing && !rig.mic);
    }
}

#[test]
fn failed_sign_stops_the_session_before_capture() {
    let mut rig = Rig {
        routes: 3,
        ..Rig::default()
    };
    let mut bench = connected(&mut rig, false).unwrap();
    wake(&mut bench, &mut rig).unwrap();
    rig.playing = false;
    rig.display_failures = 2;
    assert_eq!(
        rig.tick(&mut bench, 500, false, false),
        Err(Fault::Action(ActionFailure::IndicatorDisplay))
    );
    assert_eq!(bench.snapshot().mic, MicState::Off);
    assert_eq!(
        bench.snapshot().incident,
        Some(CriticalIncident::ListeningIndicator)
    );
    assert_eq!(rig.alerts, [CriticalIncident::ListeningIndicator]);
    assert_eq!(rig.routes, 0);
    assert!(!rig.mic);
}

#[test]
fn playback_failure_stops_dma_and_cannot_arm_the_microphone() {
    let mut rig = Rig::default();
    let mut bench = connected(&mut rig, false).unwrap();
    wake(&mut bench, &mut rig).unwrap();
    rig.fail_audio = true;
    assert_eq!(
        rig.tick(&mut bench, 200, false, false),
        Err(Fault::Action(ActionFailure::SpeechPlayback))
    );
    assert!(!rig.playing && !rig.mic);
    assert_eq!(bench.snapshot().phase, PhaseKind::Resting);
}

#[test]
fn pause_has_its_own_sign_and_closes_without_an_answer() {
    for motion in [false, true] {
        let mut rig = Rig {
            setup_ms: 100,
            ..Rig::default()
        };
        let mut bench = connected(&mut rig, motion).unwrap();
        wake(&mut bench, &mut rig).unwrap();
        for now in [200, 3300, 3400, 3500, 6600, 9400] {
            rig.playing = false;
            rig.tick(&mut bench, now, false, false).unwrap();
        }
        assert!(rig.mic);
        assert_eq!(rig.shown, Some(ListeningIndicator::PausedListening));
        rig.tick(&mut bench, 36_599, false, false).unwrap();
        assert!(rig.mic);
        rig.tick(&mut bench, 36_600, false, false).unwrap();
        assert!(!rig.mic);
        assert_eq!(rig.shown, Some(ListeningIndicator::MicOff));
        assert_eq!(bench.snapshot().phase, PhaseKind::Paused);
        if motion {
            assert_eq!(rig.motion, [HeadMotion::Nod, HeadMotion::Tilt]);
        } else {
            assert!(rig.motion.is_empty());
        }
    }
}

#[test]
fn pause_only_forwards_resume_and_stop_before_expiry() {
    for (command, sent_at, expected) in [
        (Command::Resume, 7000, TurnStageKind::Speaking),
        (Command::Stop, 7000, TurnStageKind::Speaking),
        (Command::Skip, 7000, TurnStageKind::Listening),
        (Command::Resume, 36_350, TurnStageKind::PausedMicOff),
    ] {
        let mut rig = Rig::default();
        let mut bench = pause_announcement(&mut rig).unwrap();
        rig.playing = false;
        rig.tick(&mut bench, 6500, false, false).unwrap();
        rig.display_ms = 50;
        rig.now = sent_at;
        bench.pause_command(&mut rig, command).unwrap();
        assert_eq!(bench.snapshot().stage, expected);
        assert_eq!(rig.mic, expected == TurnStageKind::Listening);
        assert_eq!(
            bench.snapshot().phase,
            match (command, expected) {
                (Command::Resume, TurnStageKind::Speaking) => PhaseKind::InQuestion,
                (Command::Stop, TurnStageKind::Speaking) => PhaseKind::Resting,
                _ => PhaseKind::Paused,
            }
        );
    }
}

fn pause_announcement(rig: &mut Rig) -> Result<Bench, Fault> {
    let mut bench = connected(rig, false)?;
    wake(&mut bench, rig)?;
    for now in [200, 3200, 3300, 3400, 6400] {
        rig.playing = false;
        rig.tick(&mut bench, now, false, false)?;
    }
    assert!(rig.playing);
    Ok(bench)
}

#[test]
fn a_failed_indicator_still_alerts_when_the_pause_expires_during_transfer() {
    let mut rig = Rig::default();
    let mut bench = pause_announcement(&mut rig).unwrap();
    rig.display_ms = 50;
    rig.display_failures = 1;
    rig.playing = false;
    assert_eq!(
        rig.tick(&mut bench, 36_350, false, false),
        Err(Fault::Action(ActionFailure::IndicatorDisplay))
    );
    assert_eq!(rig.alerts, [CriticalIncident::ListeningIndicator]);
    assert_eq!(
        bench.snapshot().incident,
        Some(CriticalIncident::ListeningIndicator)
    );
    assert_eq!(rig.opened, 2);
}

#[test]
fn expiry_during_speech_display_or_muted_setup_prevents_unmuting() {
    for (finish_speech, display_ms, setup_ms) in [(36_400, 0, 0), (36_350, 50, 0), (36_350, 0, 50)]
    {
        let mut rig = Rig::default();
        let mut bench = pause_announcement(&mut rig).unwrap();
        rig.display_ms = display_ms;
        rig.setup_ms = setup_ms;
        rig.playing = false;
        rig.tick(&mut bench, finish_speech, false, false).unwrap();
        assert_eq!(bench.snapshot().stage, TurnStageKind::PausedMicOff);
        assert!(!rig.mic && !rig.playing);
        assert_eq!(rig.opened, 2);
        assert_eq!(rig.shown, Some(ListeningIndicator::MicOff));
    }
}

#[test]
fn holding_the_head_interrupts_speech_and_release_does_not_restart() {
    let mut rig = Rig::default();
    let mut bench = connected(&mut rig, false).unwrap();
    wake(&mut bench, &mut rig).unwrap();
    rig.tick(&mut bench, 200, true, false).unwrap();
    rig.tick(&mut bench, 1200, true, false).unwrap();
    rig.tick(&mut bench, 1250, false, false).unwrap();
    assert!(!rig.playing && !rig.mic);
    assert_eq!(bench.snapshot().phase, PhaseKind::Resting);
}

#[test]
fn head_contact_during_motor_start_cancels_the_turn_without_revoking_voice() {
    let mut rig = Rig {
        head_contact: true,
        routes: 3,
        ..Rig::default()
    };
    let mut bench = connected(&mut rig, true).unwrap();
    wake(&mut bench, &mut rig).unwrap();
    rig.playing = false;
    rig.tick(&mut bench, 200, false, false).unwrap();
    rig.tick(&mut bench, 2400, true, false).unwrap();
    rig.tick(&mut bench, 3200, true, false).unwrap();
    assert_eq!(bench.snapshot().phase, PhaseKind::Resting);
    assert!(!rig.playing && !rig.mic && rig.motion.is_empty());
    assert_eq!(rig.routes, 3);
}

#[test]
fn motion_requires_two_plausible_factory_zeros_and_safe_feedback() {
    use mayoli_k151::Calibration;
    assert!(Calibration::new(-1, 600).is_none());
    assert!(Calibration::new(0, 600).is_none());
    assert!(Calibration::new(460, 990).is_none());
    let calibration = Calibration::new(455, 590).unwrap();
    assert_eq!(calibration.nod(455, 734), Some(750));
    assert_eq!(calibration.nod(455, 590), None);
    assert_eq!(calibration.nod(455, 862), None);
    assert!(calibration.within_limits(455, 862));
    assert!(!calibration.within_limits(455, 863));
    assert_eq!(calibration.turn(455, 734), Some(471));
    assert_eq!(calibration.turn(864, 734), None);
    assert_eq!(calibration.nod(1001, 734), None);
}

#[test]
fn separate_heap_minima_bound_wasm() {
    use mayoli_k151::{Heap, Sample, Trial};
    let mut trial = Trial::default();
    assert_eq!(trial.budget().wasm_ms, 0);
    let heap = |min_free, largest| Heap { min_free, largest };
    trial.record(Sample {
        internal: heap(64_000, 32_000),
        dma: heap(40_000, 18_000),
        psram: heap(800_000, 600_000),
    });
    trial.record(Sample {
        internal: heap(60_000, 36_000),
        dma: heap(41_000, 12_000),
        psram: heap(750_000, 650_000),
    });
    assert_eq!(trial.low.internal, heap(60_000, 32_000));
    assert_eq!(trial.low.dma, heap(40_000, 12_000));
    assert_eq!(trial.low.psram, heap(750_000, 600_000));
    let budget = trial.budget();
    assert_eq!(
        (budget.wasm_bytes, budget.wasm_ms, budget.output_bytes),
        (65_536, 5, 1024)
    );
    trial.record(Sample {
        dma: heap(32_768, 8191),
        ..trial.low
    });
    assert_eq!(trial.budget().wasm_bytes, 0);
}

#[test]
fn the_three_fixed_signs_are_distinct_in_one_bit_at_panel_size() {
    use mayoli_k151::display::{HEIGHT, WIDTH, render_row};
    let frame = |indicator| {
        let mut pixels = vec![[0u16; WIDTH]; HEIGHT];
        for (y, row) in pixels.iter_mut().enumerate() {
            render_row(indicator, y, row);
        }
        pixels
    };
    let off = frame(ListeningIndicator::MicOff);
    let listen = frame(ListeningIndicator::Attentive);
    let pause = frame(ListeningIndicator::PausedListening);
    for (a, b) in [(&off, &listen), (&off, &pause), (&listen, &pause)] {
        let a = a.iter().flatten();
        let b = b.iter().flatten();
        assert!(a.clone().all(|&pixel| pixel == 0 || pixel == u16::MAX));
        assert!(a.zip(b).filter(|(x, y)| x != y).count() > 5_000);
    }
}
