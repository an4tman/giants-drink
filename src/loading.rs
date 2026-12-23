//! The screen shown while a run's scene is written and built.
//!
//! Three layers, drawn in this order so that text always wins:
//! - motes of static drifting in a slow spiral towards the place where Jane's spark will
//!   appear once the game starts, with her jewel pulsing there;
//! - the connection being made, in the top left;
//! - a kernel-log of what is being done to the machine, in the bottom left, one line every
//!   few seconds for as long as the wait lasts.
//!
//! Everything is a pure function of the time elapsed and a seed, so a frame can be drawn,
//! tested and previewed (`giants-drink loading`) without a model call.

use std::time::Duration;

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
};

type Rgb = (u8, u8, u8);

/// Where the motes gather: the same spot as Jane's home in `sprite.rs`.
const HOME: (f32, f32) = (0.75, 0.25);

// Her colours, from the sprite palette: deep to light blue for the static, mint for the jewel.
const DEEP: Rgb = (0x1c, 0x34, 0x66);
const LIGHT: Rgb = (0x7f, 0xdf, 0xf0);
const MINT: Rgb = (0xb2, 0xff, 0xd9);
const SEA: Rgb = (0x4f, 0xc7, 0x9a);
const WHITE: Rgb = (0xff, 0xff, 0xff);
const INK: Rgb = (0xc8, 0xcc, 0xd8);
const FAINT: Rgb = (0x5a, 0x60, 0x78);

/// Milliseconds before the log starts, and between its lines.
pub const LOG_STARTS: u64 = 2000;
const LOG_EVERY: u64 = 2600;
/// How long the log waits for lines written for this run before it uses its own.
pub const LINES_WAIT: u64 = 8000;

/// The lines a log is made of, and when it began. Fixed once chosen, so that a line already
/// on the screen never changes.
#[derive(Clone, Copy)]
pub struct Lines<'a> {
    /// Milliseconds since the screen came up.
    pub starts: u64,
    pub lines: &'a [String],
}

/// The screen's own lines, as owned strings.
pub fn stock_lines() -> Vec<String> {
    WORK.iter().map(|line| line.to_string()).collect()
}

/// What is being done while the player waits. Each line is true of every scene: they say
/// what kind of work is going on, never what the player will find. This list is the fallback:
/// a run normally shows lines written for it by the small model (see `Lines`).
pub const WORK: [&str; 22] = [
    "choosing what went wrong here",
    "inventing a history for this machine",
    "deciding who used to work here",
    "aging the log files",
    "backdating a few things",
    "misfiling something important",
    "hiding something in plain sight",
    "rehearsing an innocent expression",
    "putting everything back almost where it was",
    "checking that none of this is a puzzle (yet)",
    "removing the instructions",
    "leaving fingerprints",
    "sweeping up, badly",
    "making it look like nobody was here",
    "making it look like somebody was",
    "wearing down the home row",
    "agreeing on a story",
    "getting the details slightly wrong, on purpose",
    "letting the dust settle",
    "consulting the manual; ignoring it",
    "filing the serial numbers off",
    "not writing any of this down",
];

/// The same for a machine that is started again: there is nothing to write, only to wake.
pub const WAKING: [&str; 10] = [
    "finding the switch",
    "letting the disks spin up",
    "checking that everything is where it was left",
    "blowing off the dust",
    "working out how long it has been",
    "looking for what was running",
    "not asking where you went",
    "putting the clock right, more or less",
    "waking what was asleep",
    "acting as if nothing had happened",
];

/// How a finished line is signed off. Mostly plain, now and then less sure of itself.
const VERDICTS: [&str; 12] =
    ["ok", "ok", "ok", "ok", "ok", "ok", "ok", "done", "done", "fine", "ok, probably", "good enough"];

fn rgb((r, g, b): Rgb) -> Color {
    Color::Rgb(r, g, b)
}

fn mix(from: Rgb, to: Rgb, t: f32) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    let part = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
    (part(from.0, to.0), part(from.1, to.1), part(from.2, to.2))
}

