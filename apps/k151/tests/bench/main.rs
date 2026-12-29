use mayoli_core::{
    ActionFailure, HeadMotion, ListeningIndicator, MicState, PhaseKind, SpokenPrompt,
};
use mayoli_k151::{Bench, Board, Fault};

#[derive(Default)]
struct Rig {
    mic: bool,
    playing: bool,
    fail_audio: bool,
    fail_display: bool,
    head_contact: bool,
    shown: Option<ListeningIndicator>,
    motion: Vec<HeadMotion>,
    routes: u8,
}

impl Board for Rig {
    fn show(&mut self, indicator: ListeningIndicator) -> Result<(), Fault> {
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
        assert!(!self.playing);
        assert!(matches!(
            self.shown,
            Some(ListeningIndicator::Attentive | ListeningIndicator::PausedListening)
        ));
        self.mic = true;
        Ok(())
    }

    fn sample(&mut self) -> Result<(), Fault> {
        assert!(self.mic);
        Ok(())
    }

    fn stop_audio(&mut self) -> Result<(), Fault> {
        self.mic = false;
        self.playing = false;
        Ok(())
    }

    fn revoke(&mut self) -> Result<(), Fault> {
        assert!(!self.mic && !self.playing);
        self.routes = 0;
        Ok(())
    }

    fn move_head(&mut self, motion: HeadMotion) -> Result<(), Fault> {
        assert!(!self.mic);
        if self.head_contact {
            return Err(Fault::HeadContact);
        }
        self.motion.push(motion);
        Ok(())
    }
}

fn wake(bench: &mut Bench, rig: &mut Rig) -> Result<(), Fault> {
    bench.tick(rig, 10, true, false)?;
    bench.tick(rig, 120, false, false)
}

#[test]
fn awaits_playback_and_display_then_withdraws_both_routes_offline() {
    let mut rig = Rig {
        routes: 3,
        ..Rig::default()
    };
    let mut bench = Bench::start(&mut rig, false).unwrap();
    wake(&mut bench, &mut rig).unwrap();
    bench.tick(&mut rig, 320, false, false).unwrap();
    assert!(rig.playing && !rig.mic);
    rig.playing = false;
    bench.tick(&mut rig, 350, false, false).unwrap();
    assert!(rig.mic);
    assert_eq!(rig.shown, Some(ListeningIndicator::Attentive));
    assert_eq!(bench.tick(&mut rig, 351, true, true), Err(Fault::Withdrawn));
    assert_eq!(rig.routes, 0);
    assert!(!rig.mic);
    assert_eq!(rig.shown, Some(ListeningIndicator::MicOff));
    assert_eq!(bench.snapshot().phase, PhaseKind::Resting);
    assert_eq!(
        bench.tick(&mut rig, 400, false, false),
        Err(Fault::Withdrawn)
    );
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
        bench.tick(&mut rig, 500, false, false),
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
        bench.tick(&mut rig, 200, false, false),
        Err(Fault::Action(ActionFailure::SpeechPlayback))
    );
    assert!(!rig.playing && !rig.mic);
    assert_eq!(bench.snapshot().phase, PhaseKind::Resting);
}

#[test]
fn pause_has_its_own_sign_and_closes_without_an_answer() {
    for motion in [false, true] {
        let mut rig = Rig::default();
        let mut bench = Bench::start(&mut rig, motion).unwrap();
        wake(&mut bench, &mut rig).unwrap();
        for now in [200, 3200, 3300, 3400, 6400, 6500] {
            rig.playing = false;
            bench.tick(&mut rig, now, false, false).unwrap();
        }
        assert!(rig.mic);
        assert_eq!(rig.shown, Some(ListeningIndicator::PausedListening));
        bench.tick(&mut rig, 35_500, false, false).unwrap();
        assert!(rig.mic);
        bench.tick(&mut rig, 36_500, false, false).unwrap();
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
    bench.tick(&mut rig, 200, true, false).unwrap();
    bench.tick(&mut rig, 1200, true, false).unwrap();
    bench.tick(&mut rig, 1250, false, false).unwrap();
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
    bench.tick(&mut rig, 200, false, false).unwrap();
    bench.tick(&mut rig, 2400, true, false).unwrap();
    bench.tick(&mut rig, 3200, true, false).unwrap();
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
