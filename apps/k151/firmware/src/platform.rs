use std::ffi::CString;
use std::net::Ipv4Addr;
use std::time::Duration;
use std::{io, ptr, thread};

use esp_idf_sys as sys;
use mayoli_core::{CriticalIncident, HeadMotion, ListeningIndicator, SpokenPrompt};
use mayoli_host::sound::voiced;
use mayoli_k151::body::{Hardware, clip};
use mayoli_k151::display::{self, Page};
use mayoli_k151::gestures::Controls;
use mayoli_k151::vault::Wifi;
use mayoli_k151::{Board, Calibration, FRAMES, Fault, Heap, Sample};
use mayoli_modules::Package;
use zeroize::Zeroizing;

pub static QUIZ: &[u8] = include_bytes!("../../../../modules/bebes-animaux/quiz.mayoli");
const CLIP_STEP: usize = FRAMES / 2;
const SHELTER_STACK: usize = 8 * 1024;

pub fn check(result: sys::esp_err_t) -> Result<(), Fault> {
    sys::esp!(result).map_err(|error| Fault::Driver(error.code()))
}

pub fn now_us() -> u64 {
    unsafe { sys::esp_timer_get_time() as u64 }
}

pub fn now_ms() -> u64 {
    now_us() / 1000
}

pub fn controls() -> Result<Controls, Fault> {
    let mut controls = Controls::default();
    check(unsafe { sys::k151_controls(&mut controls.head, &mut controls.screen) })?;
    Ok(controls)
}

fn require_clear_head() -> Result<(), Fault> {
    match controls()? {
        Controls { screen: true, .. } => Err(Fault::Withdrawn),
        Controls { head: true, .. } => Err(Fault::HeadContact),
        _ => Ok(()),
    }
}

pub fn calibration() -> Result<Calibration, Fault> {
    let (mut yaw, mut pitch) = (0, 0);
    check(unsafe { sys::k151_calibration(&mut yaw, &mut pitch) })?;
    Calibration::new(yaw, pitch).ok_or(Fault::Hardware)
}

pub fn memory() -> Sample {
    let heap = |caps| unsafe {
        Heap {
            min_free: sys::heap_caps_get_minimum_free_size(caps) as u32,
            largest: sys::heap_caps_get_largest_free_block(caps) as u32,
        }
    };
    Sample {
        internal: heap(sys::MALLOC_CAP_INTERNAL | sys::MALLOC_CAP_8BIT),
        dma: heap(sys::MALLOC_CAP_INTERNAL | sys::MALLOC_CAP_DMA),
        psram: heap(sys::MALLOC_CAP_SPIRAM | sys::MALLOC_CAP_8BIT),
    }
}

pub fn place_stacks(memory: u32) -> Result<(), Fault> {
    let config = sys::esp_pthread_cfg_t {
        inherit_cfg: true,
        stack_alloc_caps: memory | sys::MALLOC_CAP_8BIT,
        ..unsafe { sys::esp_pthread_get_default_config() }
    };
    check(unsafe { sys::esp_pthread_set_cfg(&config) })
}

fn show_rows(render: impl Fn(usize, &mut [u16; display::WIDTH])) -> Result<(), Fault> {
    let mut row = [0; display::WIDTH];
    for y in 0..display::HEIGHT {
        render(y, &mut row);
        check(unsafe { sys::k151_show_row(y as i32, row.as_ptr()) })?;
    }
    Ok(())
}

struct Playback {
    clip: Vec<u8>,
    at: usize,
    drain: u32,
}

enum Motion {
    Starting {
        motion: HeadMotion,
        ready: u64,
    },
    Moving {
        axis: u8,
        origin: u16,
        goal: u16,
        poll_at: u64,
        deadline: u64,
    },
}

#[derive(Default)]
pub struct StackChan {
    playback: Option<Playback>,
    pub zeros: Option<Calibration>,
    powered: bool,
    motion: Option<Motion>,
    quiz: Option<Package<'static>>,
    pub incident: Option<CriticalIncident>,
    pub revoked: bool,
    pub frames: u32,
    pub peak: u16,
}

