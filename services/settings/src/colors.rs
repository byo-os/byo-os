//! Combinations of colors that a theme has: a few that someone chooses, and how all others of the palette follow
//! from them. See “colors” in `assets/themes/THEMES.md`.

use crate::themes::{COLORS, OF_ACCENT, Palette, READABLE, Rgba, color, contrast, known};

/// The colors that people choose, and what they are called in the palette
pub const ROLES: [(&str, &str); 14] = [
    ("face", "surface"),
    ("text", "fg"),
    ("window", "field"),
    ("window-text", "on-field"),
    ("title", "titlebar"),
    ("title-end", "titlebar-end"),
    ("title-text", "on-titlebar"),
    ("inactive-title", "titlebar-inactive"),
    ("inactive-title-end", "titlebar-inactive-end"),
    ("inactive-title-text", "on-titlebar-inactive"),
    ("selection", "accent"),
    ("selected-text", "on-accent"),
    ("desktop", "backdrop"),
    ("tooltip", "tooltip"),
];

/// They are lighter or darker than the face, by as much as in the palette of the theme.
const OF_FACE: [&str; 16] = [
    "raised",
    "control",
    "control-hover",
    "control-pressed",
    "hover",
    "line",
    "line-faint",
    "line-strong",
    "control-line",
    "control-hover-line",
    "surface-line",
    "selected-inactive",
    "edge-light",
    "edge-lighter",
    "edge-dark",
    "edge-darker",
];

/// So are these if they are gray, and the combination says nothing about that title bar.
const TITLES: [[&str; 3]; 2] = [
    ["titlebar", "titlebar-end", "on-titlebar"],
    [
        "titlebar-inactive",
        "titlebar-inactive-end",
        "on-titlebar-inactive",
    ],
];

/// How much contrast the titles need, as in [`READABLE`]
const TITLE_CONTRAST: [f64; 2] = [3.0, 2.0];

const WHITE: Rgba = [255; 4];
const BLACK: Rgba = [0, 0, 0, 255];

/// What is this near to black can't get visibly darker.
const NEARLY_BLACK: f64 = 2.5;

pub fn hex([r, g, b, a]: Rgba) -> String {
    match a {
        255 => format!("#{r:02x}{g:02x}{b:02x}"),
        a => format!("#{r:02x}{g:02x}{b:02x}{a:02x}"),
    }
}

/// Text on something: black or white, whichever can be read better
pub fn black_or_white(back: Rgba) -> Rgba {
    match contrast(WHITE, back) >= contrast(BLACK, back) {
        true => WHITE,
        false => BLACK,
    }
}

fn mix(a: Rgba, b: Rgba, much_of_b: f64) -> Rgba {
    std::array::from_fn(|i| {
        let (a, b) = (f64::from(a[i]), f64::from(b[i]));
        (a + (b - a) * much_of_b).round() as u8
    })
}

fn is_gray([r, g, b, _]: Rgba) -> bool {
    r == g && g == b
}

fn is_nearly_black(color: Rgba) -> bool {
    contrast(color, BLACK) < NEARLY_BLACK
}

/// The color of buttons and windows, and of text on it, before and after
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Faces {
    old: Rgba,
    new: Rgba,
    old_text: Rgba,
    new_text: Rgba,
}

impl Faces {
    /// As much lighter or darker than the new one as `color` was than the old one
    fn follow(&self, color: Rgba) -> Rgba {
        if self.old == self.new {
            return color;
        }
        let turns = is_nearly_black(self.new) && !is_nearly_black(self.old);
        let mut result = color;
        for i in 0..3 {
            let [color, old, new] = [color[i], self.old[i], self.new[i]].map(f64::from);
            let lighter = |share: f64| new + (255.0 - new) * share;
            let value = if color > old {
                lighter((color - old) / (255.0 - old))
            } else if color == old {
                new
            } else if turns {
                lighter(1.0 - color / old)
            } else {
                new * color / old
            };
            result[i] = value.round() as u8;
        }
        result
    }

