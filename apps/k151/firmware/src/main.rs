use std::net::{Ipv4Addr, TcpListener};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use std::{ffi::CString, fmt, mem, ptr, thread};

use esp_idf_sys as sys;
use mayoli_core::{
    Command, CoreSnapshot, CriticalIncident, DrawStrategy, Event, LinkFailure, ListeningIndicator,
    PhaseKind, TargetCapabilities, TurnStageKind,
};
use mayoli_k151::body::{Hardware, Mayoli};
use mayoli_k151::vault::{ROOM, Vault};
use mayoli_k151::{Bench, Board, Fault, Trial};
use mayoli_modules::{FUEL, Hex, Slot, calibrate};
use mayoli_setup::robot::Profile;
use mayoli_setup::{Service, hostname};
use platform::{
    QUIZ, StackChan, calibration, check, controls, memory, now_ms, now_us, place_stacks,
};

mod platform;

macro_rules! report {
    ($($arg:tt)*) => {{
        use std::io::Write;
        let _sent = writeln!(std::io::stdout().lock(), $($arg)*);
    }};
}

const ROBOT_STACK: usize = 64 * 1024;
static BEATING_TASK: AtomicUsize = AtomicUsize::new(0);

type Robot = Mayoli<StackChan>;

fn main() {
    sys::link_patches();
    if let Err(fault) = run() {
        report!("K151 halted: {fault:?}");
    }
}

fn failed<E: fmt::Debug>(step: &'static str) -> impl FnOnce(E) -> Fault {
    move |error| {
        report!("{step}: {error:?}");
        Fault::Hardware
    }
}

fn run() -> Result<(), Fault> {
    check(unsafe { sys::esp_stdio_install_io_driver() })?;
    if unsafe { sys::fcntl(0, sys::F_SETFL as i32, sys::O_NONBLOCK as i32) } < 0 {
        return Err(Fault::Hardware);
    }
    let mut hardware = StackChan::default();
    let mut reduced = true;
    check(unsafe { sys::k151_init(&mut reduced) })?;
    check(unsafe { sys::k151_screen_init() })?;
    hardware.show(ListeningIndicator::MicOff)?;
    check(unsafe { sys::k151_audio_init() })?;
    check(unsafe { sys::k151_network_init() })?;
    check(unsafe { sys::k151_vault_mount(c"/vault".as_ptr()) })?;
    let vault = Vault::open("/vault").map_err(failed("vault"))?;
    hardware.zeros = calibration().ok();
    let zeros = hardware.zeros.is_some();
    report!("reduced={reduced} servo_zeros={zeros}");
    let profile = Profile {
        capabilities: TargetCapabilities {
            head_motion: !reduced && zeros,
            ..TargetCapabilities::full_robot()
        },
        draw: DrawStrategy::Seeded(unsafe {
            u64::from(sys::esp_random()) << 32 | u64::from(sys::esp_random())
        }),
        file: QUIZ.len(),
        storage: ROOM + QUIZ.len(),
        fuel: FUEL,
        mayoli_key: *include_bytes!("../../../desktop/assets/recalls/key"),
    };
    place_stacks(sys::MALLOC_CAP_SPIRAM)?;
    let (mayoli, _services) = apart(move || start(hardware, vault, profile))??;
    let mayoli = Arc::new(mayoli);
    let beating = mayoli.clone();
    let beat = move || {
        let task = unsafe { sys::xTaskGetCurrentTaskHandle() };
        BEATING_TASK.store(task as usize, Ordering::Release);
        loop {
            beating.beat();
            thread::sleep(Duration::from_millis(1));
        }
    };
    let robot = thread::Builder::new().stack_size(ROBOT_STACK);
    robot.spawn(beat).map_err(failed("beat"))?;
    console(&mayoli, reduced)
}

fn apart<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T, Fault> {
    let worker = thread::Builder::new().stack_size(ROBOT_STACK).spawn(work);
    let done = worker.map_err(failed("thread"))?.join();
    done.map_err(|_| Fault::Hardware)
}

fn start(
    hardware: StackChan,
    vault: Vault,
    profile: Profile,
) -> Result<(Robot, [Service; 2]), Fault> {
    let mayoli = Mayoli::wake(hardware, vault, profile, QUIZ).map_err(failed("robot"))?;
    let name = hostname(&Hex(mayoli.robot().key().to_bytes()));
    let name = CString::new(name.trim_end_matches(".local")).map_err(failed("name"))?;
    check(unsafe { sys::k151_announce(name.as_ptr()) })?;
    let listen = |port| TcpListener::bind((Ipv4Addr::UNSPECIFIED, port)).map_err(failed("port"));
    let (adults, hosts) = (
        listen(mayoli_setup::PORT)?,
        listen(mayoli_host::link::PORT)?,
    );
    let services = mayoli.receive(adults, hosts).map_err(failed("services"))?;
    Ok((mayoli, services))
}

fn key() -> Option<u8> {
    let mut byte = 0u8;
    (unsafe { sys::read(0, ptr::from_mut(&mut byte).cast(), 1) } == 1).then_some(byte)
}

