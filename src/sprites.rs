//! Sprite data: Jane's palette, forms, faces and growth order, read from a text file.
//!
//! The format is described at the top of `assets/jane.sprites`. Forms are pixel art: one
//! character per pixel, each a key into the palette. Faces are small patches laid over a
//! form, so an expression is drawn once per face set rather than once per body.

use std::collections::HashMap;

use anyhow::{anyhow, bail, Context, Result};

pub const EMBEDDED: &str = include_str!("../assets/jane.sprites");
const LOCAL_FILE: &str = "assets/jane.sprites";
pub const MOODS: [&str; 5] = ["neutral", "curious", "amused", "smug", "alarmed"];
pub const OVERLAYS: [&str; 3] = ["blink", "thinking", "deep"];

pub type Rgb = (u8, u8, u8);

/// A rectangle of palette keys; `None` is see-through.
#[derive(Clone, Debug, PartialEq)]
pub struct Grid {
    pub width: u16,
    pub height: u16,
    keys: Vec<Option<char>>,
}

impl Grid {
    fn from_rows(rows: &[String]) -> Grid {
        let width = rows.iter().map(|r| r.chars().count()).max().unwrap_or(0);
        let mut keys = Vec::with_capacity(width * rows.len());
        for row in rows {
            let mut cells: Vec<Option<char>> = row.chars().map(key).collect();
            cells.resize(width, None);
            keys.extend(cells);
        }
        Grid { width: width as u16, height: rows.len() as u16, keys }
    }

    fn pad(&mut self, width: u16, height: u16) {
        let mut keys = vec![None; width as usize * height as usize];
        for y in 0..self.height as usize {
            for x in 0..self.width as usize {
                keys[y * width as usize + x] = self.keys[y * self.width as usize + x];
            }
        }
        (self.width, self.height, self.keys) = (width, height, keys);
    }

    pub fn get(&self, x: u16, y: u16) -> Option<char> {
        if x >= self.width || y >= self.height {
            return None;
        }
        self.keys[y as usize * self.width as usize + x as usize]
    }
}

/// In a face patch, this clears the pixel to see-through instead of keeping what is under it.
const CLEAR: char = '_';

/// '.' and ' ' are see-through; anything else is a palette key.
fn key(c: char) -> Option<char> {
    (c != '.' && c != ' ').then_some(c)
}

/// A finished picture: one colour or nothing per pixel.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub width: u16,
    pub height: u16,
    pub px: Vec<Option<Rgb>>,
    /// How solid each pixel is, 0 to 255; empty when every pixel is solid.
    pub alpha: Vec<u8>,
}

impl Image {
    /// A picture whose pixels are all solid.
    pub fn solid(width: u16, height: u16, px: Vec<Option<Rgb>>) -> Image {
        Image { width, height, px, alpha: Vec::new() }
    }

    /// How solid the pixel at (x, y) is, 0 to 255.
    pub fn alpha_at(&self, x: i32, y: i32) -> u8 {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return 0;
        }
        self.alpha.get(y as usize * self.width as usize + x as usize).copied().unwrap_or(255)
    }

    pub fn get(&self, x: i32, y: i32) -> Option<Rgb> {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return None;
        }
        self.px[y as usize * self.width as usize + x as usize]
    }

    /// Mix every pixel towards a colour by `amount` (0 to 1); used for the growth flash.
    pub fn blend(&mut self, to: Rgb, amount: f32) {
        for px in self.px.iter_mut().flatten() {
            *px = mix(*px, to, amount);
        }
    }
}

pub fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let m = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
    (m(a.0, b.0), m(a.1, b.1), m(a.2, b.2))
}

#[derive(Clone, Debug)]
pub struct Form {
    pub name: String,
    /// Screen ticks each frame stays up.
    pub ticks: u64,
    /// Every frame is padded to `width` by `height` pixels.
    pub frames: Vec<Grid>,
    pub width: u16,
    pub height: u16,
    /// The face set drawn on this form and where its patches go (top-left pixel).
    pub face: Option<(String, u16, u16)>,
    /// How solid the whole form is, as a percentage.
    pub opacity: u8,
    /// If set, every other row is drawn at this percentage of its opacity, and the faint
    /// rows move down one row each time the frame advances.
    pub scanlines: Option<u8>,
}

/// A mood or overlay's colouring: the bubble's tint and palette keys it recolours.
#[derive(Clone, Debug, Default)]
struct Shade {
    tint: Option<Rgb>,
    swaps: HashMap<char, Rgb>,
}

