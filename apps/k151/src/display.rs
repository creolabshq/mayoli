use mayoli_core::ListeningIndicator;

pub const WIDTH: usize = 320;
pub const HEIGHT: usize = 240;

pub fn render_row(indicator: ListeningIndicator, y: usize, row: &mut [u16; WIDTH]) {
    let y = y as i32;
    for (column, pixel) in row.iter_mut().enumerate() {
        let x = column as i32 - 160;
        let white = match indicator {
            ListeningIndicator::MicOff => muted_mic(x, y),
            ListeningIndicator::Attentive => {
                let smile = x * x + (y - 128).pow(2);
                eye(x, y) || (y >= 159 && (52 * 52..=67 * 67).contains(&smile))
            }
            ListeningIndicator::PausedListening => {
                eye(x, y + 12) || ((14..=49).contains(&x.abs()) && (132..=219).contains(&y))
            }
        };
        *pixel = if white { u16::MAX } else { 0 };
    }
}

fn eye(x: i32, y: i32) -> bool {
    let dx = x.abs() - 69;
    let dy = y - 79;
    let radius = dx * dx + dy * dy;
    (26 * 26..=47 * 47).contains(&radius) || (dx + 10).pow(2) + (dy + 10).pow(2) <= 10 * 10
}

fn muted_mic(x: i32, y: i32) -> bool {
    let slash = (y - 120 - x).abs();
    if slash < 28 && (20..=220).contains(&y) {
        return slash < 15;
    }
    let capsule = x * x + (y - y.clamp(55, 108)).pow(2);
    let cradle = x * x + (y - y.clamp(85, 108)).pow(2);
    capsule <= 36 * 36
        || (y >= 85 && (55 * 55..=72 * 72).contains(&cradle))
        || (x.abs() <= 9 && (174..=207).contains(&y))
        || (x.abs() <= 45 && (202..=218).contains(&y))
}