    /// As far between the text and what is behind it as `color` was
    fn fainter(&self, color: Rgba) -> Rgba {
        if self.old == self.new && self.old_text == self.new_text {
            return color;
        }
        let mut result = color;
        for i in 0..3 {
            let all = [color[i], self.old[i], self.old_text[i]];
            let [color, face, text] = all.map(f64::from);
            let share = match face == text {
                true => 0.0,
                false => ((color - text) / (face - text)).clamp(0.0, 1.0),
            };
            let [face, text] = [self.new[i], self.new_text[i]].map(f64::from);
            result[i] = (text + (face - text) * share).round() as u8;
        }
        result
    }

    /// A class of a skin, whose fixed grays follow the face. `None` if it is of no use any more.
    fn class(&self, class: &str) -> Option<String> {
        if self.old == self.new && self.old_text == self.new_text {
            return Some(class.to_owned());
        }
        let plain = class.rsplit_once(':').map_or(class, |(_, plain)| plain);
        // Something white behind white letters
        let is_shade = plain.starts_with("text-shadow-") || plain.starts_with("drop-shadow-[");
        if is_shade && is_nearly_black(self.new) {
            return None;
        }
        let is_text = plain.starts_with("text-[");
        let mut result = String::new();
        let mut rest = class;
        while let Some(at) = rest.find('#') {
            result.push_str(&rest[..at]);
            let digits = rest[at + 1..].bytes().take_while(u8::is_ascii_hexdigit);
            let end = at + 1 + digits.count();
            let old = &rest[at..end];
            match color(old).filter(|c| is_gray(*c)) {
                Some(gray) if is_text => result.push_str(&hex(self.fainter(gray))),
                Some(gray) => result.push_str(&hex(self.follow(gray))),
                None => result.push_str(old),
            }
            rest = &rest[end..];
        }
        result.push_str(rest);
        Some(result)
    }
}

/// Colors that people have made themselves, such as `face=#d5ccbb title=#008080`. What isn't right doesn't count.
pub fn parse(text: &str) -> Palette {
    let pairs = text.split_whitespace().filter_map(|w| w.split_once('='));
    let pairs = pairs.filter(|(key, value)| check(key, value).is_ok());
    pairs.map(|(k, v)| (k.to_owned(), v.to_owned())).collect()
}

/// What is wrong with a value of a combination
pub fn check(key: &str, value: &str) -> Result<(), String> {
    let is_role = ROLES.iter().any(|(role, _)| *role == key);
    if !is_role && !COLORS.contains(&key) {
        return Err("unknown color".into());
    }
    match color(value) {
        None => Err("must be a color such as #c0c0c0".into()),
        Some([.., alpha]) if is_role && alpha < 255 => Err("must be opaque".into()),
        Some(_) => Ok(()),
    }
}

