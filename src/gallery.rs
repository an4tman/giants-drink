//! The gallery: every form and expression, and a stage where the avatar moves for real.
//!
//! It starts no container and makes no model calls, so looking at a sprite change is instant.
//! `p` writes the screen as a cell dump that `tools/cells_to_png.py` turns into a picture,
//! and `cargo test snapshots -- --ignored` writes a set of such dumps without a terminal.

use std::{fmt::Write as _, time::Duration};

use anyhow::Result;
use crossterm::event::{Event, EventStream, KeyCode, KeyEventKind};
use futures_util::StreamExt;
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
};

use crate::{
    sprite::{Avatar, Mood, draw_image},
    sprites::{self, MOODS, OVERLAYS, SpriteSet},
};

pub const LINES: [&str; 6] = [
    "oh. you're awake.",
    "that works, but you typed it the long way round. `ls | wc -l` is the short road.",
    "don't look in `/var/tmp`. i mean it. mostly.",
    "you keep reaching for `find`. interesting.",
    "nicely done. i moved something while you were busy; `diff` could tell you what, if you knew where to look.",
    "try `grep -r me /etc 2>/dev/null` and pretend you aren't curious.",
];
const SHEET_KEYS: &str = " tab stage   up/down scroll   r reload file   p snapshot   q quit";
const STAGE_KEYS: &str = " tab sheet  s say  m mood  f form  g grow  e restart  t think  d deep  o text  c cursor  r reload  p snap  q";

fn text(buf: &mut Buffer, x: u16, y: u16, text: &str, style: Style) {
    let area = buf.area;
    if y < area.bottom() && x < area.right() {
        buf.set_stringn(x, y, text, (area.right() - x) as usize, style);
    }
}

/// Fake shell output for the stage, one string per screen row; the last is the prompt row.
pub fn backdrop(area: Rect, cursor_at_bottom: bool, long_lines: bool) -> Vec<String> {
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

/// Paint backdrop lines as plain terminal text, with directory names in blue as `ls` would.
pub fn draw_backdrop(buf: &mut Buffer, lines: &[String]) {
    for (row, line) in lines.iter().enumerate() {
        text(buf, 0, row as u16, line, Style::new());
        for dir in ["logs", "old-backups", "bin", ".cache"] {
            for (at, _) in line.match_indices(dir) {
                text(buf, at as u16, row as u16, dir, Style::new().fg(Color::Blue).add_modifier(Modifier::BOLD));
            }
        }
    }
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
        let rows = form.height.div_ceil(2);
        let title = format!("{}  {}x{} pixels, {}x{} cells  {note}", form.name, form.width, form.height, form.width, rows);
        if y >= 0 {
            text(buf, 2, y as u16, &title, Style::new().add_modifier(Modifier::BOLD));
        }
        let column = form.width.max(9) + 3;
        let faces = MOODS.iter().map(|mood| (*mood, None));
        let faces = faces.chain(OVERLAYS.iter().map(|overlay| ("neutral", Some(*overlay))));
        for (i, (mood, overlay)) in faces.enumerate() {
            let x = 2 + i as u16 * column;
            let top = y + 2;
            if x + form.width <= area.width {
                let picture = set.picture(form, tick, mood, overlay);
                draw_image(buf, area, &picture, x as i32, top * 2);
                let label = top + rows as i32;
                if label >= 0 {
                    text(buf, x, label as u16, overlay.unwrap_or(mood), dim);
                }
            }
        }
        y += rows as i32 + 4;
    }
}

