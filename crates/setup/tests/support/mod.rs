use std::borrow::Cow;
use std::collections::BTreeMap;
use std::io;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use mayoli_core::{
    Action, ActionFailure, DrawStrategy, Event, HostTurnRequest, SpokenPrompt, TargetCapabilities,
};
use mayoli_host::line::hang_up;
use mayoli_k151::robot::VoiceLine;
use mayoli_modules::{Error, Package};
use mayoli_setup::robot::{Board, File, Heard, Profile, Robot, Stored};
use mayoli_setup::{Service, Trouble};

pub const WIFI_PASSWORD: &str = "wifi-de-la-maison";
const BEAT: Duration = Duration::from_millis(20);

#[derive(Default)]
pub struct Flash {
    pub record: Option<Vec<u8>>,
    pub notices: Option<Vec<u8>>,
    pub games: BTreeMap<String, Vec<u8>>,
    pub staged: Option<Vec<u8>>,
    pub broken: bool,
    pub forgetful: bool,
    pub stuck: bool,
}

pub struct Bench {
    clock: Arc<AtomicU64>,
    flash: Arc<Mutex<Flash>>,
    home: SocketAddr,
    pub screen: Option<String>,
    pub silent: bool,
    pub dark: bool,
    pub asleep: bool,
    pub jammed_mic: bool,
    pub jammed_speech: bool,
    pub hushed: bool,
    pub moved: bool,
    pub turn: Option<HostTurnRequest>,
    pub heard: Option<Heard>,
    pub voiced: bool,
    pub said: Vec<SpokenPrompt>,
}

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Board for Bench {
    fn now_ms(&self) -> u64 {
        self.clock.load(Ordering::Acquire)
    }

    fn show_code(&mut self, code: Option<&str>) {
        self.screen = code.map(str::to_owned);
    }

    fn join_wifi(&mut self, _ssid: &str, password: &str) -> Option<String> {
        (password == WIFI_PASSWORD).then(|| self.home.to_string())
    }

    fn store(&mut self, file: File<'_>, bytes: &[u8]) -> io::Result<()> {
        let mut flash = lock(&self.flash);
        if flash.broken || (flash.forgetful && matches!(file, File::Record)) {
            return Err(io::ErrorKind::StorageFull.into());
        }
        let place = match file {
            File::Record => &mut flash.record,
            File::Notices => &mut flash.notices,
            File::Staged(_) => &mut flash.staged,
        };
        *place = Some(bytes.to_vec());
        Ok(())
    }

    fn promote(&mut self, game: &str) -> io::Result<()> {
        let mut flash = lock(&self.flash);
        if flash.stuck {
            return Err(io::ErrorKind::StorageFull.into());
        }
        let file = flash.staged.take().ok_or(io::ErrorKind::NotFound)?;
        flash.games.insert(game.to_owned(), file);
        Ok(())
    }

    fn erase_game(&mut self, game: &str) -> io::Result<()> {
        let mut flash = lock(&self.flash);
        if flash.stuck {
            return Err(io::ErrorKind::StorageFull.into());
        }
        flash.games.remove(game);
        Ok(())
    }

    fn perform(&mut self, _game: &Package<'_>, action: Action) -> Result<(), Error> {
        match action {
            Action::Speak { .. } if self.silent => Err(Error::Launch),
            Action::SetIndicator { .. } if self.dark => Err(Error::Launch),
            Action::CloseMic { .. } if self.jammed_mic => Err(Error::Shutdown),
            Action::StopSpeech => {
                self.hushed = !self.jammed_speech;
                self.hushed.then_some(()).ok_or(Error::Shutdown)
            }
            _ => Ok(()),
        }
    }
}

pub fn settle(robot: &mut Robot<Bench>) -> Result<(), Trouble> {
    while !robot.board().asleep {
        let Some(action) = robot.next_action() else {
            break;
        };
        match action {
            Action::SetIndicator { action_id, .. } if robot.board().dark => {
                robot.event(Event::ActionFailed {
                    action_id,
                    reason: ActionFailure::IndicatorDisplay,
                })?;
            }
            Action::Speak { action_id, .. } if robot.board().silent => {
                robot.event(Event::ActionFailed {
                    action_id,
                    reason: ActionFailure::SpeechPlayback,
                })?;
            }
            Action::Speak { action_id, prompt } => {
                robot.board().said.push(prompt);
                robot.event(Event::ActionCompleted { action_id })?;
            }
            Action::SetIndicator { action_id, .. } | Action::OpenMic { action_id, .. } => {
                robot.event(Event::ActionCompleted { action_id })?;
            }
            Action::HeadMotion { action_id, .. } => {
                robot.board().moved = true;
                robot.event(Event::ActionCompleted { action_id })?;
            }
            Action::Express(_) => robot.board().moved = true,
            Action::RequestHostTurn(_) | Action::RequestPauseCommand { .. }
                if robot.board().voiced =>
            {
                let heard = robot.board().heard.take();
                robot.ask(action, heard)?;
            }
            Action::RequestHostTurn(turn) => robot.board().turn = Some(turn),
            Action::CloseMic {
                listen_id: Some(id),
            } if !robot.board().jammed_mic => robot.mic_closed(id),
            _ => {}
        }
    }
    Ok(())
}