/// The palette of a theme with the colors of a combination, and what followed from them. [`settle`] has to come
/// after this.
pub fn derive(base: &Palette, own: &Palette, scheme: usize) -> (Palette, Faces) {
    let mut new = base.clone();
    let accent = own.get("selection").and_then(|c| color(c));
    if accent.is_some() && accent != base.get("accent").and_then(|c| color(c)) {
        forget_accent(&mut new);
    }
    for (title, end) in [
        ("title", "titlebar-end"),
        ("inactive-title", "titlebar-inactive-end"),
    ] {
        // Unless it says it, too, it has only one color.
        if let Some(title) = own.get(title) {
            new.insert(end.into(), title.clone());
        }
    }
    for (role, name) in ROLES {
        if let Some(color) = own.get(role) {
            new.insert(name.into(), color.clone());
        }
    }
    let direct = own.iter().filter(|(key, _)| COLORS.contains(&key.as_str()));
    new.extend(direct.map(|(k, v)| (k.clone(), v.clone())));

    let of =
        |palette: &Palette, name: &str, usual: Rgba| known(palette, name, scheme).unwrap_or(usual);
    let face = of(&new, "surface", WHITE);
    let mut text = of(&new, "fg", BLACK);
    if contrast(text, face) < 4.5 {
        text = black_or_white(face);
        new.insert("fg".into(), hex(text));
    }
    let faces = Faces {
        old: of(base, "surface", WHITE),
        new: face,
        old_text: of(base, "fg", BLACK),
        new_text: text,
    };
    let is_said = |name: &str| {
        let role = ROLES.iter().find(|(_, n)| *n == name);
        own.contains_key(name) || role.is_some_and(|(role, _)| own.contains_key(*role))
    };
    let mut put = |name: &str, change: &dyn Fn(Rgba) -> Rgba| {
        if let Some(old) = base.get(name).and_then(|c| color(c)) {
            new.insert(name.into(), hex(change(old)));
        }
    };
    if faces.old != faces.new {
        for name in OF_FACE.into_iter().filter(|name| !is_said(name)) {
            put(name, &|c| faces.follow(c));
        }
        for title in TITLES {
            if title.iter().any(|name| is_said(name)) {
                continue;
            }
            for name in title {
                put(name, &|c| if is_gray(c) { faces.follow(c) } else { c });
            }
        }
    }
    if (faces.old, faces.old_text) != (faces.new, faces.new_text) {
        for name in ["fg-muted", "fg-faint"] {
            if !is_said(name) {
                put(name, &|c| faces.fainter(c));
            }
        }
    }
    (new, faces)
}

/// What the compositor makes from the accent color
pub fn forget_accent(palette: &mut Palette) {
    let is_of_accent =
        |key: &str| OF_ACCENT.contains(&key) || matches!(key, "accent-line" | "accent-hover-line");
    palette.retain(|key, _| !is_of_accent(key));
}

/// Make all text readable, whatever someone has chosen.
pub fn settle(palette: &mut Palette, base: &Palette, scheme: usize) {
    let get = |p: &Palette, name: &str| p.get(name).and_then(|c| color(c));
    let put = |p: &mut Palette, name: &str, color: Rgba| {
        p.insert(name.into(), hex(color));
    };
    let face = known(palette, "surface", scheme).unwrap_or(WHITE);
    let text = known(palette, "fg", scheme).unwrap_or(BLACK);
    for (name, back, least) in READABLE {
        let color = known(palette, back, scheme);
        if name == "fg" && color.is_some_and(|c| contrast(text, c) < least) {
            put(palette, back, face);
        }
    }
    for (name, least) in [("fg-muted", 3.0), ("fg-faint", 2.0)] {
        // Without a color of its own, the usual one could be too near to the new face.
        let color = get(palette, name).or(known(palette, name, scheme));
        let backs = [Some(face), known(palette, "raised", scheme)];
        let is_bad = |c| backs.iter().flatten().any(|b| contrast(c, *b) < least);
        if color.is_some_and(is_bad) {
            put(palette, name, text);
        }
    }
    for (name, back, least) in [
        ("on-field", "field", 4.5),
        ("on-tooltip", "tooltip", 4.5),
        ("on-accent", "accent", 3.0),
    ] {
        let own = get(palette, name);
        let Some(back) = known(palette, back, scheme) else {
            continue;
        };
        let usual = if name == "on-accent" { WHITE } else { text };
        let mut color = own.unwrap_or(usual);
        if contrast(color, back) < least {
            color = black_or_white(back);
        }
        if own.is_some() || color != text || name == "on-accent" {
            put(palette, name, color);
        }
    }
    for (names, least) in TITLES.into_iter().zip(TITLE_CONTRAST) {
        let [bar, end, title] = names;
        let is_same = names.iter().all(|n| palette.get(*n) == base.get(*n));
        let Some(first) = get(palette, bar).filter(|_| !is_same) else {
            continue;
        };
        let mut last = get(palette, end).unwrap_or(first);
        let own = get(palette, title).unwrap_or(text);
        let is_fine = |c: Rgba, back: Rgba| contrast(c, back) >= least;
        let all = [own, WHITE, BLACK];
        let on_both = all
            .iter()
            .find(|c| is_fine(**c, first) && is_fine(**c, last));
        let color = on_both.or(all.iter().find(|c| is_fine(**c, first)));
        let color = *color.unwrap_or(&own);
        for step in 1..=10 {
            if is_fine(color, last) {
                break;
            }
            last = mix(last, first, f64::from(step) / 10.0);
        }
        put(palette, title, color);
        put(palette, end, last);
    }
    for name in ["danger", "success", "warning"] {
        let Some(old) = get(palette, name) else {
            continue;
        };
        let steps = (0..=10).map(|step| mix(old, text, f64::from(step) / 10.0));
        let mut steps = steps.filter(|c| contrast(*c, face) >= 3.0);
        let new = steps.next().unwrap_or(text);
        if new == old {
            continue;
        }
        put(palette, name, new);
        if name == "danger" {
            for name in ["danger-hover", "danger-pressed"] {
                put(palette, name, new);
            }
        }
    }
    if let Some(danger) = get(palette, "danger") {
        let color = get(palette, "on-danger").unwrap_or(WHITE);
        if contrast(color, danger) < 3.0 {
            put(palette, "on-danger", black_or_white(danger));
        }
    }
}

