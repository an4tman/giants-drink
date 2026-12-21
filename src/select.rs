//! Selecting text with the mouse.
//!
//! The game captures the mouse so that the wheel can scroll its view, which takes away the
//! terminal's own drag-to-select. This gives it back: drag to select, double-click for a
//! word, triple-click for a line. The text is read from what is on the screen, so that
//! Jane's words can be copied as well as the shell's. On release it goes to the clipboard
//! and to the primary selection through OSC 52, which the host terminal acts on. (Holding
//! Shift still reaches the terminal's own selection, for terminals without OSC 52.)

use std::time::{Duration, Instant};

use ratatui::{buffer::Buffer, layout::Rect, style::Modifier};

/// A cell on the screen: column, row.
pub type Cell = (u16, u16);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Selection {
    /// Where the button went down, and where the pointer is now. Both cells are included.
    pub anchor: Cell,
    pub head: Cell,
    /// The button is still down.
    pub dragging: bool,
}

impl Selection {
    /// First and last cell in reading order.
    pub fn ordered(&self) -> (Cell, Cell) {
        let key = |(column, row): Cell| (row, column);
        if key(self.anchor) <= key(self.head) { (self.anchor, self.head) } else { (self.head, self.anchor) }
    }

    pub fn contains(&self, column: u16, row: u16) -> bool {
        let ((first_column, first_row), (last_column, last_row)) = self.ordered();
        (row > first_row || (row == first_row && column >= first_column))
            && (row < last_row || (row == last_row && column <= last_column))
    }

    /// The selected text as shown in `shown`. `wrapped` says whether a row of the terminal
    /// runs on into the next, so that a long line the terminal folded comes back whole.
    pub fn text(&self, shown: &Buffer, wrapped: impl Fn(u16) -> bool) -> String {
        let area = shown.area;
        let ((first_column, first_row), (last_column, last_row)) = self.ordered();
        let mut text = String::new();
        for row in first_row..=last_row.min(area.height.saturating_sub(1)) {
            let from = if row == first_row { first_column } else { 0 };
            let to = if row == last_row { last_column } else { area.width.saturating_sub(1) };
            let mut line = String::new();
            for column in from..=to.min(area.width.saturating_sub(1)) {
                line.push_str(shown[(area.x + column, area.y + row)].symbol());
            }
            let runs_on = row < last_row && wrapped(row);
            // Blank cells to the right of a line's text are not part of it.
            text.push_str(if runs_on { &line } else { line.trim_end() });
            if row < last_row && !runs_on {
                text.push('\n');
            }
        }
        text
    }
}

/// Counts clicks: a press soon after the last one, on the same cell, is a double or triple.
#[derive(Default)]
pub struct Clicks {
    last: Option<(Instant, Cell)>,
    count: u8,
}

impl Clicks {
    pub fn press(&mut self, at: Cell, now: Instant) -> u8 {
        let again = self.last.is_some_and(|(when, cell)| cell == at && now.duration_since(when) < Duration::from_millis(400));
        self.count = if again { self.count % 3 + 1 } else { 1 };
        self.last = Some((now, at));
        self.count
    }
}

/// The run of non-blank cells around `at`, or `None` on a blank cell.
pub fn word_at(shown: &Buffer, at: Cell) -> Option<Selection> {
    let (column, row) = at;
    let area = shown.area;
    if row >= area.height || column >= area.width {
        return None;
    }
    let filled = |column: u16| !shown[(area.x + column, area.y + row)].symbol().trim().is_empty();
    if !filled(column) {
        return None;
    }
    let (mut first, mut last) = (column, column);
    while first > 0 && filled(first - 1) {
        first -= 1;
    }
    while last + 1 < area.width && filled(last + 1) {
        last += 1;
    }
    Some(Selection { anchor: (first, row), head: (last, row), dragging: false })
}