pub fn say(robot: &mut Robot<Bench>, samples: Vec<i16>) -> Result<(), Trouble> {
    let slot = robot.playing_slot().ok_or(Trouble::Launch)?;
    let listen_id = slot.snapshot().active_listen_id.ok_or(Trouble::Launch)?;
    robot.board().voiced = true;
    robot.board().heard = Some(Heard {
        samples: samples.into(),
        clipped: false,
    });
    robot.event(Event::SpeechCaptured { listen_id })?;
    settle(robot)
}

pub struct Toy {
    pub robot: Arc<Mutex<Robot<Bench>>>,
    awake: Arc<AtomicBool>,
    heart: Option<JoinHandle<Result<(), Trouble>>>,
}

impl Drop for Toy {
    fn drop(&mut self) {
        self.awake.store(false, Ordering::Release);
        self.heart.take().map(JoinHandle::join);
    }
}

impl Toy {
    pub fn wake(
        clock: Arc<AtomicU64>,
        flash: Arc<Mutex<Flash>>,
        home: SocketAddr,
        mayoli_key: [u8; 32],
    ) -> Result<Self, Trouble> {
        let stored = {
            let flash = lock(&flash);
            Stored {
                record: flash.record.clone(),
                notices: flash.notices.clone(),
                games: flash.games.values().cloned().map(Cow::Owned).collect(),
            }
        };
        let profile = Profile {
            capabilities: TargetCapabilities {
                requires_visible_window: false,
                head_motion: true,
                ..TargetCapabilities::desktop()
            },
            draw: DrawStrategy::CatalogOrder,
            file: 3_000_000,
            storage: 6_000_000,
            fuel: 10_000,
            mayoli_key,
        };
        let bench = Bench {
            clock: clock.clone(),
            flash,
            home,
            screen: None,
            silent: false,
            dark: false,
            asleep: false,
            jammed_mic: false,
            jammed_speech: false,
            hushed: false,
            moved: false,
            turn: None,
            heard: None,
            voiced: false,
            said: Vec::new(),
        };
        let robot = Arc::new(Mutex::new(Robot::open(bench, profile, stored)?));
        let awake = Arc::new(AtomicBool::new(true));
        let (body, alive) = (robot.clone(), awake.clone());
        let heart = Some(thread::spawn(move || {
            while alive.load(Ordering::Acquire) {
                let now_ms = clock.fetch_add(BEAT.as_millis() as u64, Ordering::AcqRel);
                let mut robot = lock(&body);
                robot.event(Event::TimeAdvanced { now_ms })?;
                settle(&mut robot)?;
                drop(robot);
                thread::sleep(BEAT);
            }
            Ok(())
        }));
        Ok(Self {
            robot,
            awake,
            heart,
        })
    }

    pub fn listen(&self, address: SocketAddr) -> io::Result<(Service, SocketAddr)> {
        let listener = TcpListener::bind(address)?;
        let address = listener.local_addr()?;
        Ok((Service::start(listener, self.robot.clone())?, address))
    }
}

pub struct Radio {
    pub streams: Mutex<Option<Vec<Weak<TcpStream>>>>,
    pub visits: AtomicUsize,
    closed: AtomicBool,
}

pub struct VoiceDoor {
    pub address: SocketAddr,
    pub radio: Arc<Radio>,
    porter: Option<JoinHandle<io::Result<()>>>,
}

impl Drop for VoiceDoor {
    fn drop(&mut self) {
        self.radio.closed.store(true, Ordering::Release);
        self.cut();
        drop(TcpStream::connect(self.address));
        self.porter.take().map(JoinHandle::join);
    }
}

impl VoiceDoor {
    pub fn open(robot: Arc<Mutex<Robot<Bench>>>, listener: TcpListener) -> io::Result<Self> {
        let address = listener.local_addr()?;
        let radio = Arc::new(Radio {
            streams: Mutex::new(Some(Vec::new())),
            visits: AtomicUsize::new(0),
            closed: AtomicBool::new(false),
        });
        let (line, waves) = (Arc::new(VoiceLine::new(robot)), radio.clone());
        let porter = Some(thread::spawn(move || {
            for stream in listener.incoming() {
                if waves.closed.load(Ordering::Acquire) {
                    break;
                }
                let stream = Arc::new(stream?);
                if let Some(streams) = &mut *lock(&waves.streams) {
                    streams.push(Arc::downgrade(&stream));
                    waves.visits.fetch_add(1, Ordering::AcqRel);
                    let line = line.clone();
                    thread::spawn(move || line.serve(&stream, &AtomicBool::default()));
                }
            }
            Ok(())
        }));
        Ok(Self {
            address,
            radio,
            porter,
        })
    }

    pub fn cut(&self) {
        let streams = lock(&self.radio.streams).take();
        let streams = streams.iter().flatten().filter_map(Weak::upgrade);
        streams.for_each(|stream| hang_up(&stream));
    }
}