/// The classes of a skin with these colors
pub fn skin(classes: &str, faces: &Faces, palette: &Palette) -> Vec<String> {
    let all = classes.split_whitespace();
    let mut all: Vec<String> = all.filter_map(|c| faces.class(c)).collect();
    if !palette.contains_key("on-field") {
        return all;
    }
    // Text in fields has another color than all else, so everything has to say which one it has.
    let last = |start: &str| all.iter().rev().find_map(|c| c.strip_prefix(start));
    let ink = match (last("bg-"), last("inside-fg-")) {
        (Some("field"), None | Some("normal")) => Some("on-field"),
        (Some("control" | "surface" | "raised"), None) => Some("normal"),
        _ => None,
    };
    let Some(ink) = ink else {
        return all;
    };
    all.retain(|c| !c.starts_with("inside-fg-"));
    all.push(format!("inside-fg-{ink}"));
    all
}

/// All [`ROLES`] as they are in a palette, for those who draw it
pub fn shown(palette: &Palette, scheme: usize) -> String {
    let get = |name: &str| known(palette, name, scheme);
    let face = get("surface").unwrap_or(WHITE);
    let text = get("fg").unwrap_or(BLACK);
    let colors = ROLES.map(|(_, name)| {
        let color = get(name).or_else(|| match name {
            "titlebar-end" => get("titlebar"),
            "titlebar-inactive-end" => get("titlebar-inactive"),
            "on-titlebar" | "on-titlebar-inactive" => Some(text),
            "accent" => color("#3b82f6"),
            "on-accent" => Some(WHITE),
            "tooltip" => get("raised"),
            _ => None,
        });
        // These have to be opaque.
        let [r, g, b, _] = color.unwrap_or(face);
        hex([r, g, b, 255])
    });
    colors.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn palette(text: &str) -> Palette {
        parse(text)
    }

    const BASE: &str = "surface=#c0c0c0 control=#c0c0c0 raised=#c0c0c0 field=#ffffff fg=#000000 fg-muted=#404040 \
        titlebar=#000080 titlebar-end=#1084d0 on-titlebar=#ffffff titlebar-inactive=#808080 accent=#000080 \
        accent-light=#1084d0 on-accent=#ffffff edge-light=#ffffff edge-lighter=#dfdfdf edge-dark=#808080 \
        edge-darker=#000000 tooltip=#ffffe1";

    fn with(own: &str) -> Palette {
        let base = palette(BASE);
        let (mut new, _) = derive(&base, &palette(own), 0);
        settle(&mut new, &base, 0);
        new
    }

    #[test]
    fn the_same_face_changes_nothing() {
        assert_eq!(
            with("face=#c0c0c0 selection=#000080 title=#000080 title-end=#1084d0"),
            palette(BASE)
        );
    }

    #[test]
    fn edges_follow_the_face() {
        let new = with("face=#c06030");
        assert_eq!(new["surface"], "#c06030");
        assert_eq!(new["control"], "#c06030");
        assert_eq!(new["edge-dark"], "#804020", "two thirds");
        assert_eq!(new["edge-light"], "#ffffff");
        assert_eq!(new["edge-darker"], "#000000");
        assert_eq!(new["edge-lighter"], "#dfae96");
        assert_eq!(new["titlebar"], "#000080", "it isn't gray");
        assert_eq!(new["titlebar-inactive"], "#804020");
        // On black, one would see nothing of them.
        let new = with("face=#000000 window=#000000");
        assert_eq!(new["edge-dark"], "#555555");
        assert_eq!((&*new["fg"], &*new["edge-darker"]), ("#ffffff", "#ffffff"));
        assert_eq!(
            with("face=#000000 edge-dark=#808080")["edge-dark"],
            "#808080"
        );
    }

    #[test]
    fn text_can_always_be_read() {
        let colors = [
            "#000000", "#ffffff", "#808080", "#767676", "#ff0000", "#ffff00", "#0000ff", "#008080",
            "#7a99b3",
        ];
        for face in colors {
            for other in colors {
                let own = format!(
                    "face={face} text={other} window={other} title={face} title-end={other} title-text={other} \
                     inactive-title={other} inactive-title-end={face} selection={other} selected-text={face} tooltip={face}"
                );
                let new = with(&own);
                let get = |name: &str| known(&new, name, 0);
                for (text, back, least) in READABLE {
                    let Some((a, b)) = get(text).zip(get(back)) else {
                        continue;
                    };
                    let contrast = contrast(a, b);
                    assert!(
                        contrast >= least,
                        "{text} on {back} is {contrast} with {own}"
                    );
                }
            }
        }
    }

    #[test]
    fn accents_go_with_the_selection() {
        let new = with("selection=#800000");
        assert!(!new.contains_key("accent-light"));
        assert_eq!(new["on-accent"], "#ffffff");
        assert_eq!(with("selection=#ffff80")["on-accent"], "#000000");
        let title = with("title=#800000");
        assert_eq!(title["titlebar-end"], "#800000");
        assert_eq!(title["accent-light"], "#1084d0");
    }

    #[test]
    fn grays_of_skins() {
        let base = palette(BASE);
        let classes = |own: &str, classes: &str| {
            let (mut new, faces) = derive(&base, &palette(own), 0);
            settle(&mut new, &base, 0);
            skin(classes, &faces, &new).join(" ")
        };
        let all = "bg-[#808080] edge-[#fff_#808080,black] text-[#808080] border-[#ff0000] text-shadow-[1px_1px_0_white]";
        assert_eq!(classes("title=#800000", all), all);
        assert_eq!(
            classes("face=#c06030", all),
            "bg-[#804020] edge-[#ffffff_#804020,black] text-[#804020] border-[#ff0000] text-shadow-[1px_1px_0_white]"
        );
        assert!(!classes("face=#000000", all).contains("shadow"));
        // Black text on a light face, but white text in dark fields
        let own = "window=#000040";
        assert_eq!(
            classes(own, "bg-field inside-fg-normal"),
            "bg-field inside-fg-on-field"
        );
        assert_eq!(classes(own, "bg-control"), "bg-control inside-fg-normal");
        assert_eq!(
            classes(own, "bg-accent inside-fg-white"),
            "bg-accent inside-fg-white"
        );
        assert_eq!(classes("face=#a0a0a0", "bg-field"), "bg-field");
    }

    #[test]
    fn what_people_write() {
        let own = parse(
            "face=#fff title=red odd=#000000 desktop=#00000010 window #ffffff line=#00000010",
        );
        assert_eq!(own.keys().collect::<Vec<_>>(), ["face", "line"]);
        assert_eq!(
            shown(&palette("surface=#c0c0c0"), 0).split(' ').count(),
            ROLES.len()
        );
    }
}
