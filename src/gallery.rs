//! The gallery: every form and expression, and a stage where the avatar moves for real.
//!
//! It starts no container and makes no model calls, so looking at a sprite change is instant.

use std::time::Duration;

use anyhow::Result;
use crossterm::event::{Event, EventStream, KeyCode, KeyEventKind};
use futures_util::StreamExt;
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
};

use crate::{
    sprite::{draw_form, sprite_style, Avatar, Mood},
    sprites::{self, SpriteSet, MOODS, OVERLAYS},
};

const LINES: [&str; 5] = [
    "oh. you're awake.",
    "that works, but you typed it the long way round. there is a shorter road.",
    "don't look in /var/tmp.",
    "you keep reaching for find. interesting.",
    "nicely done. i moved something while you were busy; see if you can tell me what, \
     and how you would have noticed without being told.",
];
const SHEET_KEYS: &str = " tab stage   up/down scroll   r reload file   q quit";
const STAGE_KEYS: &str = " tab sheet  s say  m mood  f form  g grow  e restart  t think  o text  c cursor  r reload  q";

fn text(buf: &mut Buffer, x: u16, y: u16, text: &str, style: Style) {
    let area = buf.area;
    if y < area.bottom() && x < area.right() {
        buf.set_stringn(x, y, text, (area.right() - x) as usize, style);
    }
}

/// Fake shell output for the stage, one string per screen row; the last is the prompt row.
fn backdrop(area: Rect, cursor_at_bottom: bool, long_lines: bool) -> Vec<String> {
    let names = ["notes.txt", "todo", "logs", "old-backups", "readme", ".cache", "bin", "letters"];
    let rows = if cursor_at_bottom { area.height.saturating_sub(1) } else { 4.min(area.height) };
    let mut lines: Vec<String> = (0..rows as usize)
        .map(|i| {
            let mut line = format!(
                "-rw-r--r-- 1 player player {:>5} Dec {:>2} 09:{:02} {}",
                137 * (i + 3) % 9001,
                i % 28 + 1,
                i * 7 % 60,
                names[i % names.len()]
            );
            if long_lines {
                while line.chars().count() + 12 < area.width as usize {
                    line.push_str("  ");
                    line.push_str(names[(i + line.len()) % names.len()]);
                }
            }
            line
        })
        .collect();
    lines.push("player@outpost:~$ ".to_string());
    lines
}

fn draw_sheet(buf: &mut Buffer, area: Rect, set: &SpriteSet, tick: u64, scroll: u16) {
    let dim = Style::new().fg(Color::DarkGray);
    let mut y = 1i32 - scroll as i32;
    for (index, form) in set.forms.iter().enumerate() {
        let grows = set.growth.iter().find(|(f, _)| *f == index);
        let note = match grows {
            Some((_, 0)) => "her first form, before she has spoken".to_string(),
            Some((_, after)) => format!("from line {after} of hers"),
            None => "candidate, not in [growth]".to_string(),
        };
        let title = format!("{}  {}x{}  {note}", form.name, form.width, form.height);
        if y >= 0 {
            text(buf, 2, y as u16, &title, Style::new().add_modifier(Modifier::BOLD));
        }
        let column = form.width.max(9) + 3;
        let faces = MOODS.iter().map(|mood| (*mood, None));
        let faces = faces.chain(OVERLAYS.iter().map(|overlay| ("neutral", Some(*overlay))));
        for (i, (mood, overlay)) in faces.enumerate() {
            let x = 2 + i as u16 * column;
            let top = y + 2;
            let look = set.look(mood, overlay);
            if top >= 0 && x + form.width <= area.width {
                draw_form(buf, area, form, look, tick, x, top as u16, sprite_style(look.tint));
                let label = top + form.height as i32;
                text(buf, x, label as u16, overlay.unwrap_or(mood), dim);
            }
        }
        y += form.height as i32 + 5;
    }
}

