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
            if cell.bold() { modifier |= Modifier::BOLD; }
            if cell.dim() { modifier |= Modifier::DIM; }
            if cell.italic() { modifier |= Modifier::ITALIC; }
            if cell.underline() { modifier |= Modifier::UNDERLINED; }
            if cell.inverse() { modifier |= Modifier::REVERSED; }
            let style = Style::new()
                .fg(color(cell.fgcolor()))
                .bg(color(cell.bgcolor()))
                .add_modifier(modifier);
            if cell.has_contents() {
                target.set_symbol(cell.contents());
            }
            target.set_style(style);
        }
    }
}
