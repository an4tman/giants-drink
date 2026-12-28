//! Jane's avatar: pixel art drawn over the terminal, with a speech bubble.
//!
//! It is drawn into the frame after the terminal, so it never touches the shell's own state.
//! Each cell holds two pixels, one above the other, drawn as `▀` or `▄` with a colour for
//! each half. A see-through half shows the background of the terminal cell underneath.
//!
//! She has a home in the upper right and sits there, bobbing. She leaves it only to speak,
//! and the first time she speaks she makes an entrance.

use ratatui::{
    buffer::{Buffer, Cell},
    layout::Rect,
    style::{Color, Modifier},
};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::sprites::{Form, Image, Rgb, SpriteSet, mix};

#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Mood {
    #[default]
    Neutral,
    Curious,
    Amused,
    Smug,
    Alarmed,
}

impl Mood {
    pub const ALL: [Mood; 5] = [Mood::Neutral, Mood::Curious, Mood::Amused, Mood::Smug, Mood::Alarmed];

    pub fn name(self) -> &'static str {
        match self {
            Mood::Neutral => "neutral",
            Mood::Curious => "curious",
            Mood::Amused => "amused",
            Mood::Smug => "smug",
            Mood::Alarmed => "alarmed",
        }
    }
}

const BUBBLE_TEXT_WIDTH: usize = 40;
/// Home is where her centre rests, as a share of the screen: three-quarters across, a quarter down.
const HOME: (f32, f32) = (0.75, 0.25);
/// Where her centre goes to speak: left of home, so the bubble opens over the emptier right side.
const SPEAK_X: f32 = 0.36;
/// Speeds are in pixels per tick. Pixels are about square, so one speed serves both axes.
const CRUISE: f32 = 1.6;
const DASH: f32 = 4.5;
const HOME_CHECK_TICKS: u64 = 8;
const FLASH_TICKS: u32 = 12;
/// Ticks spent at each end of the idle bob.
const BOB_TICKS: u64 = 26;

/// The bubble's colours: a slate fill that reads over any text, with warm code, and a
/// shadow to the lower right (she is lit from the upper left) that lifts it off busy text.
pub const BUBBLE_FILL: Rgb = (38, 42, 61);
pub const BUBBLE_TEXT: Rgb = (226, 229, 240);
pub const CODE_TEXT: Rgb = (255, 204, 128);
pub const CODE_FILL: Rgb = (64, 54, 50);
pub const BUBBLE_SHADOW: Rgb = (6, 7, 10);

fn rgb((r, g, b): Rgb) -> Color {
    Color::Rgb(r, g, b)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    Hidden,
    /// Flying in on her first words; the number is the leg of the route.
    Entrance(u8),
    /// At, or on her way to, the spot she speaks from.
    Attention,
    /// At, or on her way, home.
    Idle,
}

/// One wrapped line of a bubble: each character, and whether it is inside a code span.
pub type Line = Vec<(char, bool)>;

struct Bubble {
    lines: Vec<Line>,
    total: usize,
    shown: usize,
    hold: u32,
    /// The bubble opens once she has arrived where she speaks from.
    open: bool,
}

pub struct Avatar {
    set: SpriteSet,
    state: State,
    /// Her top-left corner: `x` in columns, `y` in pixels (two to a row).
    x: f32,
    y: f32,
    tick: u64,
    mood: Mood,
    bubble: Option<Bubble>,
    thinking: bool,
    deep: bool,
    /// The bubble stays up past its reading time (while a suggestion it explains is showing).
    pinned: bool,
    spoken: u32,
    form: usize,
    pinned_form: Option<usize>,
    flash: u32,
    home: Option<(f32, f32)>,
    primary_free_checks: u32,
    /// Resting where she is headed, so she may bob.
    settled: bool,
}

/// Split a line into characters marked as code or not. Text between a pair of backticks is
/// code and the backticks are dropped; a backtick with no partner is kept as it is.
pub fn spans(text: &str) -> Line {
    let ticks = text.chars().filter(|c| *c == '`').count();
    let paired = ticks - ticks % 2;
    let (mut seen, mut code) = (0, false);
    let mut out = Vec::new();
    for c in text.chars() {
        if c == '`' && seen < paired {
            seen += 1;
            code = !code;
        } else {
            out.push((c, code));
        }
    }
    out
}

