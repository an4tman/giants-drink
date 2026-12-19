//! Jane's suggestions: one command offered as faint "ghost" text on the player's empty
//! command line, with a small Tab key beside it. Drawn into the frame over the terminal grid,
//! never written to the shell, until the player accepts it.

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
};

use crate::sprite::Mood;

/// A suggestion waiting for the player.
pub struct Ghost {
    pub command: String,
    pub comment: String,
    pub mood: Mood,
    /// Drawn on the line right now (the player is at a prompt with nothing typed).
    pub visible: bool,
    /// Has been drawn at least once.
    pub shown: bool,
}

const GAP: u16 = 2;
const CHIP: &str = " ⇥ tab ";
const CHIP_WIDTH: u16 = 7;

/// Where a ghost goes: on `row`, from `x` for `width` cells (command, gap and chip).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub row: u16,
    pub x: u16,
    pub width: u16,
    /// Cells of the command that fit (it is cut with an ellipsis if not all).
    pub command_width: u16,
    pub chip: bool,
}

/// Lays the ghost out after the cursor, cutting the command if the line is too short.
pub fn place(area: Rect, cursor: (u16, u16), command: &str) -> Option<Place> {
    let (row, col) = cursor;
    if row >= area.height || col >= area.width {
        return None;
    }
    let room = area.width - col;
    let wanted = command.chars().count().min(u16::MAX as usize) as u16;
    if room >= wanted + GAP + CHIP_WIDTH {
        return Some(Place { row, x: col, width: wanted + GAP + CHIP_WIDTH, command_width: wanted, chip: true });
    }
    // Not enough room: keep the chip and cut the command, as long as some of it shows.
    if room >= 6 + GAP + CHIP_WIDTH {
        let command_width = room - GAP - CHIP_WIDTH;
        return Some(Place { row, x: col, width: room, command_width, chip: true });
    }
    (room >= 4).then_some(Place { row, x: col, width: room, command_width: room, chip: false })
}

fn ghost_style() -> Style {
    Style::default().fg(Color::Indexed(244)).add_modifier(Modifier::ITALIC)
}

fn chip_style() -> Style {
    Style::default().fg(Color::Indexed(250)).bg(Color::Indexed(237))
}

pub fn render(buf: &mut Buffer, area: Rect, cursor: (u16, u16), command: &str) {
    let Some(place) = place(area, cursor, command) else { return };
    let y = area.y + place.row;
    let x = area.x + place.x;
    let full = command.chars().count() as u16 <= place.command_width;
    let shown: String = if full {
        command.to_string()
    } else {
        let mut cut: String = command.chars().take(place.command_width.saturating_sub(1) as usize).collect();
        cut.push('…');
        cut
    };
    // Clear the cells first so nothing from the grid shows through.
    for dx in 0..place.width {
        if let Some(cell) = buf.cell_mut((x + dx, y)) {
            cell.reset();
        }
    }
    buf.set_stringn(x, y, &shown, place.command_width as usize, ghost_style());
    if place.chip {
        let chip_x = x + place.command_width + GAP;
        buf.set_stringn(chip_x, y, CHIP, CHIP_WIDTH as usize, chip_style());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_after_the_cursor_and_cuts_to_fit() {
        let area = Rect::new(0, 0, 40, 10);
        let p = place(area, (3, 18), "ls -la").unwrap();
        assert_eq!(p, Place { row: 3, x: 18, width: 6 + 2 + 7, command_width: 6, chip: true });

        let p = place(area, (3, 18), "find / -name note.txt").unwrap();
        assert_eq!(p.width, 22);
        assert_eq!(p.command_width, 13);
        assert!(p.chip);

        let p = place(area, (3, 34), "ls -la").unwrap();
        assert!(!p.chip);
        assert_eq!(p.command_width, 6);
        assert_eq!(place(area, (3, 38), "ls"), None);
        assert_eq!(place(area, (10, 0), "ls"), None);
    }

    #[test]
    fn draws_dim_text_and_a_chip() {
        let area = Rect::new(0, 0, 40, 2);
        let mut buf = Buffer::empty(area);
        render(&mut buf, area, (0, 2), "cat note.txt");
        let row: String = (0..40).map(|x| buf[(x, 0)].symbol().to_string()).collect();
        assert_eq!(row.trim_end(), "  cat note.txt   ⇥ tab");
        assert_eq!(buf[(2, 0)].fg, Color::Indexed(244));
        assert_eq!(buf[(17, 0)].bg, Color::Indexed(237));

        let mut buf = Buffer::empty(area);
        render(&mut buf, area, (1, 20), "find / -name note.txt -print");
        let row: String = (0..40).map(|x| buf[(x, 1)].symbol().to_string()).collect();
        assert_eq!(row.trim_end(), format!("{}find / -na…   ⇥ tab", " ".repeat(20)));
    }
}
