//! “Desktop”: the wallpaper, and the files on it. `byo-desktop` reads that.

use byo::Prop;
use std::path::{Path, PathBuf};

use byo_kit::out::{SharedOut, val};
use byo_kit::page::Page;
use byo_kit::props::get;
use byo_kit::{tr, tr_later, tr_now};
use byo_scenes::walls::{self, Group, Wall};

use crate::devices;
use crate::gallery::{self, Gallery, Of, SCENES};
use crate::parts::{
    button, card, later, plain_row, row, select, swatch, switch, wide_row, with_own,
};
use crate::settings::Settings;
use crate::wallpapers::Wallpapers;

const PICTURES: &str = "*.png *.jpg *.jpeg *.webp *.bmp *.gif *.tiff";

const FITS: [(&str, &str); 4] = [
    ("cover", tr_later!("Fill screen")),
    ("contain", tr_later!("Fit to screen")),
    // Translators: How a wallpaper is placed: in the center, in its own size
    ("center", tr_later!("Center")),
    ("tile", tr_later!("Tile")),
];

/// As in the menu of the desktop
const SIZES: [(&str, &str); 8] = [
    ("", tr_later!("Default")),
    ("-", ""),
    ("32", tr_later!("Extra small")),
    ("48", tr_later!("Small")),
    ("64", tr_later!("Medium")),
    ("96", tr_later!("Large")),
    ("128", tr_later!("Extra large")),
    // Translators: A size of icons
    ("192", tr_later!("Huge")),
];

const SORTS: [(&str, &str); 4] = [
    ("name", tr_later!("Name")),
    ("size", tr_later!("Size")),
    ("modified", tr_later!("Date modified")),
    ("kind", tr_later!("Kind")),
];

/// What files in a stack have in common: `GROUPINGS` in `services/files/src/groups.rs`
const STACKS: [(&str, &str); 11] = [
    ("none", tr_later!("None")),
    ("-", ""),
    ("kind", tr_later!("Kind")),
    ("opened", tr_later!("Date last opened")),
    ("added", tr_later!("Date added")),
    ("modified", tr_later!("Date modified")),
    ("created", tr_later!("Date created")),
    ("size", tr_later!("Size")),
    ("name", tr_later!("Name")),
    ("tags", tr_later!("Tags")),
    ("app", tr_later!("Application")),
];

/// What can be around a picture. Without a color, that depends on whether everything is dark.
const COLORS: [(&str, &str); 7] = [
    ("", tr_later!("Automatic")),
    ("#000000", tr_later!("Black")),
    ("#ffffff", tr_later!("White")),
    ("#475569", tr_later!("Gray")),
    ("#1e3a8a", tr_later!("Blue")),
    ("#14532d", tr_later!("Green")),
    ("#7f1d1d", tr_later!("Red")),
];

fn expand(path: &str) -> PathBuf {
    match path.strip_prefix("~/") {
        Some(rest) => byo_kit::folders::home().join(rest),
        None => path.into(),
    }
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or_default()
}

/// Colors to have without a picture. Some systems had these at first.
const PLAIN: [(&str, &str); 14] = [
    ("#000000", tr_later!("Black")),
    ("#3f4450", tr_later!("Graphite")),
    ("#8e8e93", tr_later!("Gray")),
    ("#d8d8dc", tr_later!("Silver")),
    ("#008080", tr_later!("Teal")),
    ("#3a6ea5", tr_later!("Blue")),
    // Translators: The color navy blue
    ("#1b2a5c", tr_later!("Navy")),
    ("#5b3a8c", tr_later!("Purple")),
    ("#9c3f6e", tr_later!("Plum")),
    ("#b3372f", tr_later!("Red")),
    ("#d9822b", tr_later!("Orange")),
    ("#e0b83c", tr_later!("Yellow")),
    ("#4f7f3a", tr_later!("Green")),
    ("#6b4f3a", tr_later!("Brown")),
];

/// More files than anyone would look through
const MOST: usize = 200;

/// How many of a group one sees at first
const FEW: usize = 6;

