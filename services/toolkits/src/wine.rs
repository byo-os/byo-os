//! A visual style for Windows programs in Wine. It is made of the one that comes with Wine, so that
//! it has all parts that there are: a file with resources, which are bitmaps and an INI that says
//! what they are for. The bitmaps get our colors, and those of the most common controls are drawn
//! like our own, in all the sizes there are for screens with a high DPI.

use std::collections::{BTreeMap, HashMap, hash_map::DefaultHasher};
use std::hash::{Hash, Hasher};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

use crate::{Look, parse};

const RT_BITMAP: u32 = 2;

type Rgba = [f64; 4];

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Name {
    /// These have to come first, in the order of the alphabet.
    Text(Vec<u16>),
    Number(u32),
}

type Resources = BTreeMap<(Name, Name, u32), Vec<u8>>;

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

fn put(data: &mut [u8], at: usize, value: u32) {
    data[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

/// Where in a file for Windows its only section is, and how that is described
struct Layout {
    /// Of the optional header
    header: usize,
    /// Of the entry of the section
    section: usize,
    address: u32,
    start: usize,
}

fn layout(file: &[u8]) -> Option<Layout> {
    let pe = u32_at(file, 0x3c)? as usize;
    let (sections, size) = (u16_at(file, pe + 6)?, u16_at(file, pe + 20)?);
    let header = pe + 24;
    let section = header + usize::from(size);
    // Themes have nothing but resources.
    if sections != 1
        || file.get(section..section + 5)? != b".rsrc"
        || u16_at(file, header)? != 0x20b
    {
        return None;
    }
    Some(Layout {
        header,
        section,
        address: u32_at(file, section + 12)?,
        start: u32_at(file, section + 20)? as usize,
    })
}

fn read(file: &[u8]) -> Option<Resources> {
    let at = layout(file)?;
    let data = file.get(at.start..)?;
    // The name, and where it is
    let entries = |folder: u32| -> Option<Vec<(Name, u32)>> {
        let folder = (folder & 0x7fff_ffff) as usize;
        let count = u16_at(data, folder + 12)? + u16_at(data, folder + 14)?;
        let entry = |i: usize| {
            let name = u32_at(data, folder + 16 + 8 * i)?;
            let name = match name & 0x8000_0000 {
                0 => Name::Number(name),
                _ => {
                    let at = (name & 0x7fff_ffff) as usize;
                    let length = usize::from(u16_at(data, at)?);
                    let text = (0..length).map(|i| u16_at(data, at + 2 + 2 * i));
                    Name::Text(text.collect::<Option<_>>()?)
                }
            };
            Some((name, u32_at(data, folder + 20 + 8 * i)?))
        };
        (0..usize::from(count)).map(entry).collect()
    };
    let mut all = Resources::new();
    for (kind, names) in entries(0)? {
        for (name, languages) in entries(names)? {
            for (language, leaf) in entries(languages)? {
                let Name::Number(language) = language else {
                    return None;
                };
                let start = u32_at(data, leaf as usize)?.checked_sub(at.address)? as usize;
                let size = u32_at(data, leaf as usize + 4)? as usize;
                let content = data.get(start..start + size)?.to_vec();
                all.insert((kind.clone(), name.clone(), language), content);
            }
        }
    }
    Some(all)
}

/// The same file with other resources
fn write(file: &[u8], all: &Resources) -> Option<Vec<u8>> {
    let at = layout(file)?;
    type Languages<'a> = Vec<(u32, &'a Vec<u8>)>;
    let mut tree: BTreeMap<&Name, BTreeMap<&Name, Languages>> = BTreeMap::new();
    for ((kind, name, language), content) in all {
        let names = tree.entry(kind).or_default();
        names.entry(name).or_default().push((*language, content));
    }
    let folder = |entries: usize| 16 + 8 * entries;
    let names = tree.values().map(|names| folder(names.len()));
    let languages = tree
        .values()
        .flat_map(|n| n.values().map(|l| folder(l.len())));
    let folders = folder(tree.len()) + names.sum::<usize>() + languages.sum::<usize>();
    let mut out = vec![0; folders + 16 * all.len()];
    let (mut next, mut next_leaf) = (folder(tree.len()), folders);

    let head = |out: &mut Vec<u8>, at: usize, texts: usize, count: usize| {
        put(out, at + 12, (texts | (count - texts) << 16) as u32);
    };
    let entry = |out: &mut Vec<u8>, at: usize, name: &Name, to: usize, is_folder: bool| {
        let id = match name {
            Name::Number(number) => *number,
            Name::Text(text) => {
                let at = out.len() as u32;
                out.extend((text.len() as u16).to_le_bytes());
                out.extend(text.iter().flat_map(|c| c.to_le_bytes()));
                at | 0x8000_0000
            }
        };
        put(out, at, id);
        put(out, at + 4, to as u32 | u32::from(is_folder) << 31);
    };
    let texts = |names: &mut dyn Iterator<Item = &&Name>| {
        names.filter(|n| matches!(n, Name::Text(_))).count()
    };
    let mut leaves = Vec::new();
    head(&mut out, 0, texts(&mut tree.keys()), tree.len());
    for (i, (kind, names)) in tree.iter().enumerate() {
        let here = next;
        next += folder(names.len());
        entry(&mut out, folder(i), kind, here, true);
        head(&mut out, here, texts(&mut names.keys()), names.len());
        for (i, (name, languages)) in names.iter().enumerate() {
            let place = next;
            next += folder(languages.len());
            entry(&mut out, here + folder(i), name, place, true);
            head(&mut out, place, 0, languages.len());
            for (i, (language, content)) in languages.iter().enumerate() {
                let language = Name::Number(*language);
                entry(&mut out, place + folder(i), &language, next_leaf, false);
                leaves.push((next_leaf, *content));
                next_leaf += 16;
            }
        }
    }
    for (leaf, content) in leaves {
        out.resize(out.len().next_multiple_of(8), 0);
        let place = at.address + out.len() as u32;
        put(&mut out, leaf, place);
        put(&mut out, leaf + 4, content.len() as u32);
        out.extend(content);
    }

    let size = out.len() as u32;
    let align = |at: usize| u32_at(file, at).filter(|a| a.is_power_of_two());
    let in_memory = align(at.header + 32)?;
    let in_file = align(at.header + 36)?;
    out.resize(size.next_multiple_of(in_file) as usize, 0);
    let mut new = file.get(..at.start)?.to_vec();
    // How large the data is, the program, and its resources
    put(&mut new, at.header + 8, out.len() as u32);
    put(
        &mut new,
        at.header + 56,
        (at.address + size).next_multiple_of(in_memory),
    );
    put(&mut new, at.header + 64, 0);
    put(&mut new, at.header + 112 + 2 * 8 + 4, size);
    put(&mut new, at.section + 8, size);
    put(&mut new, at.section + 16, out.len() as u32);
    new.append(&mut out);
    Some(new)
}

struct Bitmap {
    width: usize,
    height: usize,
    /// From the top left, not multiplied by the alpha
    pixels: Vec<Rgba>,
}

impl Bitmap {
    fn new(width: usize, height: usize, cells: usize) -> Self {
        Self {
            width,
            height: height * cells,
            pixels: vec![[0.0; 4]; width * height * cells],
        }
    }

    fn read(data: &[u8]) -> Option<Self> {
        let (width, height) = (u32_at(data, 4)? as usize, u32_at(data, 8)? as i32);
        let bytes = match u16_at(data, 14)? {
            32 => 4,
            24 => 3,
            _ => return None,
        };
        let mut start = u32_at(data, 0)? as usize;
        // The masks follow the smallest header.
        if start == 40 && u32_at(data, 16)? == 3 {
            start += 12;
        }
        let row = (width * bytes).next_multiple_of(4);
        let rows = height.unsigned_abs() as usize;
        let mut pixels = Vec::with_capacity(width * rows);
        for y in 0..rows {
            let y = if height > 0 { rows - 1 - y } else { y };
            for x in 0..width {
                let at = start + y * row + x * bytes;
                let p = data.get(at..at + bytes)?;
                let of = |i: usize| f64::from(p[i]) / 255.0;
                pixels.push([of(2), of(1), of(0), if bytes == 4 { of(3) } else { 1.0 }]);
            }
        }
        Some(Self {
            width,
            height: rows,
            pixels,
        })
    }

    fn write(&self) -> Vec<u8> {
        let mut out = vec![0; 40];
        put(&mut out, 0, 40);
        put(&mut out, 4, self.width as u32);
        put(&mut out, 8, self.height as u32);
        put(&mut out, 12, 1 | 32 << 16);
        for row in self.pixels.chunks(self.width).rev() {
            for [r, g, b, a] in row {
                out.extend([b, g, r, a].map(|c| (c * 255.0).round().clamp(0.0, 255.0) as u8));
            }
        }
        out
    }

    /// Draw `shape`, which says how much of a pixel it covers, into one of several pictures that
    /// are below each other.
    fn fill(&mut self, cell: usize, cells: usize, color: Rgba, shape: impl Fn(f64, f64) -> f64) {
        let height = self.height / cells;
        for y in 0..height {
            for x in 0..self.width {
                let over = shape(x as f64 + 0.5, y as f64 + 0.5).clamp(0.0, 1.0) * color[3];
                let pixel = &mut self.pixels[(cell * height + y) * self.width + x];
                let alpha = over + pixel[3] * (1.0 - over);
                if over > 0.0 {
                    for (old, new) in pixel.iter_mut().zip(&color[..3]) {
                        *old = (new * over + *old * (alpha - over)) / alpha;
                    }
                    pixel[3] = alpha;
                }
            }
        }
    }
}

/// How much of a pixel is in a box with round corners, from left, top, right and bottom
fn round_box([left, top, right, bottom]: [f64; 4], radius: f64) -> impl Fn(f64, f64) -> f64 {
    let half = ((right - left) / 2.0, (bottom - top) / 2.0);
    let radius = radius.max(0.0).min(half.0).min(half.1);
    move |x, y| {
        let dx = (x - (left + right) / 2.0).abs() - half.0 + radius;
        let dy = (y - (top + bottom) / 2.0).abs() - half.1 + radius;
        let far = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - radius;
        0.5 - far
    }
}

/// The edge of such a box, `width` wide
fn ring(size: (f64, f64), radius: f64, width: f64) -> impl Fn(f64, f64) -> f64 {
    let outside = round_box([0.0, 0.0, size.0, size.1], radius);
    let inside = [width, width, size.0 - width, size.1 - width];
    let inside = round_box(inside, radius - width);
    move |x, y| outside(x, y).clamp(0.0, 1.0) - inside(x, y).clamp(0.0, 1.0)
}

fn line(points: Vec<(f64, f64)>, width: f64) -> impl Fn(f64, f64) -> f64 {
    move |x, y| {
        let far = points.windows(2).map(|p| {
            let ((ax, ay), (bx, by)) = (p[0], p[1]);
            let (dx, dy) = (bx - ax, by - ay);
            let along = ((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy);
            let along = along.clamp(0.0, 1.0);
            (x - ax - along * dx).hypot(y - ay - along * dy)
        });
        width / 2.0 + 0.5 - far.fold(f64::MAX, f64::min)
    }
}

fn mix(a: Rgba, b: Rgba, much_of_b: f64) -> Rgba {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * much_of_b)
}

/// A picture that is stretched to the size of a control, in pixels at 96 DPI
struct Part {
    width: f64,
    height: f64,
    /// How much of it stays as it is on each side
    margin: (f64, f64),
}

fn part(name: &str) -> Option<Part> {
    let (width, height, x, y) = match name {
        "BUTTON" | "COMBOBOX_READONLY" => (20.0, 20.0, 8.0, 8.0),
        "GROUPBOX" | "TAB_PANE_EDGE" => (20.0, 20.0, 8.0, 8.0),
        "TAB_ITEM" | "TAB_ITEM_LEFT" | "TAB_ITEM_RIGHT" => (16.0, 16.0, 6.0, 6.0),
        "SCROLLBAR_THUMB_VERTICAL" => (17.0, 20.0, 8.0, 8.0),
        "SCROLLBAR_THUMB_HORIZONTAL" => (20.0, 17.0, 8.0, 8.0),
        "SCROLLBAR_ARROWS" => (4.0, 4.0, 0.0, 0.0),
        "TRACKBAR_THUMB_HORIZONTAL" => (11.0, 19.0, 5.0, 8.0),
        "TRACKBAR_THUMB_VERTICAL" => (19.0, 11.0, 8.0, 5.0),
        "TRACKBAR_SLIDER_TRACK" => (4.0, 4.0, 1.0, 1.0),
        "PROGRESS_BAR" | "PROGRESS_FILL" => (12.0, 12.0, 4.0, 4.0),
        "MENU_BAR_ITEM" | "MENU_POPUP_ITEM" => (12.0, 12.0, 4.0, 4.0),
        "COMBOBOX_DROPDOWNBUTTON"
        | "COMBOBOX_DROPDOWNBUTTON_LEFT"
        | "COMBOBOX_DROPDOWNBUTTON_RIGHT" => (14.0, 14.0, 5.0, 5.0),
        _ if name == "COMBOBOX_BORDER" || name.starts_with("EDIT_BORDER_") => {
            (10.0, 10.0, 3.0, 3.0)
        }
        _ if name.starts_with("SPIN_BACKGROUND_") => (12.0, 8.0, 5.0, 3.0),
        _ if name.starts_with("SCROLLBAR_") && name.contains("_TRACK_") => (4.0, 4.0, 0.0, 0.0),
        _ => return None,
    };
    Some(Part {
        width,
        height,
        margin: (x, y),
    })
}

/// `blue_button.bmp` is `BUTTON`
fn short(file: &str) -> String {
    let file = file.trim().to_ascii_uppercase().replace('.', "_");
    let file = file.strip_prefix("BLUE_").unwrap_or(&file);
    file.strip_suffix("_BMP").unwrap_or(file).to_owned()
}

/// What sections have that they don't have in Wine's theme
fn extra(section: &str) -> &'static [(&'static str, &'static str)] {
    match section {
        "[Progress.Bar]" | "[Progress.BarVert]" => &[
            ("BgType", "ImageFile"),
            ("ImageFile", "blue_progress_bar.bmp"),
            ("ContentMargins", "0, 0, 0, 0"),
        ],
        "[Progress.Chunk]" | "[Progress.ChunkVert]" | "[Progress.Fill]" | "[Progress.FillVert]" => {
            &[
                ("BgType", "ImageFile"),
                ("ImageFile", "blue_progress_fill.bmp"),
                ("ImageCount", "4"),
                ("ImageLayout", "Vertical"),
            ]
        }
        _ if section.starts_with("[Tab") => &[("TextColor", "0 0 0")],
        _ => &[],
    }
}