#[derive(Clone, Debug)]
pub struct SpriteSet {
    palette: HashMap<char, Rgb>,
    /// Palette keys that are not solid, and how solid they are (0 to 255).
    alphas: HashMap<char, u8>,
    shades: HashMap<String, Shade>,
    /// Patches by (face set, mood or overlay).
    faces: HashMap<(String, String), Grid>,
    pub forms: Vec<Form>,
    /// (index into `forms`, times spoken before she takes that form), in rising order.
    pub growth: Vec<(usize, u32)>,
}

impl SpriteSet {
    /// The accent colour for a mood, with an overlay such as `thinking` on top.
    pub fn tint(&self, mood: &str, overlay: Option<&str>) -> Rgb {
        let over = overlay.and_then(|o| self.shades.get(o)).and_then(|s| s.tint);
        over.or_else(|| self.shades.get(mood).and_then(|s| s.tint)).unwrap_or((120, 220, 255))
    }

    /// One frame of a form wearing a mood's face, with an overlay (blink, thinking) on top.
    pub fn picture(&self, form: &Form, tick: u64, mood: &str, overlay: Option<&str>) -> Image {
        let frame = &form.frames[(tick / form.ticks) as usize % form.frames.len()];
        let mut keys = frame.keys.clone();
        if let Some((set, fx, fy)) = &form.face {
            let patches = [Some(mood), overlay].into_iter().flatten();
            for patch in patches.filter_map(|name| self.faces.get(&(set.clone(), name.to_string()))) {
                for y in 0..patch.height {
                    for x in 0..patch.width {
                        let (px, py) = (fx + x, fy + y);
                        if let Some(k) = patch.get(x, y).filter(|_| px < form.width && py < form.height) {
                            keys[py as usize * form.width as usize + px as usize] = (k != CLEAR).then_some(k);
                        }
                    }
                }
            }
        }
        let shades = [Some(mood), overlay].into_iter().flatten().filter_map(|n| self.shades.get(n));
        let mut palette = self.palette.clone();
        for shade in shades {
            palette.extend(shade.swaps.iter().map(|(k, v)| (*k, *v)));
        }
        let px = keys.iter().map(|k| k.and_then(|k| palette.get(&k).copied())).collect();
        let step = tick / form.ticks;
        let mut alpha: Vec<u8> = Vec::with_capacity(keys.len());
        for (i, k) in keys.iter().enumerate() {
            let row = (i / form.width.max(1) as usize) as u64;
            let own = k.and_then(|k| self.alphas.get(&k).copied()).unwrap_or(255) as u32;
            let line = match form.scanlines {
                Some(faint) if (row + step) % 2 == 1 => faint as u32,
                _ => 100,
            };
            alpha.push((own * form.opacity as u32 * line / 10_000) as u8);
        }
        if alpha.iter().all(|a| *a == 255) {
            alpha.clear();
        }
        Image { width: form.width, height: form.height, px, alpha }
    }

    /// The form she has grown into after speaking `spoken` times.
    pub fn form_for(&self, spoken: u32) -> usize {
        let reached = self.growth.iter().rev().find(|(_, after)| *after <= spoken);
        reached.or(self.growth.first()).map_or(0, |(form, _)| *form)
    }
}

/// A palette colour, which may end in two more hex digits for how solid it is.
fn colour_and_alpha(token: &str) -> Result<(Rgb, u8)> {
    if token.len() == 9 && token.is_ascii() {
        let alpha = u8::from_str_radix(&token[7..], 16);
        let alpha = alpha.map_err(|_| anyhow!("colour must look like #78dcff or #78dcff80, got '{token}'"))?;
        return Ok((colour(&token[..7])?, alpha));
    }
    Ok((colour(token)?, 255))
}

fn percent(token: &str) -> Option<u8> {
    token.parse::<u8>().ok().filter(|n| *n <= 100)
}

fn colour(token: &str) -> Result<Rgb> {
    let hex = token.strip_prefix('#').filter(|h| h.len() == 6 && h.is_ascii());
    let hex = hex.ok_or_else(|| anyhow!("colour must look like #78dcff, got '{token}'"))?;
    let part = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16);
    match (part(0), part(2), part(4)) {
        (Ok(r), Ok(g), Ok(b)) => Ok((r, g, b)),
        _ => bail!("colour must look like #78dcff, got '{token}'"),
    }
}

fn single_char(token: &str) -> Option<char> {
    let mut chars = token.chars();
    chars.next().filter(|_| chars.next().is_none())
}