/// What someone has as their wallpaper, and what is known about it
struct Now<'a> {
    path: &'a str,
    color: &'a str,
    drawn: Option<&'static Wall>,
}

impl<'a> Now<'a> {
    fn of(settings: &'a Settings) -> Self {
        let path = settings.get("desktop-wallpaper");
        Self {
            path,
            color: settings.get("desktop-color"),
            drawn: walls::of_path(path),
        }
    }

    fn label(&self) -> &str {
        match (self.drawn, self.path, self.color) {
            (Some(wall), ..) => SCENES.of(wall.label),
            (_, "", "") => tr!("Default"),
            (_, "", color) => {
                let all = PLAIN.iter().chain(&COLORS);
                let mut names = all.filter(|(c, _)| *c == color).map(|(_, name)| *name);
                names.next().unwrap_or(color)
            }
            (_, path, _) => file_name(path),
        }
    }
}

fn props_light(look: &[Prop]) -> bool {
    get(look, "color-scheme") == Some("light")
}

/// What the theme has without a wallpaper: a picture or a color. `byo-desktop` does the same.
fn of_theme(look: &[Prop]) -> (Option<&str>, Option<&str>) {
    let picture = get(look, "desktop-picture");
    let has_none = matches!(get(look, "desktop-look"), Some("plain" | "own"));
    let color = get(look, "backdrop").filter(|_| has_none && picture.is_none());
    (picture, color)
}

/// Pictures in the folders for wallpapers, such as those that `assets/wallpapers/blender` makes
pub fn in_folders() -> Vec<PathBuf> {
    let is_picture = |path: &PathBuf| {
        let end = path.extension().map(|e| e.to_ascii_lowercase());
        end.is_some_and(|e| ["jpg", "jpeg", "png", "webp"].iter().any(|k| e == *k))
    };
    let folders = byo_kit::types::data_folders().into_iter();
    let all = folders.filter_map(|f| std::fs::read_dir(f.join("byo-os/wallpapers")).ok());
    let mut all: Vec<_> = all.flatten().flatten().map(|e| e.path()).collect();
    all.retain(is_picture);
    all.sort_by_key(|path| path.file_name().map(|n| n.to_ascii_lowercase()));
    all.dedup_by_key(|path| path.file_name().map(|n| n.to_owned()));
    all.truncate(MOST);
    all
}

/// The name of such a file for people: “clay-hills.jpg” is “Clay Hills”.
fn title(path: &Path) -> String {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let words = stem.split(['-', '_', ' ']).filter(|w| !w.is_empty());
    let words = words.map(|word| {
        let mut all = word.chars();
        let first = all.next().map(|c| c.to_uppercase().to_string());
        first.unwrap_or_default() + all.as_str()
    });
    byo_kit::plain::line(&words.collect::<Vec<_>>().join(" "), 60)
}

fn draw_files(files: &[PathBuf], now: &str, gallery: &Gallery, page: &mut Page) {
    if files.is_empty() {
        return;
    }
    let name = "files";
    let is_open = gallery.is_open(name);
    let count = if is_open { files.len() } else { FEW };
    card("walls-files", tr!("On This Computer"), page, |page| {
        gallery::grid("walls-files-g", gallery::TILE, page, |page| {
            for (i, path) in files.iter().take(count).enumerate() {
                let is_chosen = !now.is_empty() && expand(now) == *path;
                let of = Of::File(path.clone());
                gallery.tile(
                    &format!("wall-file-{i}"),
                    &of,
                    &title(path),
                    is_chosen,
                    page,
                );
            }
        });
        if files.len() > FEW {
            gallery::more(name, is_open, files.len(), page);
        }
    });
}

