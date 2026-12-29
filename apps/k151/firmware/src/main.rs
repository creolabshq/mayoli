mod platform;

use std::{ptr, thread, time::Duration};

use esp_idf_sys as sys;
use mayoli_core::{ListeningIndicator, PhaseKind, TurnStageKind};
use mayoli_k151::{Bench, Board, Fault, Trial};
use platform::{CLIPS, Robot, check, controls, memory, now_ms};

fn main() {
    sys::link_patches();
    if let Err(fault) = run() {
        eprintln!("K151 halted: {fault:?}");
    }
}

fn run() -> Result<(), Fault> {
    let mut robot = Robot::default();
    let mut reduced = true;
    check(unsafe { sys::k151_init(&mut reduced) })?;
    robot.show(ListeningIndicator::MicOff)?;
    check(unsafe { sys::k151_audio_init() })?;
    check(unsafe { sys::k151_wifi() })?;
    let free = unsafe { sys::k151_flash_free() };
    let mut bytes = 0;
    for (id, clip) in CLIPS {
        println!("reply={} bytes={}", id.raw(), clip.len());
        bytes += clip.len();
    }
    println!(
        "pcm_bytes={bytes} assets_free={free} reduced={reduced} {:?}",
        memory()
    );
    let result = console(&mut robot, &mut reduced, free);
    let stopped = robot.disarm();
    let off = robot.show(ListeningIndicator::MicOff);
    stopped?;
    off?;
    result
}

fn console(robot: &mut Robot, reduced: &mut bool, free: u32) -> Result<(), Fault> {
    if unsafe { sys::fcntl(0, sys::F_SETFL as i32, sys::O_NONBLOCK as i32) } < 0 {
        return Err(Fault::Hardware);
    }
    let mut baseline = false;
    println!("Bench: s=stationary m=motors r=reduce f=full");
    loop {
        if controls()?.1 {
            robot.revoke()?;
            return Err(Fault::Withdrawn);
        }
        let mut key = 0u8;
        if unsafe { sys::read(0, ptr::from_mut(&mut key).cast(), 1) } == 1 {
            match key {
                b'r' | b'f' => {
                    let value = key == b'r';
                    check(unsafe { sys::k151_set_reduced(value) })?;
                    *reduced = value;
                    println!("reduced={value}");
                }
                b's' => baseline = measure(robot, false, free)?,
                b'm' if baseline && !*reduced => {
                    measure(robot, true, free)?;
                }
                b'm' => println!("motors blocked: baseline={baseline} reduced={reduced}"),
                _ => {}
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn measure(robot: &mut Robot, motion: bool, free: u32) -> Result<bool, Fault> {
    check(unsafe { sys::heap_caps_monitor_local_minimum_free_size_start() })?;
    let (rx, tx, scans) = unsafe {
        (
            sys::k151_rx_overruns(),
            sys::k151_tx_underruns(),
            sys::k151_scans(),
        )
    };
    let mut trial = Trial::default();
    robot.frames = 0;
    robot.peak = 0;
    let result = exercise(robot, motion, &mut trial);
    let stopped = robot.disarm();
    trial.record(memory());
    check(unsafe { sys::heap_caps_monitor_local_minimum_free_size_stop() })?;
    let (rx, tx, scans, stack) = unsafe {
        (
            sys::k151_rx_overruns() - rx,
            sys::k151_tx_underruns() - tx,
            sys::k151_scans() - scans,
            sys::uxTaskGetStackHighWaterMark(ptr::null_mut()),
        )
    };
    println!(
        "motion={motion} result={result:?} scans={scans} rx_lost={rx} tx_lost={tx} frames={} peak={} stack={stack} {:?}",
        robot.frames, robot.peak, trial.low
    );
    stopped?;
    let valid = result? && scans > 0 && rx == 0 && tx == 0 && robot.peak > 0;
    if valid {
        println!("provisional {:?}", trial.budget(free));
    }
    Ok(valid)
}

fn exercise(robot: &mut Robot, motion: bool, trial: &mut Trial) -> Result<bool, Fault> {
    let mut bench = Bench::start(robot, motion)?;
    let mut playing = false;
    let start = now_ms();
    loop {
        let (head, withdraw) = controls()?;
        bench.tick(robot, now_ms(), head, withdraw)?;
        trial.record(memory());
        let state = bench.snapshot();
        if state.stage == TurnStageKind::PausedMicOff {
            return Ok(true);
        }
        if state.phase != PhaseKind::Resting {
            playing = true;
        } else if playing || now_ms() - start > 30_000 {
            return Ok(false);
        }
        thread::sleep(Duration::from_millis(1));
    }
}