/// The whole of a row.
pub fn line_at(shown: &Buffer, row: u16) -> Selection {
    Selection { anchor: (0, row), head: (shown.area.width.saturating_sub(1), row), dragging: false }
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (chunk[0] as u32) << 16 | (*chunk.get(1).unwrap_or(&0) as u32) << 8 | *chunk.get(2).unwrap_or(&0) as u32;
        out.push(ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(ALPHABET[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { ALPHABET[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { ALPHABET[n as usize & 63] as char } else { '=' });
    }
    out
}

/// What to send the host terminal so that `text` lands on the clipboard and in the primary
/// selection (the one a middle click pastes).
pub fn copy_sequence(text: &str) -> String {
    let data = base64(text.as_bytes());
    format!("\x1b]52;c;{data}\x07\x1b]52;p;{data}\x07")
}

/// Shows the selection by reversing its cells.
pub fn render(buf: &mut Buffer, area: Rect, selection: &Selection) {
    let ((_, first_row), (_, last_row)) = selection.ordered();
    for row in first_row..=last_row.min(area.height.saturating_sub(1)) {
        for column in 0..area.width {
            if selection.contains(column, row) {
                if let Some(cell) = buf.cell_mut((area.x + column, area.y + row)) {
                    cell.modifier.toggle(Modifier::REVERSED);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(lines: &[&str]) -> Buffer {
        let mut buf = Buffer::empty(Rect::new(0, 0, 20, lines.len() as u16));
        for (row, line) in lines.iter().enumerate() {
            buf.set_string(0, row as u16, line, ratatui::style::Style::default());
        }
        buf
    }

    #[test]
    fn a_selection_reads_in_order_whichever_way_it_was_dragged() {
        let forward = Selection { anchor: (3, 0), head: (1, 2), dragging: false };
        let backward = Selection { anchor: (1, 2), head: (3, 0), dragging: false };
        assert_eq!(forward.ordered(), ((3, 0), (1, 2)));
        assert_eq!(backward.ordered(), forward.ordered());
        assert!(forward.contains(19, 0) && forward.contains(0, 1) && forward.contains(1, 2));
        assert!(!forward.contains(2, 0) && !forward.contains(2, 2));
    }

    #[test]
    fn selected_text_spans_rows_without_the_blank_ends() {
        let buf = shown(&["alpha beta", "gamma", "delta epsilon"]);
        let all = Selection { anchor: (6, 0), head: (4, 2), dragging: false };
        assert_eq!(all.text(&buf, |_| false), "beta\ngamma\ndelta");
        let one = Selection { anchor: (0, 1), head: (19, 1), dragging: false };
        assert_eq!(one.text(&buf, |_| false), "gamma");
    }

    #[test]
    fn a_line_the_terminal_folded_is_copied_whole() {
        let buf = shown(&["cat /a/very/long/pat", "h/to/a/file", "next"]);
        let all = Selection { anchor: (0, 0), head: (3, 2), dragging: false };
        assert_eq!(all.text(&buf, |row| row == 0), "cat /a/very/long/path/to/a/file\nnext");
    }

    #[test]
    fn a_double_click_takes_the_word_and_a_triple_the_line() {
        let buf = shown(&["cat /etc/passwd now"]);
        let word = word_at(&buf, (7, 0)).unwrap();
        assert_eq!(word.text(&buf, |_| false), "/etc/passwd");
        assert_eq!(word_at(&buf, (3, 0)), None);
        assert_eq!(word_at(&buf, (7, 9)), None);
        assert_eq!(line_at(&buf, 0).text(&buf, |_| false), "cat /etc/passwd now");
    }

    #[test]
    fn clicks_count_up_to_three_on_one_cell_and_start_again_elsewhere() {
        let mut clicks = Clicks::default();
        let now = Instant::now();
        assert_eq!(clicks.press((1, 1), now), 1);
        assert_eq!(clicks.press((1, 1), now + Duration::from_millis(100)), 2);
        assert_eq!(clicks.press((1, 1), now + Duration::from_millis(200)), 3);
        assert_eq!(clicks.press((1, 1), now + Duration::from_millis(300)), 1);
        assert_eq!(clicks.press((2, 1), now + Duration::from_millis(350)), 1);
        assert_eq!(clicks.press((2, 1), now + Duration::from_millis(900)), 1);
    }

    #[test]
    fn the_copy_sequence_carries_the_text_in_base64_to_both_selections() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(copy_sequence("ls"), "\x1b]52;c;bHM=\x07\x1b]52;p;bHM=\x07");
    }
}