fn shade(tokens: &[&str]) -> Result<Shade> {
    let Some(tint) = tokens.first() else { bail!("a mood is: name tint [key=colour ...]") };
    let tint = if *tint == "=" { None } else { Some(colour(tint)?) };
    let mut swaps = HashMap::new();
    for token in &tokens[1..] {
        let (k, c) = token.split_once('=').ok_or_else(|| anyhow!("expected key=colour, got '{token}'"))?;
        let k = single_char(k).ok_or_else(|| anyhow!("a palette key is one character, got '{k}'"))?;
        swaps.insert(k, colour(c)?);
    }
    Ok(Shade { tint, swaps })
}

enum Section {
    None,
    Palette,
    Moods,
    Growth,
    Form,
    Face,
}

/// Rows of pixels as read, with the line each came from, for error messages.
#[derive(Default)]
struct RawGrid {
    rows: Vec<String>,
    lines: Vec<usize>,
}

impl RawGrid {
    fn check(&self, palette: &HashMap<char, Rgb>) -> Result<Grid> {
        for (row, line) in self.rows.iter().zip(&self.lines) {
            if let Some(bad) = row.chars().filter_map(key).find(|k| *k != CLEAR && !palette.contains_key(k)) {
                bail!("line {line}: '{bad}' is not in [palette]");
            }
        }
        Ok(Grid::from_rows(&self.rows))
    }
}

struct RawForm {
    name: String,
    line: usize,
    ticks: u64,
    face: Option<(String, u16, u16)>,
    opacity: u8,
    scanlines: Option<u8>,
    frames: Vec<RawGrid>,
}

