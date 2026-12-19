//! Jane's avatar: a small sprite that drifts over the terminal, with a speech bubble.
//!
//! It is drawn into the frame after the terminal, so it never touches the shell's own state.

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
};
use schemars::JsonSchema;
use serde::Deserialize;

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

const WIDTH: u16 = 5;
const HEIGHT: u16 = 4;
const BUBBLE_TEXT_WIDTH: usize = 30;

struct Bubble {
    lines: Vec<String>,
    total: usize,
    shown: usize,
    hold: u32,
}

#[derive(Default)]
pub struct Avatar {
    visible: bool,
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    tick: u64,
    mood: Mood,
    bubble: Option<Bubble>,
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

impl Avatar {
    pub fn say(&mut self, text: &str, mood: Mood, area: Rect) {
        if !self.visible {
            self.visible = true;
            self.x = area.width.saturating_sub(WIDTH + 2) as f32;
            self.y = 1.0;
            self.vx = -0.30;
            self.vy = 0.08;
        }
        self.mood = mood;
        let width = BUBBLE_TEXT_WIDTH.min(area.width.saturating_sub(4) as usize).max(8);
        let lines = wrap(text, width);
        let total: usize = lines.iter().map(|l| l.chars().count()).sum();
        // Stay up for three seconds plus reading time (20 ticks per second).
        let hold = 60 + (total as u32 * 3) / 2;
        self.bubble = Some(Bubble { lines, total, shown: 0, hold });
    }

    /// Advance one frame. `cursor_row` is where the player is typing; the avatar keeps off it.
    pub fn update(&mut self, area: Rect, cursor_row: u16) {
        self.tick += 1;
        if !self.visible {
            return;
        }
        if let Some(bubble) = &mut self.bubble {
            if bubble.shown < bubble.total {
                bubble.shown = (bubble.shown + 2).min(bubble.total);
            } else if bubble.hold > 0 {
                bubble.hold -= 1;
            } else {
                self.bubble = None;
                self.mood = Mood::Neutral;
            }
        }

        // Drift slowly while speaking so the bubble stays readable.
        let speed = if self.bubble.is_some() { 0.25 } else { 1.0 };
        let max_x = area.width.saturating_sub(WIDTH) as f32;
        self.x += self.vx * speed;
        if self.x <= 0.0 {
            self.x = 0.0;
            self.vx = self.vx.abs();
        } else if self.x >= max_x {
            self.x = max_x;
            self.vx = -self.vx.abs();
        }

        // Stay on whichever side of the cursor row has more room.
        let rows = area.height;
        let (mut low, mut high) = if cursor_row >= rows / 2 {
            (0.0, cursor_row.saturating_sub(HEIGHT + 1) as f32)
        } else {
            ((cursor_row + 2) as f32, rows.saturating_sub(HEIGHT) as f32)
        };
        if high - low < 1.0 {
            low = 0.0;
            high = rows.saturating_sub(HEIGHT) as f32;
        }
        self.y += self.vy * speed;
        if self.y < low {
            self.y += ((low - self.y) * 0.2).max(0.05);
            self.vy = self.vy.abs();
        } else if self.y > high {
            self.y -= ((self.y - high) * 0.2).max(0.05);
            self.vy = -self.vy.abs();
        }
    }

    fn frame(&self) -> [String; HEIGHT as usize] {
        let blinking = self.tick % 90 < 4;
        let (left, right, mouth) = match self.mood {
            _ if blinking => ('-', '-', '▿'),
            Mood::Neutral => ('o', 'o', '▿'),
            Mood::Curious => ('o', 'O', '▵'),
            Mood::Amused => ('^', '^', '▿'),
            Mood::Smug => ('¬', '¬', '▿'),
            Mood::Alarmed => ('O', 'O', '▵'),
        };
        let tail = ["  ·  ", " ·   ", "  ·  ", "   · "][(self.tick / 6 % 4) as usize];
        [
            " ▄▄▄ ".to_string(),
            format!("▐{left} {right}▌"),
            format!(" ▀{mouth}▀ "),
            tail.to_string(),
        ]
    }

