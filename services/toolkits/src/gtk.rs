//! Themes for GTK 3 and 4, and colors for libadwaita, which doesn't have themes.

use std::fmt::Write;
use std::io;
use std::path::Path;

use crate::{Colors, Look, parse};

/// GTK reads a theme again only if it has another name. So there are two that take turns. Apps know
/// by the end of the name whether it is a dark one.
const NAMES: [[&str; 2]; 2] = [["BYO-1-dark", "BYO-2-dark"], ["BYO-1", "BYO-2"]];

const SHAPES: &str = include_str!("gtk.css");
const ADWAITA: &str = include_str!("adwaita.css");

/// As icons, since GTK stretches other pictures
const ICONS: [(&str, &str); 8] = [
    ("check", include_str!("byo-check-symbolic.svg")),
    (
        "chevron-down",
        include_str!("byo-chevron-down-symbolic.svg"),
    ),
    ("chevron-end", include_str!("byo-chevron-end-symbolic.svg")),
    ("chevron-up", include_str!("byo-chevron-up-symbolic.svg")),
    // Buttons of windows: dots, until the pointer is there
    ("dot", include_str!("byo-dot-symbolic.svg")),
    ("close", include_str!("byo-close-symbolic.svg")),
    ("minimize", include_str!("byo-minimize-symbolic.svg")),
    ("maximize", include_str!("byo-maximize-symbolic.svg")),
];

/// Whoever finds it in a file knows that it is ours.
const MARK: &str = "/* Written by byo-toolkits. Remove this line to change it yourself. */\n";

fn define(name: &str, color: &str) -> String {
    let [r, g, b, a] = parse(color).unwrap_or([0.0, 0.0, 0.0, 1.0]);
    let [r, g, b] = [r, g, b].map(|c| (c * 255.0).round() as u8);
    match a {
        1.0 => format!("@define-color {name} rgb({r},{g},{b});\n"),
        a => format!("@define-color {name} rgba({r},{g},{b},{a:.3});\n"),
    }
}

fn names(colors: &Colors) -> String {
    let names = colors.iter();
    let lines = names.map(|(n, c)| define(&format!("byo_{}", n.replace('-', "_")), c));
    lines.collect()
}

/// Put sizes in the place of names such as `$control-radius`. `$control-inside` is what fits into
/// that, and `$control-half` half of the height inside. `$control-inner` is `control-size`
/// without a border, which GTK adds to it, as is `control-side` for `control-padding`.
fn with_sizes(css: &str, look: &Look) -> String {
    let mut out = css.to_owned();
    // Longer names first, as others could be the start of them
    let mut sizes: Vec<_> = look.sizes.iter().collect();
    sizes.sort_by_key(|(name, _)| std::cmp::Reverse(name.len()));
    for (name, size) in sizes {
        out = out.replace(&format!("${name}"), &format!("{size}px"));
        if let Some(name) = name.strip_suffix("-padding") {
            out = out.replace(&format!("${name}-side"), &format!("{}px", size - 1.0));
        }
        if let Some(name) = name.strip_suffix("-radius") {
            out = out.replace(&format!("${name}-inside"), &format!("{}px", size - 1.0));
        }
        if let Some(name) = name.strip_suffix("-size") {
            // Check boxes have a thicker one.
            let border = if name == "check" { 4.0 } else { 2.0 };
            out = out.replace(&format!("${name}-inner"), &format!("{}px", size - border));
            let half = ((size - border) / 2.0).floor();
            out = out.replace(&format!("${name}-half"), &format!("{half}px"));
        }
    }
    out
}

/// Returns the name of the new theme.
pub fn write_theme(look: &Look, data: &Path) -> io::Result<String> {
    let shapes = with_sizes(SHAPES, look);
    // Every icon theme has what is in this one.
    let icons = data.join("icons/hicolor/scalable/actions");
    for (name, svg) in ICONS {
        crate::write(&icons.join(format!("byo-{name}-symbolic.svg")), svg)?;
    }
    let themes = data.join("themes");
    // The one that is older
    let time = |name: &&&str| {
        let file = themes.join(name).join("index.theme");
        file.metadata().and_then(|m| m.modified()).ok()
    };
    let names_of = NAMES[usize::from(look.is_light)];
    let name = *names_of.iter().min_by_key(time).expect("there are some");
    let theme = themes.join(name);
    // GTK 3 and 4 keep what everything is based on in different places.
    let base = |version: u8, is_light: bool| match (version, is_light) {
        (3, true) => "resource:///org/gtk/libgtk/theme/Adwaita/gtk-contained.css",
        (3, false) => "resource:///org/gtk/libgtk/theme/Adwaita/gtk-contained-dark.css",
        (_, true) => "resource:///org/gtk/libgtk/theme/Default/Default-light.css",
        (_, false) => "resource:///org/gtk/libgtk/theme/Default/Default-dark.css",
    };
    for version in [3, 4] {
        let other = if version == 4 { "/* 3 */" } else { "/* 4 */" };
        let of_version = |line: &&str| !line.ends_with(other);
        let shapes: Vec<_> = shapes.lines().filter(of_version).collect();
        let shapes = shapes.join("\n");
        // Apps that are always dark ask for the second one.
        for (file, is_light) in [("gtk.css", look.is_light), ("gtk-dark.css", false)] {
            let colors = if is_light { &look.light } else { &look.dark };
            let text = format!(
                "@import url(\"{}\");\n{}{shapes}",
                base(version, is_light),
                names(colors)
            );
            crate::write(&theme.join(format!("gtk-{version}.0")).join(file), &text)?;
        }
    }
    let index = theme.join("index.theme");
    let _ = std::fs::remove_file(&index);
    let text = format!("[Desktop Entry]\nType=X-GNOME-Metatheme\nName={name}\nComment=BYO/OS\n");
    crate::write(&index, &text)?;
    Ok(name.to_owned())
}

