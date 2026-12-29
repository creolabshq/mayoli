use mayoli_core::{
    ActionFailure, HeadMotion, ListeningIndicator, MicState, PhaseKind, SpokenPrompt,
};
use mayoli_k151::{Bench, Board, Fault};

#[derive(Default)]
struct Rig {
    now: u64,
    setup_ms: u64,
    mic: bool,
    playing: bool,
    fail_audio: bool,
    fail_open: bool,
    fail_stop: bool,
    fail_display: bool,
    head_contact: bool,
    moving: bool,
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

    fn show(&mut self, indicator: ListeningIndicator) -> Result<(), Fault> {
        assert!(indicator != ListeningIndicator::MicOff || !self.mic);
        if self.fail_display {
            return Err(Fault::Hardware);
        }
        self.shown = Some(indicator);
        Ok(())
    }

    fn play(&mut self, _: SpokenPrompt) -> Result<(), Fault> {
        assert!(!self.mic);
        self.playing = true;
        Ok(())
    }

    fn playback_finished(&mut self) -> Result<bool, Fault> {
        if self.fail_audio {
            return Err(Fault::Hardware);
        }
        Ok(!self.playing)
    }

    fn open_mic(&mut self) -> Result<(), Fault> {
        assert!(!self.playing && !self.moving);
        assert!(matches!(
            self.shown,
            Some(ListeningIndicator::Attentive | ListeningIndicator::PausedListening)
        ));
        self.mic = true;
        self.now += self.setup_ms;
        if self.fail_open {
            return Err(Fault::Hardware);
        }
        Ok(())
    }

    fn sample(&mut self) -> Result<(), Fault> {
        assert!(self.mic);
        Ok(())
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

    fn start_motion(&mut self, motion: HeadMotion) -> Result<(), Fault> {
        assert!(!self.mic);
        if self.head_contact {
            return Err(Fault::HeadContact);
        }
        self.motion.push(motion);
        self.moving = true;
        Ok(())
    }

    fn motion_finished(&mut self) -> Result<bool, Fault> {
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

fn wake(bench: &mut Bench, rig: &mut Rig) -> Result<(), Fault> {
    rig.tick(bench, 10, true, false)?;
    rig.tick(bench, 120, false, false)
}

#[test]
fn awaits_playback_and_display_then_withdraws_both_routes_offline() {
    let mut rig = Rig {
        routes: 3,
        ..Rig::default()
    };
    let mut bench = Bench::start(&mut rig, false).unwrap();
    wake(&mut bench, &mut rig).unwrap();
    rig.tick(&mut bench, 320, false, false).unwrap();
    assert!(rig.playing && !rig.mic);
    rig.playing = false;
    rig.tick(&mut bench, 350, false, false).unwrap();
    assert!(rig.mic);
    assert_eq!(rig.shown, Some(ListeningIndicator::Attentive));
    assert_eq!(rig.tick(&mut bench, 351, true, true), Err(Fault::Withdrawn));
    assert_eq!(rig.routes, 0);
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
        let mut bench = Bench::start(&mut rig, false).unwrap();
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
    let mut bench = Bench::start(&mut rig, false).unwrap();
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
    let mut bench = Bench::start(&mut rig, true).unwrap();
    wake(&mut bench, &mut rig).unwrap();
    rig.playing = false;
    rig.tick(&mut bench, 200, false, false).unwrap();
    rig.tick(&mut bench, 3299, false, false).unwrap();
    assert!(rig.mic);
    rig.tick(&mut bench, 3300, false, false).unwrap();
    assert!(!rig.mic && rig.moving && rig.playing);
    rig.fail_disarm = true;
    assert_eq!(
        rig.tick(&mut bench, 3301, true, false),
        Err(Fault::Driver(11))
    );
    assert!(bench.stopped());
    assert!(!rig.playing);
    assert_eq!(rig.routes, 3);
}

#[test]
fn failed_sign_stops_the_session_before_capture() {
    let mut rig = Rig {
        routes: 3,
        ..Rig::default()
    };
    let mut bench = Bench::start(&mut rig, false).unwrap();
    wake(&mut bench, &mut rig).unwrap();
    rig.playing = false;
    rig.fail_display = true;
    assert_eq!(
        rig.tick(&mut bench, 500, false, false),
        Err(Fault::Action(ActionFailure::IndicatorDisplay))
    );
    assert_eq!(bench.snapshot().mic, MicState::Off);
    assert_eq!(rig.routes, 0);
    assert!(!rig.mic);
}

#[test]
fn playback_failure_stops_dma_and_cannot_arm_the_microphone() {
    let mut rig = Rig::default();
    let mut bench = Bench::start(&mut rig, false).unwrap();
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
        let mut bench = Bench::start(&mut rig, motion).unwrap();
        wake(&mut bench, &mut rig).unwrap();
        for now in [200, 3300, 3400, 3500, 6600, 6700] {
            rig.playing = false;
            rig.tick(&mut bench, now, false, false).unwrap();
        }
        assert!(rig.mic);
        assert_eq!(rig.shown, Some(ListeningIndicator::PausedListening));
        rig.tick(&mut bench, 35_700, false, false).unwrap();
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
fn holding_the_head_interrupts_speech_and_release_does_not_restart() {
    let mut rig = Rig::default();
    let mut bench = Bench::start(&mut rig, false).unwrap();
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
    let mut bench = Bench::start(&mut rig, true).unwrap();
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
fn separate_heap_minima_and_flash_space_bound_two_packages() {
    use mayoli_k151::{Heap, Sample, Trial};
    let mut trial = Trial::default();
    assert_eq!(trial.budget(4 << 20).wasm_ms, 0);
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
    assert_eq!(trial.budget(0).package_bytes, 0);
    assert_eq!(trial.budget(1_000_000).package_bytes, 0);
    assert_eq!(trial.budget(2 << 20).package_bytes, 384 * 1024);
    let budget = trial.budget(4 << 20);
    assert_eq!(budget.package_bytes, 1024 * 1024);
    assert_eq!(
        (budget.wasm_bytes, budget.wasm_ms, budget.output_bytes),
        (65_536, 5, 1024)
    );
    trial.record(Sample {
        dma: heap(32_768, 8191),
        ..trial.low
    });
    assert_eq!(trial.budget(4 << 20).wasm_bytes, 0);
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
