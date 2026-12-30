use esp_idf_sys as sys;
use mayoli_core::{CriticalIncident, HeadMotion, ListeningIndicator, ReplyId, SpokenPrompt};
use mayoli_k151::{Board, Calibration, Fault, Heap, Sample, display};

pub static CLIPS: &[(ReplyId, &[u8])] = include!(concat!(env!("OUT_DIR"), "/clips.rs"));

pub fn check(result: sys::esp_err_t) -> Result<(), Fault> {
    sys::esp!(result).map_err(|error| Fault::Driver(error.code()))
}

fn check_capture(result: sys::esp_err_t) -> Result<(), Fault> {
    match result {
        sys::ESP_ERR_NOT_ALLOWED => Err(Fault::Withdrawn),
        _ => check(result),
    }
}

pub fn now_ms() -> u64 {
    unsafe { sys::esp_timer_get_time() as u64 / 1000 }
}

pub fn controls() -> Result<(bool, bool), Fault> {
    let (mut head, mut withdraw) = (false, false);
    check(unsafe { sys::k151_controls(&mut head, &mut withdraw) })?;
    Ok((head, withdraw))
}

fn require_clear_head() -> Result<(), Fault> {
    match controls()? {
        (_, true) => Err(Fault::Withdrawn),
        (true, _) => Err(Fault::HeadContact),
        _ => Ok(()),
    }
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

struct Playback {
    remaining: &'static [u8],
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
pub struct Robot {
    playback: Option<Playback>,
    motors: Option<Calibration>,
    motion: Option<Motion>,
    pub frames: u32,
    pub peak: u16,
}

impl Robot {
    pub fn moving_during_playback(&self) -> bool {
        matches!(self.motion, Some(Motion::Moving { .. }))
            && self
                .playback
                .as_ref()
                .is_some_and(|clip| !clip.remaining.is_empty())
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

impl Board for Robot {
    fn now_ms(&self) -> u64 {
        now_ms()
    }

    fn show(&mut self, indicator: ListeningIndicator) -> Result<(), Fault> {
        let mut row = [0; display::WIDTH];
        for y in 0..display::HEIGHT {
            display::render_row(indicator, y, &mut row);
            check(unsafe { sys::k151_show_row(y as i32, row.as_ptr()) })?;
        }
        Ok(())
    }

    fn play(&mut self, prompt: SpokenPrompt) -> Result<(), Fault> {
        let &(_, remaining) = CLIPS
            .iter()
            .find(|(id, _)| prompt == SpokenPrompt::Reply(*id))
            .ok_or(Fault::Protocol)?;
        check(unsafe { sys::k151_audio_start(false) })?;
        self.playback = Some(Playback {
            remaining,
            drain: sys::K151_I2S_DESCRIPTORS + 1,
        });
        Ok(())
    }

    fn playback_finished(&mut self) -> Result<bool, Fault> {
        let playback = self.playback.as_mut().ok_or(Fault::Protocol)?;
        if playback.remaining.is_empty() {
            if playback.drain == 0 {
                self.stop_audio()?;
                return Ok(true);
            }
            playback.drain -= 1;
        }
        let (chunk, rest) = playback.remaining.split_at(
            playback
                .remaining
                .len()
                .min(sys::K151_I2S_FRAMES as usize * 2),
        );
        check(unsafe { sys::k151_audio_write(chunk.as_ptr(), chunk.len()) })?;
        playback.remaining = rest;
        Ok(false)
    }

    fn prepare_mic(&mut self) -> Result<(), Fault> {
        if controls()?.1 {
            return Err(Fault::Withdrawn);
        }
        check_capture(unsafe { sys::k151_audio_start(true) })
    }

    fn open_mic(&mut self) -> Result<(), Fault> {
        check_capture(unsafe { sys::k151_audio_unmute() })
    }

    fn sample(&mut self) -> Result<(), Fault> {
        check(unsafe { sys::k151_audio_read(&mut self.peak) })?;
        self.frames += sys::K151_I2S_FRAMES;
        Ok(())
    }

    fn stop_audio(&mut self) -> Result<(), Fault> {
        self.playback = None;
        check(unsafe { sys::k151_audio_stop() })
    }

    fn revoke(&mut self) -> Result<(), Fault> {
        check(unsafe { sys::k151_revoke() })
    }

    fn alert_adult(&mut self, incident: CriticalIncident) {
        report!(
            "Alerte adulte. Voix bloquée ({incident:?}). Vérifier la protection avant tout nouvel essai."
        );
    }

    fn disarm(&mut self) -> Result<(), Fault> {
        self.motion = None;
        self.motors = None;
        let power = check(unsafe { sys::k151_motor_power(false) });
        self.stop_audio().and(power)
    }

    fn start_motion(&mut self, motion: HeadMotion) -> Result<(), Fault> {
        require_clear_head()?;
        let ready = if self.motors.is_none() {
            let (mut yaw, mut pitch) = (0, 0);
            check(unsafe { sys::k151_calibration(&mut yaw, &mut pitch) })?;
            let calibration = Calibration::new(yaw, pitch).ok_or(Fault::Hardware)?;
            require_clear_head()?;
            check(unsafe { sys::k151_motor_power(true) })?;
            self.motors = Some(calibration);
            now_ms() + 200
        } else {
            now_ms()
        };
        self.motion = Some(Motion::Starting { motion, ready });
        Ok(())
    }

    fn motion_finished(&mut self) -> Result<bool, Fault> {
        let calibration = self.motors.as_ref().ok_or(Fault::Hardware)?;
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
