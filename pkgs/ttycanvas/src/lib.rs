pub mod audio;

use std::time::{SystemTime, UNIX_EPOCH};

pub const TICK_MS: u64 = 125;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(transparent)]
pub struct Cell(u32);

impl Cell {
    pub fn ch(self) -> char {
        char::from_u32(self.0 & 0x1f_ffff).unwrap_or(' ')
    }

    pub fn fg(self) -> u8 {
        (self.0 >> 21 & 0xf) as u8
    }

    pub fn bg(self) -> u8 {
        (self.0 >> 25 & 0x7) as u8
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Surge {
    #[default]
    Calm,
    Dark,
    Static,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mood {
    pub frame: u64,
    pub surge: Surge,
    pub eyes: Option<f32>,
}

#[repr(C, align(8))]
struct State([u8; 64]);

extern "C" {
    fn blackwall_init(state: *mut State);
    fn blackwall_draw(state: *mut State, frame: u64, cells: *mut Cell, w: i32, h: i32) -> Surge;
}

pub struct Blackwall {
    state: State,
    start: u64,
    drawn: Option<(u64, usize, usize)>,
    surge: Surge,
    cells: Vec<Cell>,
}

impl Blackwall {
    pub fn from_clock() -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        Blackwall::new(u64::from(nanos % 65_536))
    }

    pub fn new(start: u64) -> Self {
        let mut state = State([0; 64]);
        // SAFETY: blackwall.zig checks at compile time that the scene fits State.
        unsafe { blackwall_init(&mut state) };
        Blackwall {
            state,
            start,
            drawn: None,
            surge: Surge::Calm,
            cells: Vec::new(),
        }
    }

    /// The scene advances on every draw, so a repeated tick returns the cells it already drew.
    pub fn render(&mut self, tick: u64, w: usize, h: usize) -> &[Cell] {
        if self.drawn != Some((tick, w, h)) {
            self.cells.resize(w * h, Cell(0));
            let side = |n| i32::try_from(n).expect("a terminal side is a u16");
            let (cols, rows) = (side(w), side(h));
            // SAFETY: `cells` holds exactly w * h packed u32 cells and `state` was initialised by `new`.
            self.surge = unsafe {
                blackwall_draw(
                    &mut self.state,
                    self.start + tick,
                    self.cells.as_mut_ptr(),
                    cols,
                    rows,
                )
            };
            self.drawn = Some((tick, w, h));
        }
        &self.cells
    }

    pub fn mood(&self, tick: u64) -> Mood {
        let frame = self.start + tick;
        match self.drawn {
            Some((drawn, w, _)) if drawn == tick => Mood {
                frame,
                surge: self.surge,
                eyes: self
                    .cells
                    .iter()
                    .position(|cell| cell.ch() == '▄')
                    .map(|at| (at % w) as f32 / w as f32),
            },
            _ => Mood {
                frame,
                ..Mood::default()
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_at_any_size() {
        for (w, h) in [
            (0, 0),
            (1, 1),
            (39, 12),
            (40, 13),
            (80, 24),
            (81, 25),
            (240, 67),
            (500, 20),
            (41, 200),
            (640, 200),
        ] {
            for start in [0, 65_535, 8 * 86_400 * 90] {
                let mut wall = Blackwall::new(start);
                for tick in 0..400 {
                    assert_eq!(wall.render(tick, w, h).len(), w * h);
                }
            }
        }
    }

    #[test]
    fn cells_decode_to_the_scenes_glyphs_and_colours() {
        let mut wall = Blackwall::new(0);
        let mut seen = String::new();
        for tick in 0..400 {
            for cell in wall.render(tick, 120, 40) {
                assert!(" ·.*▓▒░─\\│▌:█▄".contains(cell.ch()), "{:?}", cell.ch());
                assert!([0, 1, 5].contains(&cell.bg()), "{}", cell.bg());
                seen.push(cell.ch());
            }
        }
        assert!(seen.contains('│') && seen.contains('▒'));
    }

    #[test]
    fn a_repeated_tick_does_not_advance_the_scene() {
        let (mut a, mut b) = (Blackwall::new(7), Blackwall::new(7));
        for tick in 0..200 {
            a.render(tick, 80, 24);
            a.render(tick, 80, 24);
            assert_eq!(a.render(tick, 80, 24), b.render(tick, 80, 24));
        }
    }

    #[test]
    fn the_mood_matches_the_picture() {
        let mut wall = Blackwall::new(0);
        let (mut dark, mut flooded, mut eyes) = (0, 0, 0);
        let mut last = Surge::Calm;
        for tick in 0..8 * 45 * 8 {
            let blank = wall.render(tick, 120, 40).iter().all(|c| c.ch() == ' ');
            let mood = wall.mood(tick);
            assert_eq!(mood.surge == Surge::Dark, blank, "tick {tick}");
            if last == Surge::Dark {
                assert_eq!(mood.surge, Surge::Static);
            }
            dark += usize::from(mood.surge == Surge::Dark);
            flooded += usize::from(mood.surge == Surge::Static);
            eyes += usize::from(mood.eyes.is_some());
            last = mood.surge;
        }
        assert!(dark > 0 && flooded >= 3 * dark - 6 && eyes > 0);
        assert_eq!(wall.mood(1).surge, Surge::Calm);
    }
}