/// A color that is one with dark text, and another with white text.
///
/// Apps with libadwaita read these only when they start, but can change from dark to light while
/// they run. Then `window_fg_color` is all that changes, from white to black. This mixes both
/// colors out of it.
fn both(name: &str, dark: &str, light: &str) -> Option<String> {
    let (dark, light) = (parse(dark)?, parse(light)?);
    let sum = |c: [f64; 4]| (c[0] + c[1] + c[2]) / 3.0;
    let factor = 1.0 + sum(light) - sum(dark);
    let [r, g, b] = [light[0], light[1], light[2]].map(|c| (c / factor * 255.0).round() as u8);
    Some(format!(
        "@define-color {name} mix(@window_fg_color, rgb({r},{g},{b}), {factor:.3});\n"
    ))
}

const BOTH: [(&str, &str); 15] = [
    ("byo_highlight", "highlight"),
    ("window_bg_color", "surface"),
    ("view_bg_color", "field"),
    ("headerbar_bg_color", "titlebar"),
    ("headerbar_backdrop_color", "titlebar-inactive"),
    ("headerbar_fg_color", "on-titlebar"),
    ("sidebar_bg_color", "raised"),
    ("sidebar_backdrop_color", "raised"),
    ("secondary_sidebar_bg_color", "raised"),
    ("secondary_sidebar_backdrop_color", "raised"),
    ("card_bg_color", "raised"),
    ("dialog_bg_color", "surface"),
    ("popover_bg_color", "raised"),
    ("thumbnail_bg_color", "raised"),
    ("overview_bg_color", "raised"),
];

fn adwaita(look: &Look) -> String {
    let mut out = String::new();
    let colors = look.current();
    let same = [
        ("accent_bg_color", "accent"),
        ("accent_fg_color", "on-accent"),
        ("accent_color", "accent"),
        ("destructive_bg_color", "danger"),
        ("destructive_fg_color", "on-danger"),
    ];
    for (name, ours) in same {
        if let Some(color) = colors.get(ours) {
            out += &define(name, color);
        }
    }
    for (name, ours) in BOTH {
        if let (Some(dark), Some(light)) = (look.dark.get(ours), look.light.get(ours)) {
            let _ = write!(out, "{}", both(name, dark, light).unwrap_or_default());
        }
    }
    out + &with_sizes(ADWAITA, look)
}

/// This is the only place where libadwaita looks. What people have written there themselves stays.
pub fn write_adwaita(look: &Look, config: &Path) -> io::Result<()> {
    let ours = config.join("byo-os/libadwaita.css");
    crate::write(&ours, &adwaita(look))?;
    let own = config.join("gtk-4.0/gtk.css");
    match std::fs::read_to_string(&own) {
        Ok(text) if !text.starts_with(MARK) => return Ok(()),
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let text = format!("{MARK}@import url(\"../byo-os/libadwaita.css\");\n");
    crate::write(&own, &text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_color_for_dark_and_light() {
        let text = both("x", "#18181b", "#fafafa").unwrap();
        let (c, factor) = text
            .split_once("rgb(")
            .unwrap()
            .1
            .split_once("), ")
            .unwrap();
        let c: f64 = c.split(',').next().unwrap().parse::<f64>().unwrap() / 255.0;
        let factor: f64 = factor.trim_end_matches(");\n").parse().unwrap();
        let mix = |fg: f64| (fg + (c - fg) * factor) * 255.0;
        assert!((mix(1.0) - 24.0).abs() < 3.0, "{}", mix(1.0));
        assert!((mix(0.0) - 250.0).abs() < 1.5, "{}", mix(0.0));
    }

    #[test]
    fn what_people_wrote_stays() {
        let config = std::env::temp_dir().join(format!("byo-adwaita-{}", std::process::id()));
        let own = config.join("gtk-4.0/gtk.css");
        write_adwaita(&Look::default(), &config).unwrap();
        assert!(std::fs::read_to_string(&own).unwrap().starts_with(MARK));
        std::fs::write(&own, "label {}").unwrap();
        write_adwaita(&Look::default(), &config).unwrap();
        assert_eq!(std::fs::read_to_string(&own).unwrap(), "label {}");
        std::fs::remove_dir_all(config).unwrap();
    }
}