/// The colors of a look by their names
struct Paint<'a>(&'a Look);

impl Paint<'_> {
    fn color(&self, name: &str) -> Rgba {
        let color = self.0.current().get(name).and_then(|c| parse(c));
        color.unwrap_or([0.5, 0.5, 0.5, 1.0])
    }

    /// What Wine's theme has in place of our colors: white, some grays, and blue for all that is
    /// chosen or under the pointer.
    fn instead_of(&self, [r, g, b, a]: Rgba, white: &str) -> Rgba {
        const BLUE: [f64; 3] = [48.0 / 255.0, 150.0 / 255.0, 250.0 / 255.0];
        let much = (b - r).max(0.0) / (BLUE[2] - BLUE[0]);
        // Red and yellow stay.
        if r - b > 0.1 {
            return [r, g, b, a];
        }
        let much = much.min(1.0);
        let rest = if much > 0.95 {
            0.0
        } else {
            let left = [r, g, b]
                .into_iter()
                .zip(BLUE)
                .map(|(c, blue)| c - blue * much);
            (left.sum::<f64>() / 3.0 / (1.0 - much)).clamp(0.0, 1.0) * 255.0
        };
        let grays = [
            (0.0, "fg"),
            (106.0, "fg-muted"),
            (166.0, "fg-faint"),
            (189.0, "line"),
            (227.0, "line-faint"),
            (245.0, "surface"),
            (255.0, white),
        ];
        let after = grays.iter().position(|(at, _)| *at >= rest).unwrap_or(6);
        let gray = match after {
            0 => self.color("fg"),
            i => {
                let ((from, a), (to, b)) = (grays[i - 1], grays[i]);
                mix(self.color(a), self.color(b), (rest - from) / (to - from))
            }
        };
        let [r, g, b, _] = mix(gray, self.color("accent"), much);
        [r, g, b, a]
    }

    fn radius(&self, name: &str, or: f64) -> f64 {
        *self.0.sizes.get(name).unwrap_or(&or)
    }

    /// Parts that are stretched, drawn like our own controls for just this DPI
    fn draw(&self, name: &str, cells: usize, scale: f64) -> Option<Bitmap> {
        let part = part(name)?;
        let (width, height) = (part.width * scale, part.height * scale);
        let mut bitmap = Bitmap::new(width.round() as usize, height.round() as usize, cells);
        let size = (width.round(), height.round());
        let all = [0.0, 0.0, size.0, size.1];
        let inset = |by: [f64; 4]| {
            let by = by.map(|b| b * scale);
            [by[0], by[1], size.0 - by[2], size.1 - by[3]]
        };
        let hair = scale.floor().max(1.0);
        let item = self.radius("item-radius", 6.0) * scale;
        let check = self.radius("check-radius", 4.0) * scale;
        for cell in 0..cells {
            // As it is, under the pointer, pressed, and disabled. Whatever is after that differs.
            let state = cell % 4;
            let faint = |c: Rgba| [c[0], c[1], c[2], c[3] * if state == 3 { 0.4 } else { 1.0 }];
            let mut fill = |color: Rgba, shape: &dyn Fn(f64, f64) -> f64| {
                bitmap.fill(cell, cells, color, shape);
            };
            match name {
                "BUTTON" | "COMBOBOX_READONLY" => {
                    // The fifth and sixth are what Enter presses.
                    let state = if cell < 4 { state } else { 0 };
                    let color = ["control", "control-hover", "control-pressed", "control"][state];
                    let mut inside = all;
                    if cell >= 4 {
                        fill(self.color("accent"), &round_box(all, item));
                        inside = inset([1.5; 4]);
                    }
                    let radius = item - inside[0];
                    fill(faint(self.color(color)), &round_box(inside, radius));
                    // A bit more light above than below, and an outline. One should hardly
                    // notice either.
                    if cell < 4 && state < 2 {
                        let shape = round_box(all, item);
                        let height = size.1;
                        let above = |x: f64, y: f64| {
                            shape(x, y).clamp(0.0, 1.0) * (1.0 - 2.0 * y / height).max(0.0)
                        };
                        let below = |x: f64, y: f64| {
                            shape(x, y).clamp(0.0, 1.0) * (2.0 * y / height - 1.0).max(0.0)
                        };
                        fill([1.0, 1.0, 1.0, 0.03], &above);
                        fill([0.0, 0.0, 0.0, 0.03], &below);
                        let line = ["control-line", "control-hover-line"][state];
                        fill(self.color(line), &ring(size, item, hair));
                    }
                }
                "TAB_PANE_EDGE" | "GROUPBOX" => {
                    fill(self.color("line"), &ring(size, item, hair));
                }
                "TRACKBAR_SLIDER_TRACK" => fill(self.color("control"), &round_box(all, check)),
                "PROGRESS_BAR" => fill(self.color("control"), &round_box(all, check)),
                "PROGRESS_FILL" => {
                    // And with a mistake, paused, and for a part of it
                    let color = ["accent", "danger", "warning", "line-strong"][state];
                    fill(self.color(color), &round_box(all, check));
                }
                "MENU_BAR_ITEM" | "MENU_POPUP_ITEM" => {
                    let is_chosen = match name {
                        "MENU_BAR_ITEM" => cell == 1 || cell == 2,
                        _ => cell == 1,
                    };
                    let below = match name {
                        "MENU_BAR_ITEM" => "surface",
                        _ => "raised",
                    };
                    fill(self.color(below), &|_, _| 1.0);
                    if is_chosen {
                        fill(self.color("accent"), &round_box(all, check));
                    }
                }
                "TRACKBAR_THUMB_HORIZONTAL" | "TRACKBAR_THUMB_VERTICAL" => {
                    let state = if cell == 4 { 3 } else { cell };
                    let color = ["accent", "accent-hover", "accent-pressed", "accent"][state];
                    fill(self.color(color), &round_box(all, size.0));
                }
                _ if name.starts_with("TAB_ITEM") => {
                    // The third is chosen, and the fifth, too, by the keyboard.
                    let color = match cell {
                        1 => "hover",
                        2 | 4 => "control",
                        _ => continue,
                    };
                    fill(
                        self.color(color),
                        &round_box(inset([1.0, 1.0, 1.0, 3.0]), check),
                    );
                }
                _ if name.contains("_BORDER") => {
                    let edge = ["line", "line-strong", "accent", "line"][state];
                    // What is in it has no round corners.
                    let radius = check.min(3.0 * scale);
                    fill(self.color("field"), &round_box(all, radius));
                    fill(faint(self.color(edge)), &ring(size, radius, hair));
                }
                "SCROLLBAR_THUMB_HORIZONTAL" | "SCROLLBAR_THUMB_VERTICAL" => {
                    fill(self.color("surface"), &|_, _| 1.0);
                    let color = ["line", "line-strong", "fg-muted", "line"];
                    let color = color.get(cell).unwrap_or(&"line");
                    let by = match name.ends_with("VERTICAL") {
                        true => [4.0, 1.0, 4.0, 1.0],
                        false => [1.0, 4.0, 1.0, 4.0],
                    };
                    fill(self.color(color), &round_box(inset(by), size.0));
                }
                _ if name.starts_with("SCROLLBAR_") => fill(self.color("surface"), &|_, _| 1.0),
                // Buttons with an arrow in something else
                _ => {
                    fill(self.color("field"), &|_, _| {
                        f64::from(name.starts_with("SPIN_"))
                    });
                    if state == 1 || state == 2 {
                        let color = ["hover", "control"][state - 1];
                        fill(self.color(color), &round_box(inset([1.0; 4]), check));
                    }
                }
            }
        }
        Some(bitmap)
    }

    /// Check boxes and such things, in the sizes that they have
    fn draw_mark(&self, name: &str, bitmap: &mut Bitmap, cells: usize) -> bool {
        let is_radio = name.starts_with("RADIOBUTTON_");
        let is_tree = name.starts_with("TREEVIEW_EXPAND_COLLAPSE_");
        let is_thumb = name.starts_with("TRACKBAR_THUMB_");
        if !is_radio && !is_tree && !is_thumb && !name.starts_with("CHECKBOX_") {
            return false;
        }
        bitmap.pixels.fill([0.0; 4]);
        let size = (bitmap.width as f64, (bitmap.height / cells) as f64);
        let side = size.0.min(size.1);
        let points = |all: &[(f64, f64)]| -> Vec<_> {
            all.iter().map(|(x, y)| (x * side, y * side)).collect()
        };
        let all = [0.0, 0.0, size.0, size.1];
        let radius = side * if is_radio { 0.5 } else { 0.2 };
        for cell in 0..cells {
            if is_thumb {
                // The last one is disabled, the one before has the focus.
                let color = [
                    "accent",
                    "accent-hover",
                    "accent-pressed",
                    "accent",
                    "line-strong",
                ];
                let color = color.get(cell).unwrap_or(&"accent");
                bitmap.fill(cell, cells, self.color(color), round_box(all, side));
                continue;
            }
            if is_tree {
                let chevron = match cell % 2 {
                    0 => [(0.38, 0.2), (0.68, 0.5), (0.38, 0.8)],
                    _ => [(0.2, 0.38), (0.5, 0.68), (0.8, 0.38)],
                };
                bitmap.fill(cell, cells, self.color("field"), |_, _| 1.0);
                let line = line(points(&chevron), side * 0.13);
                bitmap.fill(cell, cells, self.color("fg-muted"), line);
                continue;
            }
            let (state, kind) = (cell % 4, cell / 4);
            let faint = |c: Rgba| [c[0], c[1], c[2], c[3] * if state == 3 { 0.4 } else { 1.0 }];
            if kind == 0 {
                let edge = if state == 0 {
                    "line-strong"
                } else {
                    "fg-muted"
                };
                let ring = ring(size, radius, (side * 0.08).max(1.0));
                bitmap.fill(
                    cell,
                    cells,
                    faint(self.color("field")),
                    round_box(all, radius),
                );
                bitmap.fill(cell, cells, faint(self.color(edge)), ring);
                continue;
            }
            let fill = ["accent", "accent-hover", "accent-pressed", "accent"][state];
            bitmap.fill(cell, cells, faint(self.color(fill)), round_box(all, radius));
            let mark = faint(self.color("on-accent"));
            if is_radio {
                let by = side * 0.3;
                let dot = round_box([by, by, size.0 - by, size.1 - by], side);
                bitmap.fill(cell, cells, mark, dot);
                continue;
            }
            // The same tick as everywhere, or a dash if it is only partly so
            let mark_line = match kind {
                1 => points(&[(0.3125, 0.4975), (0.4375, 0.6225), (0.6875, 0.3725)]),
                _ => points(&[(0.3, 0.5), (0.7, 0.5)]),
            };
            bitmap.fill(cell, cells, mark, line(mark_line, side * 0.1));
        }
        true
    }

    fn recolor(&self, name: &str, bitmap: &mut Bitmap, cells: usize) {
        let has = |part: &str| name.contains(part);
        // Arrows are always on the same color here.
        let is_arrow = has("GLYPH") && ["SCROLLBAR_", "SPIN_", "COMBOBOX_"].iter().any(|p| has(p));
        let white = if has("GLYPH") {
            "on-accent"
        } else if has("MENU_") || has("TOOLTIP") {
            "raised"
        } else {
            "field"
        };
        let cell = bitmap.width * (bitmap.height / cells).max(1);
        for (i, pixel) in bitmap.pixels.iter_mut().enumerate() {
            let alpha = pixel[3];
            *pixel = match is_arrow {
                true if (i / cell) % 4 == 3 => self.color("fg-faint"),
                true => self.color("fg-muted"),
                false => self.instead_of(*pixel, white),
            };
            pixel[3] = alpha;
        }
    }

    /// The colors of Windows, which programs draw with by themselves
    fn of_windows(&self, name: &str) -> Option<Rgba> {
        Some(match name {
            "Window" => self.color("field"),
            "Menu" | "MenuBar" | "InfoBk" => self.color("raised"),
            "BtnFace" | "Scrollbar" | "ActiveBorder" | "InactiveBorder" | "ButtonAlternateFace" => {
                self.color("surface")
            }
            "Background" | "AppWorkSpace" => self.color("backdrop"),
            "ActiveCaption" | "GradientActiveCaption" => self.color("titlebar"),
            "InactiveCaption" | "GradientInactiveCaption" => self.color("titlebar-inactive"),
            "MenuText" | "WindowText" | "CaptionText" | "BtnText" | "InfoText" => self.color("fg"),
            "InactiveCaptionText" => self.color("fg-muted"),
            "GrayText" => self.color("fg-faint"),
            "Highlight" | "MenuHilight" | "HotTracking" => self.color("accent"),
            "HighlightText" => self.color("on-accent"),
            "BtnShadow" | "WindowFrame" => self.color("line"),
            // What is raised has edges that are hardly visible.
            "BtnHighlight" | "Light3d" => self.color("line"),
            "DkShadow3d" => self.color("line-strong"),
            _ => return None,
        })
    }

    fn ini(&self, old: &str, font: &str, scale: f64) -> String {
        let mut out = String::new();
        let mut lines = old.lines().map(str::trim_end).peekable();
        while let Some(line) = lines.next() {
            // Wine 9 doesn't set a color for text on tabs and on what is in them, if they have a
            // theme. So it is black, which nobody could read. Without one, it draws them by itself.
            let is_missing = !self.0.is_light && line.starts_with("[Tab");
            let mut keys: Vec<(String, String)> = Vec::new();
            let section = line;
            while let Some(line) = lines.next_if(|l| !l.starts_with('[')) {
                if let Some((key, value)) = line.split_once('=').filter(|_| !line.starts_with(';'))
                {
                    keys.push((key.trim().to_owned(), value.trim().to_owned()));
                }
            }
            let mut set = |key: &str, value: String| {
                keys.retain(|(k, _)| !k.eq_ignore_ascii_case(key));
                keys.push((key.to_owned(), value));
            };
            for (key, value) in extra(section) {
                set(key, (*value).to_owned());
            }
            let file = keys
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("ImageFile"));
            let name = file.map(|(_, file)| short(file)).unwrap_or_default();
            if let Some(part) = part(&name) {
                let [x, y] = [part.margin.0, part.margin.1].map(|m| (m * scale).round());
                let mut set = |key: &str, value: String| {
                    keys.retain(|(k, _)| !k.eq_ignore_ascii_case(key));
                    keys.push((key.to_owned(), value));
                };
                set("SizingMargins", format!("{x}, {x}, {y}, {y}"));
                set("SizingType", "Stretch".to_owned());
                if !name.starts_with("SCROLLBAR_") && !name.starts_with("SPIN_") {
                    set("Transparent", "True".to_owned());
                }
            }
            if is_missing {
                continue;
            }
            out.push_str(section);
            out.push_str("\r\n");
            for (key, value) in keys {
                let value = self.value(section, &key, &value, font).unwrap_or(value);
                out.push_str(&format!("{key} = {value}\r\n"));
            }
            out.push_str("\r\n");
        }
        out
    }

    /// What a value in the INI is with our colors and font, if it has any
    fn value(&self, section: &str, key: &str, value: &str, font: &str) -> Option<String> {
        if value.starts_with("Tahoma") && !key.eq_ignore_ascii_case("GlyphFont") {
            // In Windows, it is a bit larger as well.
            let size = if value.contains("10") { "10" } else { "9" };
            let bold = if value.contains("bold") { ", bold" } else { "" };
            return Some(format!("{font}, {size}{bold}"));
        }
        let numbers = value.split_whitespace().map(|v| v.parse::<u8>().ok());
        let numbers: Vec<u8> = numbers.collect::<Option<_>>()?;
        let [r, g, b] = numbers[..] else {
            return None;
        };
        let [r, g, b] = [r, g, b].map(|c| f64::from(c) / 255.0);
        let is_popup = ["[Menu.", "[Tooltip."]
            .iter()
            .any(|s| section.starts_with(s));
        let white = match is_popup {
            _ if key.eq_ignore_ascii_case("TextColor") => "on-accent",
            true => "raised",
            false => "field",
        };
        let of_windows = (section == "[SysMetrics]").then(|| self.of_windows(key));
        let color = match (of_windows.flatten(), section) {
            (Some(color), _) => color,
            _ if key.eq_ignore_ascii_case("BorderColor") => self.color("line"),
            // Pressed buttons aren't blue.
            (_, "[Button.Pushbutton(Pressed)]") => self.color("fg"),
            _ => self.instead_of([r, g, b, 1.0], white),
        };
        let [r, g, b, _] = color.map(|c| (c * 255.0).round() as u8);
        Some(format!("{r} {g} {b}"))
    }
}

