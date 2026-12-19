//! Sprite data: Jane's forms, faces and growth order, read from a text file.
//!
//! The format is described at the top of `assets/jane.sprites`.

use std::collections::HashMap;

use anyhow::{anyhow, bail, Context, Result};
use ratatui::style::Color;

pub const EMBEDDED: &str = include_str!("../assets/jane.sprites");
const LOCAL_FILE: &str = "assets/jane.sprites";
pub const MOODS: [&str; 5] = ["neutral", "curious", "amused", "smug", "alarmed"];
pub const OVERLAYS: [&str; 2] = ["blink", "thinking"];

/// One line of `[faces]`. `None` keeps whatever the mood underneath has.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Face {
    left: Option<char>,
    right: Option<char>,
    mouth: Option<char>,
    tint: Option<Color>,
}

/// A face ready to draw: a mood, with an overlay such as a blink applied on top.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub left: char,
    pub right: char,
    pub mouth: char,
    pub tint: Color,
}

#[derive(Clone, Debug)]
pub struct Form {
    pub name: String,
    /// Screen ticks each frame stays up.
    pub ticks: u64,
    /// Every frame is padded to `width` by `height`.
    pub frames: Vec<Vec<Vec<char>>>,
    pub width: u16,
    pub height: u16,
}

#[derive(Clone, Debug)]
pub struct SpriteSet {
    faces: HashMap<String, Face>,
    pub forms: Vec<Form>,
    /// (index into `forms`, times spoken before she takes that form), in rising order.
    pub growth: Vec<(usize, u32)>,
}

impl SpriteSet {
    pub fn look(&self, mood: &str, overlay: Option<&str>) -> Look {
        let base = self.faces.get(mood).copied().unwrap_or_default();
        let over = overlay.and_then(|name| self.faces.get(name)).copied().unwrap_or_default();
        Look {
            left: over.left.or(base.left).unwrap_or('o'),
            right: over.right.or(base.right).unwrap_or('o'),
            mouth: over.mouth.or(base.mouth).unwrap_or('-'),
            tint: over.tint.or(base.tint).unwrap_or(Color::Cyan),
        }
    }

    /// The form she has grown into after speaking `spoken` times.
    pub fn form_for(&self, spoken: u32) -> usize {
        let reached = self.growth.iter().rev().find(|(_, after)| *after <= spoken);
        reached.or(self.growth.first()).map_or(0, |(form, _)| *form)
    }
}

fn colour(token: &str) -> Result<Color> {
    let hex = token.strip_prefix('#').filter(|h| h.len() == 6 && h.is_ascii());
    let hex = hex.ok_or_else(|| anyhow!("colour must look like #78dcff, got '{token}'"))?;
    let part = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16);
    match (part(0), part(2), part(4)) {
        (Ok(r), Ok(g), Ok(b)) => Ok(Color::Rgb(r, g, b)),
        _ => bail!("colour must look like #78dcff, got '{token}'"),
    }
}

fn glyph(token: &str) -> Result<Option<char>> {
    let mut chars = token.chars();
    match (chars.next(), chars.next()) {
        (Some('='), None) => Ok(None),
        (Some(c), None) => Ok(Some(c)),
        _ => bail!("expected a single character, got '{token}'"),
    }
}

fn face(tokens: &[&str]) -> Result<Face> {
    if tokens.len() < 3 || tokens.len() > 4 {
        bail!("a face is: name left right mouth [colour]");
    }
    Ok(Face {
        left: glyph(tokens[0])?,
        right: glyph(tokens[1])?,
        mouth: glyph(tokens[2])?,
        tint: tokens.get(3).map(|t| colour(t)).transpose()?,
    })
}

enum Section {
    None,
    Faces,
    Growth,
    Form,
}