impl StackChan {
    pub fn moving_during_playback(&self) -> bool {
        let speaks = |playback: &Playback| playback.at < playback.clip.len();
        matches!(self.motion, Some(Motion::Moving { .. }))
            && self.playback.as_ref().is_some_and(speaks)
    }

    pub fn open_quiz(&mut self) -> Result<(), Fault> {
        if self.quiz.is_none() {
            self.quiz = Some(Package::verify(QUIZ).map_err(|_| Fault::Protocol)?);
        }
        Ok(())
    }

    fn move_to(&mut self, axis: u8, goal: u16, origin: u16) -> Result<(), Fault> {
        require_clear_head()?;
        check(unsafe { sys::k151_move(axis, goal, origin) })?;
        let now = now_ms();
        self.motion = Some(Motion::Moving {
            axis,
            origin,
            goal,
            poll_at: now + 15,
            deadline: now + 300,
        });
        Ok(())
    }
}

impl Board for StackChan {
    fn now_ms(&self) -> u64 {
        now_ms()
    }

    fn controls(&mut self) -> Result<Controls, Fault> {
        controls()
    }

    fn show(&mut self, indicator: ListeningIndicator) -> Result<(), Fault> {
        show_rows(|y, row| display::render_row(indicator, y, row))
    }

    fn play(&mut self, prompt: SpokenPrompt) -> Result<(), Fault> {
        let quiz = self.quiz.as_ref().ok_or(Fault::Protocol)?;
        self.say(clip(quiz, prompt)?)
    }

    fn playback_finished(&mut self) -> Result<bool, Fault> {
        let playback = self.playback.as_mut().ok_or(Fault::Protocol)?;
        let mut frame = [0; FRAMES];
        let rest = playback.clip.get(playback.at..).unwrap_or_default();
        if rest.is_empty() {
            if playback.drain == 0 {
                self.stop_audio()?;
                return Ok(true);
            }
            playback.drain -= 1;
        }
        for (sample, voice) in frame.iter_mut().zip(voiced(rest)) {
            *sample = voice;
        }
        check(unsafe { sys::k151_audio_write(frame.as_ptr(), FRAMES) })?;
        playback.at += CLIP_STEP;
        Ok(false)
    }

    fn prepare_mic(&mut self) -> Result<(), Fault> {
        check(unsafe { sys::k151_audio_start(true) })
    }

    fn open_mic(&mut self) -> Result<(), Fault> {
        check(unsafe { sys::k151_audio_unmute() })
    }

    fn sample(&mut self) -> Result<Zeroizing<[i16; FRAMES]>, Fault> {
        let mut frame = Zeroizing::new([0; FRAMES]);
        check(unsafe { sys::k151_audio_read(frame.as_mut_ptr(), &mut self.peak) })?;
        self.frames += FRAMES as u32;
        Ok(frame)
    }

    fn stop_audio(&mut self) -> Result<(), Fault> {
        self.playback = None;
        check(unsafe { sys::k151_audio_stop() })
    }

    fn revoke(&mut self) -> Result<(), Fault> {
        self.revoked = true;
        Ok(())
    }

    fn alert_adult(&mut self, incident: CriticalIncident) {
        self.incident = Some(incident);
    }

    fn disarm(&mut self) -> Result<(), Fault> {
        let released = self.release_head();
        self.stop_audio().and(released)
    }

    fn start_motion(&mut self, motion: HeadMotion) -> Result<(), Fault> {
        require_clear_head()?;
        if self.zeros.is_none() {
            return Err(Fault::Hardware);
        }
        let ready = if self.powered {
            now_ms()
        } else {
            check(unsafe { sys::k151_motor_power(true) })?;
            self.powered = true;
            now_ms() + 200
        };
        self.motion = Some(Motion::Starting { motion, ready });
        Ok(())
    }