/// A well-mixed number from two inputs; the same inputs always give the same number.
fn hash(a: u64, b: u64) -> u64 {
    let mut x = a.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ b.wrapping_add(0x7f4a_7c15_9e37_79b9);
    x ^= x >> 30;
    x = x.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

/// The same, as a fraction from 0 up to (not including) 1.
fn unit(a: u64, b: u64) -> f32 {
    (hash(a, b) >> 40) as f32 / (1u64 << 24) as f32
}

/// One line of the log.
#[derive(Debug, PartialEq)]
pub struct Entry {
    /// When it began, in milliseconds since the screen came up.
    pub at: u64,
    pub text: String,
    /// The sign-off, once the next line has begun.
    pub verdict: Option<&'static str>,
}

/// The log as it stands `millis` after the screen came up. `building` is when the scene was
/// finished and the machine began to be built, if it has been.
pub fn log(millis: u64, seed: u64, building: Option<u64>, source: Option<Lines>) -> Vec<Entry> {
    let mut entries = Vec::new();
    let (starts, work) = match source {
        Some(source) if !source.lines.is_empty() => (source.starts, source.lines),
        // No lines chosen yet: nothing to say but the hand-off below.
        _ => (u64::MAX, &[][..]),
    };
    let writing_ends = building.unwrap_or(u64::MAX);
    let mut at = starts;
    let mut step = 0u64;
    while at <= millis && at < writing_ends {
        // A different order each run, and no line twice until all have been used.
        let lap = step / work.len() as u64;
        let mut order: Vec<usize> = (0..work.len()).collect();
        order.sort_by_key(|i| hash(seed ^ lap, *i as u64));
        let text = &work[order[(step % work.len() as u64) as usize]];
        entries.push(Entry { at, text: text.clone(), verdict: None });
        // Say so, once, when the wait has become long.
        if step == 22 {
            entries.push(Entry { at, text: "this is taking longer than usual. still working".into(), verdict: None });
        }
        at += LOG_EVERY;
        step += 1;
    }
    if let Some(built) = building.filter(|built| *built <= millis) {
        entries.push(Entry { at: built, text: "scene written. building the machine".into(), verdict: None });
    }
    // Every line but the last has been signed off.
    let last = entries.len().saturating_sub(1);
    for (index, entry) in entries.iter_mut().enumerate() {
        if index < last {
            entry.verdict = Some(VERDICTS[(hash(seed, entry.at) % VERDICTS.len() as u64) as usize]);
        }
    }
    entries
}

fn put(buf: &mut Buffer, area: Rect, x: i32, y: i32, glyph: char, style: Style) {
    if x < 0 || y < 0 || x >= area.width as i32 || y >= area.height as i32 {
        return;
    }
    if let Some(cell) = buf.cell_mut((area.x + x as u16, area.y + y as u16)) {
        cell.set_char(glyph);
        cell.set_style(style);
    }
}

fn text(buf: &mut Buffer, area: Rect, x: u16, y: u16, line: &str, style: Style) {
    if y < area.height && x < area.width {
        buf.set_stringn(area.x + x, area.y + y, line, (area.width - x) as usize, style);
    }
}

/// Clears a row from its left edge to `to`, so that no mote sits among the words.
fn clear(buf: &mut Buffer, area: Rect, y: u16, to: u16) {
    for x in 0..to.min(area.width) {
        if y < area.height {
            if let Some(cell) = buf.cell_mut((area.x + x, area.y + y)) {
                cell.reset();
            }
        }
    }
}

/// The static: motes that start at the edges and spiral in to the jewel, brightening.
fn motes(buf: &mut Buffer, area: Rect, millis: u64, seed: u64, centre: (f32, f32), building: Option<u64>) {
    let (cx, cy) = centre;
    // Far enough to reach the furthest corner. A cell is twice as tall as wide, so distances
    // are measured in rows and columns count for half.
    let reach = {
        let dx = cx.max(area.width as f32 - cx) / 2.0;
        let dy = cy.max(area.height as f32 - cy);
        (dx * dx + dy * dy).sqrt() + 2.0
    };
    // Most of a wide spiral is off the screen, so there are more motes than will show.
    let count = ((area.width as u64 * area.height as u64) / 11).clamp(40, 900);
    // Once the scene is written they fall in three times as fast.
    let hurried = building.map_or(0, |built| millis.saturating_sub(built) * 2);
    let seconds = (millis + hurried) as f32 / 1000.0;
    for mote in 0..count {
        // They arrive over the first few seconds, not all at once.
        if (millis as f32 / 1000.0) < unit(seed, mote * 4 + 3) * 5.0 {
            continue;
        }
        let life = 6.0 + unit(seed, mote * 4) * 7.0;
        let t = ((seconds + unit(seed, mote * 4 + 1) * life) % life) / life;
        // Slow at the edge, quick at the end, turning as it falls in.
        let radius = reach * (1.0 - t * t);
        let angle = unit(seed, mote * 4 + 2) * std::f32::consts::TAU + t * 2.2;
        let x = (cx + radius * angle.cos() * 2.0).round() as i32;
        let y = (cy + radius * angle.sin()).round() as i32;
        if radius < 2.5 {
            continue; // The jewel's own cells.
        }
        // Faint specks far out, brighter and heavier as they close in.
        let near = 1.0 - (radius / reach).min(1.0);
        let glyph = match near {
            n if n < 0.45 => '.',
            n if n < 0.75 => '·',
            n if n < 0.88 => '+',
            _ => '*',
        };
        put(buf, area, x, y, glyph, Style::default().fg(rgb(mix(DEEP, LIGHT, near * near))));
    }
}

/// Jane's jewel, as in her spark form: five pixels across, drawn two to a cell and pulsing.
fn jewel(buf: &mut Buffer, area: Rect, millis: u64, centre: (f32, f32)) {
    const ROWS: [&str; 5] = ["..s..", ".scs.", "scwCs", ".sCs.", "..s.."];
    let pulse = ((millis as f32 / 1000.0 * 2.4).sin() + 1.0) / 2.0;
    // It kindles: nothing, then the core, then the whole of it.
    let lit = ((millis as f32 - 1100.0) / 1500.0).clamp(0.0, 1.0);
    if lit == 0.0 {
        return;
    }
    let colour = |row: usize, col: usize| -> Option<Rgb> {
        let pixel = ROWS.get(row)?.as_bytes()[col];
        let full = match pixel {
            b'w' => WHITE,
            b'c' => MINT,
            b'C' => SEA,
            // The halo breathes; it is the part that shows the pulse.
            b's' if lit > 0.6 => mix((0x0b, 0x12, 0x2a), (0x2b, 0x55, 0x90), pulse),
            _ => return None,
        };
        Some(mix((0, 0, 0), full, 0.35 + 0.65 * lit * (0.75 + 0.25 * pulse)))
    };
    let (left, top) = (centre.0.round() as i32 - 2, centre.1.round() as i32 - 1);
    for cell_row in 0..3usize {
        for col in 0..5usize {
            let (upper, lower) = (colour(cell_row * 2, col), colour(cell_row * 2 + 1, col));
            let style = match (upper, lower) {
                (None, None) => continue,
                (Some(upper), Some(lower)) => Style::default().fg(rgb(upper)).bg(rgb(lower)),
                (Some(only), None) | (None, Some(only)) => Style::default().fg(rgb(only)),
            };
            let glyph = if upper.is_some() { '▀' } else { '▄' };
            put(buf, area, left + col as i32, top + cell_row as i32, glyph, style);
        }
    }
}

/// The connection being made, a line at a time.
fn connection(buf: &mut Buffer, area: Rect, millis: u64) {
    const SCRIPT: [(u64, &str); 3] =
        [(0, "Trying 0.0.0.0..."), (700, "Connected."), (1100, "Escape character is '^]'.")];
    for (row, (at, line)) in SCRIPT.iter().enumerate() {
        if millis >= *at {
            clear(buf, area, row as u16, line.len() as u16 + 2);
            text(buf, area, 0, row as u16, line, Style::default().fg(rgb(INK)));
        }
    }
}

/// The log, newest line at the bottom and typing itself out; older lines fade as they rise.
fn log_lines(buf: &mut Buffer, area: Rect, millis: u64, seed: u64, building: Option<u64>, source: Option<Lines>) {
    let entries = log(millis, seed, building, source);
    // Leave the connection lines and a gap above, and a clear row below.
    let room = (area.height.saturating_sub(6) as usize).min(7);
    let shown = &entries[entries.len().saturating_sub(room)..];
    let bottom = area.height.saturating_sub(2);
    for (age, entry) in shown.iter().rev().enumerate() {
        let Some(row) = bottom.checked_sub(age as u16) else { break };
        let newest = age == 0;
        let fade = 1.0 - (age as f32 / room.max(1) as f32);
        let ink = if newest { INK } else { mix((0x1e, 0x22, 0x30), FAINT, fade) };
        let stamp = format!("[{:>4}.{:03}] ", entry.at / 1000, entry.at % 1000);
        let width = entry.text.chars().count() + entry.verdict.map_or(1, |verdict| verdict.len() + 4);
        clear(buf, area, row, (1 + stamp.len() + width + 2) as u16);
        text(buf, area, 1, row, &stamp, Style::default().fg(rgb(mix((0x1e, 0x22, 0x30), FAINT, fade))));
        // The newest line is typed, about 45 characters a second.
        let typed = ((millis.saturating_sub(entry.at)) * 45 / 1000) as usize;
        let line: String = entry.text.chars().take(if newest { typed } else { usize::MAX }).collect();
        let x = 1 + stamp.len() as u16;
        text(buf, area, x, row, &line, Style::default().fg(rgb(ink)));
        let after = x + line.chars().count() as u16;
        match entry.verdict {
            Some(verdict) => {
                text(buf, area, after, row, &format!(" .. {verdict}"), Style::default().fg(rgb(mix((0x1e, 0x22, 0x30), SEA, fade * 0.7))));
            }
            // A block cursor on the line being written, blinking once it has caught up.
            None if typed < entry.text.chars().count() || millis / 450 % 2 == 0 => {
                text(buf, area, after, row, "█", Style::default().fg(rgb(MINT)));
            }
            None => {}
        }
    }
    // How long it has been, and the way out, in the bottom right.
    let clock = format!("{}:{:02}  F12 quits ", millis / 60_000, millis / 1000 % 60);
    let x = area.width.saturating_sub(clock.len() as u16);
    text(buf, area, x, area.height.saturating_sub(1), &clock, Style::default().fg(rgb(FAINT)).add_modifier(Modifier::DIM));
}

/// One frame. `source` is the log's lines, once they have been chosen. `building` is the time, since the screen came up, at which the scene was
/// finished and the machine began to be built.
pub fn draw(buf: &mut Buffer, area: Rect, elapsed: Duration, seed: u64, building: Option<Duration>, source: Option<Lines>) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let millis = elapsed.as_millis() as u64;
    let centre = (area.width as f32 * HOME.0, area.height as f32 * HOME.1);
    // On a very small screen the static would only be noise over the text.
    if area.width >= 40 && area.height >= 12 {
        motes(buf, area, millis, seed, centre, building.map(|at| at.as_millis() as u64));
        jewel(buf, area, millis, centre);
    }
    connection(buf, area, millis);
    if area.height >= 6 {
        log_lines(buf, area, millis, seed, building.map(|at| at.as_millis() as u64), source);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(width: u16, height: u16, millis: u64, building: Option<u64>) -> Vec<String> {
        let area = Rect::new(0, 0, width, height);
        let mut buf = Buffer::empty(area);
        let stock = stock_lines();
        let source = Some(Lines { starts: LOG_STARTS, lines: &stock });
        draw(&mut buf, area, Duration::from_millis(millis), 7, building.map(Duration::from_millis), source);
        (0..height)
            .map(|y| (0..width).map(|x| buf[(x, y)].symbol().to_string()).collect::<String>())
            .collect()
    }

    fn stock_log(millis: u64, seed: u64, building: Option<u64>) -> Vec<Entry> {
        let stock = stock_lines();
        log(millis, seed, building, Some(Lines { starts: LOG_STARTS, lines: &stock }))
    }

    #[test]
    fn the_log_grows_a_line_at_a_time_and_signs_off_all_but_the_last() {
        assert!(stock_log(1999, 1, None).is_empty());
        assert_eq!(stock_log(2000, 1, None).len(), 1);
        let entries = stock_log(LOG_STARTS + LOG_EVERY * 3 + 5, 1, None);
        assert_eq!(entries.len(), 4);
        assert!(entries[..3].iter().all(|entry| entry.verdict.is_some()));
        assert_eq!(entries[3].verdict, None);
    }

    #[test]
    fn no_line_repeats_until_every_one_has_been_used() {
        let entries = stock_log(LOG_STARTS + LOG_EVERY * (WORK.len() as u64 - 1), 3, None);
        let mut texts: Vec<&str> = entries.iter().map(|entry| entry.text.as_str()).collect();
        assert_eq!(texts.len(), WORK.len());
        texts.sort();
        texts.dedup();
        assert_eq!(texts.len(), WORK.len());
        // And another run reads them in another order.
        assert_ne!(stock_log(20_000, 3, None), stock_log(20_000, 4, None));
    }

    #[test]
    fn building_ends_the_log_with_one_line() {
        let entries = stock_log(30_000, 1, Some(9_000));
        assert_eq!(entries.last().unwrap().text, "scene written. building the machine");
        assert!(entries.iter().all(|entry| entry.at <= 9_000));
        assert_eq!(entries.len(), stock_log(8_999, 1, None).len() + 1);
    }

    #[test]
    fn a_long_wait_is_admitted_once() {
        let entries = stock_log(120_000, 1, None);
        assert_eq!(entries.iter().filter(|entry| entry.text.contains("longer than usual")).count(), 1);
    }

    #[test]
    fn the_log_uses_the_lines_it_is_given_from_when_they_start() {
        let fresh = vec!["first".to_string(), "second".to_string()];
        let source = Some(Lines { starts: 3300, lines: &fresh });
        assert!(log(3299, 1, None, source).is_empty());
        let entries = log(3300 + LOG_EVERY, 1, None, source);
        assert_eq!(entries.iter().map(|entry| entry.at).collect::<Vec<_>>(), [3300, 3300 + LOG_EVERY]);
        assert!(entries.iter().all(|entry| fresh.contains(&entry.text)));
        // Before any lines are chosen there is no log, but the hand-off is still announced.
        assert!(log(4000, 1, None, None).is_empty());
        assert_eq!(log(4000, 1, Some(3000), None).len(), 1);
    }

    #[test]
    fn a_frame_shows_the_connection_the_log_and_the_way_out() {
        let lines = frame(100, 30, 6000, None);
        assert!(lines[0].starts_with("Trying 0.0.0.0..."));
        assert!(lines[1].starts_with("Connected."));
        assert!(lines[28].contains("[   4.600] "), "{}", lines[28]);
        assert!(lines[27].contains(" .. "), "{}", lines[27]);
        assert!(lines[29].trim_end().ends_with("0:06  F12 quits"));
        // The jewel sits where Jane's spark will.
        assert!(lines[7].chars().nth(75) == Some('▀'), "{}", lines[7]);
    }

    /// Writes frames as cell dumps for `tools/cells_to_png.py`:
    /// `GIANTS_DRINK_SNAPSHOTS=DIR cargo test loading_snapshots -- --ignored`.
    #[test]
    #[ignore]
    fn loading_snapshots() {
        let dir = std::env::var("GIANTS_DRINK_SNAPSHOTS").unwrap_or_else(|_| std::env::temp_dir().display().to_string());
        let area = Rect::new(0, 0, 120, 34);
        for (name, millis, building) in [("early", 3200, None), ("waiting", 16_500, None), ("building", 18_200, Some(17_000))] {
            let mut buf = Buffer::empty(area);
            let stock = stock_lines();
            let source = Some(Lines { starts: LOG_STARTS, lines: &stock });
            draw(&mut buf, area, Duration::from_millis(millis), 7, building.map(Duration::from_millis), source);
            std::fs::write(format!("{dir}/loading-{name}.cells"), crate::gallery::dump(&buf)).unwrap();
        }
    }

    #[test]
    fn any_size_of_screen_can_be_drawn() {
        for (width, height) in [(0, 0), (1, 1), (5, 2), (20, 6), (39, 12), (40, 12), (300, 90)] {
            for millis in [0, 1500, 2600, 9000, 200_000] {
                frame(width, height, millis, Some(8000));
            }
        }
    }
}