fn console(mayoli: &Robot, mut reduced: bool) -> ! {
    let mut baseline = false;
    let mut play = Play::default();
    let help = "i=identity w=wasm s=stationary m=motors r=reduce f=full";
    report!("{help}");
    identify(mayoli).unwrap_or_else(|fault| report!("identity: {fault:?}"));
    loop {
        let result = match key() {
            Some(b'i') => identify(mayoli),
            Some(b'w') => apart(|| calibrate(now_us)).map(|fuel| report!("fuel={fuel:?}")),
            Some(key @ (b'r' | b'f')) => {
                check(unsafe { sys::k151_set_reduced(key == b'r') }).map(|()| {
                    reduced = key == b'r';
                    report!("reduced={reduced} after the next restart");
                })
            }
            Some(b's') => {
                let valid = rehearse(mayoli, false);
                baseline = valid == Ok(true);
                valid.map(drop)
            }
            Some(b'm') if baseline && !reduced => rehearse(mayoli, true).map(drop),
            Some(b'm') => {
                report!("motors blocked: baseline={baseline} reduced={reduced}");
                Ok(())
            }
            Some(_) => {
                report!("{help}");
                Ok(())
            }
            None => play.follow(mayoli),
        };
        if let Err(fault) = result {
            report!("refused: {fault:?}");
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn identify(mayoli: &Robot) -> Result<(), Fault> {
    let mut image = [0; 32];
    check(unsafe {
        sys::esp_partition_get_sha256(sys::esp_ota_get_running_partition(), image.as_mut_ptr())
    })?;
    let (game, address) = {
        let mut robot = mayoli.robot();
        let game = robot.next_slot().and_then(Slot::active).map(|game| {
            let manifest = game.manifest();
            let fingerprint = Hex(game.fingerprint());
            format!("{} v{} {fingerprint}", manifest.id, manifest.version)
        });
        (game, robot.board().hardware.address())
    };
    let task = BEATING_TASK.load(Ordering::Acquire) as sys::TaskHandle_t;
    let stack = unsafe { sys::uxTaskGetStackHighWaterMark(task) };
    report!("firmware={} game={game:?}", Hex(image));
    report!("address={address:?} stack={stack} {:?}", memory());
    Ok(())
}

struct Measure {
    trial: Trial,
    rx: u32,
    tx: u32,
}

impl Measure {
    fn start() -> Result<Self, Fault> {
        check(unsafe { sys::heap_caps_monitor_local_minimum_free_size_start() })?;
        let (rx, tx) = unsafe { (sys::k151_rx_overruns(), sys::k151_tx_underruns()) };
        let trial = Trial::default();
        Ok(Self { trial, rx, tx })
    }

    fn finish(mut self) -> Result<Self, Fault> {
        self.trial.record(memory());
        check(unsafe { sys::heap_caps_monitor_local_minimum_free_size_stop() })?;
        let (rx, tx) = unsafe { (sys::k151_rx_overruns(), sys::k151_tx_underruns()) };
        self.rx = rx.wrapping_sub(self.rx);
        self.tx = tx.wrapping_sub(self.tx);
        Ok(self)
    }
}

#[derive(Default)]
struct Play {
    state: Option<CoreSnapshot>,
    measure: Option<Measure>,
}

impl Play {
    fn follow(&mut self, mayoli: &Robot) -> Result<(), Fault> {
        let (state, playing, incident) = {
            let mut robot = mayoli.robot();
            let state = robot.playing_slot().map(Slot::snapshot);
            let incident = robot.board().hardware.incident.take();
            (state, robot.is_playing(), incident)
        };
        if let Some(incident) = incident {
            report!("Alerte adulte. Voix bloquée ({incident:?}). Vérifier la protection.");
        }
        if state == self.state {
            return Ok(());
        }
        report!("{} {state:?}", now_ms());
        self.state = state;
        if playing {
            if self.measure.is_none() {
                self.measure = Some(Measure::start()?);
            }
            if let Some(measure) = &mut self.measure {
                measure.trial.record(memory());
            }
        } else if let Some(measure) = self.measure.take() {
            let Measure { trial, rx, tx } = measure.finish()?;
            report!("play rx_lost={rx} tx_lost={tx} {:?}", trial.low);
            report!("provisional {:?}", trial.budget());
        }
        Ok(())
    }
}

fn rehearse(mayoli: &Robot, motion: bool) -> Result<bool, Fault> {
    let mut robot = mayoli.robot();
    if !robot.is_idle() {
        return Err(Fault::Protocol);
    }
    let hardware = &mut robot.board().hardware;
    hardware.open_quiz()?;
    let scanning = check(unsafe { sys::k151_scan_start() });
    let measured = scanning.and_then(|()| measure(hardware, motion));
    let stopped = check(unsafe { sys::k151_scan_stop() });
    let (revoked, incident) = (mem::take(&mut hardware.revoked), hardware.incident);
    let recovered = robot.board().recover();
    let alerted = incident.map_or(Ok(()), |incident| {
        robot.event(Event::CriticalIncident(incident))
    });
    let withdrawn = if revoked {
        robot.withdraw_voice()
    } else {
        Ok(())
    };
    let protected = alerted.and(withdrawn).map_err(failed("protection"));
    recovered.and(protected).and(stopped).and(measured)
}

fn measure(robot: &mut StackChan, motion: bool) -> Result<bool, Fault> {
    let mut measure = Measure::start()?;
    robot.frames = 0;
    robot.peak = 0;
    let result = exercise(robot, motion, &mut measure.trial);
    let stopped = robot.disarm();
    let Measure { trial, rx, tx } = measure.finish()?;
    let stack = unsafe { sys::uxTaskGetStackHighWaterMark(ptr::null_mut()) };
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
        report!("provisional {:?}", trial.budget());
    }
    Ok(valid)
}

fn scans() -> Result<u32, Fault> {
    let mut count = 0;
    check(unsafe { sys::k151_scans(&mut count) })?;
    Ok(count)
}

fn exercise(robot: &mut StackChan, motion: bool, trial: &mut Trial) -> Result<u32, Fault> {
    let mut bench = Bench::start(robot, motion)?;
    bench.connect_simulated_host(robot)?;
    let mut interrupted = false;
    let mut at_wake = None;
    let start = now_ms();
    loop {
        let touched = controls()?;
        bench.tick(robot, touched.head, touched.screen)?;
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
