use ttycanvas::Blackwall;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Color {
    Rgb(u8, u8, u8),
    Ansi(u8),
}

pub const ACCENT: Color = Color::Rgb(255, 176, 0);
pub const FG: Color = Color::Rgb(230, 224, 214);
pub const DIM: Color = Color::Rgb(120, 110, 92);
pub const ERROR: Color = Color::Rgb(255, 90, 60);
pub const BG: Color = Color::Rgb(10, 10, 12);

#[derive(Clone, Copy, PartialEq)]
pub struct Ink {
    pub ch: char,
    pub fg: Color,
    pub bg: u8,
    pub bold: bool,
}

impl Default for Ink {
    fn default() -> Self {
        Ink::new(' ', BG)
    }
}

impl Ink {
    pub fn new(ch: char, fg: Color) -> Self {
        Ink { ch, fg, bg: 0, bold: false }
    }

    pub fn bold(ch: char, fg: Color) -> Self {
        Ink { bold: true, ..Ink::new(ch, fg) }
    }
}

pub fn background(wall: &mut Blackwall, tick: u64, w: usize, h: usize) -> Vec<Ink> {
    wall.render(tick, w, h)
        .iter()
        .map(|cell| Ink { bg: cell.bg(), ..Ink::new(cell.ch(), Color::Ansi(cell.fg())) })
        .collect()
}

pub struct Screen {
    pub w: usize,
    pub h: usize,
    shown: Option<Vec<Ink>>,
}

impl Screen {
    pub fn new(w: usize, h: usize) -> Self {
        Screen { w, h, shown: None }
    }

    #[cfg(test)]
    pub fn blank(&self) -> Vec<Ink> {
        vec![Ink::default(); self.w * self.h]
    }

    pub fn flush(&mut self, next: &[Ink]) -> Vec<u8> {
        let mut out = Vec::new();
        if self.w == 0 || self.h == 0 || next.len() != self.w * self.h {
            return out;
        }
        if self.shown.is_none() {
            out.extend_from_slice(b"\x1b[?25l\x1b[2J");
        }
        for y in 0..self.h {
            let row = &next[y * self.w..(y + 1) * self.w];
            for (lo, hi) in runs(row, self.shown.as_ref().map(|s| &s[y * self.w..(y + 1) * self.w])) {
                out.extend_from_slice(format!("\x1b[{};{}H", y + 1, lo + 1).as_bytes());
                emit(&mut out, &row[lo..=hi]);
            }
        }
        out.extend_from_slice(b"\x1b[0m");
        self.shown = Some(next.to_vec());
        out
    }
}

const JUMP: usize = 8;

fn runs(row: &[Ink], shown: Option<&[Ink]>) -> Vec<(usize, usize)> {
    let Some(shown) = shown else {
        return vec![(0, row.len() - 1)];
    };
    let mut out: Vec<(usize, usize)> = Vec::new();
    for (i, _) in row.iter().zip(shown).enumerate().filter(|(_, (a, b))| a != b) {
        match out.last_mut() {
            Some((_, hi)) if i - *hi <= JUMP => *hi = i,
            _ => out.push((i, i)),
        }
    }
    out
}

fn emit(out: &mut Vec<u8>, run: &[Ink]) {
    for span in run.chunk_by(|a, b| (a.fg, a.bg, a.bold) == (b.fg, b.bg, b.bold)) {
        let Ink { fg, bg, bold, .. } = span[0];
        let weight = if bold { "1" } else { "22" };
        let fg = match fg {
            Color::Rgb(r, g, b) => format!("38;2;{r};{g};{b}"),
            Color::Ansi(n) => format!("38;5;{n}"),
        };
        let bg = if bg == 0 { 49 } else { 40 + bg };
        out.extend_from_slice(format!("\x1b[{weight};{fg};{bg}m").as_bytes());
        out.extend(span.iter().map(|ink| ink.ch).collect::<String>().into_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(chars: &str, fg: Color) -> Vec<Ink> {
        chars.chars().map(|c| Ink::new(c, fg)).collect()
    }

    #[test]
    fn the_first_flush_clears_and_paints_everything() {
        let mut screen = Screen::new(4, 2);
        let out = String::from_utf8(screen.flush(&screen.blank())).unwrap();
        assert!(out.contains("\x1b[2J"), "no clear on the first frame");
        assert!(out.contains("\x1b[?25l"), "cursor left visible");
        assert!(out.contains("\x1b[1;1H") && out.contains("\x1b[2;1H"));
    }

    #[test]
    fn an_unchanged_frame_costs_nothing() {
        let mut screen = Screen::new(8, 3);
        let frame = screen.blank();
        screen.flush(&frame);
        let out = screen.flush(&frame);
        assert_eq!(out, b"\x1b[0m", "a still frame repainted");
    }

    #[test]
    fn only_the_changed_span_is_repainted() {
        let mut screen = Screen::new(8, 1);
        let before = row("........", DIM);
        screen.flush(&before);
        let mut after = before.clone();
        after[3] = Ink::new('#', ACCENT);
        after[5] = Ink::new('#', ACCENT);
        let out = String::from_utf8(screen.flush(&after)).unwrap();
        assert!(out.contains("\x1b[1;4H"), "did not seek to the first change");
        assert!(out.contains('#'));
        assert_eq!(out.matches('.').count(), 1, "repainted beyond the dirty span");
    }

    #[test]
    fn one_escape_per_colour_run() {
        let mut screen = Screen::new(6, 1);
        screen.flush(&screen.blank());
        let mut next = row("aaabbb", ACCENT);
        for ink in next.iter_mut().take(3) {
            ink.fg = DIM;
        }
        let out = String::from_utf8(screen.flush(&next)).unwrap();
        assert_eq!(out.matches("38;2;").count(), 2, "a run was not coalesced");
    }

    #[test]
    fn a_mismatched_frame_is_refused() {
        let mut screen = Screen::new(4, 2);
        assert!(screen.flush(&[Ink::default(); 3]).is_empty());
    }

    #[test]
    fn a_background_ends_where_its_cells_do() {
        let mut screen = Screen::new(3, 1);
        let mut next = row("abc", ACCENT);
        next[1].bg = 1;
        let out = String::from_utf8(screen.flush(&next)).unwrap();
        assert!(out.contains(";41mb") && out.contains(";49mc"), "{out:?}");
    }

    #[test]
    fn the_background_fills_every_cell_and_moves() {
        let mut wall = Blackwall::new(11);
        let a = background(&mut wall, 10, 40, 13);
        let b = background(&mut wall, 11, 40, 13);
        assert_eq!(a.len(), 40 * 13);
        assert!(a != b, "the background did not move between ticks");
    }

    #[test]
    fn a_zero_area_background_is_empty() {
        assert!(background(&mut Blackwall::new(0), 0, 0, 0).is_empty());
    }
}
