pub struct Calibration {
    yaw: u16,
    pitch: u16,
}

impl Calibration {
    pub fn new(yaw: i32, pitch: i32) -> Option<Self> {
        if !(410..=590).contains(&yaw) || !(1..=728).contains(&pitch) {
            return None;
        }
        Some(Self {
            yaw: yaw as u16,
            pitch: pitch as u16,
        })
    }

    pub fn within_limits(&self, yaw: u16, pitch: u16) -> bool {
        yaw.abs_diff(self.yaw) <= 409 && (self.pitch + 16..=self.pitch + 272).contains(&pitch)
    }

    pub fn nod(&self, yaw: u16, pitch: u16) -> Option<u16> {
        let target = pitch.checked_add(16)?;
        (self.within_limits(yaw, pitch) && self.within_limits(yaw, target)).then_some(target)
    }

    pub fn turn(&self, yaw: u16, pitch: u16) -> Option<u16> {
        let target = yaw.checked_add(16)?;
        (self.within_limits(yaw, pitch) && self.within_limits(target, pitch)).then_some(target)
    }
}