    fn motion_finished(&mut self) -> Result<bool, Fault> {
        let zeros = self.zeros.as_ref().filter(|_| self.powered);
        let calibration = zeros.ok_or(Fault::Hardware)?;
        let now = now_ms();
        match self.motion.as_mut().ok_or(Fault::Protocol)? {
            &mut Motion::Starting { motion, ready } if now >= ready => {
                let (yaw, pitch) = positions()?;
                let (axis, origin, target) = match motion {
                    HeadMotion::Nod => (2, pitch, calibration.nod(yaw, pitch)),
                    HeadMotion::Tilt => (1, yaw, calibration.turn(yaw, pitch)),
                    HeadMotion::Center => return Err(Fault::Protocol),
                };
                self.move_to(axis, target.ok_or(Fault::Hardware)?, origin)?;
            }
            Motion::Moving {
                axis,
                origin,
                goal,
                poll_at,
                deadline,
            } if now >= *poll_at => {
                let (yaw, pitch) = positions()?;
                let actual = if *axis == 1 { yaw } else { pitch };
                if !calibration.within_limits(yaw, pitch)
                    || actual.abs_diff(*origin) > 20
                    || now_ms() > *deadline
                {
                    return Err(Fault::Hardware);
                }
                if actual.abs_diff(*goal) > 2 {
                    *poll_at = now + 15;
                } else if goal == origin {
                    self.motion = None;
                    return Ok(true);
                } else {
                    let (axis, origin) = (*axis, *origin);
                    self.move_to(axis, origin, origin)?;
                }
            }
            _ => {}
        }
        Ok(false)
    }
}

fn positions() -> Result<(u16, u16), Fault> {
    let (mut yaw, mut pitch) = (0, 0);
    check(unsafe { sys::k151_positions(&mut yaw, &mut pitch) })?;
    Ok((yaw, pitch))
}

fn words(first: &str, second: &str) -> Result<(CString, CString), Fault> {
    let word = |text| CString::new(text).map_err(|_| Fault::Protocol);
    Ok((word(first)?, word(second)?))
}

impl Hardware for StackChan {
    fn rest(&mut self) {
        thread::sleep(Duration::from_millis(1));
    }

    fn say(&mut self, clip: Vec<u8>) -> Result<(), Fault> {
        check(unsafe { sys::k151_audio_start(false) })?;
        self.playback = Some(Playback {
            clip,
            at: 0,
            drain: sys::K151_I2S_DESCRIPTORS + 1,
        });
        Ok(())
    }

    fn show_page(&mut self, page: &Page) -> Result<(), Fault> {
        let lines = page.lines();
        show_rows(|y, row| display::render_page_row(&lines, y, row))
    }

    fn release_head(&mut self) -> Result<(), Fault> {
        self.motion = None;
        self.powered = false;
        check(unsafe { sys::k151_motor_power(false) })
    }

    fn open_hotspot(&mut self, name: &str, password: &str) -> Result<(), Fault> {
        let (name, password) = words(name, password)?;
        check(unsafe { sys::k151_hotspot_open(name.as_ptr(), password.as_ptr()) })
    }

    fn close_hotspot(&mut self) -> Result<(), Fault> {
        check(unsafe { sys::k151_hotspot_close() })
    }

    fn join(&mut self, wifi: Option<&Wifi>) -> Result<(), Fault> {
        let Some(wifi) = wifi else {
            return check(unsafe { sys::k151_join(ptr::null(), ptr::null()) });
        };
        let (ssid, password) = words(&wifi.ssid, &wifi.password)?;
        check(unsafe { sys::k151_join(ssid.as_ptr(), password.as_ptr()) })
    }

    fn address(&self) -> Option<String> {
        let address = unsafe { sys::k151_address() };
        (address != 0).then(|| Ipv4Addr::from(address.to_ne_bytes()).to_string())
    }

    fn shelter<T: Send>(&self, work: impl FnOnce() -> io::Result<T> + Send) -> io::Result<T> {
        let refused = |fault| io::Error::other(format!("{fault:?}"));
        thread::scope(|scope| {
            place_stacks(sys::MALLOC_CAP_INTERNAL).map_err(refused)?;
            let worker = thread::Builder::new()
                .stack_size(SHELTER_STACK)
                .spawn_scoped(scope, work);
            place_stacks(sys::MALLOC_CAP_SPIRAM).map_err(refused)?;
            let done = worker?.join();
            done.unwrap_or_else(|_| Err(io::ErrorKind::Other.into()))
        })
    }
}