pub fn parse(text: &str) -> Result<SpriteSet> {
    let mut palette = HashMap::new();
    let mut alphas = HashMap::new();
    let mut shades = HashMap::new();
    let mut growth_names: Vec<(String, u32, usize)> = Vec::new();
    let mut forms_raw: Vec<RawForm> = Vec::new();
    let mut faces_raw: Vec<((String, String), usize, RawGrid)> = Vec::new();
    let mut section = Section::None;

    for (index, line) in text.lines().enumerate() {
        let number = index + 1;
        let line = line.trim_end();
        let at = || format!("line {number}");
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        if let Some(header) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            let words: Vec<&str> = header.split_whitespace().collect();
            section = match words[..] {
                ["palette"] => Section::Palette,
                ["moods"] => Section::Moods,
                ["growth"] => Section::Growth,
                ["form", name] => {
                    if forms_raw.iter().any(|f| f.name == name) {
                        bail!("{}: form '{name}' is defined twice", at());
                    }
                    let frames = vec![RawGrid::default()];
                    forms_raw.push(RawForm {
                        name: name.into(),
                        line: number,
                        ticks: 6,
                        face: None,
                        opacity: 100,
                        scanlines: None,
                        frames,
                    });
                    Section::Form
                }
                ["face", set, name] => {
                    if !MOODS.contains(&name) && !OVERLAYS.contains(&name) {
                        bail!("{}: '{name}' is not a mood or an overlay", at());
                    }
                    let id = (set.to_string(), name.to_string());
                    if faces_raw.iter().any(|(other, ..)| *other == id) {
                        bail!("{}: face '{set} {name}' is defined twice", at());
                    }
                    faces_raw.push((id, number, RawGrid::default()));
                    Section::Face
                }
                _ => bail!("{}: unknown section [{header}]", at()),
            };
            continue;
        }
        let tokens: Vec<&str> = line.split_whitespace().collect();
        match section {
            Section::None => bail!("{}: text before the first [section]", at()),
            Section::Palette => {
                let k = single_char(tokens[0]).filter(|k| key(*k).is_some() && !"#[_".contains(*k));
                let k = k.ok_or_else(|| anyhow!("{}: a palette key is one character, not '.', '_', '#' or '['", at()))?;
                let c = tokens.get(1).ok_or_else(|| anyhow!("{}: expected 'key colour'", at()))?;
                let (rgb, alpha) = colour_and_alpha(c).with_context(at)?;
                palette.insert(k, rgb);
                if alpha < 255 {
                    alphas.insert(k, alpha);
                }
            }
            Section::Moods => {
                let name = tokens[0];
                if !MOODS.contains(&name) && !OVERLAYS.contains(&name) {
                    bail!("{}: '{name}' is not a mood or an overlay", at());
                }
                shades.insert(name.to_string(), shade(&tokens[1..]).with_context(at)?);
            }
            Section::Growth => {
                let count = tokens.get(1).and_then(|t| t.parse().ok());
                let count = count.ok_or_else(|| anyhow!("{}: expected 'form count'", at()))?;
                growth_names.push((tokens[0].to_string(), count, number));
            }
            Section::Form => {
                let form = forms_raw.last_mut().expect("a form is open");
                match tokens[..] {
                    ["ticks", n] => form.ticks = n.parse::<u64>().ok().filter(|n| *n > 0).with_context(at)?,
                    ["opacity", n] => form.opacity = percent(n).with_context(|| format!("{}: opacity is 0 to 100", at()))?,
                    ["scanlines", n] => {
                        form.scanlines = Some(percent(n).with_context(|| format!("{}: scanlines is 0 to 100", at()))?)
                    }
                    ["face", set, x, y] => {
                        let (x, y) = x.parse().ok().zip(y.parse().ok()).with_context(|| {
                            format!("{}: expected 'face set x y' with pixel numbers", at())
                        })?;
                        form.face = Some((set.to_string(), x, y));
                    }
                    _ if line == "---" => form.frames.push(RawGrid::default()),
                    _ => {
                        let frame = form.frames.last_mut().expect("a frame is open");
                        frame.rows.push(line.to_string());
                        frame.lines.push(number);
                    }
                }
            }
            Section::Face => {
                let (_, _, grid) = faces_raw.last_mut().expect("a face is open");
                grid.rows.push(line.to_string());
                grid.lines.push(number);
            }
        }
    }

    if palette.is_empty() {
        bail!("[palette] is missing or empty");
    }
    for name in MOODS {
        let shade = shades.get(name).ok_or_else(|| anyhow!("[moods] is missing '{name}'"))?;
        if shade.tint.is_none() {
            bail!("'{name}' is a mood, so it needs a tint colour, not '='");
        }
    }
    for name in OVERLAYS {
        shades.entry(name.to_string()).or_default();
    }

    let mut faces = HashMap::new();
    for (id, line, raw) in faces_raw {
        if raw.rows.is_empty() {
            bail!("line {line}: face '{} {}' has no rows", id.0, id.1);
        }
        faces.insert(id, raw.check(&palette)?);
    }

    let mut forms = Vec::new();
    for raw in forms_raw {
        if raw.frames.iter().any(|f| f.rows.is_empty()) {
            bail!("line {}: form '{}' has an empty frame", raw.line, raw.name);
        }
        let mut frames = raw.frames.iter().map(|f| f.check(&palette)).collect::<Result<Vec<_>>>()?;
        let width = frames.iter().map(|f| f.width).max().unwrap_or(0);
        let height = frames.iter().map(|f| f.height).max().unwrap_or(0);
        frames.iter_mut().for_each(|f| f.pad(width, height));
        if let Some((set, x, y)) = &raw.face {
            for mood in MOODS {
                let patch = faces.get(&(set.clone(), mood.to_string()));
                let patch = patch.ok_or_else(|| {
                    anyhow!("line {}: form '{}' wears face set '{set}', which has no '{mood}'", raw.line, raw.name)
                })?;
                if x + patch.width > width || y + patch.height > height {
                    bail!("line {}: face '{set} {mood}' does not fit inside form '{}' at {x},{y}", raw.line, raw.name);
                }
            }
        }
        forms.push(Form {
            name: raw.name,
            ticks: raw.ticks,
            frames,
            width,
            height,
            face: raw.face,
            opacity: raw.opacity,
            scanlines: raw.scanlines,
        });
    }
    if forms.is_empty() {
        bail!("no [form ...] sections");
    }

    let mut growth = Vec::new();
    for (name, after, line) in growth_names {
        let form = forms.iter().position(|f| f.name == name);
        growth.push((form.ok_or_else(|| anyhow!("line {line}: [growth] names unknown form '{name}'"))?, after));
    }
    if growth.first().map(|(_, after)| *after) != Some(0) {
        bail!("[growth] must start with a form at 0");
    }
    if growth.windows(2).any(|pair| pair[0].1 >= pair[1].1) {
        bail!("[growth] counts must rise");
    }
    Ok(SpriteSet { palette, alphas, shades, faces, forms, growth })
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

    const SMALL: &str = "\
[palette]
a #ff0000
b #00ff00
e #0000ff

[moods]
neutral  #111111
curious  #222222
amused   #333333
smug     #444444
alarmed  #555555  a=#ffffff
blink    =
thinking #999999

[growth]
dot 0

[form dot]
ticks 2
face f 1 1
.aa.
abba
.aa.