fn resolve(color: Color, fallback: (u8, u8, u8)) -> (u8, u8, u8) {
    const BASE: [(u8, u8, u8); 16] = [
        (0, 0, 0),
        (205, 49, 49),
        (13, 188, 121),
        (229, 229, 16),
        (59, 142, 234),
        (188, 63, 188),
        (17, 168, 205),
        (229, 229, 229),
        (102, 102, 102),
        (241, 76, 76),
        (35, 209, 139),
        (245, 245, 67),
        (59, 142, 234),
        (214, 112, 214),
        (41, 184, 219),
        (255, 255, 255),
    ];
    let index = match color {
        Color::Reset => return fallback,
        Color::Rgb(r, g, b) => return (r, g, b),
        Color::Indexed(i) => i,
        Color::Black => 0,
        Color::Red => 1,
        Color::Green => 2,
        Color::Yellow => 3,
        Color::Blue => 4,
        Color::Magenta => 5,
        Color::Cyan => 6,
        Color::Gray => 7,
        Color::DarkGray => 8,
        Color::LightRed => 9,
        Color::LightGreen => 10,
        Color::LightYellow => 11,
        Color::LightBlue => 12,
        Color::LightMagenta => 13,
        Color::LightCyan => 14,
        Color::White => 15,
    };
    match index {
        0..=15 => BASE[index as usize],
        16..=231 => {
            let level = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
            let i = index - 16;
            (level(i / 36), level(i / 6 % 6), level(i % 6))
        }
        _ => {
            let v = 8 + (index - 232) * 10;
            (v, v, v)
        }
    }
}

/// The screen as text, one cell per line: `fg bg flags symbol`, colours as hex, with a
/// dark terminal's defaults filled in and reversed cells already swapped.
pub fn dump(buf: &Buffer) -> String {
    let area = buf.area;
    let mut out = format!("{} {}\n", area.width, area.height);
    for y in area.top()..area.bottom() {
        for x in area.left()..area.right() {
            let cell = buf.cell((x, y)).expect("inside the buffer");
            let mut fg = resolve(cell.fg, (204, 204, 204));
            let mut bg = resolve(cell.bg, (16, 18, 22));
            if cell.modifier.contains(Modifier::REVERSED) {
                std::mem::swap(&mut fg, &mut bg);
            }
            let bold = if cell.modifier.contains(Modifier::BOLD) { "b" } else { "-" };
            let symbol = if cell.symbol().is_empty() { " " } else { cell.symbol() };
            let hex = |(r, g, b): (u8, u8, u8)| format!("{r:02x}{g:02x}{b:02x}");
            let _ = writeln!(out, "{} {} {bold} {symbol}", hex(fg), hex(bg));
        }
    }
    out
}

