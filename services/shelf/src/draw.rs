//! What the shelf looks like.

use byo::Prop;
use byo_kit::out::val;
use byo_kit::page::{Page, Part, Parts, shorten};
use byo_kit::tr;

use crate::shelf::{Item, Shelf, What};

/// In front of windows and the dock, but behind menus and what opens where someone types
const ORDER: &str = "880000";

const WIDTH: u32 = 136;

/// How high something on it is, and the space between two of them
const TILE: f64 = 104.0;
const GAP: f64 = 8.0;

/// How much of the screen the shelf can take, and what of that is for other things
const MOST: f64 = 0.8;
const REST: f64 = 96.0;

/// How far it is from the edge of the screen, and from it with the dock between them
const EDGE: u32 = 8;
const DOCK: u32 = 84;

const COMES: &str = "scale-75 opacity-0";

/// What changes: the title, the things, and what is below them
#[derive(Default)]
pub struct All {
    head: Parts,
    tiles: Parts,
    foot: Parts,
}

pub fn frame(page: &mut Page) {
    let all = "absolute left-0 top-0 w-full h-full pointer-events-none";
    // Only there to know how large the screen is
    let screen = [
        val("order", "-1000"),
        val("class", all),
        val("events", "resize"),
    ];
    page.put("view", "screen", &screen);
    page.put("view", "all", &[val("order", ORDER), val("class", all)]);
}

fn place_class(shelf: &Shelf) -> String {
    let far = match shelf.settings.is_at_dock() {
        true => DOCK,
        false => EDGE,
    };
    let side = match shelf.settings.is_left() {
        true => "left",
        false => "right",
    };
    format!(
        "absolute top-0 {side}-[{far}px] h-full flex-col justify-center pointer-events-none \
         translate-x-0 opacity-100 transition-all duration-200 ease-out"
    )
}

fn panel_class(shelf: &Shelf) -> String {
    let over = if shelf.is_over { "skin-shelf-over" } else { "" };
    format!(
        "relative dir-auto w-[{WIDTH}px] flex-col items-center gap-2 p-2 overflow-clip pointer-events-auto \
         transition-colors duration-200 skin-shelf {over}"
    )
}

/// Two lights that move past each other, slowly
fn glow_class(shelf: &Shelf, index: usize) -> String {
    let at = match index {
        0 => "left-[-40px] top-[-40px]",
        _ => "right-[-40px] bottom-[-40px]",
    };
    let to = match (index == 0, shelf.is_other_side) {
        (_, false) => "translate-x-0 translate-y-0",
        (true, true) => "translate-x-[56px] translate-y-[40px]",
        (false, true) => "translate-x-[-56px] translate-y-[-40px]",
    };
    format!(
        "absolute {at} w-[160px] h-[160px] rounded-full pointer-events-none skin-shelf-glow {to} \
         transition-transform duration-3000 ease-in-out"
    )
}

/// As high as there is something in it, unless there isn't enough space
fn list_class(shelf: &Shelf) -> String {
    let count = shelf.items.len().max(1) as f64;
    let height = count * TILE + (count - 1.0) * GAP;
    let most = (shelf.screen.1 * MOST - REST).max(TILE);
    format!("w-full h-[{:.0}px] shrink-0", height.min(most))
}

const LIST: &str = "flex-col items-center gap-2";

pub fn open(shelf: &Shelf, page: &mut Page) {
    let away = match shelf.settings.is_left() {
        true => "translate-x-[-160px] opacity-0",
        false => "translate-x-[160px] opacity-0",
    };
    let place = [
        val("class", place_class(shelf)),
        val("enter", away),
        val("exit", away),
    ];
    page.patch_with("view", "all", |page| {
        page.put_with("view", "place", &place, |page| {
            let panel = [
                val("class", panel_class(shelf)),
                val("events", "dragover, pointerdown"),
            ];
            page.put_with("view", "shelf", &panel, |page| {
                for index in 0..2 {
                    let class = glow_class(shelf, index);
                    page.view(&format!("glow-{index}"), &class, |_| ());
                }
                let class =
                    "relative w-full h-5 shrink-0 flex-row items-center justify-between px-1";
                page.view("head", class, |_| ());
                page.scroll("tiles", &list_class(shelf), LIST, |_| ());
                page.view("foot", "relative w-full shrink-0 flex-col", |_| ());
            });
        });
    });
}

/// The same after something about it has changed, but not what is on it
pub fn place(shelf: &Shelf, page: &mut Page) {
    page.patch("view", "place", &[val("class", place_class(shelf))]);
    page.patch("view", "shelf", &[val("class", panel_class(shelf))]);
    for index in 0..2 {
        let class = val("class", glow_class(shelf, index));
        page.patch("view", &format!("glow-{index}"), &[class]);
    }
    page.patch_scroll("tiles", &list_class(shelf), LIST);
}

pub fn all(shelf: &Shelf, parts: &mut All, page: &mut Page) {
    place(shelf, page);
    parts.head.update("head", head(shelf), page);
    let tiles = match shelf.items.is_empty() {
        true => vec![empty()],
        false => shelf.items.iter().map(tile).collect(),
    };
    parts.tiles.update("tiles", tiles, page);
    let foot = shelf.has_all().then(every);
    parts.foot.update("foot", foot.into_iter().collect(), page);
}