pub async fn run(terminal: &mut ratatui::DefaultTerminal) -> Result<()> {
    let (set, mut source) = sprites::load()?;
    let mut avatar = Avatar::new(set);
    let mut on_stage = false;
    let mut scroll = 0u16;
    let mut tick = 0u64;
    let (mut mood, mut line, mut pinned) = (0usize, 0usize, None::<usize>);
    let (mut cursor_at_bottom, mut long_lines, mut thinking) = (true, false, false);
    let mut status = format!("sprites: {source}");

    let mut events = EventStream::new();
    let mut timer = tokio::time::interval(Duration::from_millis(50));
    timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    loop {
        let size = terminal.size()?;
        let stage = Rect::new(0, 0, size.width, size.height.saturating_sub(2));
        tokio::select! {
            Some(Ok(event)) = events.next() => {
                let Event::Key(key) = event else { continue };
                if key.kind == KeyEventKind::Release {
                    continue;
                }
                match key.code {
                    KeyCode::Char('q') | KeyCode::Esc | KeyCode::F(12) => return Ok(()),
                    KeyCode::Tab => on_stage = !on_stage,
                    KeyCode::Up => scroll = scroll.saturating_sub(3),
                    KeyCode::Down => scroll += 3,
                    KeyCode::Char('r') => match sprites::load() {
                        Ok((set, from)) => {
                            avatar.replace_sprites(set);
                            source = from;
                            status = format!("reloaded {source}");
                        }
                        Err(error) => status = format!("not reloaded: {error:#}"),
                    },
                    KeyCode::Char('s') => {
                        avatar.say(LINES[line % LINES.len()], Mood::ALL[mood], stage);
                        line += 1;
                    }
                    KeyCode::Char('m') => {
                        mood = (mood + 1) % Mood::ALL.len();
                        status = format!("next line will be {}", Mood::ALL[mood].name());
                    }
                    KeyCode::Char('f') => {
                        let next = pinned.map_or(0, |form| (form + 1) % avatar.sprites().forms.len());
                        pinned = Some(next);
                        avatar.pin_form(pinned);
                        avatar.appear(stage);
                        status = format!("form held at {}; g lets her grow again", avatar.form().name);
                    }
                    KeyCode::Char('g') => {
                        pinned = None;
                        avatar.pin_form(None);
                        status = "growing with each line, as in the game".to_string();
                    }
                    KeyCode::Char('e') => {
                        avatar.reset();
                        avatar.set_thinking(thinking);
                        status = "session restarted: s for her first words, t for the first flicker".to_string();
                    }
                    KeyCode::Char('t') => {
                        thinking = !thinking;
                        avatar.appear(stage);
                        avatar.set_thinking(thinking);
                    }
                    KeyCode::Char('o') => long_lines = !long_lines,
                    KeyCode::Char('c') => cursor_at_bottom = !cursor_at_bottom,
                    _ => {}
                }
            }
            _ = timer.tick() => {
                tick += 1;
                let lines = backdrop(stage, cursor_at_bottom, long_lines);
                let cursor_row = lines.len() as u16 - 1;
                let occupied = |column: u16, row: u16| {
                    let line = lines.get(row as usize);
                    line.and_then(|l| l.chars().nth(column as usize)).is_some_and(|c| c != ' ')
                };
                avatar.update(stage, cursor_row, &occupied);
                terminal.draw(|frame| {
                    let area = frame.area();
                    let buf = frame.buffer_mut();
                    if on_stage {
                        for (row, line) in lines.iter().enumerate() {
                            text(buf, 0, row as u16, line, Style::new());
                        }
                        avatar.render(buf, stage);
                    } else {
                        draw_sheet(buf, stage, avatar.sprites(), tick, scroll);
                    }
                    let state = format!(" {status}   [{:?}, {}]", avatar.state(), avatar.form().name);
                    text(buf, 0, area.height.saturating_sub(2), &state, Style::new().fg(Color::Yellow));
                    let keys = if on_stage { STAGE_KEYS } else { SHEET_KEYS };
                    text(buf, 0, area.height.saturating_sub(1), keys, Style::new().fg(Color::DarkGray));
                    if on_stage {
                        frame.set_cursor_position((18, cursor_row));
                    }
                })?;
            }
        }
    }
}
