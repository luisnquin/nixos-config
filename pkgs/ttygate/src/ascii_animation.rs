use std::sync::{LazyLock, Mutex, MutexGuard};

use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span, Text};

use ttycanvas::{Blackwall, Cell, Mood};

static BLACKWALL: LazyLock<Mutex<Blackwall>> =
    LazyLock::new(|| Mutex::new(Blackwall::from_clock()));

pub fn frame(tick: u64, w: u16, h: u16) -> Text<'static> {
    frame_with(&mut wall(), tick, w, h)
}

pub fn mood(tick: u64) -> Mood {
    wall().mood(tick)
}

fn wall() -> MutexGuard<'static, Blackwall> {
    BLACKWALL.lock().expect("a panic aborts, so the lock is never poisoned")
}

fn frame_with(wall: &mut Blackwall, tick: u64, w: u16, h: u16) -> Text<'static> {
    let (w, h) = (usize::from(w), usize::from(h));
    if w == 0 || h == 0 {
        return Text::default();
    }
    wall.render(tick, w, h)
        .chunks_exact(w)
        .map(row_to_line)
        .collect()
}

fn row_to_line(row: &[Cell]) -> Line<'static> {
    row.chunk_by(|a, b| (a.fg(), a.bg()) == (b.fg(), b.bg()))
        .map(|run| {
            Span::styled(
                run.iter().map(|c| c.ch()).collect::<String>(),
                style(run[0]),
            )
        })
        .collect()
}

fn style(cell: Cell) -> Style {
    let style = Style::default().fg(Color::Indexed(cell.fg()));
    match cell.bg() {
        0 => style,
        bg => style.bg(Color::Indexed(bg)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn animates_between_ticks() {
        let mut wall = Blackwall::new(0);
        let frames: Vec<_> = (0..20).map(|t| frame_with(&mut wall, t, 80, 24)).collect();
        assert!(frames.windows(2).all(|pair| pair[0] != pair[1]));
    }

    #[test]
    fn fills_exact_dimensions() {
        let mut wall = Blackwall::new(0);
        for tick in 0..50 {
            let f = frame_with(&mut wall, tick, 64, 20);
            assert_eq!(f.lines.len(), 20);
            for l in &f.lines {
                assert_eq!(l.width(), 64, "row not full width at tick {tick}");
            }
        }
    }

    #[test]
    fn zero_area_is_empty() {
        assert_eq!(frame(0, 0, 0).lines.len(), 0);
    }
}
