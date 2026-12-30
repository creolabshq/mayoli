use std::{ptr, thread, time::Duration};

use esp_idf_sys as sys;
use mayoli_core::{
    Command, CriticalIncident, LinkFailure, ListeningIndicator, PhaseKind, TurnStageKind,
};
use mayoli_k151::{Bench, Board, Fault, Trial};
use platform::{CLIPS, Robot, check, controls, memory, now_ms};

macro_rules! report {
    ($($arg:tt)*) => {{
        use std::io::Write;
        let _sent = writeln!(std::io::stdout().lock(), $($arg)*);
    }};
}

mod platform;

fn main() {
    sys::link_patches();
    if let Err(fault) = run() {
        report!("K151 halted: {fault:?}");
    }
}

fn run() -> Result<(), Fault> {
    check(unsafe { sys::esp_stdio_install_io_driver() })?;
    let mut robot = Robot::default();
    let mut reduced = true;
    check(unsafe { sys::k151_init(&mut reduced) })?;
    if let Err(fault) = check(unsafe { sys::k151_screen_init() })
        .and_then(|()| robot.show(ListeningIndicator::MicOff))
    {
        robot.alert_adult(CriticalIncident::ListeningIndicator);
        robot.revoke()?;
        return Err(fault);
    }
    check(unsafe { sys::k151_audio_init() })?;
    check(unsafe { sys::k151_wifi() })?;
    let (mut packed, mut free) = (0, 0);
    match check(unsafe { sys::k151_flash_space(&mut packed, &mut free) }) {
        Ok(()) if packed > 0 => report!(
            "assets=packed used={packed} outside={} package_space=0",
            sys::K151_ASSETS_BYTES - packed
        ),
        Ok(()) => report!("assets=spiffs package_space={free}"),
        Err(fault) => report!("assets=unsupported_or_unreadable error={fault:?} package_space=0"),
    }
    let mut bytes = 0;
    for (id, clip) in CLIPS {
        report!("reply={} bytes={}", id.raw(), clip.len());
        bytes += clip.len();
    }
    report!("pcm_bytes={bytes} reduced={reduced} {:?}", memory());
    let result = console(&mut robot, &mut reduced, free);
    robot.disarm()?;
    robot.show(ListeningIndicator::MicOff)?;
    result
}

fn key() -> Option<u8> {
    let mut byte = 0u8;
    (unsafe { sys::read(0, ptr::from_mut(&mut byte).cast(), 1) } == 1).then_some(byte)
}

fn console(robot: &mut Robot, reduced: &mut bool, free: u32) -> Result<(), Fault> {
    if unsafe { sys::fcntl(0, sys::F_SETFL as i32, sys::O_NONBLOCK as i32) } < 0 {
        return Err(Fault::Hardware);
    }
    let mut baseline = false;
    report!("Bench: s=stationary m=motors r=reduce f=full");
    loop {
        if controls()?.1 {
            robot.revoke()?;
            return Err(Fault::Withdrawn);
        }
        if let Some(key) = key() {
            match key {
                b'r' | b'f' => {
                    let value = key == b'r';
                    check(unsafe { sys::k151_set_reduced(value) })?;
                    *reduced = value;
                    report!("reduced={value}");
                }
                b's' => baseline = measure(robot, false, free)?,
                b'm' if baseline && !*reduced => {
                    measure(robot, true, free)?;
                }
                b'm' => report!("motors blocked: baseline={baseline} reduced={reduced}"),
                _ => {}
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn measure(robot: &mut Robot, motion: bool, free: u32) -> Result<bool, Fault> {
    check(unsafe { sys::heap_caps_monitor_local_minimum_free_size_start() })?;
    let (rx, tx) = unsafe { (sys::k151_rx_overruns(), sys::k151_tx_underruns()) };
    let mut trial = Trial::default();
    robot.frames = 0;
    robot.peak = 0;
    let result = exercise(robot, motion, &mut trial);
    let stopped = robot.disarm();
    trial.record(memory());
    check(unsafe { sys::heap_caps_monitor_local_minimum_free_size_stop() })?;
    let (rx, tx, stack) = unsafe {
        (
            sys::k151_rx_overruns().wrapping_sub(rx),
            sys::k151_tx_underruns().wrapping_sub(tx),
            sys::uxTaskGetStackHighWaterMark(ptr::null_mut()),
        )
    };
    report!(
        "motion={motion} scans={result:?} rx_lost={rx} tx_lost={tx} frames={} peak={} stack={stack} overlap={} {:?}",
        robot.frames,
        robot.peak,
        trial.overlap,
        trial.low
    );
    stopped?;
    let valid =
        result? > 0 && rx == 0 && tx == 0 && robot.peak > 0 && (!motion || trial.overlap > 0);
    if valid {
        report!("provisional {:?}", trial.budget(free));
    }
    Ok(valid)
}

fn scans() -> Result<u32, Fault> {
    let mut count = 0;
    check(unsafe { sys::k151_scans(&mut count) })?;
    Ok(count)
}

fn exercise(robot: &mut Robot, motion: bool, trial: &mut Trial) -> Result<u32, Fault> {
    let mut bench = Bench::start(robot, motion)?;
    bench.connect_simulated_host(robot)?;
    let mut interrupted = false;
    let mut at_wake = None;
    let start = now_ms();
    loop {
        let (head, withdraw) = controls()?;
        bench.tick(robot, head, withdraw)?;
        if bench.stopped() {
            return Ok(0);
        }
        match key() {
            Some(b'd') => {
                interrupted = true;
                bench.link_lost(robot, LinkFailure::Disconnected)?;
            }
            Some(b'h') => bench.connect_simulated_host(robot)?,
            Some(key @ (b'c' | b'a')) => {
                interrupted = true;
                let command = if key == b'c' {
                    Command::Resume
                } else {
                    Command::Stop
                };
                bench.pause_command(robot, command)?;
            }
            Some(b'x') => bench.critical_incident(robot, CriticalIncident::UnexpectedCopy)?,
            _ => {}
        }
        if robot.moving_during_playback() {
            trial.overlap += 1;
        }
        trial.record(memory());
        let state = bench.snapshot();
        if state.phase == PhaseKind::Resting {
            if (at_wake.is_some() && state.stage == TurnStageKind::Idle)
                || (at_wake.is_none() && now_ms() - start > 30_000)
            {
                return Ok(0);
            }
        } else {
            let count = scans()?;
            let first = *at_wake.get_or_insert(count);
            if state.stage == TurnStageKind::PausedMicOff {
                return Ok(if interrupted {
                    0
                } else {
                    count.wrapping_sub(first)
                });
            }
        }
        thread::sleep(Duration::from_millis(1));
    }
}