/// Wrap at `width` characters. Words break at spaces outside code; a code span is kept whole
/// unless it is longer than a line, and then it breaks at one of its own spaces if it can.
pub fn wrap(text: &str, width: usize) -> Vec<Line> {
    let width = width.max(1);
    let mut words: Vec<Line> = Vec::new();
    let mut word = Line::new();
    for (c, code) in spans(text) {
        if c.is_whitespace() && !code {
            if !word.is_empty() {
                words.push(std::mem::take(&mut word));
            }
        } else {
            word.push((c, code));
        }
    }
    if !word.is_empty() {
        words.push(word);
    }

    let mut lines = Vec::new();
    let mut line = Line::new();
    for mut word in words {
        while word.len() > width {
            if !line.is_empty() {
                lines.push(std::mem::take(&mut line));
            }
            let space = word[1..=width].iter().rposition(|(c, _)| *c == ' ').map(|i| i + 1);
            match space {
                Some(at) => {
                    lines.push(word[..at].to_vec());
                    word.drain(..=at);
                }
                None => lines.push(word.drain(..width).collect()),
            }
        }
        if line.len() + word.len() + usize::from(!line.is_empty()) > width && !line.is_empty() {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            // A space between two parts of the same code span stays code-styled.
            let joined = line.last().is_some_and(|l| l.1) && word.first().is_some_and(|w| w.1);
            line.push((' ', joined));
        }
        line.extend(word);
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

/// The colour a see-through half of `cell` should take: its background as seen on screen.
/// Returns the colour slot to keep and whether the cell is drawn reversed.
fn seen_background(cell: &Cell) -> (Color, bool) {
    if cell.modifier.contains(Modifier::REVERSED) { (cell.fg, true) } else { (cell.bg, false) }
}

/// What a terminal shows where a cell has no colour of its own. A partly see-through pixel
/// is mixed with these, since the terminal's real colours cannot be read.
const TERMINAL_BACKGROUND: Rgb = (16, 18, 22);
const TERMINAL_TEXT: Rgb = (204, 204, 204);

/// The colour behind a cell's glyph as an actual colour, for mixing a faint pixel into.
fn seen_colour(cell: &Cell) -> Rgb {
    match seen_background(cell) {
        (Color::Rgb(r, g, b), _) => (r, g, b),
        (_, true) => TERMINAL_TEXT,
        (_, false) => TERMINAL_BACKGROUND,
    }
}

/// Draw `glyph` in `ink` over a cell, keeping the cell's visible background for the rest of
/// it. The cell's own character is lost. A reversed cell stays reversed, with the ink in its
/// background slot, so even a default colour underneath survives exactly.
pub fn ink_over(cell: &mut Cell, glyph: char, ink: Rgb) {
    let (under, reversed) = seen_background(cell);
    cell.reset();
    cell.set_char(glyph);
    if reversed {
        cell.fg = under;
        cell.bg = rgb(ink);
        cell.modifier = Modifier::REVERSED;
    } else {
        cell.fg = rgb(ink);
        cell.bg = under;
    }
}

/// Paint two stacked pixels into a cell. With both see-through the cell is untouched.
pub fn paint_cell(cell: &mut Cell, top: Option<Rgb>, bottom: Option<Rgb>) {
    match (top, bottom) {
        (None, None) => {}
        (Some(top), Some(bottom)) => {
            cell.reset();
            cell.set_char('▀');
            cell.fg = rgb(top);
            cell.bg = rgb(bottom);
        }
        (Some(top), None) => ink_over(cell, '▀', top),
        (None, Some(bottom)) => ink_over(cell, '▄', bottom),
    }
}

/// Draw an image with its top-left pixel at column `x`, pixel row `py` (two per screen
/// row), clipped to `clip`.
pub fn draw_image(buf: &mut Buffer, clip: Rect, image: &Image, x: i32, py: i32) {
    let first_row = py.div_euclid(2);
    let last_row = (py + image.height as i32 - 1).div_euclid(2);
    for row in first_row..=last_row {
        for dx in 0..image.width as i32 {
            let (cx, cy) = (x + dx, row);
            if cx < clip.x as i32 || cy < clip.y as i32 || cx >= clip.right() as i32 || cy >= clip.bottom() as i32 {
                continue;
            }
            if let Some(cell) = buf.cell_mut((cx as u16, cy as u16)) {
                // A pixel that is not solid is mixed with what the cell shows behind it.
                let under = seen_colour(cell);
                let pixel = |y: i32| match (image.get(dx, y), image.alpha_at(dx, y)) {
                    (_, 0) => None,
                    (Some(colour), 255) => Some(colour),
                    (Some(colour), alpha) => Some(mix(under, colour, alpha as f32 / 255.0)),
                    (None, _) => None,
                };
                paint_cell(cell, pixel(row * 2 - py), pixel(row * 2 + 1 - py));
            }
        }
    }
}

/// Which side of the bubble the tail comes out of, and on which text row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tail {
    Left(u16),
    Right(u16),
}

/// The size in cells of the bubble around these lines.
pub fn bubble_size(lines: &[Line]) -> (u16, u16) {
    let text_width = lines.iter().map(Vec::len).max().unwrap_or(0) as u16;
    (text_width + 4, lines.len() as u16 + 2)
}

/// Draw a bubble with its top-left at (x, y) showing the first `shown` characters.
///
/// The frame is half a cell of fill above and below the text and at the outer edges, with
/// quarter-cell corners, so it sits on the terminal like a rounded panel. A slim bar in the
/// mood's tint runs down the left. The tail is a two-cell wedge.
pub fn draw_bubble(buf: &mut Buffer, clip: Rect, (x, y): (u16, u16), lines: &[Line], shown: usize, tint: Rgb, tail: Option<Tail>) {
    let (bw, bh) = bubble_size(lines);
    let mut put = |cx: u16, cy: u16, paint: &dyn Fn(&mut Cell)| {
        if clip.contains((cx, cy).into())
            && let Some(cell) = buf.cell_mut((cx, cy))
        {
            paint(cell);
        }
    };
    let solid = |cell: &mut Cell| {
        cell.reset();
        cell.bg = rgb(BUBBLE_FILL);
    };
    let mut remaining = shown;
    for row in 0..bh {
        for col in 0..bw {
            let (top, bottom, left, right) = (row == 0, row == bh - 1, col == 0, col == bw - 1);
            let edge = match (top, bottom, left, right) {
                (true, _, true, _) => Some('▗'),
                (true, _, _, true) => Some('▖'),
                (true, ..) => Some('▄'),
                (_, true, true, _) => Some('▝'),
                (_, true, _, true) => Some('▘'),
                (_, true, ..) => Some('▀'),
                (.., true, _) => Some('▐'),
                (.., true) => Some('▌'),
                _ => None,
            };
            // The shadow takes the outer half of the bottom row and right column.
            let shadowed = (bottom && !left) || (right && !top);
            match edge {
                Some(glyph) if shadowed => put(x + col, y + row, &|cell| {
                    cell.reset();
                    cell.set_char(glyph);
                    cell.fg = rgb(BUBBLE_FILL);
                    cell.bg = rgb(BUBBLE_SHADOW);
                }),
                Some(glyph) => put(x + col, y + row, &|cell| ink_over(cell, glyph, BUBBLE_FILL)),
                None if col == 1 => put(x + col, y + row, &|cell| {
                    solid(cell);
                    cell.set_char('▎');
                    cell.fg = rgb(tint);
                }),
                None => put(x + col, y + row, &solid),
            }
        }
        if row == 0 || row == bh - 1 {
            continue;
        }
        for (i, (c, code)) in lines[(row - 1) as usize].iter().enumerate() {
            if remaining == 0 {
                break;
            }
            remaining -= 1;
            put(x + 2 + i as u16, y + row, &|cell| {
                cell.set_char(*c);
                cell.fg = rgb(if *code { CODE_TEXT } else { BUBBLE_TEXT });
                cell.bg = rgb(if *code { CODE_FILL } else { BUBBLE_FILL });
            });
        }
    }
    #[allow(clippy::type_complexity)] // The type of `put` above, written out this once.
    let wedge = |near: u16, mid: u16, far: u16, glyphs: (char, char), row: u16, put: &mut dyn FnMut(u16, u16, &dyn Fn(&mut Cell))| {
        put(near, y + 1 + row, &solid);
        put(mid, y + 1 + row, &|cell| ink_over(cell, glyphs.0, BUBBLE_FILL));
        put(far, y + 1 + row, &|cell| ink_over(cell, glyphs.1, BUBBLE_FILL));
    };
    match tail {
        Some(Tail::Left(row)) if x >= 2 => wedge(x, x - 1, x - 2, ('▟', '▗'), row.min(bh - 3), &mut put),
        Some(Tail::Right(row)) => wedge(x + bw - 1, x + bw, x + bw + 1, ('▙', '▖'), row.min(bh - 3), &mut put),
        _ => {}
    }
}

/// Screen rows covered by something `h` pixels tall with its top at pixel `y`, allowing
/// for a pixel of bob above.
fn rows_at(y: f32, h: u16) -> std::ops::RangeInclusive<u16> {
    let top = (y as u16).saturating_sub(1) / 2;
    top..=(y as u16 + h - 1) / 2
}

fn approach(pos: &mut f32, target: f32, max: f32) {
    let gap = target - *pos;
    if gap.abs() < 0.4 {
        *pos = target;
    } else {
        // Ease in: cover a third of the gap each tick, within a floor and the speed limit.
        *pos += gap.signum() * (gap.abs() * 0.3).clamp(0.5_f32.min(max), max);
    }
}

impl Avatar {
    pub fn new(set: SpriteSet) -> Self {
        let form = set.form_for(0);
        Avatar {
            set,
            state: State::Hidden,
            x: 0.0,
            y: 0.0,
            tick: 0,
            mood: Mood::Neutral,
            bubble: None,
            thinking: false,
            deep: false,
            pinned: false,
            spoken: 0,
            form,
            pinned_form: None,
            flash: 0,
            home: None,
            primary_free_checks: 0,
            settled: false,
        }
    }

    pub fn state(&self) -> State {
        self.state
    }

    pub fn form(&self) -> &Form {
        &self.set.forms[self.form]
    }

    pub fn sprites(&self) -> &SpriteSet {
        &self.set
    }

    /// Width in columns, height in pixels.
    fn size(&self) -> (u16, u16) {
        (self.form().width, self.form().height)
    }

    fn max_pos(&self, area: Rect) -> (f32, f32) {
        let (w, h) = self.size();
        (area.width.saturating_sub(w) as f32, (area.height * 2).saturating_sub(h) as f32)
    }

    /// Top-left corner that puts her centre at the given share of the screen.
    fn corner_for(&self, area: Rect, share: (f32, f32)) -> (f32, f32) {
        let (w, h) = self.size();
        let (max_x, max_y) = self.max_pos(area);
        let x = (area.width as f32 * share.0 - w as f32 / 2.0).round().clamp(0.0, max_x);
        let y = (area.height as f32 * 2.0 * share.1 - h as f32 / 2.0).round().clamp(0.0, max_y);
        (x, y)
    }

    /// Rows down from her top to the row her eyes are on.
    fn eye_row(&self) -> u16 {
        self.form().face.as_ref().map_or(0, |(_, _, y)| y.div_ceil(2))
    }

    fn set_form(&mut self, form: usize) {
        if form == self.form {
            return;
        }
        // Keep her centre where it was, so growing doesn't look like a jump sideways.
        let (old_w, old_h) = self.size();
        self.form = form;
        let (w, h) = self.size();
        self.x = (self.x + (old_w as f32 - w as f32) / 2.0).round().max(0.0);
        self.y = (self.y + (old_h as f32 - h as f32) / 2.0).round().max(0.0);
        self.home = None;
        self.flash = FLASH_TICKS;
    }

    /// Show her at home without a word. Does nothing if she is already on screen.
    pub fn appear(&mut self, area: Rect) {
        if self.state == State::Hidden {
            (self.x, self.y) = self.corner_for(area, HOME);
            self.state = State::Idle;
            self.flash = FLASH_TICKS;
        }
    }

    /// She has spoken so often before, on an earlier visit: she is there from the start, in the
    /// form she had reached.
    pub fn come_back(&mut self, spoken: u32, area: Rect) {
        self.spoken = spoken;
        self.set_form(self.set.form_for(spoken));
        self.appear(area);
    }

    pub fn spoken(&self) -> u32 {
        self.spoken
    }

    /// Keep the bubble up for as long as this is on; its reading time runs once it is off.
    pub fn pin_bubble(&mut self, pinned: bool) {
        self.pinned = pinned;
    }

    pub fn set_thinking(&mut self, thinking: bool) {
        self.thinking = thinking;
    }

    /// Deep thought, for the long calls to the designer: motes circle her head, and her eyes
    /// shut while she is neither speaking nor working out a turn. A design is worked out in the background, so this outlasts the turn that asked
    /// for it and is independent of `set_thinking`.
    pub fn set_deep(&mut self, deep: bool) {
        self.deep = deep;
    }

    /// The motes that circle her head in deep thought: three, each with a fading trail, on a
    /// tilted ring. `front` picks the half of the ring that passes in front of her; `reach`
    /// is how many pixels the ring stands out from her sides.
    fn draw_orbit(&self, buf: &mut Buffer, area: Rect, (x0, py0): (u16, i32), tint: Rgb, front: bool, reach: f32) {
        let (w, _) = self.size();
        let face_y = self.form().face.as_ref().map_or(0, |(_, _, y)| *y as i32);
        let (cx, cy) = (x0 as f32 + w as f32 / 2.0 - 0.5, py0 as f32 + face_y as f32 + 1.0);
        let (rx, ry, tilt) = (w as f32 / 2.0 + reach, 3.0, 2.0);
        for mote in 0..3 {
            for (trail, fade) in [(2, 0.55), (1, 0.3), (0, 0.0)] {
                let angle = self.tick as f32 * 0.11 + mote as f32 * std::f32::consts::TAU / 3.0 - trail as f32 * 0.28;
                if (angle.sin() >= 0.0) != front {
                    continue;
                }
                let x = (cx + rx * angle.cos()).round() as i32;
                let y = (cy + ry * angle.sin() - tilt * angle.cos()).round() as i32;
                let colour = if trail == 0 { mix(tint, (255, 255, 255), 0.5) } else { mix(tint, (0, 0, 0), fade) };
                draw_image(buf, area, &Image::solid(1, 1, vec![Some(colour)]), x, y);
            }
        }
    }

    /// Gallery only: hold one form whatever she has said, or `None` to let her grow.
    pub fn pin_form(&mut self, form: Option<usize>) {
        self.pinned_form = form;
        self.set_form(form.unwrap_or_else(|| self.set.form_for(self.spoken)));
    }

    /// Gallery only: swap in freshly loaded sprites, keeping her where she is.
    pub fn replace_sprites(&mut self, set: SpriteSet) {
        self.set = set;
        self.pinned_form = self.pinned_form.filter(|form| *form < self.set.forms.len());
        self.form = self.pinned_form.unwrap_or_else(|| self.set.form_for(self.spoken));
        self.home = None;
    }

    /// Gallery only: forget everything, as at the start of a session.
    pub fn reset(&mut self) {
        let pinned = self.pinned_form;
        *self = Avatar::new(self.set.clone());
        self.pin_form(pinned);
        self.flash = 0;
    }

    pub fn say(&mut self, text: &str, mood: Mood, area: Rect) {
        if self.state == State::Hidden {
            self.appear(area);
        }
        self.spoken += 1;
        if self.pinned_form.is_none() {
            self.set_form(self.set.form_for(self.spoken));
        }
        if self.spoken == 1 {
            self.state = State::Entrance(0);
        } else if !matches!(self.state, State::Entrance(_)) {
            self.state = State::Attention;
        }
        self.mood = mood;
        let width = BUBBLE_TEXT_WIDTH.min(area.width.saturating_sub(self.size().0 + 8) as usize).max(8);
        let lines = wrap(text, width);
        let total: usize = lines.iter().map(Vec::len).sum();
        // Stay up for six seconds plus unhurried reading time: an eighth of a second for each
        // character (20 ticks per second). The player is often mid-command when she speaks.
        let hold = 120 + (total as u32 * 5) / 2;
        self.bubble = Some(Bubble { lines, total, shown: 0, hold, open: false });
    }

    /// How many rows below her top the bubble starts: one above her eyes, so the tail
    /// points at her face.
    fn bubble_offset(&self) -> u16 {
        self.eye_row().saturating_sub(1)
    }

    /// Where she speaks from: on the roomier side of the row the player is typing on,
    /// with room for the bubble, and away from the newest output just above that row.
    fn speaking_spot(&self, area: Rect, cursor_row: u16) -> (f32, f32) {
        let (_, h) = self.size();
        let bubble_h = self.bubble.as_ref().map_or(0, |b| bubble_size(&b.lines).1);
        let block = h.max((self.bubble_offset() + bubble_h) * 2);
        let (x, high) = self.corner_for(area, (SPEAK_X, 0.2));
        let (_, max_y) = self.max_pos(area);
        let y = if cursor_row >= area.height / 2 {
            high.min((cursor_row * 2).saturating_sub(block + 2) as f32)
        } else {
            ((cursor_row * 2 + 4) as f32).min((area.height * 2).saturating_sub(block) as f32)
        };
        (x, y.clamp(0.0, max_y))
    }

    /// The far-left turn of her entrance, level with the middle of the free space.
    fn entrance_turn(&self, area: Rect, cursor_row: u16) -> (f32, f32) {
        let (_, max_y) = self.max_pos(area);
        let share = if cursor_row >= area.height / 2 { 0.3 } else { 0.7 };
        let (x, y) = self.corner_for(area, (0.1, share));
        (x, y.min(max_y))
    }

    /// Pick where home is. It is the usual spot unless text or the player's row is under
    /// it; then the nearest clear spot. She goes back once the usual spot has stayed clear.
    fn choose_home(&mut self, area: Rect, cursor_row: u16, occupied: &dyn Fn(u16, u16) -> bool) {
        let (w, h) = self.size();
        let primary = self.corner_for(area, HOME);
        let (max_x, max_y) = self.max_pos(area);
        let clear = |(x, y): (f32, f32)| {
            let rows = rows_at(y, h);
            if x > max_x || y > max_y || rows.contains(&cursor_row) {
                return false;
            }
            let x0 = x as u16;
            let columns = x0.saturating_sub(1)..(x0 + w + 1).min(area.width);
            rows.clone().all(|row| columns.clone().all(|column| !occupied(column, row)))
        };
        let primary_clear = clear(primary);
        self.primary_free_checks = if primary_clear { self.primary_free_checks + 1 } else { 0 };
        let current = self.home.unwrap_or(primary);
        if current == primary && primary_clear {
            self.home = Some(primary);
            return;
        }
        if current != primary {
            if self.primary_free_checks >= 5 {
                self.home = Some(primary);
                return;
            }
            if clear(current) {
                return;
            }
        }
        // Other spots sit on whole rows, so a sidestep doesn't leave her straddling text.
        let mut spots: Vec<f32> = (0..=max_y as u16).step_by(2).map(f32::from).collect();
        spots.sort_by_key(|y| (*y - primary.1).abs() as i32);
        let spot = [primary.0, max_x].into_iter().flat_map(|x| spots.iter().map(move |y| (x, *y))).find(|spot| clear(*spot));
        // With text everywhere she covers some, but never the line being typed.
        let beside = || [primary.1].into_iter().chain(spots.iter().copied()).find(|y| !rows_at(*y, h).contains(&cursor_row));
        self.home = Some(spot.or_else(|| beside().map(|y| (primary.0, y))).unwrap_or(primary));
    }

    /// Advance one frame. `cursor_row` is the row the player is typing on, and
    /// `occupied(column, row)` says whether the terminal has text in a cell.
    pub fn update(&mut self, area: Rect, cursor_row: u16, occupied: &dyn Fn(u16, u16) -> bool) {
        self.tick += 1;
        self.flash = self.flash.saturating_sub(1);
        if self.state == State::Hidden {
            return;
        }
        if self.home.is_none() || (self.state == State::Idle && self.tick.is_multiple_of(HOME_CHECK_TICKS)) {
            self.choose_home(area, cursor_row, occupied);
        }

        let (target, speed) = match self.state {
            State::Entrance(0) => (self.entrance_turn(area, cursor_row), DASH),
            State::Entrance(_) => (self.speaking_spot(area, cursor_row), DASH),
            State::Attention => (self.speaking_spot(area, cursor_row), CRUISE),
            _ => (self.home.unwrap_or_else(|| self.corner_for(area, HOME)), CRUISE),
        };
        approach(&mut self.x, target.0, speed);
        approach(&mut self.y, target.1, speed);
        let (max_x, max_y) = self.max_pos(area);
        self.x = self.x.clamp(0.0, max_x);
        self.y = self.y.clamp(0.0, max_y);
        let arrived = (self.x - target.0.min(max_x)).abs() < 0.5 && (self.y - target.1.min(max_y)).abs() < 0.5;
        if !arrived {
            self.settled = false;
        } else if !self.settled {
            // Start each bob at rest, so arriving never looks like a hop.
            self.settled = true;
            self.tick -= self.tick % (BOB_TICKS * 2);
        }

        match self.state {
            // She only swings near the turn; stopping dead on it would look like a pause.
            State::Entrance(0) if (self.x - target.0).abs() < 6.0 => self.state = State::Entrance(1),
            State::Entrance(_) if arrived => self.state = State::Attention,
            _ => {}
        }
        if self.state != State::Attention {
            return;
        }
        let Some(bubble) = &mut self.bubble else {
            self.state = State::Idle;
            return;
        };
        bubble.open |= arrived;
        if !bubble.open {
            return;
        }
        if bubble.shown < bubble.total {
            bubble.shown = (bubble.shown + 2).min(bubble.total);
        } else if self.pinned {
            // Waiting with its suggestion.
        } else if bubble.hold > 0 {
            bubble.hold -= 1;
        } else {
            self.bubble = None;
            self.mood = Mood::Neutral;
            self.state = State::Idle;
        }
    }

    /// Pixels to lift her by: a slow one-pixel bob while she rests.
    fn bob(&self) -> i32 {
        if self.settled && (self.tick / BOB_TICKS) % 2 == 1 { -1 } else { 0 }
    }

    /// Her top-left corner on screen: column and pixel row.
    fn placed(&self, area: Rect) -> (u16, i32) {
        let (w, h) = self.size();
        let x = area.x + (self.x.round() as u16).min(area.width - w);
        let max_y = (area.height * 2 - h) as i32;
        let mut y = (self.y.round() as i32).min(max_y) + self.bob();
        if y < 0 {
            y = 1; // At the very top she bobs down instead.
        }
        (x, area.y as i32 * 2 + y.min(max_y))
    }

    pub fn render(&self, buf: &mut Buffer, area: Rect) {
        let (w, h) = self.size();
        if self.state == State::Hidden || area.width < w || area.height * 2 < h {
            return;
        }
        let speaking = self.bubble.as_ref().is_some_and(|b| b.open);
        // A design is worked out in the background while she goes on taking turns, so the
        // motes circle her through everything else. Her eyes shut only when she has nothing
        // nearer to attend to: a turn's thinking and a line being spoken both take her face.
        let deep = self.deep && self.form().face.is_some();
        let pondering = self.thinking && !speaking;
        let overlay = if pondering {
            Some("thinking")
        } else if deep && !speaking {
            Some("deep")
        } else if self.tick % 90 < 4 {
            Some("blink")
        } else {
            None
        };
        let mut picture = self.set.picture(self.form(), self.tick, self.mood.name(), overlay);
        if self.flash > 0 && self.flash % 4 < 2 {
            picture.blend((255, 255, 255), 0.6);
        }
        let tint = self.set.tint(self.mood.name(), overlay);
        let (x0, py0) = self.placed(area);
        // The ring draws in while she speaks, to stay clear of the bubble.
        let ring = (self.set.tint(self.mood.name(), Some("deep")), if speaking { 1.0 } else { 3.0 });
        if deep {
            // She glows and dims slowly, and the far half of the ring goes down before her.
            picture.blend(ring.0, 0.1 + 0.1 * (self.tick as f32 * 0.08).sin());
            self.draw_orbit(buf, area, (x0, py0), ring.0, false, ring.1);
        }

        // The bubble goes down first, so she is drawn over its tail and never under it.
        if let Some(bubble) = self.bubble.as_ref().filter(|b| b.open) {
            let (bw, bh) = bubble_size(&bubble.lines);
            if bw + 2 <= area.width && bh <= area.height {
                // Measured from where she rests, so the bubble holds still while she bobs.
                let rest_row = area.y + (self.y.round() as u16).min(area.height * 2 - h) / 2;
                let on_right_half = x0 + w / 2 > area.x + area.width / 2;
                let (bx, side) = if on_right_half {
                    (x0.saturating_sub(bw + 2).max(area.x), Tail::Right as fn(u16) -> Tail)
                } else {
                    ((x0 + w + 2).min(area.right() - bw), Tail::Left as fn(u16) -> Tail)
                };
                let by = (rest_row + self.bubble_offset()).min(area.bottom() - bh);
                let eyes = rest_row + self.eye_row();
                let tail = side(eyes.saturating_sub(by + 1));
                draw_bubble(buf, area, (bx, by), &bubble.lines, bubble.shown, self.set.tint(self.mood.name(), None), Some(tail));
            }
        }

        draw_image(buf, area, &picture, x0 as i32, py0);
        if deep {
            self.draw_orbit(buf, area, (x0, py0), ring.0, true, ring.1);
        }

        if pondering {
            // Three pixels that light one at a time beside her head.
            let lit = (self.tick / 5 % 4) as usize;
            let dim = mix(tint, (0, 0, 0), 0.55);
            let px = (0..5).map(|i| (i % 2 == 0).then_some(if i / 2 < lit { tint } else { dim })).collect();
            let dots = Image::solid(5, 1, px);
            let left = if x0 + w + 6 <= area.right() { x0 as i32 + w as i32 + 1 } else { x0 as i32 - 6 };
            draw_image(buf, area, &dots, left, py0 + 2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sprites;

    const AREA: Rect = Rect { x: 0, y: 0, width: 80, height: 24 };
    const RED: Rgb = (255, 0, 0);
    const SMALL: Rect = Rect { x: 0, y: 0, width: 4, height: 3 };

    fn avatar() -> Avatar {
        Avatar::new(sprites::parse(sprites::EMBEDDED).unwrap())
    }

    fn run(avatar: &mut Avatar, ticks: u32, cursor_row: u16, occupied: &dyn Fn(u16, u16) -> bool) {
        for _ in 0..ticks {
            avatar.update(AREA, cursor_row, occupied);
            let (w, h) = avatar.size();
            assert!(avatar.x >= 0.0 && avatar.x + w as f32 <= 80.0, "x = {}", avatar.x);
            assert!(avatar.y >= 0.0 && avatar.y + h as f32 <= 48.0, "y = {}", avatar.y);
        }
    }

    fn text(line: &Line) -> String {
        line.iter().map(|(c, _)| c).collect()
    }

    fn code(line: &Line) -> String {
        line.iter().map(|(c, code)| if *code { '^' } else { *c }).collect()
    }

    /// A screen of '#' with a blue background, except one reversed cell at (1, 0).
    fn backdrop() -> Buffer {
        let mut buf = Buffer::empty(Rect::new(0, 0, 4, 3));
        for cell in buf.content.iter_mut() {
            cell.set_char('#');
            cell.fg = Color::White;
            cell.bg = Color::Blue;
            cell.modifier = Modifier::UNDERLINED;
        }
        let reversed = buf.cell_mut((1, 0)).unwrap();
        reversed.fg = Color::Reset;
        reversed.modifier = Modifier::REVERSED;
        buf
    }

    #[test]
    fn wrap_breaks_on_words_and_splits_long_ones() {
        let lines = |t: &str, w| wrap(t, w).iter().map(text).collect::<Vec<_>>();
        assert_eq!(lines("the quick brown fox", 9), ["the quick", "brown fox"]);
        assert_eq!(lines("abcdefghij kl", 4), ["abcd", "efgh", "ij", "kl"]);
        assert!(wrap("   ", 10).is_empty());
    }

    #[test]
    fn backticks_mark_code_and_are_not_shown() {
        assert_eq!(code(&spans("try `ls -la` now")), "try ^^^^^^ now");
        assert_eq!(text(&spans("try `ls -la` now")), "try ls -la now");
        // An unpaired backtick is just a character.
        assert_eq!(code(&spans("a `b` c`d")), "a ^ c`d");
        assert_eq!(code(&spans("`x`,")), "^,");
    }

    #[test]
    fn wrap_keeps_code_spans_whole_unless_they_are_too_long() {
        let lines = |t: &str, w| wrap(t, w).iter().map(code).collect::<Vec<_>>();
        // `ls -la` would fit after "use" by length of words, but not whole: it moves down.
        assert_eq!(lines("now use `ls -la` here", 10), ["now use", "^^^^^^", "here"]);
        assert_eq!(text(&wrap("now use `ls -la` here", 10)[1]), "ls -la");
        // Punctuation sticks to the span it follows.
        assert_eq!(lines("see `man ls`.", 20), ["see ^^^^^^."]);
        // A span longer than the line breaks at its own spaces where it can.
        let long = wrap("run `find / -name core -delete` ok", 12);
        assert_eq!(long.iter().map(text).collect::<Vec<_>>(), ["run", "find / -name", "core -delete", "ok"]);
        assert!(long[1].iter().all(|(_, c)| *c));
        // And mid-word when it has no spaces.
        assert_eq!(lines("`abcdefgh`", 3), ["^^^", "^^^", "^^"]);
    }

    #[test]
    fn see_through_halves_show_the_background_underneath() {
        let mut buf = backdrop();
        let px = vec![Some(RED), Some(RED), None, None, Some(RED), None, Some(RED), None];
        let image = Image::solid(4, 2, px);
        draw_image(&mut buf, SMALL, &image, 0, 0);
        // Both halves opaque: upper half block with a colour for each half.
        let both = buf.cell((0, 0)).unwrap();
        assert_eq!((both.symbol(), both.fg, both.bg), ("▀", rgb(RED), rgb(RED)));
        // Top only, over a reversed cell: still reversed, ink in the background slot, so
        // the default colour that shows as its background is kept exactly.
        let rev = buf.cell((1, 0)).unwrap();
        assert_eq!((rev.symbol(), rev.fg, rev.bg, rev.modifier), ("▀", Color::Reset, rgb(RED), Modifier::REVERSED));
        // Bottom only: lower half block over the cell's own background, no underline.
        let low = buf.cell((2, 0)).unwrap();
        assert_eq!((low.symbol(), low.fg, low.bg, low.modifier), ("▄", rgb(RED), Color::Blue, Modifier::empty()));
        // Both see-through: untouched, glyph and all.
        let untouched = buf.cell((3, 0)).unwrap();
        assert_eq!((untouched.symbol(), untouched.modifier), ("#", Modifier::UNDERLINED));
    }

    #[test]
    fn odd_pixel_rows_straddle_cells() {
        let mut buf = backdrop();
        let image = Image::solid(1, 2, vec![Some(RED), Some((0, 255, 0))]);
        draw_image(&mut buf, SMALL, &image, 0, 1);
        let first = buf.cell((0, 0)).unwrap();
        assert_eq!((first.symbol(), first.fg, first.bg), ("▄", rgb(RED), Color::Blue));
        let second = buf.cell((0, 1)).unwrap();
        assert_eq!((second.symbol(), second.fg, second.bg), ("▀", Color::Rgb(0, 255, 0), Color::Blue));
        // Off the top and the side is clipped, not wrapped round.
        let mut buf = backdrop();
        draw_image(&mut buf, SMALL, &image, -1, -1);
        draw_image(&mut buf, SMALL, &image, 3, -1);
        assert_eq!(buf.cell((0, 0)).unwrap().symbol(), "#");
        assert_eq!(buf.cell((3, 0)).unwrap().symbol(), "▀");
    }

    #[test]
    fn bubble_shows_code_in_its_own_colours_without_backticks() {
        let wide = Rect::new(0, 0, 30, 6);
        let mut buf = Buffer::empty(wide);
        let lines = wrap("try `ls` now", 20);
        draw_bubble(&mut buf, wide, (3, 1), &lines, 100, RED, Some(Tail::Left(0)));
        let row: String = (5..15).map(|x| buf.cell((x, 2)).unwrap().symbol().to_string()).collect();
        assert_eq!(row.trim_end(), "try ls now");
        assert_eq!(buf.cell((9, 2)).unwrap().fg, rgb(CODE_TEXT));
        assert_eq!(buf.cell((5, 2)).unwrap().fg, rgb(BUBBLE_TEXT));
        assert_eq!(buf.cell((4, 2)).unwrap().fg, rgb(RED)); // the tint bar
        assert_eq!(buf.cell((3, 1)).unwrap().symbol(), "▗");
        assert_eq!(buf.cell((1, 2)).unwrap().symbol(), "▗"); // the tail's tip
        // Half-shown: the typewriter stops part way.
        let mut buf = Buffer::empty(wide);
        draw_bubble(&mut buf, wide, (3, 1), &lines, 5, RED, None);
        assert_eq!(buf.cell((9, 2)).unwrap().symbol(), "l");
        assert_eq!(buf.cell((10, 2)).unwrap().symbol(), " ");
    }

    #[test]
    fn she_appears_at_home_and_bobs_in_place() {
        let mut avatar = avatar();
        avatar.appear(AREA);
        run(&mut avatar, 400, 23, &|_, _| false);
        assert_eq!(avatar.state(), State::Idle);
        let (w, h) = avatar.size();
        // Her centre is 3/4 across and 1/4 down.
        assert_eq!(avatar.x + w as f32 / 2.0, 60.0 + (w % 2) as f32 / 2.0);
        assert!((avatar.y + h as f32 / 2.0 - 12.0).abs() <= 0.5, "y = {}", avatar.y);
        // She bobs by one pixel, half a row, without moving her resting place.
        let tops: std::collections::BTreeSet<i32> = (0..BOB_TICKS * 3)
            .map(|_| {
                run(&mut avatar, 1, 23, &|_, _| false);
                avatar.placed(AREA).1
            })
            .collect();
        assert_eq!(tops.len(), 2);
        assert_eq!(tops.last().unwrap() - tops.first().unwrap(), 1);
    }

    #[test]
    fn first_words_are_an_entrance_and_then_she_goes_home() {
        let mut avatar = avatar();
        avatar.appear(AREA);
        avatar.say("hello there", Mood::Curious, AREA);
        assert_eq!(avatar.state(), State::Entrance(0));
        assert_eq!(avatar.form().name, "motes");
        let mut leftmost = f32::MAX;
        let mut spoke_at = None;
        let mut half_rows = false;
        for tick in 0..600 {
            run(&mut avatar, 1, 23, &|_, _| false);
            leftmost = leftmost.min(avatar.x);
            half_rows |= avatar.y.round() as i32 % 2 == 1;
            if spoke_at.is_none() && avatar.bubble.as_ref().is_some_and(|b| b.open) {
                spoke_at = Some((tick, avatar.x, avatar.y));
            }
        }
        // She swept out to the left edge, then spoke within three seconds, clear of the bottom row.
        assert!(leftmost < 16.0, "leftmost = {leftmost}");
        let (tick, x, y) = spoke_at.expect("the bubble opened");
        assert!(tick < 30, "bubble opened at tick {tick}");
        assert!(x < 40.0 && y / 2.0 + 3.0 < 23.0);
        // She travelled through half rows, not only whole ones.
        assert!(half_rows);
        // And she ended up back home with nothing to say.
        assert_eq!(avatar.state(), State::Idle);
        assert!(avatar.bubble.is_none());
        assert_eq!((avatar.x, avatar.y), avatar.corner_for(AREA, HOME));
    }

    #[test]
    fn later_words_skip_the_entrance_and_she_grows() {
        let mut avatar = avatar();
        for _ in 0..6 {
            avatar.say("again", Mood::Neutral, AREA);
            run(&mut avatar, 300, 23, &|_, _| false);
        }
        assert_eq!(avatar.form().name, "full");
        avatar.say("once more", Mood::Smug, AREA);
        assert_eq!(avatar.state(), State::Attention);
    }

    #[test]
    fn she_steps_aside_when_text_reaches_home_and_returns_when_it_clears() {
        let mut avatar = avatar();
        avatar.pin_form(avatar.set.forms.iter().position(|f| f.name == "full"));
        avatar.appear(AREA);
        run(&mut avatar, 40, 23, &|_, _| false);
        let home = avatar.corner_for(AREA, HOME);
        assert_eq!((avatar.x, avatar.y), home);

        // Text fills rows 0 to 7 across the whole width.
        let text = |_: u16, row: u16| row < 8;
        run(&mut avatar, 200, 23, &text);
        assert!(*rows_at(avatar.y, avatar.size().1).start() >= 8, "y = {}", avatar.y);
        assert_eq!(avatar.x, home.0);

        run(&mut avatar, 300, 23, &|_, _| false);
        assert_eq!((avatar.x, avatar.y), home);
    }

    #[test]
    fn she_keeps_off_the_row_being_typed_on_when_it_is_near_the_top() {
        let mut avatar = avatar();
        avatar.pin_form(avatar.set.forms.iter().position(|f| f.name == "full"));
        avatar.say("first", Mood::Neutral, AREA);
        run(&mut avatar, 600, 5, &|_, _| false);
        // Wherever she rests, bobbing included, she stays off the typing row.
        for _ in 0..BOB_TICKS * 2 {
            run(&mut avatar, 1, 5, &|_, _| false);
            let (_, top) = avatar.placed(AREA);
            let rows = top / 2..=(top + avatar.size().1 as i32 - 1) / 2;
            assert!(!rows.contains(&5), "resting on rows {rows:?}");
        }
    }

    #[test]
    fn with_text_everywhere_she_still_leaves_the_typing_row_clear() {
        let area = Rect::new(0, 0, 100, 30);
        let mut avatar = avatar();
        for cursor_row in 0..area.height {
            avatar.home = None;
            avatar.choose_home(area, cursor_row, &|_, _| true);
            let (_, y) = avatar.home.unwrap();
            assert!(!rows_at(y, avatar.size().1).contains(&cursor_row), "row {cursor_row}");
        }
    }

    #[test]
    fn the_bubble_points_at_her_and_covers_neither_her_nor_the_typing_row() {
        let mut avatar = avatar();
        avatar.pin_form(avatar.set.forms.iter().position(|f| f.name == "full"));
        avatar.spoken = 6;
        avatar.appear(AREA);
        avatar.say("a longer line, so that the bubble wraps onto `three` or more rows of text", Mood::Smug, AREA);
        run(&mut avatar, 40, 23, &|_, _| false);
        assert!(avatar.bubble.as_ref().is_some_and(|b| b.open));
        let mut buf = Buffer::empty(AREA);
        avatar.render(&mut buf, AREA);
        let row = |y: u16| (0..80).map(|x| buf.cell((x, y)).unwrap().symbol().to_string()).collect::<String>();
        assert!(row(23).trim().is_empty(), "typing row: {}", row(23));
        let tip = (0..24).find(|y| row(*y).contains('▗') && row(*y).contains('▟'));
        assert!(tip.is_some(), "no tail drawn");
    }
}
