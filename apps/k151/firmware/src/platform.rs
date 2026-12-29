use std::{thread, time::Duration};

use esp_idf_sys as sys;
use mayoli_core::{HeadMotion, ListeningIndicator, ReplyId, SpokenPrompt};
use mayoli_k151::{Board, Calibration, Fault, Heap, Sample, display};

pub static CLIPS: &[(ReplyId, &[u8])] = include!(concat!(env!("OUT_DIR"), "/clips.rs"));

pub fn check(result: sys::esp_err_t) -> Result<(), Fault> {
    sys::esp!(result).map_err(|error| Fault::Driver(error.code()))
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

#[derive(Default)]
pub struct Robot {
    playback: Option<Playback>,
    motors: Option<Calibration>,
    pub frames: u32,
    pub peak: u16,
}

impl Robot {
    fn enable_motors(&mut self) -> Result<(), Fault> {
        let (mut yaw, mut pitch) = (0, 0);
        check(unsafe { sys::k151_calibration(&mut yaw, &mut pitch) })?;
        let calibration = Calibration::new(yaw, pitch).ok_or(Fault::Hardware)?;
        require_clear_head()?;
        check(unsafe { sys::k151_motor_power(true) })?;
        for _ in 0..10 {
            thread::sleep(Duration::from_millis(20));
            require_clear_head()?;
        }
        self.motors = Some(calibration);
        Ok(())
    }

    pub fn disarm(&mut self) -> Result<(), Fault> {
        self.motors = None;
        let audio = self.stop_audio();
        check(unsafe { sys::k151_motor_power(false) })?;
        audio
    }
}

impl Board for Robot {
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

    fn open_mic(&mut self) -> Result<(), Fault> {
        if controls()?.1 {
            return Err(Fault::Withdrawn);
        }
        check(unsafe { sys::k151_audio_start(true) })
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
        let disarm = self.disarm();
        check(unsafe { sys::k151_revoke() })?;
        disarm
    }

    fn move_head(&mut self, motion: HeadMotion) -> Result<(), Fault> {
        let result = self.move_and_return(motion);
        if result.is_err() {
            self.disarm()?;
        }
        result
    }
}

impl Robot {
    fn move_and_return(&mut self, motion: HeadMotion) -> Result<(), Fault> {
        if self.motors.is_none() {
            self.enable_motors()?;
        }
        let calibration = self.motors.as_ref().ok_or(Fault::Hardware)?;
        let (yaw, pitch) = positions()?;
        let (axis, start, target) = match motion {
            HeadMotion::Nod => (2, pitch, calibration.nod(yaw, pitch)),
            HeadMotion::Tilt => (1, yaw, calibration.turn(yaw, pitch)),
            HeadMotion::Center => return Err(Fault::Protocol),
        };
        let target = target.ok_or(Fault::Hardware)?;
        for goal in [target, start] {
            require_clear_head()?;
            check(unsafe { sys::k151_move(axis, goal, start) })?;
            let deadline = now_ms() + 300;
            loop {
                thread::sleep(Duration::from_millis(15));
                require_clear_head()?;
                let (yaw, pitch) = positions()?;
                let actual = if axis == 1 { yaw } else { pitch };
                if !calibration.within_limits(yaw, pitch)
                    || actual.abs_diff(start) > 20
                    || now_ms() > deadline
                {
                    return Err(Fault::Hardware);
                }
                if actual.abs_diff(goal) <= 2 {
                    break;
                }
            }
        }
        Ok(())
    }
}

fn positions() -> Result<(u16, u16), Fault> {
    let (mut yaw, mut pitch) = (0, 0);
    check(unsafe { sys::k151_positions(&mut yaw, &mut pitch) })?;
    Ok((yaw, pitch))
}