pub fn parse(text: &str) -> Result<SpriteSet> {
    let mut faces = HashMap::new();
    let mut growth_names: Vec<(String, u32)> = Vec::new();
    // Each form as (name, ticks, frames of rows); the last frame is the one being read.
    let mut raw: Vec<(String, u64, Vec<Vec<String>>)> = Vec::new();
    let mut section = Section::None;

    for (index, line) in text.lines().enumerate() {
        let line = line.trim_end();
        let at = || format!("line {}", index + 1);
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        if line == "[faces]" {
            section = Section::Faces;
            continue;
        }
        if line == "[growth]" {
            section = Section::Growth;
            continue;
        }
        if let Some(name) = line.strip_prefix("[form ").and_then(|l| l.strip_suffix(']')) {
            let name = name.trim().to_string();
            if raw.iter().any(|(other, ..)| *other == name) {
                bail!("{}: form '{name}' is defined twice", at());
            }
            raw.push((name, 6, vec![Vec::new()]));
            section = Section::Form;
            continue;
        }
        let tokens: Vec<&str> = line.split_whitespace().collect();
        match section {
            Section::None => bail!("{}: text before the first [section]", at()),
            Section::Faces => {
                faces.insert(tokens[0].to_string(), face(&tokens[1..]).with_context(at)?);
            }
            Section::Growth => {
                let count = tokens.get(1).and_then(|t| t.parse().ok());
                let count = count.ok_or_else(|| anyhow!("{}: expected 'form count'", at()))?;
                growth_names.push((tokens[0].to_string(), count));
            }
            Section::Form => {
                let (_, ticks, frames) = raw.last_mut().expect("a form is open");
                if let ["ticks", n] = tokens[..] {
                    *ticks = n.parse::<u64>().ok().filter(|n| *n > 0).with_context(at)?;
                } else if line == "---" {
                    frames.push(Vec::new());
                } else {
                    frames.last_mut().expect("a frame is open").push(line.to_string());
                }
            }
        }
    }

    for name in MOODS {
        let face = faces.get(name).ok_or_else(|| anyhow!("[faces] is missing '{name}'"))?;
        if face.left.is_none() || face.right.is_none() || face.mouth.is_none() || face.tint.is_none() {
            bail!("face '{name}' is a mood, so it needs all three glyphs and a colour");
        }
    }
    for name in OVERLAYS {
        if !faces.contains_key(name) {
            bail!("[faces] is missing '{name}'");
        }
    }

    let mut forms = Vec::new();
    for (name, ticks, frames) in raw {
        if frames.iter().any(Vec::is_empty) {
            bail!("form '{name}' has an empty frame");
        }
        let width = frames.iter().flatten().map(|row| row.chars().count()).max().unwrap_or(0);
        let height = frames.iter().map(Vec::len).max().unwrap_or(0);
        let frames = frames
            .iter()
            .map(|frame| {
                let mut rows: Vec<Vec<char>> = frame
                    .iter()
                    .map(|row| {
                        let mut cells: Vec<char> = row.chars().collect();
                        cells.resize(width, ' ');
                        cells
                    })
                    .collect();
                rows.resize(height, vec![' '; width]);
                rows
            })
            .collect();
        forms.push(Form { name, ticks, frames, width: width as u16, height: height as u16 });
    }
    if forms.is_empty() {
        bail!("no [form ...] sections");
    }

    let mut growth = Vec::new();
    for (name, after) in growth_names {
        let form = forms.iter().position(|f| f.name == name);
        growth.push((form.ok_or_else(|| anyhow!("[growth] names unknown form '{name}'"))?, after));
    }
    if growth.first().map(|(_, after)| *after) != Some(0) {
        bail!("[growth] must start with a form at 0");
    }
    if growth.windows(2).any(|pair| pair[0].1 >= pair[1].1) {
        bail!("[growth] counts must rise");
    }
    Ok(SpriteSet { faces, forms, growth })
}

/// Load the sprites and say where they came from: the file named by
/// `GIANTS_DRINK_SPRITES`, else `assets/jane.sprites` under the current directory,
/// else the copy built into the program.
pub fn load() -> Result<(SpriteSet, String)> {
    let path = match std::env::var("GIANTS_DRINK_SPRITES") {
        Ok(path) => Some(path),
        Err(_) => std::path::Path::new(LOCAL_FILE).exists().then(|| LOCAL_FILE.to_string()),
    };
    match path {
        Some(path) => {
            let text = std::fs::read_to_string(&path).with_context(|| format!("reading {path}"))?;
            Ok((parse(&text).with_context(|| format!("in {path}"))?, path))
        }
        None => Ok((parse(EMBEDDED).context("in the built-in sprites")?, "built-in".into())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_sprites_parse_and_grow_from_spark_to_full() {
        let set = parse(EMBEDDED).unwrap();
        assert_eq!(set.forms[set.form_for(0)].name, "spark");
        assert_eq!(set.forms[set.form_for(1)].name, "wisp");
        assert_eq!(set.forms[set.form_for(4)].name, "sketch");
        assert_eq!(set.forms[set.form_for(99)].name, "full");
        let full = &set.forms[set.form_for(99)];
        assert_eq!((full.width, full.height), (9, 5));
        for form in &set.forms {
            for frame in &form.frames {
                assert_eq!(frame.len(), form.height as usize);
                assert!(frame.iter().all(|row| row.len() == form.width as usize));
            }
        }
    }

    #[test]
    fn an_overlay_keeps_what_it_marks_with_equals() {
        let set = parse(EMBEDDED).unwrap();
        let plain = set.look("alarmed", None);
        let blink = set.look("alarmed", Some("blink"));
        assert_eq!((blink.left, blink.mouth, blink.tint), ('-', plain.mouth, plain.tint));
        assert_ne!(set.look("neutral", Some("thinking")).tint, set.look("neutral", None).tint);
    }

    #[test]
    fn mistakes_are_reported_with_a_reason() {
        let broken = EMBEDDED.replace("wisp       1", "ghost      1");
        assert!(format!("{:#}", parse(&broken).unwrap_err()).contains("unknown form 'ghost'"));
        let broken = EMBEDDED.replace("#ff8282", "red");
        assert!(format!("{:#}", parse(&broken).unwrap_err()).contains("line 14"));
        assert!(parse("stray").is_err());
    }
}
