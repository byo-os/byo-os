//! “Desktop”: the wallpaper, and the files on it. `byo-desktop` reads that.

use byo::Prop;
use byo_kit::out::{SharedOut, val};
use byo_kit::page::Page;
use byo_kit::props::get;

use crate::devices;
use crate::parts::{button, card, row, select, swatch, switch, wide_row, with_own};
use crate::settings::Settings;
use crate::wallpapers::Wallpapers;

const PICTURES: &str = "Images:*.png *.jpg *.jpeg *.webp *.bmp *.gif *.tiff";

const FITS: &str = "cover=Fill screen\ncontain=Fit to screen\ncenter=Center\n\
                    tile=Tile";

/// As in the menu of the desktop
const SIZES: &str =
    "=Default\n-\n32=Extra small\n48=Small\n64=Medium\n96=Large\n128=Extra large\n192=Huge";

const SORTS: &str = "name=Name\nsize=Size\nmodified=Date modified\nkind=Kind";

/// What files in a stack have in common: `GROUPINGS` in `services/files/src/groups.rs`
const STACKS: &str = "none=None\n-\nkind=Kind\nopened=Date last opened\nadded=Date added\n\
                      modified=Date modified\ncreated=Date created\nsize=Size\nname=Name\ntags=Tags\n\
                      app=Application";

/// What can be around a picture. Without a color, that depends on whether everything is dark.
const COLORS: [(&str, &str); 7] = [
    ("", "Automatic"),
    ("#000000", "Black"),
    ("#ffffff", "White"),
    ("#475569", "Gray"),
    ("#1e3a8a", "Blue"),
    ("#14532d", "Green"),
    ("#7f1d1d", "Red"),
];

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or_default()
}

pub fn draw(settings: &Settings, web: &Wallpapers, page: &mut Page) {
    let get = |key| settings.get(key);
    card("back", "Wallpaper", page, |page| {
        if web.draw(settings, page) {
            return;
        }
        let (picture, dark) = (get("desktop-wallpaper"), get("desktop-wallpaper-dark"));
        let (name, color) = (file_name(picture), get("desktop-color"));
        // Without a picture, a color is all there is.
        let note = match (name, color) {
            ("", "") => "Default",
            ("", color) => color,
            (name, _) => name,
        };
        row("wall", "Image", note, page, |page| {
            page.view(
                "wall-do",
                "flex flex-row flex-wrap justify-end gap-2",
                |page| {
                    if !(picture.is_empty() && color.is_empty()) {
                        button("wall-own", "Use Default", "default", page);
                    }
                    button("wall-choose", "Choose…", "default", page);
                },
            );
        });
        let note = if dark.is_empty() {
            "Same image"
        } else {
            file_name(dark)
        };
        row("wall-dark", "Image in Dark Mode", note, page, |page| {
            page.view(
                "dark-do",
                "flex flex-row flex-wrap justify-end gap-2",
                |page| {
                    if !dark.is_empty() {
                        button("wall-same", "Use Same Image", "default", page);
                    }
                    button("wall-choose-dark", "Choose…", "default", page);
                },
            );
        });
        if picture.is_empty() && dark.is_empty() {
            return;
        }
        let fit = get("desktop-fit");
        row("fit", "Scaling", "", page, |page| {
            select("opt-desktop-fit", FITS, fit, page);
        });
        if matches!(fit, "contain" | "center") {
            let name = COLORS.iter().find(|(c, _)| *c == color);
            let name = name.map_or(color, |(_, name)| name);
            wide_row("wall-color-r", "Background color", name, page, |page| {
                page.view("wall-colors", "flex flex-row flex-wrap gap-2", |page| {
                    for (i, (fill, name)) in COLORS.iter().enumerate() {
                        let id = format!("wall-color-{i}");
                        swatch(&id, name, fill, *fill == color, page, |page| {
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
            });
        }
    });
    if devices::on_phone() {
        // There are none on the home screen.
        return;
    }
    card("files", "Files", page, |page| {
        let has_files = settings.is("desktop-icons");
        row(
            "files-icons-r",
            "Show files on the desktop",
            "",
            page,
            |page| {
                switch("opt-desktop-icons", has_files, page);
            },
        );
        if !has_files {
            return;
        }
        row("files-size-r", "Icon size", "", page, |page| {
            let size = get("desktop-icon-size");
            let sizes = with_own(SIZES, size, || format!("{size} px"));
            select("opt-desktop-icon-size", &sizes, size, page);
        });
        row("files-sort-r", "Sort by", "", page, |page| {
            select("opt-desktop-sort", SORTS, get("desktop-sort"), page);
        });
        row("files-turn-r", "Reverse order", "", page, |page| {
            switch(
                "opt-desktop-descending",
                settings.is("desktop-descending"),
                page,
            );
        });
        let note = "Press a stack to expand it";
        row(
            "files-stacks-r",
            "Group into stacks by",
            note,
            page,
            |page| {
                let by = match settings.is("desktop-stacks") {
                    true => get("desktop-stack-by"),
                    false => "none",
                };
                select("files-stacks", STACKS, by, page);
            },
        );
    });
}

fn choose(key: &str, out: &SharedOut) {
    let props = [
        val("mode", "open"),
        val("title", "Choose Wallpaper"),
        val("parent", "settings"),
        val("filters", PICTURES),
    ];
    out.batch(|em| em.upsert("file-dialog", &format!("file-{key}"), &props));
}

/// Returns whether it was about this.
pub fn event(
    kind: &str,
    id: &str,
    props: &[Prop],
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