/// How many pictures are in each bitmap, by its short name
fn counts(ini: &str) -> HashMap<String, usize> {
    let mut all = HashMap::new();
    let mut files = Vec::new();
    let mut count = 1;
    for line in ini.lines().chain(["["]) {
        if line.starts_with('[') {
            all.extend(files.drain(..).map(|f| (f, count)));
            count = 1;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key.trim().to_ascii_lowercase().as_str() {
            "imagecount" => count = value.trim().parse().unwrap_or(1).max(1),
            key if key.starts_with("imagefile") => {
                files.push(short(value));
            }
            _ => {}
        }
    }
    all
}

/// Wine's own theme in our colors
fn style(original: &[u8], look: &Look, scale: f64) -> Option<Vec<u8>> {
    let mut all = read(original)?;
    let paint = Paint(look);
    let text = |name: &str| Name::Text(name.encode_utf16().collect());
    let (kind, name) = (text("TEXTFILE"), text("BLUE_INI"));
    let mut language = 0;
    let ini = all
        .iter_mut()
        .find(|((k, n, _), _)| (k, n) == (&kind, &name))?
        .1;
    let units = ini.as_chunks().0.iter().map(|c| u16::from_le_bytes(*c));
    let old = String::from_utf16_lossy(&units.collect::<Vec<_>>());
    let has_mark = old.starts_with('\u{feff}');
    let old = old.trim_start_matches('\u{feff}');
    let mut new = paint.ini(old, look.font_names()[0], scale);
    let counts = counts(&new);
    if has_mark {
        new.insert(0, '\u{feff}');
    }
    *ini = new.encode_utf16().flat_map(u16::to_le_bytes).collect();

    for ((kind, name, of), data) in &mut all {
        let (Name::Number(RT_BITMAP), Name::Text(name)) = (kind, name) else {
            continue;
        };
        language = *of;
        let short = short(&String::from_utf16_lossy(name));
        let cells = counts.get(&short).copied().unwrap_or(1);
        if let Some(bitmap) = paint.draw(&short, cells, scale) {
            *data = bitmap.write();
            continue;
        }
        let Some(mut bitmap) = Bitmap::read(data) else {
            continue;
        };
        if !paint.draw_mark(&short, &mut bitmap, cells) {
            paint.recolor(&short, &mut bitmap, cells);
        }
        *data = bitmap.write();
    }
    for name in ["PROGRESS_BAR", "PROGRESS_FILL"] {
        let cells = counts.get(name).copied().unwrap_or(1);
        let bitmap = paint.draw(name, cells, scale)?.write();
        let name = text(&format!("BLUE_{name}_BMP"));
        all.insert((Name::Number(RT_BITMAP), name, language), bitmap);
    }
    write(original, &all)
}

/// Wine's own theme, wherever a distribution has it
fn original() -> Option<Vec<u8>> {
    let mut roots: Vec<PathBuf> = ["/usr/lib", "/usr/lib64", "/usr/local/lib"]
        .map(Into::into)
        .into();
    for (folder, inside) in [("/usr/lib", ""), ("/opt", "lib"), ("/opt", "lib64")] {
        let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
        roots.extend(entries.map(|e| e.path().join(inside)));
    }
    let files = roots.iter().flat_map(|root| {
        ["x86_64-windows", "i386-windows"].map(|w| root.join("wine").join(w).join("light.msstyles"))
    });
    files
        .filter_map(|f| std::fs::read(f).ok())
        .find(|f| layout(f).is_some())
}

/// The program that has Wine use a theme
fn helper() -> Option<PathBuf> {
    let folders = byo_kit::types::data_folders().into_iter();
    let mut files = folders.map(|f| f.join("byo-os/wine/apply.exe"));
    files.find(|f| f.exists())
}

/// The prefixes that exist, from a setting with one in each line
pub fn prefixes(setting: &str) -> Vec<PathBuf> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    let paths = setting.lines().map(|line| match line.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None => PathBuf::from(line),
    });
    paths.filter(|p| p.join("system.reg").exists()).collect()
}

