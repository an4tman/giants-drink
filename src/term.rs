//! Paints the emulator's cell grid into the frame.

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
};

fn color(c: vt100::Color) -> Color {
    match c {
        vt100::Color::Default => Color::Reset,
        vt100::Color::Idx(i) => Color::Indexed(i),
        vt100::Color::Rgb(r, g, b) => Color::Rgb(r, g, b),
    }
}

pub fn draw(screen: &vt100::Screen, buf: &mut Buffer, area: Rect) {
    for row in 0..area.height {
        for col in 0..area.width {
            let Some(target) = buf.cell_mut((area.x + col, area.y + row)) else { continue };
            target.reset();
            let Some(cell) = screen.cell(row, col) else { continue };
            if cell.is_wide_continuation() {
                continue;
            }
            let mut modifier = Modifier::empty();
            if cell.bold() {
                modifier |= Modifier::BOLD;
            }
            if cell.dim() {
                modifier |= Modifier::DIM;
            }
            if cell.italic() {
                modifier |= Modifier::ITALIC;
            }
            if cell.underline() {
                modifier |= Modifier::UNDERLINED;
            }
            if cell.inverse() {
                modifier |= Modifier::REVERSED;
            }
            let style = Style::new().fg(color(cell.fgcolor())).bg(color(cell.bgcolor())).add_modifier(modifier);
            if cell.has_contents() {
                target.set_symbol(cell.contents());
            }
            target.set_style(style);
        }
    }
}

/// The note shown while the view is scrolled back: `-- 42 lines back --`.
pub fn scrolled_note(back: usize) -> String {
    format!(" -- {back} {} back -- ", if back == 1 { "line" } else { "lines" })
}

/// Where the note goes: the right end of the bottom row. Nothing when the view is at the
/// bottom, or when the screen is too narrow to hold the note and leave half the row free.
pub fn scrolled_place(area: Rect, back: usize) -> Option<Rect> {
    let width = scrolled_note(back).len() as u16;
    (back > 0 && area.height > 0 && width <= area.width / 2)
        .then(|| Rect::new(area.x + area.width - width, area.y + area.height - 1, width, 1))
}

/// Draws the note over the grid, dim, so the player knows why the prompt is out of sight.
pub fn draw_scrolled(buf: &mut Buffer, area: Rect, back: usize) {
    let Some(place) = scrolled_place(area, back) else { return };
    let style = Style::new().fg(Color::Indexed(245)).bg(Color::Indexed(236));
    for x in place.x..place.x + place.width {
        if let Some(cell) = buf.cell_mut((x, place.y)) {
            cell.reset();
        }
    }
    buf.set_stringn(place.x, place.y, scrolled_note(back), place.width as usize, style);
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect { x: 0, y: 0, width: 100, height: 24 };

    #[test]
    fn the_note_counts_lines() {
        assert_eq!(scrolled_note(1), " -- 1 line back -- ");
        assert_eq!(scrolled_note(42), " -- 42 lines back -- ");
    }

    #[test]
    fn the_note_sits_at_the_right_end_of_the_bottom_row() {
        assert_eq!(scrolled_place(AREA, 0), None);
        assert_eq!(scrolled_place(AREA, 42), Some(Rect::new(79, 23, 21, 1)));
        assert_eq!(scrolled_place(AREA, 2000), Some(Rect::new(77, 23, 23, 1)));
        // Too narrow to spare the room.
        assert_eq!(scrolled_place(Rect::new(0, 0, 30, 24), 42), None);
        assert_eq!(scrolled_place(Rect::new(0, 0, 100, 0), 42), None);
    }

    #[test]
    fn the_note_is_drawn_over_the_grid_and_only_when_scrolled_back() {
        let mut parser = vt100::Parser::new(crate::nonzero(24), crate::nonzero(100), 100);
        for n in 0..60 {
            parser.process(format!("line {n} {}\r\n", "x".repeat(90)).as_bytes());
        }
        let row = |buf: &Buffer, y: u16| -> String { (0..100).map(|x| buf[(x, y)].symbol()).collect() };

        let mut buf = Buffer::empty(AREA);
        draw(parser.screen(), &mut buf, AREA);
        draw_scrolled(&mut buf, AREA, parser.screen().scrollback());
        assert_eq!(row(&buf, 23).trim(), "", "at the bottom the last row is the empty line");
        assert!(row(&buf, 22).starts_with("line 59 x"));

        parser.screen_mut().set_scrollback(7);
        let mut buf = Buffer::empty(AREA);
        draw(parser.screen(), &mut buf, AREA);
        draw_scrolled(&mut buf, AREA, parser.screen().scrollback());
        assert!(row(&buf, 23).starts_with("line 53 x"), "{}", row(&buf, 23));
        assert!(row(&buf, 23).ends_with("x -- 7 lines back -- "), "{}", row(&buf, 23));
        assert!(row(&buf, 22).trim_end().ends_with("xxxx"), "only the bottom row is covered");
    }
}