    pub fn render(&self, buf: &mut Buffer, area: Rect) {
        if !self.visible || area.width < WIDTH || area.height < HEIGHT {
            return;
        }
        let tint = match self.mood {
            Mood::Alarmed => Color::Rgb(255, 130, 130),
            Mood::Amused => Color::Rgb(255, 215, 120),
            _ => Color::Rgb(120, 220, 255),
        };
        let style = Style::new().fg(tint).bg(Color::Reset).add_modifier(Modifier::BOLD);
        let x0 = area.x + self.x.round() as u16;
        let y0 = area.y + (self.y.round().max(0.0) as u16).min(area.height - HEIGHT);

        for (dy, line) in self.frame().iter().enumerate() {
            let chars: Vec<char> = line.chars().collect();
            // Cells outside the sprite's outline stay transparent; cells inside are solid.
            let Some(first) = chars.iter().position(|c| *c != ' ') else { continue };
            let last = chars.iter().rposition(|c| *c != ' ').unwrap_or(first);
            for dx in first..=last {
                if let Some(cell) = buf.cell_mut((x0 + dx as u16, y0 + dy as u16)) {
                    cell.reset();
                    cell.set_char(chars[dx]).set_style(style);
                }
            }
        }

        let Some(bubble) = &self.bubble else { return };
        let text_width = bubble.lines.iter().map(|l| l.chars().count()).max().unwrap_or(0) as u16;
        let (bw, bh) = (text_width + 4, bubble.lines.len() as u16 + 2);
        if bw > area.width || bh > area.height {
            return;
        }
        let on_right_half = x0 + WIDTH / 2 > area.x + area.width / 2;
        let bx = if on_right_half {
            x0.saturating_sub(bw + 1).max(area.x)
        } else {
            (x0 + WIDTH + 1).min(area.x + area.width - bw)
        };
        let by = y0.min(area.y + area.height - bh);
        let box_style = Style::new().fg(Color::Rgb(235, 235, 245)).bg(Color::Rgb(38, 40, 58));
        let border = box_style.fg(tint);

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

    #[test]
    fn wrap_breaks_on_words_and_splits_long_ones() {
        assert_eq!(wrap("the quick brown fox", 9), ["the quick", "brown fox"]);
        assert_eq!(wrap("abcdefghij kl", 4), ["abcd", "efgh", "ij", "kl"]);
        assert!(wrap("   ", 10).is_empty());
    }

    #[test]
    fn sprite_leaves_cells_outside_its_outline_untouched() {
        let area = Rect::new(0, 0, 40, 12);
        let mut buf = Buffer::empty(area);
        for y in 0..12 {
            for x in 0..40 {
                buf.cell_mut((x, y)).unwrap().set_char('#');
            }
        }
        let mut avatar = Avatar::default();
        avatar.say("hi", Mood::Neutral, area);
        avatar.bubble = None;
        avatar.render(&mut buf, area);
        let (x0, y0) = (avatar.x.round() as u16, avatar.y.round() as u16);
        // Top row is " ▄▄▄ ": the corners are outside the outline.
        assert_eq!(buf.cell((x0, y0)).unwrap().symbol(), "#");
        assert_eq!(buf.cell((x0 + 1, y0)).unwrap().symbol(), "▄");
        // The gap between the eyes is inside the outline, so it is solid.
        assert_eq!(buf.cell((x0 + 2, y0 + 1)).unwrap().symbol(), " ");
    }

    #[test]
    fn avatar_stays_inside_the_screen_and_off_the_cursor_row() {
        let area = Rect::new(0, 0, 80, 24);
        let mut avatar = Avatar::default();
        avatar.say("hello there", Mood::Curious, area);
        for _ in 0..5000 {
            avatar.update(area, 23);
            assert!(avatar.x >= 0.0 && avatar.x <= 75.0);
            assert!(avatar.y.round() + HEIGHT as f32 <= 23.0, "y = {}", avatar.y);
        }
    }
}