/// Have the programs in a prefix look like ours, also those that run already. It takes a while.
/// Nothing happens if it was the same before.
fn apply(task: &Task, prefix: &Path) -> io::Result<()> {
    let (look, dpi) = (&task.look, task.dpi);
    let missing = |what: &str| io::Error::new(io::ErrorKind::NotFound, what.to_owned());
    let helper = helper().ok_or_else(|| missing("apply.exe isn't installed"))?;
    let original = original().ok_or_else(|| missing("Wine has no theme to begin with"))?;
    let style = style(&original, look, f64::from(dpi) / 96.0)
        .ok_or_else(|| missing("Wine's theme is unlike those we know"))?;
    let folder = prefix.join("drive_c/windows/resources/themes/BYO");
    let mut hasher = DefaultHasher::new();
    (&style, look.is_light, look.font_names(), dpi).hash(&mut hasher);
    let state = folder.join("applied");
    let old = std::fs::read_to_string(&state).unwrap_or_default();
    let mark = format!("{:016x}", hasher.finish());
    if old.starts_with(&mark) {
        return Ok(());
    }
    // Programs that run have the last one open, and notice only another name.
    let name = if old.ends_with('1') { "BYO-2" } else { "BYO-1" };
    std::fs::create_dir_all(&folder)?;
    std::fs::write(folder.join(name).with_extension("msstyles"), style)?;
    let [r, g, b, _] = Paint(look)
        .color("accent")
        .map(|c| (c * 255.0).round() as u8);
    let status = Command::new("wine")
        .arg(helper)
        .arg(format!(
            "C:\\windows\\resources\\themes\\BYO\\{name}.msstyles"
        ))
        .arg(if look.is_light { "light" } else { "dark" })
        .arg(format!("{r:02x}{g:02x}{b:02x}"))
        .arg(look.font_names()[0])
        .arg(dpi.to_string())
        .env("WINEPREFIX", prefix)
        .env("DISPLAY", &task.display)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if !status.success() {
        return Err(io::Error::other(format!("Wine didn't take it: {status}")));
    }
    crate::write(&state, &format!("{mark} {name}"))
}