/// What is there now, with what one can do with it
fn draw_now(
    settings: &Settings,
    gallery: &Gallery,
    (look, is_light): (&[Prop], bool),
    page: &mut Page,
) {
    let of_theme = of_theme(look);
    let (now, dark) = (Now::of(settings), settings.get("desktop-wallpaper-dark"));
    let is_drawn = now.drawn.is_some();
    plain_row("wall-row", page, |page| {
        page.view(
            "wall-box",
            "w-full flex flex-row items-center gap-4 py-1",
            |page| {
                let class = "w-[176px] h-[110px]";
                match (now.drawn, now.path) {
                    (Some(wall), _) => {
                        let of = Of::Wall(wall.id, is_light);
                        gallery.picture("wall-now-big", &of, class, false, page);
                    }
                    (None, "") if !now.color.is_empty() => {
                        let class = format!("{class} shrink-0 rounded-lg border border-line");
                        let props = [val("class", class), val("background-color", now.color)];
                        page.put("view", "wall-now-big", &props);
                    }
                    (None, "") if of_theme.1.is_some() => {
                        let class = format!("{class} shrink-0 rounded-lg border border-line");
                        let color = of_theme.1.unwrap_or_default();
                        let props = [val("class", class), val("background-color", color)];
                        page.put("view", "wall-now-big", &props);
                    }
                    (None, "") => {
                        let of = match of_theme.0 {
                            Some(path) => Of::File(path.into()),
                            None => Of::Wall("own", is_light),
                        };
                        gallery.picture("wall-now-big", &of, class, false, page);
                    }
                    (None, path) => {
                        let of = Of::File(expand(path));
                        gallery.picture("wall-now-big", &of, class, false, page);
                    }
                }
                page.view(
                    "wall-side",
                    "flex-1 min-w-0 flex flex-col items-start gap-2",
                    |page| {
                        let note = match now.drawn {
                            Some(wall) if wall.has_dark() => tr!("Changes with Dark Mode"),
                            Some(_) => tr!("Drawn for your display"),
                            None if now.path.is_empty() => "",
                            None => tr!("Your image"),
                        };
                        page.view("wall-what", "flex flex-col max-w-full", |page| {
                            let class = "text-sm font-semibold skin-form-label truncate max-w-full";
                            page.text("wall-name", now.label(), class);
                            if !note.is_empty() {
                                page.text("wall-note", note, "text-xs skin-form-note");
                            }
                        });
                        page.view("wall-do", "flex flex-row flex-wrap gap-2", |page| {
                            button("wall-choose", tr!("Choose File…"), "default", page);
                            if !(now.path.is_empty() && now.color.is_empty()) {
                                button("wall-own", tr!("Use Default"), "default", page);
                            }
                        });
                    },
                );
            },
        );
    });
    let has_file = !now.path.is_empty() && !is_drawn;
    if has_file || !dark.is_empty() {
        let note = match walls::of_path(dark) {
            Some(wall) => SCENES.of(wall.label),
            None if dark.is_empty() => tr!("Same image"),
            None => file_name(dark),
        };
        row("wall-dark", tr!("Image in Dark Mode"), note, page, |page| {
            let class = "flex flex-row flex-wrap justify-end gap-2";
            page.view("dark-do", class, |page| {
                if !dark.is_empty() {
                    button("wall-same", tr!("Use Same Image"), "default", page);
                }
                button("wall-choose-dark", tr!("Choose File…"), "default", page);
            });
        });
    }
    if !has_file {
        return;
    }
    let fit = settings.get("desktop-fit");
    // Translators: How the wallpaper fits the screen
    row("fit", tr!("Scaling"), "", page, |page| {
        select("opt-desktop-fit", &later(&FITS), fit, page);
    });
    if matches!(fit, "contain" | "center") {
        let name = COLORS.iter().find(|(c, _)| *c == now.color);
        let name = name.map_or(now.color, |(_, name)| tr_now!(name));
        wide_row(
            "wall-color-r",
            tr!("Background color"),
            name,
            page,
            |page| {
                page.view("wall-colors", "flex flex-row flex-wrap gap-2", |page| {
                    for (i, (fill, name)) in COLORS.iter().enumerate() {
                        let id = format!("wall-color-{i}");
                        swatch(&id, name, fill, *fill == now.color, page, |page| {
                            // Half dark, half light
                            let class = "w-full h-full rounded-full border border-line \
                                     overflow-clip flex flex-row pointer-events-none";
                            page.view(&format!("{id}-c"), class, |page| {
                                page.view(&format!("{id}-a"), "w-1/2 h-full bg-zinc-950", |_| ());
                                page.view(&format!("{id}-b"), "w-1/2 h-full bg-zinc-300", |_| ());
                            });
                        });
                    }
                });
            },
        );
    }
}