fn head(shelf: &Shelf) -> Vec<Part> {
    let title = Part::new("text", "title", |id, page| {
        // Translators: A small panel that holds files while they are dragged from one place to another
        page.text(id, tr!("Shelf"), "text-xs font-medium text-fg-muted");
    });
    let mut parts = vec![title];
    if !shelf.items.is_empty() {
        parts.push(Part::new("button", "clear", |id, page| {
            let props = [
                val("label", tr!("Clear")),
                val("variant", "ghost"),
                val("size", "sm"),
            ];
            page.put("button", id, &props);
        }));
    } else if shelf.is_pinned {
        parts.push(Part::new("button", "hide", |id, page| {
            page.put("button", id, &cross(tr!("Hide Shelf")));
        }));
    }
    parts
}

fn cross(label: &str) -> [Prop; 4] {
    [
        val("label", label),
        val("sign", "close"),
        val("variant", "ghost"),
        val("size", "sm"),
    ]
}

fn empty() -> Part {
    Part::new("view", "empty", |id, page| {
        let class = format!(
            "w-full h-[{TILE}px] shrink-0 items-center justify-center p-2 rounded-lg \
             skin-shelf-slot"
        );
        page.view(id, &class, |page| {
            let class = "text-xs text-fg-muted text-center";
            page.text("empty-text", tr!("Drop items here"), class);
        });
    })
}

/// What can be dragged from here
fn grip(class: &str) -> [Prop; 3] {
    [
        val("class", class),
        val(
            "events",
            "pointerdown, pointermove, pointerup, pointerleave",
        ),
        val("cursor", "grab"),
    ]
}

fn tile(item: &Item) -> Part {
    let number = item.number;
    Part::new("view", format!("t{number}"), |id, page| {
        let class = format!(
            "relative w-full h-[{TILE}px] shrink-0 flex-col items-center gap-1 scale-100 opacity-100 \
             transition-all duration-200 ease-out"
        );
        let props = [val("class", class), val("enter", COMES), val("exit", COMES)];
        page.put_with("view", id, &props, |page| {
            let faint = match item.is_away || item.is_loading {
                true => "opacity-50",
                false => "",
            };
            let class = format!("w-full h-[84px] shrink-0 p-2 skin-shelf-slot {faint}");
            page.view(&format!("s{number}"), &class, |page| {
                let id = format!("h{number}");
                match &item.what {
                    What::Held(drag) => {
                        // The compositor has the picture. It doesn't expect anything else in there.
                        let mut props = grip("w-full h-full").to_vec();
                        props.push(val("drag", &**drag));
                        page.put("hold", &id, &props);
                    }
                    What::Kept(_) => {
                        let class = "w-full h-full flex-col items-center justify-center";
                        page.put_with("view", &id, &grip(class), |page| {
                            picture(&format!("i{number}"), item, 44, page);
                        });
                    }
                }
            });
            let class = "text-xs text-fg whitespace-nowrap";
            page.text(&format!("n{number}"), &shorten(&item.name, 18), class);
            let class = "absolute end-0 top-0 flex-row";
            page.view(&format!("c{number}"), class, |page| {
                let label = tr!("Remove “{name}”", name = item.name);
                page.put("button", &format!("x{number}"), &cross(&label));
            });
        });
    })
}

/// What a copy looks like: the icon of its file, or of that kind of data
fn picture(id: &str, item: &Item, size: u32, page: &mut Page) {
    let paths = match &item.what {
        What::Kept(kept) => kept.paths(),
        What::Held(_) => Vec::new(),
    };
    if let [path] = &paths[..] {
        let props = [
            val("path", path.to_string_lossy()),
            val("size", size.to_string()),
        ];
        return page.put("file-icon", id, &props);
    }
    let name = match item.types.first() {
        Some(kind) if paths.is_empty() => {
            let kind = kind.split(';').next().unwrap_or_default().trim();
            format!("mime:{kind} sf:doc fd:text-x-generic")
        }
        _ => "sf:doc.on.doc fd:edit-copy".to_owned(),
    };
    let props = [val("name", name), val("size", size.to_string())];
    page.put("icon", id, &props);
}

fn every() -> Part {
    Part::new("view", "every", |id, page| {
        let class = "w-full h-7 flex-row items-center justify-center gap-1.5 skin-shelf-slot";
        page.put_with("view", id, &grip(class), |page| {
            let icon = [
                val("name", "sf:square.stack fd:edit-select-all"),
                val("size", "14"),
            ];
            page.put("icon", "every-icon", &icon);
            page.text("every-text", tr!("Drag All"), "text-xs text-fg");
        });
    })
}

/// A `drag` of our own, for copies
pub fn dragged(id: &str, props: &[Prop], name: &str, item: &Item, is_all: bool, page: &mut Page) {
    page.put_with("drag", id, props, |page| {
        let class = "flex-row items-center gap-2 px-2 py-1 skin-drag-file";
        page.view(&format!("{id}-box"), class, |page| {
            let icon = format!("{id}-icon");
            if is_all {
                let icon_props = [
                    val("name", "sf:square.stack fd:edit-copy"),
                    val("size", "18"),
                ];
                page.put("icon", &icon, &icon_props);
            } else {
                picture(&icon, item, 18, page);
            }
            let class = "text-sm text-fg whitespace-nowrap";
            page.text(&format!("{id}-name"), &shorten(name, 30), class);
        });
    });
}