[face f neutral]
bb
[face f curious]
eb
[face f amused]
be
[face f smug]
ee
[face f alarmed]
.e
[face f blink]
a.
";

    #[test]
    fn built_in_sprites_parse_and_grow_from_spark_to_full() {
        let set = parse(EMBEDDED).unwrap();
        assert_eq!(set.forms[set.form_for(0)].name, "spark");
        assert_eq!(set.forms[set.form_for(1)].name, "motes");
        assert_eq!(set.forms[set.form_for(5)].name, "scan");
        assert_eq!(set.forms[set.form_for(99)].name, "full");
        let full = &set.forms[set.form_for(99)];
        assert!((12..=16).contains(&full.width), "full is {} wide", full.width);
        for form in &set.forms {
            for frame in &form.frames {
                assert_eq!((frame.width, frame.height), (form.width, form.height));
            }
            // Every mood and overlay can be drawn on every form.
            for mood in MOODS {
                for overlay in [None, Some("blink"), Some("thinking"), Some("deep")] {
                    let image = set.picture(form, 0, mood, overlay);
                    assert!(image.px.iter().any(Option::is_some), "{} {mood} is empty", form.name);
                }
            }
        }
    }

    #[test]
    fn faces_lay_over_the_body_and_overlays_over_the_face() {
        let set = parse(SMALL).unwrap();
        let dot = &set.forms[0];
        let (r, g, b) = (Some((255, 0, 0)), Some((0, 255, 0)), Some((0, 0, 255)));
        let row = |image: &Image, y: i32| (0..4).map(|x| image.get(x, y)).collect::<Vec<_>>();
        let neutral = set.picture(dot, 0, "neutral", None);
        assert_eq!(row(&neutral, 0), [None, r, r, None]);
        assert_eq!(row(&neutral, 1), [r, g, g, r]);
        let curious = set.picture(dot, 0, "curious", None);
        assert_eq!(row(&curious, 1), [r, b, g, r]);
        // '.' in a patch keeps what is below it; a blink keeps the mood's other eye.
        let blink = set.picture(dot, 0, "curious", Some("blink"));
        assert_eq!(row(&blink, 1), [r, r, g, r]);
        // A mood can recolour palette keys, and an overlay with '=' keeps the mood's tint.
        let alarmed = set.picture(dot, 0, "alarmed", Some("blink"));
        assert_eq!(alarmed.get(1, 0), Some((255, 255, 255)));
        assert_eq!(set.tint("alarmed", Some("blink")), (0x55, 0x55, 0x55));
        assert_eq!(set.tint("alarmed", Some("thinking")), (0x99, 0x99, 0x99));
        // A palette colour can be partly see-through, and a form can be faint or lined.
        let faint = SMALL.replace("a #ff0000", "a #ff000080").replace("ticks 2", "ticks 2\nopacity 50\nscanlines 50");
        let set = parse(&faint).unwrap();
        let image = set.picture(&set.forms[0], 0, "neutral", None);
        assert_eq!((image.alpha_at(1, 0), image.alpha_at(1, 1), image.alpha_at(0, 1)), (64, 63, 32));
        // The faint rows move down a row when the frame advances.
        assert_eq!(set.picture(&set.forms[0], 2, "neutral", None).alpha_at(1, 0), 32);
        assert_eq!(neutral.alpha_at(1, 0), 255);
        // '_' in a patch clears the pixel, so an overlay can take away what a mood drew.
        let set = parse(&SMALL.replace("[face f blink]\na.", "[face f blink]\n_.")).unwrap();
        let cleared = set.picture(&set.forms[0], 0, "curious", Some("blink"));
        assert_eq!(row(&cleared, 1), [r, None, g, r]);
    }

    #[test]
    fn mistakes_are_reported_with_line_and_reason() {
        let err = |text: &str| format!("{:#}", parse(text).unwrap_err());
        assert!(err(&SMALL.replace("dot 0", "ghost 0")).contains("unknown form 'ghost'"));
        assert!(err(&SMALL.replace("#00ff00", "green")).contains("line 3"));
        let e = err(&SMALL.replace("abba", "abza"));
        assert!(e.contains("line 22") && e.contains("'z' is not in [palette]"), "{e}");
        let e = err(&SMALL.replace("[face f smug]\nee\n", ""));
        assert!(e.contains("no 'smug'"), "{e}");
        let e = err(&SMALL.replace("face f 1 1", "face f 3 1"));
        assert!(e.contains("does not fit"), "{e}");
        assert!(err(&SMALL.replace("[face f smug]", "[face f smirk]")).contains("not a mood"));
        assert!(parse("stray").is_err());
    }
}
