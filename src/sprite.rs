//! Jane's avatar: a sprite drawn over the terminal, with a speech bubble.
//!
//! It is drawn into the frame after the terminal, so it never touches the shell's own state.
//! She has a home in the upper right and sits there. She leaves it only to speak, and the
//! first time she speaks she makes an entrance.

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::sprites::{Form, Look, SpriteSet};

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
    pub const ALL: [Mood; 5] =
        [Mood::Neutral, Mood::Curious, Mood::Amused, Mood::Smug, Mood::Alarmed];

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

const BUBBLE_TEXT_WIDTH: usize = 30;
/// Home is where her centre rests, as a share of the screen: three-quarters across, a quarter down.
const HOME: (f32, f32) = (0.75, 0.25);
/// Where her centre goes to speak: left of home, so the bubble opens over the emptier right side.
const SPEAK_X: f32 = 0.42;
const CRUISE: f32 = 1.6; // columns per tick; rows move at half this, since cells are tall
const DASH: f32 = 4.5;
const HOME_CHECK_TICKS: u64 = 8;
const FLASH_TICKS: u32 = 12;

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

struct Bubble {
    lines: Vec<String>,
    total: usize,
    shown: usize,
    hold: u32,
    /// The bubble opens once she has arrived where she speaks from.
    open: bool,
}

pub struct Avatar {
    set: SpriteSet,
    state: State,
    x: f32,
    y: f32,
    tick: u64,
    mood: Mood,
    bubble: Option<Bubble>,
    thinking: bool,
    spoken: u32,
    form: usize,
    pinned_form: Option<usize>,
    flash: u32,
    home: Option<(f32, f32)>,
    primary_free_checks: u32,
}

pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let mut word = word.to_string();
        // A word longer than the bubble is split so it can't overflow.
        while word.chars().count() > width {
            if !line.is_empty() {
                lines.push(std::mem::take(&mut line));
            }
            let head: String = word.chars().take(width).collect();
            word = word.chars().skip(width).collect();
            lines.push(head);
        }
        let needed = line.chars().count() + word.chars().count() + usize::from(!line.is_empty());
        if needed > width && !line.is_empty() {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(&word);
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

/// Draw one frame of a form with its top-left corner at (x0, y0), clipped to `clip`.
pub fn draw_form(buf: &mut Buffer, clip: Rect, form: &Form, look: Look, tick: u64, x0: u16, y0: u16, style: Style) {
    let frame = &form.frames[(tick / form.ticks) as usize % form.frames.len()];
    for (dy, row) in frame.iter().enumerate() {
        // Cells outside the sprite's outline stay see-through; cells inside are solid.
        let Some(first) = row.iter().position(|c| *c != ' ') else { continue };
        let last = row.iter().rposition(|c| *c != ' ').unwrap_or(first);
        for dx in first..=last {
            let (x, y) = (x0 + dx as u16, y0 + dy as u16);
            if x >= clip.right() || y >= clip.bottom() {
                continue;
            }
            let ch = match row[dx] {
                '1' => look.left,
                '2' => look.right,
                '3' => look.mouth,
                other => other,
            };
            if let Some(cell) = buf.cell_mut((x, y)) {
                cell.reset();
                cell.set_char(ch).set_style(style);
            }
        }
    }
}

pub fn sprite_style(tint: Color) -> Style {
    Style::new().fg(tint).bg(Color::Reset).add_modifier(Modifier::BOLD)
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
            spoken: 0,
            form,
            pinned_form: None,
            flash: 0,
            home: None,
            primary_free_checks: 0,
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

    fn size(&self) -> (u16, u16) {
        (self.form().width, self.form().height)
    }

    fn max_pos(&self, area: Rect) -> (f32, f32) {
        let (w, h) = self.size();
        (area.width.saturating_sub(w) as f32, area.height.saturating_sub(h) as f32)
    }

    /// Top-left corner that puts her centre at the given share of the screen.
    fn corner_for(&self, area: Rect, share: (f32, f32)) -> (f32, f32) {
        let (w, h) = self.size();
        let (max_x, max_y) = self.max_pos(area);
        let x = (area.width as f32 * share.0 - w as f32 / 2.0).round().clamp(0.0, max_x);
        let y = (area.height as f32 * share.1 - h as f32 / 2.0).round().clamp(0.0, max_y);
        (x, y)
    }

    fn set_form(&mut self, form: usize) {
        if form == self.form {
            return;
        }
        // Keep her centre where it was, so growing doesn't look like a jump sideways.
        let (old_w, old_h) = self.size();
        self.form = form;
        let (w, h) = self.size();
        self.x = (self.x + (old_w as f32 - w as f32) / 2.0).max(0.0);
        self.y = (self.y + (old_h as f32 - h as f32) / 2.0).max(0.0);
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

    pub fn set_thinking(&mut self, thinking: bool) {
        self.thinking = thinking;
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
        let width = BUBBLE_TEXT_WIDTH.min(area.width.saturating_sub(4) as usize).max(8);
        let lines = wrap(text, width);
        let total: usize = lines.iter().map(|l| l.chars().count()).sum();
        // Stay up for three seconds plus reading time (20 ticks per second).
        let hold = 60 + (total as u32 * 3) / 2;
        self.bubble = Some(Bubble { lines, total, shown: 0, hold, open: false });
    }

    /// Where she speaks from: on the roomier side of the row the player is typing on,
    /// with room for the bubble, and away from the newest output just above that row.
    fn speaking_spot(&self, area: Rect, cursor_row: u16) -> (f32, f32) {
        let (_, h) = self.size();
        let bubble_h = self.bubble.as_ref().map_or(0, |b| b.lines.len() as u16 + 2);
        let block = h.max(bubble_h);
        let (x, high) = self.corner_for(area, (SPEAK_X, 0.2));
        let (_, max_y) = self.max_pos(area);
        let y = if cursor_row >= area.height / 2 {
            high.min(cursor_row.saturating_sub(block + 1) as f32)
        } else {
            ((cursor_row + 2) as f32).min(area.height.saturating_sub(block) as f32)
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
            let (x0, y0) = (x as u16, y as u16);
            if x > max_x || y > max_y || (y0..y0 + h).contains(&cursor_row) {
                return false;
            }
            let columns = x0.saturating_sub(1)..(x0 + w + 1).min(area.width);
            (y0..y0 + h).all(|row| columns.clone().all(|column| !occupied(column, row)))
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
        let mut rows: Vec<u16> = (0..=max_y as u16).collect();
        rows.sort_by_key(|row| (*row as i32 - primary.1 as i32).abs());
        let spot = [primary.0, max_x]
            .into_iter()
            .flat_map(|x| rows.iter().map(move |row| (x, *row as f32)))
            .find(|spot| clear(*spot));
        self.home = Some(spot.unwrap_or(primary));
    }

    /// Advance one frame. `cursor_row` is the row the player is typing on, and
    /// `occupied(column, row)` says whether the terminal has text in a cell.
    pub fn update(&mut self, area: Rect, cursor_row: u16, occupied: &dyn Fn(u16, u16) -> bool) {
        self.tick += 1;
        self.flash = self.flash.saturating_sub(1);
        if self.state == State::Hidden {
            return;
        }
        if self.home.is_none() || (self.state == State::Idle && self.tick % HOME_CHECK_TICKS == 0) {
            self.choose_home(area, cursor_row, occupied);
        }

        let (target, speed) = match self.state {
            State::Entrance(0) => (self.entrance_turn(area, cursor_row), DASH),
            State::Entrance(_) => (self.speaking_spot(area, cursor_row), DASH),
            State::Attention => (self.speaking_spot(area, cursor_row), CRUISE),
            _ => (self.home.unwrap_or_else(|| self.corner_for(area, HOME)), CRUISE),
        };
        approach(&mut self.x, target.0, speed);
        approach(&mut self.y, target.1, speed / 2.0);
        let (max_x, max_y) = self.max_pos(area);
        self.x = self.x.clamp(0.0, max_x);
        self.y = self.y.clamp(0.0, max_y);
        let arrived = (self.x - target.0.min(max_x)).abs() < 0.5 && (self.y - target.1.min(max_y)).abs() < 0.5;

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
        } else if bubble.hold > 0 {
            bubble.hold -= 1;
        } else {
            self.bubble = None;
            self.mood = Mood::Neutral;
            self.state = State::Idle;
        }
    }

    pub fn render(&self, buf: &mut Buffer, area: Rect) {
        let (w, h) = self.size();
        if self.state == State::Hidden || area.width < w || area.height < h {
            return;
        }
        let speaking = self.bubble.as_ref().is_some_and(|b| b.open);
        let pondering = self.thinking && !speaking;
        let overlay = if pondering {
            Some("thinking")
        } else if self.tick % 90 < 4 {
            Some("blink")
        } else {
            None
        };
        let look = self.set.look(self.mood.name(), overlay);
        let tint = if self.flash > 0 && self.flash % 4 < 2 { Color::White } else { look.tint };
        let x0 = area.x + (self.x.round() as u16).min(area.width - w);
        let y0 = area.y + (self.y.round() as u16).min(area.height - h);
        draw_form(buf, area, self.form(), look, self.tick, x0, y0, sprite_style(tint));

        if pondering {
            // Three dots that fill in one at a time, beside her head.
            let dots = (self.tick / 5 % 4) as u16;
            let left = if x0 + w + 4 <= area.right() { x0 + w + 1 } else { x0.saturating_sub(4) };
            for i in 0..dots {
                if let Some(cell) = buf.cell_mut((left + i, y0)) {
                    cell.reset();
                    cell.set_char('·').set_style(sprite_style(look.tint));
                }
            }
        }

        let Some(bubble) = self.bubble.as_ref().filter(|b| b.open) else { return };
        let text_width = bubble.lines.iter().map(|l| l.chars().count()).max().unwrap_or(0) as u16;
        let (bw, bh) = (text_width + 4, bubble.lines.len() as u16 + 2);
        if bw > area.width || bh > area.height {
            return;
        }
        let on_right_half = x0 + w / 2 > area.x + area.width / 2;
        let bx = if on_right_half {
            x0.saturating_sub(bw + 1).max(area.x)
        } else {
            (x0 + w + 1).min(area.x + area.width - bw)
        };
        let by = y0.min(area.y + area.height - bh);
        let box_style = Style::new().fg(Color::Rgb(235, 235, 245)).bg(Color::Rgb(38, 40, 58));
        let border = box_style.fg(look.tint);

        let mut remaining = bubble.shown;
        for row in 0..bh {
            for col in 0..bw {
                let Some(cell) = buf.cell_mut((bx + col, by + row)) else { continue };
                cell.reset();
                let edge_row = row == 0 || row == bh - 1;
                let edge_col = col == 0 || col == bw - 1;
                let (ch, st) = match (edge_row, edge_col) {
                    (true, true) => (
                        match (row == 0, col == 0) {
                            (true, true) => '╭',
                            (true, false) => '╮',
                            (false, true) => '╰',
                            (false, false) => '╯',
                        },
                        border,
                    ),
                    (true, false) => ('─', border),
                    (false, true) => ('│', border),
                    (false, false) => (' ', box_style),
                };
                cell.set_char(ch).set_style(st);
            }
            if row > 0 && row < bh - 1 {
                let line = &bubble.lines[(row - 1) as usize];
                for (i, ch) in line.chars().enumerate() {
                    if remaining == 0 {
                        break;
                    }
                    remaining -= 1;
                    if let Some(cell) = buf.cell_mut((bx + 2 + i as u16, by + row)) {
                        cell.set_char(ch).set_style(box_style);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sprites;

    const AREA: Rect = Rect { x: 0, y: 0, width: 80, height: 24 };

    fn avatar() -> Avatar {
        Avatar::new(sprites::parse(sprites::EMBEDDED).unwrap())
    }

    fn run(avatar: &mut Avatar, ticks: u32, cursor_row: u16, occupied: &dyn Fn(u16, u16) -> bool) {
        for _ in 0..ticks {
            avatar.update(AREA, cursor_row, occupied);
            let (w, h) = avatar.size();
            assert!(avatar.x >= 0.0 && avatar.x + w as f32 <= 80.0, "x = {}", avatar.x);
            assert!(avatar.y >= 0.0 && avatar.y + h as f32 <= 24.0, "y = {}", avatar.y);
        }
    }

    #[test]
    fn wrap_breaks_on_words_and_splits_long_ones() {
        assert_eq!(wrap("the quick brown fox", 9), ["the quick", "brown fox"]);
        assert_eq!(wrap("abcdefghij kl", 4), ["abcd", "efgh", "ij", "kl"]);
        assert!(wrap("   ", 10).is_empty());
    }

    #[test]
    fn sprite_leaves_cells_outside_its_outline_untouched() {
        let mut buf = Buffer::empty(AREA);
        for y in 0..24 {
            for x in 0..80 {
                buf.cell_mut((x, y)).unwrap().set_char('#');
            }
        }
        let set = sprites::parse(sprites::EMBEDDED).unwrap();
        let full = set.forms.iter().find(|f| f.name == "full").unwrap();
        let look = set.look("neutral", None);
        draw_form(&mut buf, AREA, full, look, 0, 10, 5, sprite_style(look.tint));
        // Top row is " ▄▀▀▀▀▀▄ ": the corners are outside the outline.
        assert_eq!(buf.cell((10, 5)).unwrap().symbol(), "#");
        assert_eq!(buf.cell((11, 5)).unwrap().symbol(), "▄");
        // Eyes are filled in, and the gap between them is inside the outline, so it is solid.
        assert_eq!(buf.cell((13, 6)).unwrap().symbol(), "o");
        assert_eq!(buf.cell((14, 6)).unwrap().symbol(), " ");
        // Nothing is drawn past the clip edge.
        draw_form(&mut buf, Rect::new(0, 0, 12, 24), full, look, 0, 10, 10, sprite_style(look.tint));
        assert_eq!(buf.cell((12, 11)).unwrap().symbol(), "#");
    }

    #[test]
    fn she_appears_at_home_and_stays_put() {
        let mut avatar = avatar();
        avatar.appear(AREA);
        run(&mut avatar, 400, 23, &|_, _| false);
        assert_eq!(avatar.state(), State::Idle);
        // The spark is one cell, so its corner is its centre: 3/4 across, 1/4 down.
        assert_eq!((avatar.x, avatar.y), (60.0, 6.0));
    }

    #[test]
    fn first_words_are_an_entrance_and_then_she_goes_home() {
        let mut avatar = avatar();
        avatar.appear(AREA);
        avatar.say("hello there", Mood::Curious, AREA);
        assert_eq!(avatar.state(), State::Entrance(0));
        assert_eq!(avatar.form().name, "wisp");
        let mut leftmost = f32::MAX;
        let mut spoke_at = None;
        for tick in 0..600 {
            run(&mut avatar, 1, 23, &|_, _| false);
            leftmost = leftmost.min(avatar.x);
            if spoke_at.is_none() && avatar.bubble.as_ref().is_some_and(|b| b.open) {
                spoke_at = Some((tick, avatar.x, avatar.y));
            }
        }
        // She swept out to the left edge, then spoke within three seconds, clear of the bottom row.
        assert!(leftmost < 16.0, "leftmost = {leftmost}");
        let (tick, x, y) = spoke_at.expect("the bubble opened");
        assert!(tick < 30, "bubble opened at tick {tick}");
        assert!(x < 40.0 && y + 3.0 < 23.0);
        // And she ended up back home with nothing to say.
        assert_eq!(avatar.state(), State::Idle);
        assert!(avatar.bubble.is_none());
        assert_eq!((avatar.x, avatar.y), avatar.corner_for(AREA, HOME));
    }

    #[test]
    fn later_words_skip_the_entrance_and_she_grows() {
        let mut avatar = avatar();
        for _ in 0..5 {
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

        // Text fills rows 0 to 11 across the whole width.
        let text = |_: u16, row: u16| row < 12;
        run(&mut avatar, 200, 23, &text);
        assert!(avatar.y >= 12.0, "y = {}", avatar.y);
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
        let rows = avatar.y as u16..avatar.y as u16 + 5;
        assert!(!rows.contains(&5), "resting on rows {rows:?}");
    }
}