/// What has to be done for all prefixes
#[derive(Debug, Clone, PartialEq)]
pub struct Task {
    pub look: Look,
    /// Of X11. If Wine starts without one, its programs have no windows until all have ended.
    pub display: String,
    pub dpi: u32,
    pub prefixes: Vec<PathBuf>,
}

/// A thread for it, as Wine takes a while. If there is more than one task, only the last counts.
pub fn start() -> Sender<Task> {
    let (tasks, next) = channel::<Task>();
    std::thread::spawn(move || {
        while let Ok(mut task) = next.recv() {
            // The colors, and the settings, often arrive one after the other.
            while let Ok(newer) = next.recv_timeout(Duration::from_millis(500)) {
                task = newer;
            }
            for prefix in &task.prefixes {
                if let Err(e) = apply(&task, prefix) {
                    tracing::warn!("Wine in {} looks as before: {e}", prefix.display());
                }
            }
        }
    });
    tasks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors() {
        let mut look = Look::default();
        for (name, color) in [
            ("fg", "#f4f4f5"),
            ("field", "#18181b"),
            ("surface", "#18181b"),
            ("accent", "#ec4899"),
            ("on-accent", "#ffffff"),
        ] {
            look.dark.insert(name.into(), color.into());
        }
        let paint = Paint(&look);
        let hex = |c: Rgba| {
            let [r, g, b, _] = c.map(|c| (c * 255.0).round() as u8);
            format!("{r:02x}{g:02x}{b:02x}")
        };
        assert_eq!(hex(paint.instead_of([1.0; 4], "field")), "18181b");
        assert_eq!(
            hex(paint.instead_of([0.0, 0.0, 0.0, 1.0], "field")),
            "f4f4f5"
        );
        let blue = [48.0 / 255.0, 150.0 / 255.0, 250.0 / 255.0, 1.0];
        assert_eq!(hex(paint.instead_of(blue, "field")), "ec4899");
        let red = [213.0 / 255.0, 0.0, 0.0, 1.0];
        assert_eq!(hex(paint.instead_of(red, "field")), "d50000");

        let old = "[SysMetrics]\nWindow = 255 255 255\nMenuFont = Tahoma, 8\n\n[Button.Pushbutton]\n\
                   ImageFile = blue_button.bmp\nImageCount = 6\nTextColor = 0 0 0\n";
        let new = paint.ini(old, "Inter", 2.0);
        assert!(new.contains("SizingMargins = 16, 16, 16, 16"), "{new}");
        assert!(
            new.contains("Window = 24 24 27\r\nMenuFont = Inter, 9\r\n"),
            "{new}"
        );
        assert!(new.contains("TextColor = 244 244 245"), "{new}");
        assert_eq!(counts(old)["BUTTON"], 6);
    }

    /// Only where Wine is installed
    #[test]
    fn resources_stay_the_same() {
        let Some(file) = original() else {
            return;
        };
        let all = read(&file).unwrap();
        assert!(all.len() > 100);
        let again = write(&file, &all).unwrap();
        assert_eq!(read(&again).unwrap(), all);
        let mut bitmap =
            Bitmap::read(&all.values().find(|d| Bitmap::read(d).is_some()).unwrap()[..]);
        let bitmap = bitmap.as_mut().unwrap();
        let copy = Bitmap::read(&bitmap.write()).unwrap();
        assert_eq!((copy.width, copy.height), (bitmap.width, bitmap.height));
        assert_eq!(copy.pixels, bitmap.pixels);
    }
}
