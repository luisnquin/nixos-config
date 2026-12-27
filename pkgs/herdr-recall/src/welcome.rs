
use std::io;

use ratatui::crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Flex, Layout, Margin, Rect};
use ratatui::style::{Color, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

const MAX_WIDTH: u16 = 72;

const TEXT: Color = Color::Rgb(0xe0, 0xde, 0xf4);
const SUBTLE: Color = Color::Rgb(0x90, 0x8c, 0xaa);
const MUTED: Color = Color::Rgb(0x6e, 0x6a, 0x86);
const ICE: Color = Color::Rgb(0x6b, 0x7f, 0x99);
const LOVE: Color = Color::Rgb(0xeb, 0x6f, 0x92);
const SPACE_COLORS: [Color; 4] = [
    Color::Rgb(0x9c, 0xcf, 0xd8),
    Color::Rgb(0xc4, 0xa7, 0xe7),
    Color::Rgb(0xeb, 0xbc, 0xba),
    Color::Rgb(0x3e, 0x8f, 0xb0),
];

const LOGO: [&str; 12] = [
    "        ▄▄▄  ▄▄▄▄▄",
    "         ▄ ████████▄",
    "     ▄█████▄ ▄▄▄ ▀██▄ ▄ ▄▄▄    ▄",
    "   ▄██ ▀█████▀▀█▀ ██▀ ███████▄██",
    " ▄████▀▄█▄▄█  ▄▄▄██▀ ▄██████████",
    "▄████████████▄ ▀▀▀ ▄████████████",
    "▀███████████████████████████████",
    "  ▀▀▀▀▀▀████████████████████████",
    "         ███████████████████████",
    "         ▀██████████████████████",
    "          ▀█████████████████████",
    "          ▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀",
];

#[derive(Default)]
pub struct Space {
    pub live: bool,
    pub label: String,
    pub icon: String,
    pub branch: String,
    pub ahead: usize,
    pub behind: usize,
    pub titles: Vec<String>,
    pub panes: Vec<(String, String)>,
}

pub struct Screen {
    title: &'static str,
    subtitle: &'static str,
    enter: &'static str,
    esc: &'static str,
}

pub const START: Screen = Screen {
    title: "Welcome back.",
    subtitle: "Your spaces are frozen. Enter thaws the ones in color.",
    enter: "thaw the ones in color",
    esc: "leave them all frozen",
};

pub const PARK: Screen = Screen {
    title: "Freeze or thaw",
    subtitle: "Enter keeps the spaces in color running and freezes the rest.",
    enter: "apply",
    esc: "cancel, touch nothing",
};

pub fn run(spaces: &[Space], screen: &Screen, mut awake: Vec<bool>) -> io::Result<Option<Vec<bool>>> {
    let mut cursor = 0;
    let mut terminal = ratatui::init();
    let result = (|| -> io::Result<Option<Vec<bool>>> {
        loop {
            terminal.draw(|frame| draw(frame, spaces, cursor, &awake, screen))?;

            let Event::Key(key) = event::read()? else {
                continue;
            };
            if key.kind != KeyEventKind::Press {
                continue;
            }
            match key.code {
                KeyCode::Esc | KeyCode::Char('q') => return Ok(None),
                KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => return Ok(None),
                KeyCode::Enter => return Ok(Some(awake.clone())),
                code => select(code, &mut cursor, &mut awake),
            }
        }
    })();
    ratatui::restore();
    result
}

fn select(code: KeyCode, cursor: &mut usize, awake: &mut [bool]) {
    match code {
        KeyCode::Down | KeyCode::Char('j') => *cursor = (*cursor + 1).min(awake.len() - 1),
        KeyCode::Up | KeyCode::Char('k') => *cursor = cursor.saturating_sub(1),
        KeyCode::Char(' ') => awake[*cursor] = !awake[*cursor],
        KeyCode::Char('a') => {
            let thaw = !awake.contains(&true);
            awake.fill(thaw);
        }
        // ignored: unbound keys do nothing
        _ => {}
    }
}

pub fn changes<'a>(spaces: &'a [Space], awake: &[bool]) -> (Vec<&'a Space>, Vec<&'a Space>) {
    let pick = |live: bool| {
        spaces
            .iter()
            .zip(awake)
            .filter(|(space, &awake)| space.live == live && awake != live)
            .map(|(space, _)| space)
            .collect()
    };
    (pick(true), pick(false))
}

