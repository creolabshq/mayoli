use mayoli_core::ListeningIndicator;

pub const WIDTH: usize = 320;
pub const HEIGHT: usize = 240;
const GLYPH_WIDTH: usize = 5;
const GLYPH_HEIGHT: usize = 7;
const MARGIN: usize = 16;
const SMALL_SIGN: i32 = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    Hotspot { name: String, password: String },
    Home(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Page {
    Code { code: String, place: Option<Place> },
    Withdrawn,
    Reset,
}

pub struct Line {
    text: String,
    y: usize,
    scale: usize,
}

impl Page {
    pub fn lines(&self) -> Vec<Line> {
        let line = |y, scale, text: &str| Line {
            text: text.to_owned(),
            y,
            scale,
        };
        match self {
            Self::Code { code, place } => {
                let (start, end) = code.split_at(code.len() / 2);
                let mut lines = vec![line(12, 2, "CODE"), line(38, 5, &format!("{start} {end}"))];
                match place {
                    Some(Place::Hotspot { name, password }) => lines.extend([
                        line(96, 2, "WI-FI"),
                        line(116, 4, name),
                        line(162, 2, "MOT DE PASSE"),
                        line(182, 4, password),
                    ]),
                    Some(Place::Home(address)) => {
                        lines.extend([line(96, 2, "ADRESSE"), line(116, 3, address)]);
                    }
                    None => {}
                }
                lines
            }
            Self::Withdrawn => vec![line(104, 4, "MICRO COUPE")],
            Self::Reset => vec![
                line(72, 3, "TOUT EFFACER ?"),
                line(116, 2, "OUI : TETE ET ECRAN 3 S"),
                line(144, 2, "NON : ATTENDRE"),
            ],
        }
    }
}

pub fn render_page_row(lines: &[Line], y: usize, row: &mut [u16; WIDTH]) {
    for (x, pixel) in row.iter_mut().enumerate() {
        let sign = muted_mic(
            (x as i32 - 276) * SMALL_SIGN,
            (y as i32 - 32) * SMALL_SIGN + 120,
        );
        let written = || lines.iter().any(|line| line.covers(x, y));
        *pixel = if sign || written() { u16::MAX } else { 0 };
    }
}

impl Line {
    fn covers(&self, x: usize, y: usize) -> bool {
        let (Some(x), Some(y)) = (x.checked_sub(MARGIN), y.checked_sub(self.y)) else {
            return false;
        };
        let (column, row) = (x / self.scale, y / self.scale);
        let advance = GLYPH_WIDTH + 1;
        row < GLYPH_HEIGHT
            && self.text.chars().nth(column / advance).is_some_and(|c| {
                let column = glyph(c).get(column % advance).copied();
                column.is_some_and(|bits| bits >> row & 1 == 1)
            })
    }
}

fn glyph(character: char) -> [u8; GLYPH_WIDTH] {
    match character {
        '0' => [0x3e, 0x51, 0x49, 0x45, 0x3e],
        '1' => [0x00, 0x42, 0x7f, 0x40, 0x00],
        '2' => [0x42, 0x61, 0x51, 0x49, 0x46],
        '3' => [0x21, 0x41, 0x45, 0x4b, 0x31],
        '4' => [0x18, 0x14, 0x12, 0x7f, 0x10],
        '5' => [0x27, 0x45, 0x45, 0x45, 0x39],
        '6' => [0x3c, 0x4a, 0x49, 0x49, 0x30],
        '7' => [0x01, 0x71, 0x09, 0x05, 0x03],
        '8' => [0x36, 0x49, 0x49, 0x49, 0x36],
        '9' => [0x06, 0x49, 0x49, 0x29, 0x1e],
        'A' => [0x7e, 0x11, 0x11, 0x11, 0x7e],
        'B' => [0x7f, 0x49, 0x49, 0x49, 0x36],
        'C' => [0x3e, 0x41, 0x41, 0x41, 0x22],
        'D' => [0x7f, 0x41, 0x41, 0x22, 0x1c],
        'E' => [0x7f, 0x49, 0x49, 0x49, 0x41],
        'F' => [0x7f, 0x09, 0x09, 0x09, 0x01],
        'I' => [0x00, 0x41, 0x7f, 0x41, 0x00],
        'M' => [0x7f, 0x02, 0x0c, 0x02, 0x7f],
        'N' => [0x7f, 0x04, 0x08, 0x10, 0x7f],
        'O' => [0x3e, 0x41, 0x41, 0x41, 0x3e],
        'P' => [0x7f, 0x09, 0x09, 0x09, 0x06],
        'R' => [0x7f, 0x09, 0x19, 0x29, 0x46],
        'S' => [0x46, 0x49, 0x49, 0x49, 0x31],
        'T' => [0x01, 0x01, 0x7f, 0x01, 0x01],
        'U' => [0x3f, 0x40, 0x40, 0x40, 0x3f],
        'W' => [0x3f, 0x40, 0x38, 0x40, 0x3f],
        'a' => [0x20, 0x54, 0x54, 0x54, 0x78],
        'i' => [0x00, 0x44, 0x7d, 0x40, 0x00],
        'l' => [0x00, 0x41, 0x7f, 0x40, 0x00],
        'o' => [0x38, 0x44, 0x44, 0x44, 0x38],
        'y' => [0x0c, 0x50, 0x50, 0x50, 0x3c],
        '-' => [0x08, 0x08, 0x08, 0x08, 0x08],
        '.' => [0x00, 0x60, 0x60, 0x00, 0x00],
        ':' => [0x00, 0x36, 0x36, 0x00, 0x00],
        '?' => [0x02, 0x01, 0x51, 0x09, 0x06],
        _ => [0; GLYPH_WIDTH],
    }
}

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