/// Wallpapers that are drawn by code. `name` is part of the IDs, as one can be in two groups.
fn draw_group(
    (name, label): (&str, &str),
    all: &[&'static Wall],
    chosen: Option<&str>,
    (gallery, is_light): (&Gallery, bool),
    page: &mut Page,
) {
    if all.is_empty() {
        return;
    }
    let is_open = gallery.is_open(name);
    let count = if is_open { all.len() } else { FEW };
    card(&format!("walls-{name}"), label, page, |page| {
        gallery::grid(&format!("walls-{name}-g"), gallery::TILE, page, |page| {
            for wall in all.iter().take(count) {
                let id = format!("wall-pick-{name}-{}", wall.id);
                let is_chosen = chosen == Some(wall.id);
                let of = Of::Wall(wall.id, is_light);
                gallery.tile(&id, &of, SCENES.of(wall.label), is_chosen, page);
            }
        });
        if all.len() > FEW {
            gallery::more(name, is_open, all.len(), page);
        }
    });
}

/// `theme` has the ID and the name of the one that is on, and `look` is the `appearance`.
pub fn draw(
    settings: &Settings,
    web: &Wallpapers,
    gallery: &Gallery,
    files: &[PathBuf],
    theme: Option<(&str, &str)>,
    look: &[Prop],
    page: &mut Page,
) {
    let get = |key| settings.get(key);
    let is_light = props_light(look);
    let mut is_online = false;
    card("back", tr!("Wallpaper"), page, |page| {
        is_online = web.draw(settings, page);
        if !is_online {
            draw_now(settings, gallery, (look, is_light), page);
        }
        web.draw_link(page);
    });
    let now = Now::of(settings);
    let chosen = now.drawn.filter(|_| !is_online).map(|w| w.id);
    let pictures = (gallery, is_light);
    if let Some((id, name)) = theme {
        let all: Vec<_> = walls::for_theme(id).collect();
        draw_group(
            ("theme", &tr!("Matches {theme}", theme = name)),
            &all,
            chosen,
            pictures,
            page,
        );
    }
    let path = if is_online { "" } else { now.path };
    draw_files(files, path, gallery, page);
    for group in Group::ALL {
        let all: Vec<_> = walls::all().filter(|w| w.group == group).collect();
        let name = format!("{group:?}").to_lowercase();
        draw_group(
            (&name, SCENES.of(group.label())),
            &all,
            chosen,
            pictures,
            page,
        );
    }
    card("plain", tr!("Colors"), page, |page| {
        plain_row("plain-r", page, |page| {
            page.view(
                "plain-all",
                "w-full flex flex-row flex-wrap gap-3 py-1",
                |page| {
                    for (i, (color, name)) in PLAIN.iter().enumerate() {
                        let is_chosen = !is_online && now.path.is_empty() && now.color == *color;
                        swatch(
                            &format!("wall-plain-{i}"),
                            name,
                            color,
                            is_chosen,
                            page,
                            |_| (),
                        );
                    }
                },
            );
        });
    });
    if devices::on_phone() {
        // There are none on the home screen.
        return;
    }
    card("files", tr!("Files"), page, |page| {
        let has_files = settings.is("desktop-icons");
        row(
            "files-icons-r",
            tr!("Show files on the desktop"),
            "",
            page,
            |page| {
                switch("opt-desktop-icons", has_files, page);
            },
        );
        if !has_files {
            return;
        }
        row("files-size-r", tr!("Icon size"), "", page, |page| {
            let size = get("desktop-icon-size");
            let sizes = with_own(&later(&SIZES), size, || tr!("{size} px", size));
            select("opt-desktop-icon-size", &sizes, size, page);
        });
        row("files-sort-r", tr!("Sort by"), "", page, |page| {
            select(
                "opt-desktop-sort",
                &later(&SORTS),
                get("desktop-sort"),
                page,
            );
        });
        row("files-turn-r", tr!("Reverse order"), "", page, |page| {
            switch(
                "opt-desktop-descending",
                settings.is("desktop-descending"),
                page,
            );
        });
        let note = tr!("Press a stack to expand it");
        row(
            "files-stacks-r",
            tr!("Group into stacks by"),
            note,
            page,
            |page| {
                let by = match settings.is("desktop-stacks") {
                    true => get("desktop-stack-by"),
                    false => "none",
                };
                select("files-stacks", &later(&STACKS), by, page);
            },
        );
    });
}

fn choose(key: &str, out: &SharedOut) {
    let props = [
        val("mode", "open"),
        val("title", tr!("Choose Wallpaper")),
        val("parent", "settings"),
        val("filters", format!("{}:{PICTURES}", tr!("Images"))),
    ];
    out.batch(|em| em.upsert("file-dialog", &format!("file-{key}"), &props));
}

/// Returns whether it was about this.
pub fn event(
    kind: &str,
    id: &str,
    props: &[Prop],
    files: &[PathBuf],
    settings: &mut Settings,
    out: &SharedOut,
) -> bool {
    match (kind, id) {
        ("press", "wall-own") => {
            settings.set("desktop-wallpaper", "", out);
            // Otherwise that would be all there is.
            if !settings.get("desktop-color").is_empty() {
                settings.set("desktop-color", "", out);
            }
        }
        ("press", "wall-same") => settings.set("desktop-wallpaper-dark", "", out),
        ("press", "wall-choose") => choose("wallpaper", out),
        ("press", "wall-choose-dark") => choose("wallpaper-dark", out),
        ("select" | "close", "file-wallpaper" | "file-wallpaper-dark") => {
            out.batch(|em| em.destroy("file-dialog", id));
            let path = get(props, "paths").and_then(|p| p.lines().next());
            if let Some(path) = path.filter(|_| kind == "select") {
                let key = id.trim_start_matches("file-");
                settings.set(&format!("desktop-{key}"), path, out);
            }
        }
        ("change", "files-stacks") => {
            let by = get(props, "value").unwrap_or_default();
            let has_stacks = by != "none";
            settings.set("desktop-stacks", &has_stacks.to_string(), out);
            if has_stacks {
                settings.set("desktop-stack-by", by, out);
            }
        }
        ("pointerdown", id) if id.starts_with("wall-pick-") => {
            // IDs of groups have no dash in them.
            let rest = &id["wall-pick-".len()..];
            let wall = rest.split_once('-').and_then(|(_, id)| walls::find(id));
            let Some(wall) = wall else { return false };
            let path = format!("{}{}", walls::SCHEME, wall.id);
            settings.set("desktop-wallpaper", &path, out);
            settings.set("desktop-wallpaper-dark", "", out);
            settings.set("wallpapers-source", "off", out);
        }
        ("pointerdown", id) if id.starts_with("wall-file-") => {
            let i = id["wall-file-".len()..].parse::<usize>().ok();
            let path = i.and_then(|i| files.get(i)).and_then(|p| p.to_str());
            let Some(path) = path else { return false };
            settings.set("desktop-wallpaper", path, out);
            settings.set("desktop-wallpaper-dark", "", out);
            settings.set("wallpapers-source", "off", out);
        }
        ("pointerdown", id) if id.starts_with("wall-plain-") => {
            let i = id["wall-plain-".len()..].parse::<usize>().ok();
            let Some((color, _)) = i.and_then(|i| PLAIN.get(i)) else {
                return false;
            };
            settings.set("desktop-wallpaper", "", out);
            settings.set("desktop-wallpaper-dark", "", out);
            settings.set("desktop-color", color, out);
            settings.set("wallpapers-source", "off", out);
        }
        ("pointerdown", id) => {
            let i = id.strip_prefix("wall-color-").and_then(|i| i.parse().ok());
            let Some((color, _)) = i.and_then(|i: usize| COLORS.get(i)) else {
                return false;
            };
            settings.set("desktop-color", color, out);
        }
        _ => return false,
    }
    true
}