fn draw(frame: &mut Frame, spaces: &[Space], cursor: usize, awake: &[bool], screen: &Screen) {
    let full = frame.area();
    let width = full.width.saturating_sub(4).min(MAX_WIDTH);
    let area = Rect {
        x: full.x + (full.width - width) / 2,
        width,
        ..full.inner(Margin::new(0, 1))
    };

    let mut lines: Vec<Line> = Vec::new();
    let mut selected_end = 0;
    for (index, space) in spaces.iter().enumerate() {
        let frozen = !awake[index];
        let color = if frozen { ICE } else { SPACE_COLORS[index % SPACE_COLORS.len()] };
        let selected = index == cursor;
        let bar = Span::raw(if frozen { "│ " } else { "▌ " }).fg(color);
        space_lines(&mut lines, space, &bar, color, frozen, selected, width);
        if selected {
            selected_end = lines.len();
        }
    }

    let show_logo = area.height as usize >= LOGO.len() + 1 + 3 + lines.len() + 4;
    let [logo, question, list, footer] = Layout::vertical([
        Constraint::Length(if show_logo { LOGO.len() as u16 + 1 } else { 0 }),
        Constraint::Length(3),
        Constraint::Max(lines.len() as u16),
        Constraint::Length(4),
    ])
    .flex(Flex::Center)
    .areas(area);

    frame.render_widget(
        Paragraph::new(LOGO.iter().map(|row| Line::from(*row).fg(SUBTLE)).collect::<Vec<_>>()),
        logo,
    );
    frame.render_widget(
        Paragraph::new(vec![
            Line::from(screen.title).fg(TEXT).bold(),
            Line::from(screen.subtitle).fg(SUBTLE),
        ]),
        question,
    );
    let scroll = selected_end.saturating_sub(list.height as usize) as u16;
    frame.render_widget(Paragraph::new(lines).scroll((scroll, 0)), list);

    let key = |key: &'static str, what: &'static str| {
        vec![Span::raw(format!("{key:<6}")).fg(TEXT).bold(), Span::raw(format!("{what:<30}")).fg(SUBTLE)]
    };
    let footer_lines = vec![
        Line::default(),
        Line::from([key("enter", screen.enter), key("↑↓", "move")].concat()),
        Line::from([key("space", "freeze or thaw a space"), key("esc", screen.esc)].concat()),
        Line::from(key("a", "freeze or thaw them all")),
    ];
    frame.render_widget(Paragraph::new(footer_lines), footer);
}

fn space_lines(lines: &mut Vec<Line>, space: &Space, bar: &Span<'static>, color: Color, frozen: bool, selected: bool, width: u16) {
    lines.push(Line::from(vec![
        bar.clone(),
        if frozen { Span::raw("\u{f2dc} ").fg(ICE) } else { Span::raw("· ").fg(MUTED) },
        Span::raw(format!("{} ", space.icon)).fg(color),
        Span::raw("· ").fg(MUTED),
        Span::raw(space.label.clone()).fg(if selected { TEXT } else { color }).bold(),
    ]));
    let mut git = vec![bar.clone(), Span::raw(format!("  {}", space.branch)).fg(MUTED)];
    if space.ahead > 0 {
        git.push(Span::raw(format!(" ↑{}", space.ahead)).fg(color));
    }
    if space.behind > 0 {
        git.push(Span::raw(format!(" ↓{}", space.behind)).fg(LOVE));
    }
    if !space.branch.is_empty() {
        lines.push(Line::from(git));
    }
    for title in &space.titles {
        let room = (width as usize).saturating_sub(8);
        lines.push(Line::from(vec![
            bar.clone(),
            Span::raw(format!("    {}", crate::truncate(title, room))).fg(if selected { SUBTLE } else { MUTED }),
        ]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enter_touches_only_the_flipped_spaces() {
        let spaces = [("a", true), ("b", true), ("c", false), ("d", false)]
            .map(|(label, live)| Space { label: label.into(), live, ..Space::default() });
        let labels = |awake: [bool; 4]| {
            let (freeze, thaw) = changes(&spaces, &awake);
            let names = |spaces: Vec<&Space>| spaces.iter().map(|space| space.label.clone()).collect::<String>();
            (names(freeze), names(thaw))
        };
        assert_eq!(labels([true, true, false, false]), ("".into(), "".into()));
        assert_eq!(labels([true, false, true, false]), ("b".into(), "c".into()));
    }

    #[test]
    fn logo_fits_its_width() {
        assert!(LOGO.iter().all(|row| row.chars().count() <= 32));
    }
}