pub async fn run(terminal: &mut ratatui::DefaultTerminal) -> Result<()> {
    let (set, mut source) = sprites::load()?;
    let mut avatar = Avatar::new(set);
    let mut on_stage = false;
    let mut scroll = 0u16;
    let mut tick = 0u64;
    let (mut mood, mut line, mut pinned) = (0usize, 0usize, None::<usize>);
    let (mut cursor_at_bottom, mut long_lines, mut thinking, mut deep) = (true, false, false, false);
    let mut status = format!("sprites: {source}");
    let mut snapshot = false;
    let mut snapshots = 0;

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
                // The keys that act on her only show anything on the stage, so they go there.
                if matches!(key.code, KeyCode::Char('s' | 'm' | 'f' | 'g' | 'e' | 't' | 'd' | 'o' | 'c')) {
                    on_stage = true;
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
                        status = format!("her next line will be {}: press s to hear it", Mood::ALL[mood].name());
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
                        avatar.set_deep(deep);
                        status = "session restarted: s for her first words, t for the first flicker".to_string();
                    }
                    KeyCode::Char('t') => {
                        thinking = !thinking;
                        avatar.appear(stage);
                        avatar.set_thinking(thinking);
                    }
                    KeyCode::Char('d') => {
                        deep = !deep;
                        avatar.appear(stage);
                        avatar.set_thinking(thinking);
                        avatar.set_deep(deep);
                    }
                    KeyCode::Char('o') => long_lines = !long_lines,
                    KeyCode::Char('c') => cursor_at_bottom = !cursor_at_bottom,
                    KeyCode::Char('p') => snapshot = true,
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
                let mut dumped = None;
                terminal.draw(|frame| {
                    let area = frame.area();
                    let buf = frame.buffer_mut();
                    if on_stage {
                        draw_backdrop(buf, &lines);
                        avatar.render(buf, stage);
                    } else {
                        draw_sheet(buf, stage, avatar.sprites(), tick, scroll);
                    }
                    if snapshot {
                        dumped = Some(dump(buf));
                    }
                    let state = format!(" {status}   [{:?}, {}]", avatar.state(), avatar.form().name);
                    text(buf, 0, area.height.saturating_sub(2), &state, Style::new().fg(Color::Yellow));
                    let keys = if on_stage { STAGE_KEYS } else { SHEET_KEYS };
                    text(buf, 0, area.height.saturating_sub(1), keys, Style::new().fg(Color::DarkGray));
                    if on_stage {
                        frame.set_cursor_position((18, cursor_row));
                    }
                })?;
                if let Some(cells) = dumped {
                    snapshot = false;
                    snapshots += 1;
                    let path = std::env::temp_dir().join(format!("giants-drink-gallery-{snapshots}.cells"));
                    status = match std::fs::write(&path, cells) {
                        Ok(()) => format!("wrote {}", path.display()),
                        Err(error) => format!("snapshot failed: {error}"),
                    };
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sprite::{Tail, draw_bubble, wrap};

    fn set() -> SpriteSet {
        // `GIANTS_DRINK_SPRITES` picks another file, so a candidate can be snapshotted too.
        sprites::load().unwrap().0
    }

    /// A screen full of shell output, with a highlighted bar like `less` shows.
    fn shell_screen(area: Rect) -> Buffer {
        let mut buf = Buffer::empty(area);
        draw_backdrop(&mut buf, &backdrop(area, true, true));
        let bar = Style::new().add_modifier(Modifier::REVERSED);
        text(&mut buf, 0, 5, &format!("{:width$}", " notes.txt (END) ", width = area.width as usize), bar);
        buf
    }

    #[test]
    fn dump_resolves_colours_and_reversal() {
        let mut buf = Buffer::empty(Rect::new(0, 0, 2, 1));
        buf.cell_mut((0, 0)).unwrap().set_char('x').set_style(Style::new().fg(Color::Rgb(1, 2, 3)));
        buf.cell_mut((1, 0)).unwrap().set_char('y').set_style(Style::new().add_modifier(Modifier::REVERSED));
        assert_eq!(dump(&buf), "2 1\n010203 101216 - x\n101216 cccccc - y\n");
    }

    /// Writes cell dumps of the sheet, the growth stages and the bubble in every mood to
    /// `GIANTS_DRINK_SNAPSHOTS` (default `target/snapshots`). Turn them into pictures with
    /// `python3 tools/cells_to_png.py target/snapshots/*.cells`.
    #[test]
    #[ignore]
    fn snapshots() {
        let dir = std::env::var("GIANTS_DRINK_SNAPSHOTS").unwrap_or_else(|_| "target/snapshots".into());
        std::fs::create_dir_all(&dir).unwrap();
        let save = |name: &str, buf: &Buffer| std::fs::write(format!("{dir}/{name}.cells"), dump(buf)).unwrap();
        let set = set();

        // The sheet, tall enough for every form.
        let height = set.forms.iter().map(|f| f.height.div_ceil(2) + 4).sum::<u16>() + 2;
        let area = Rect::new(0, 0, 176, height);
        let mut buf = Buffer::empty(area);
        draw_sheet(&mut buf, area, &set, 0, 0);
        save("sheet", &buf);

        // Each growth stage, and each candidate, over shell output in two animation frames.
        let area = Rect::new(0, 0, 100, 24);
        let wide = Rect::new(0, 0, 150, 24);
        let mut buf = shell_screen(wide);
        let mut x = 2;
        for form in &set.forms {
            for (row, tick) in [(1, 0), (12, form.ticks)] {
                let picture = set.picture(form, tick, "neutral", None);
                draw_image(&mut buf, wide, &picture, x, row * 2 + 1);
            }
            text(&mut buf, x as u16, 22, &form.name, Style::new().fg(Color::Yellow));
            x += form.width as i32 + 4;
        }
        save("growth", &buf);

        // Every mood and overlay on the full form, over text, at whole and half rows.
        let full = set.forms.iter().find(|f| f.name == "full").unwrap();
        let mut buf = shell_screen(wide);
        let faces = MOODS.iter().map(|m| (*m, None)).chain(OVERLAYS.iter().map(|o| ("neutral", Some(*o))));
        for (i, (mood, overlay)) in faces.enumerate() {
            let x = 2 + i as i32 * (full.width as i32 + 1);
            draw_image(&mut buf, wide, &set.picture(full, 0, mood, overlay), x, 2 + (i as i32 % 2));
            text(&mut buf, x as u16, 13, overlay.unwrap_or(mood), Style::new().fg(Color::Yellow));
        }
        save("moods", &buf);

        // The avatar speaking each mood's line, from her real speaking spot.
        for (i, mood) in Mood::ALL.iter().enumerate() {
            let mut avatar = Avatar::new(set.clone());
            avatar.pin_form(set.forms.iter().position(|f| f.name == "full"));
            avatar.appear(area);
            let lines = backdrop(area, true, true);
            let occupied = |c: u16, r: u16| lines.get(r as usize).and_then(|l| l.chars().nth(c as usize)).is_some_and(|c| c != ' ');
            avatar.say("warming up", Mood::Neutral, area);
            for _ in 0..400 {
                avatar.update(area, 23, &occupied);
            }
            avatar.say(LINES[(i + 1) % LINES.len()], *mood, area);
            for _ in 0..120 {
                avatar.update(area, 23, &occupied);
            }
            let mut buf = shell_screen(area);
            avatar.render(&mut buf, area);
            save(&format!("speak-{}", mood.name()), &buf);
        }

        // Deep thought alone, with a turn's thinking, and while she speaks.
        let mut buf = shell_screen(area);
        for (i, ticks) in [0, 9].into_iter().enumerate() {
            let mut avatar = Avatar::new(set.clone());
            avatar.pin_form(set.forms.iter().position(|f| f.name == "full"));
            let part = Rect::new(i as u16 * 30, 0, 40, 24);
            avatar.appear(part);
            avatar.set_thinking(i == 1);
            avatar.set_deep(true);
            for _ in 0..200 + ticks {
                avatar.update(part, 23, &|_, _| false);
            }
            avatar.render(&mut buf, part);
        }
        save("deep", &buf);
        let mut avatar = Avatar::new(set.clone());
        avatar.pin_form(set.forms.iter().position(|f| f.name == "full"));
        avatar.appear(area);
        avatar.set_deep(true);
        avatar.say("warming up", Mood::Neutral, area);
        for _ in 0..400 {
            avatar.update(area, 23, &|_, _| false);
        }
        avatar.say(LINES[1], Mood::Amused, area);
        for _ in 0..120 {
            avatar.update(area, 23, &|_, _| false);
        }
        let mut buf = shell_screen(area);
        avatar.render(&mut buf, area);
        save("deep-speaking", &buf);

        // Bubbles alone over text, to judge the frame and the code style.
        let mut buf = shell_screen(area);
        let mut y = 1;
        for (i, line) in LINES.iter().enumerate().skip(1) {
            let lines = wrap(line, 40);
            let tint = set.tint(Mood::ALL[i % 5].name(), None);
            let (x, tail) = if i % 2 == 0 { (4, Tail::Left(0)) } else { (54, Tail::Right(1)) };
            draw_bubble(&mut buf, area, (x, y), &lines, usize::MAX, tint, Some(tail));
            y += lines.len() as u16 + 1;
        }
        save("bubbles", &buf);
    }
}
