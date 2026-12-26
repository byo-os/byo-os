//! What the window looks like.

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, flag_if};
use byo_kit::props::{get, has};

use super::{APP, Map, Row, SIZES};

/// Narrower windows have either the list or the characters.
pub const NARROW: f64 = 620.0;

/// In wider ones, what there is to know is at the right, and not below.
const WIDE: f64 = 900.0;

/// The menu bar, as in Files: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
pub const MENUS: [(&str, &[Item]); 3] = [
    ("File", &[("close", "Close", "Ctrl+W")]),
    (
        "Edit",
        &[
            ("copy", "Copy", "Ctrl+C"),
            ("copy-code", "Copy code point", "Ctrl+Shift+C"),
            ("copy-html", "Copy for HTML", "Ctrl+Alt+C"),
            ("copy-name", "Copy name", ""),
            LINE,
            ("favor", "Favorite", "Ctrl+D"),
            LINE,
            ("find", "Find", "Ctrl+F"),
        ],
    ),
    (
        "View",
        &[
            ("larger", "Larger", "Ctrl++"),
            ("smaller", "Smaller", "Ctrl+-"),
            ("usual", "Usual size", "Ctrl+0"),
            LINE,
            ("block", "Show others around it", "Ctrl+Shift+B"),
            ("info", "Information", "Ctrl+I"),
            LINE,
            ("toolbar", "Customize toolbar…", ""),
        ],
    ),
];

/// What is said about a character: the name of the prop, what it is, and whether one can copy it
const ROWS: [(&str, &str, bool); 9] = [
    ("points", "Code point", true),
    ("block", "Block", false),
    ("script", "Script", false),
    ("category", "Kind", false),
    ("version", "Emoji since version", false),
    ("html", "HTML", true),
    ("escape", "In programs", true),
    ("utf-8", "UTF-8", true),
    ("utf-16", "UTF-16", true),
];

const CARD: &str = "w-full shrink-0 rounded-xl border border-line-faint bg-raised overflow-clip";
const LABEL: &str = "text-xs text-fg-muted";

pub fn window(map: &Map, page: &mut Page) {
    let window = [
        val("title", "Character Map"),
        val("app-id", APP),
        val("width", "1000"),
        val("height", "660"),
        val("decorations", "overlay"),
        val("bar-height", "52"),
        val("min-width", "360"),
        val("min-height", "420"),
    ];
    let class = "relative w-full h-full flex-row bg-surface rounded-concentric overflow-clip";
    let body = [
        val("class", class),
        val("events", "keydown,resize"),
        flag("focusable"),
    ];
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |page| {
            page.view("side", "hidden", |page| {
                page.view("side-top", "w-full h-safe-top-or-3 shrink-0", |_| ());
                let list = [val("count", "0"), val("class", "w-full flex-1 min-h-0")];
                page.put("list-view", "cats", &list);
            });
            page.view("right", "flex-1 min-w-0 h-full flex-col", |page| {
                let class = "w-full h-safe-top-or-13 px-safe-top-or-3 shrink-0";
                let bar = [val("name", APP), val("window", "w"), val("class", class)];
                page.put("toolbar", "bar-top", &bar);
                page.view("main", "flex-1 min-h-0 w-full flex-row", |page| {
                    let props = [
                        val("category", &*map.category),
                        val("size", SIZES[map.size].to_string()),
                        val("class", "flex-1 min-w-0 min-h-0 px-3 pb-2"),
                    ];
                    page.put("character-view", "chars", &props);
                    page.view("info", "hidden", |_| ());
                });
            });
        });
    });
    page.put("menu", "bar", &[val("window", "w")]);
}

pub fn all(map: &mut Map, page: &mut Page) {
    let is_narrow = map.is_narrow();
    let side = match (is_narrow, map.has_side) {
        (true, false) => "hidden",
        (true, true) => "w-full h-full flex-col bg-raised rounded-concentric",
        _ => {
            "w-[230px] h-full shrink-0 flex-col border-r border-line-faint bg-raised \
             rounded-l-concentric"
        }
    };
    page.patch("view", "side", &[val("class", side)]);
    let right = match is_narrow && map.has_side {
        true => "hidden",
        false => "flex-1 min-w-0 h-full flex-col",
    };
    // The buttons of the window are over the side, if it is there.
    let corners = match side {
        "hidden" => "inherit",
        _ => "0 inherit inherit inherit",
    };
    let right = [val("class", right), val("safe-corners", corners)];
    page.patch("view", "right", &right);
    let is_wide = map.width >= WIDE;
    let main = match is_wide {
        true => "flex-row",
        false => "flex-col",
    };
    let main = val("class", format!("flex-1 min-h-0 w-full {main}"));
    page.patch("view", "main", &[main]);
    let info = match (map.has_info, is_wide) {
        (false, _) => "hidden",
        (_, true) => {
            "w-[290px] h-full shrink-0 flex-col gap-3 px-4 pb-safe-offset-4 overflow-y-scroll"
        }
        (_, false) => {
            "w-full h-[45%] shrink-0 flex-col gap-3 p-4 pb-safe-offset-4 border-t border-line-faint \
             overflow-y-scroll"
        }
    };
    page.patch("view", "info", &[val("class", info)]);

    let parts = bar(map);
    map.bar.update_in("toolbar", "bar-top", parts, page);
    categories(map, page);
    let parts = info_parts(map);
    map.info.update("info", parts, page);
    let parts = menus(map);
    map.titles.update_in("menu", "bar", parts, page);
}

/// What is shown now, and how much there is of it
fn title(map: &Map) -> (String, String) {
    let count = match map.count {
        1 => "1 character".to_owned(),
        count => format!("{count} characters"),
    };
    match map.text.trim() {
        "" => (map.name.clone(), count),
        text => (format!("“{}”", byo_kit::page::shorten(text, 30)), count),
    }
}

fn bar(map: &Map) -> Vec<Part> {
    let icon = |name: &str, icon: &str, label: &str, more: Vec<Prop>| {
        let mut props = vec![val("name", name), val("label", label), val("icon", icon)];
        props.extend(more);
        Part::new("button", format!("do-{name}"), |id, page| {
            page.put("button", id, &props);
        })
    };
    let unless = |can: bool| {
        (!can)
            .then(|| flag("disabled"))
            .into_iter()
            .collect::<Vec<_>>()
    };
    let mut all = Vec::new();
    if map.is_narrow() {
        let look = "sf:sidebar.left fd:sidebar-show";
        all.push(icon("side", look, "Categories", vec![flag("always")]));
    }
    let (name, count) = title(map);
    all.push(Part::new("toolbar-item", "title", |id, page| {
        let props = [
            val("label", "Title"),
            val("min-width", "90"),
            val("class", "flex-col items-start px-1"),
            flag("flexible"),
            flag("always"),
        ];
        page.put_with("toolbar-item", id, &props, |page| {
            let class = "text-sm font-semibold text-fg truncate w-full";
            page.text("title-name", &name, class);
            page.text(
                "title-count",
                &count,
                "text-xs text-fg-muted truncate w-full",
            );
        });
    }));
    let has_one = map.detail("text").is_some();
    let (look, label) = match map.is_favorite() {
        true => ("sf:star.fill fd:starred", "Remove from favorites"),
        false => ("sf:star fd:non-starred", "Add to favorites"),
    };
    all.push(icon("favor", look, label, unless(has_one)));
    let look = "sf:doc.on.doc fd:edit-copy";
    all.push(icon("copy", look, "Copy", unless(has_one)));
    let look = "sf:info.circle fd:dialog-information";
    all.push(icon("info", look, "Information", vec![flag("hidden")]));
    all.push(Part::new("toolbar-item", "search", |id, page| {
        let props = [
            val("label", "Search"),
            val("sample", "Search"),
            flag("field"),
            flag("always"),
        ];
        page.put_with("toolbar-item", id, &props, |page| {
            let props = [
                val("class", "w-[180px]"),
                // The arrow down leads to the characters.
                val("events", "keydown capture"),
            ];
            page.put_with("view", "find-box", &props, |page| {
                let props = [
                    val("placeholder", "Name, code or character"),
                    val("spelling", "off"),
                    val("events", "input"),
                    val("variant", "bubble"),
                    val("class", "w-full"),
                ];
                page.put("text-field", "find", &props);
            });
        });
    }));
    all
}

fn categories(map: &mut Map, page: &mut Page) {
    let rows = map.rows();
    // If there is only the list, a click on where one is has to count, too, to get back.
    let row = map.row().filter(|_| !(map.is_narrow() && map.has_side));
    let selected = row.map_or(String::new(), |r| r.to_string());
    let props = [
        val("count", rows.len().to_string()),
        val("selected", selected),
    ];
    page.patch("list-view", "cats", &props);
    let end = map.range.1.min(rows.len());
    let range = map.range.0.min(end)..end;
    let items = range.map(|i| {
        Part::new("list-item", format!("cat-{i}"), |id, page| {
            // All of a heading is for opening it.
            let class = match &rows[i] {
                Row::Heading(..) => "",
                Row::One(_) => "flex-row items-center gap-2 px-2",
            };
            let props = [val("index", i.to_string()), val("class", class)];
            page.put_with("list-item", id, &props, |page| match &rows[i] {
                Row::Heading(group, is_open) => heading(group, *is_open, page),
                Row::One(at) => {
                    let category = &map.categories[*at];
                    let class = "w-5 h-full shrink-0 flex-row items-center justify-center";
                    page.view(&format!("{id}-box"), class, |page| {
                        let class = "text-sm leading-none text-fg whitespace-nowrap";
                        page.text(&format!("{id}-glyph"), &category.glyph, class);
                    });
                    let class = "text-sm text-fg truncate flex-1";
                    page.text(&format!("{id}-label"), &category.label, class);
                }
            });
        })
    });
    let items = items.collect();
    map.side.update_in("list-view", "cats", items, page);
}

/// The name of a group, which opens and closes it
fn heading(group: &str, is_open: bool, page: &mut Page) {
    let props = [
        val("class", "w-full h-full flex-row items-center gap-1 px-2"),
        // The list would take a second click for one that opens it, too.
        val("events", "pointerdown,click"),
        val("cursor", "pointer"),
    ];
    page.put_with("view", &format!("head-{group}"), &props, |page| {
        let class = "text-xs font-semibold text-fg-muted flex-1";
        page.text(&format!("name-{group}"), group, class);
        let look = match is_open {
            true => "sf:chevron.down fd:pan-down",
            false => "sf:chevron.right fd:pan-end",
        };
        let icon = [
            val("name", look),
            val("size", "14"),
            val("class", "opacity-60"),
        ];
        page.put("icon", &format!("arrow-{group}"), &icon);
    });
}

/// `1F44B-1F3FD` as text
fn from_codes(codes: &str) -> String {
    let code = |c| char::from_u32(u32::from_str_radix(c, 16).ok()?);
    codes.split('-').filter_map(code).collect()
}

fn copy_button(map: &Map, name: &str, variant: &str, page: &mut Page) {
    let label = match map.copied.as_deref() == Some(name) {
        true => "Copied",
        false => "Copy",
    };
    let props = [
        val("label", label),
        val("size", "sm"),
        val("variant", variant),
    ];
    page.put("button", &format!("copy-{name}"), &props);
}

/// Several small buttons with a character on each
fn choices(id: &str, kind: &str, all: &[(&str, String)], chosen: &str) -> Part {
    Part::new("view", id, |id, page| {
        page.view(id, "w-full shrink-0 flex-row flex-wrap gap-1", |page| {
            for (code, label) in all {
                let variant = if *code == chosen { "default" } else { "ghost" };
                let props = [val("label", &**label), val("variant", variant)];
                page.put("button", &format!("{kind}-{code}"), &props);
            }
        });
    })
}

fn note(id: &str, title: &str, text: String) -> Part {
    Part::new("view", id, |id, page| {
        page.view(id, "w-full shrink-0 flex-col gap-0.5", |page| {
            page.text(&format!("{id}-title"), title, LABEL);
            page.text(&format!("{id}-text"), &text, "text-sm text-fg w-full");
        });
    })
}

fn info_parts(map: &Map) -> Vec<Part> {
    let Some(details) = &map.details else {
        let text = "Choose a character to find out more about it.";
        return vec![Part::new("text", "nothing", |id, page| {
            page.text(id, text, "text-sm text-fg-muted w-full text-center p-6");
        })];
    };
    let of = |name| get(details, name).unwrap_or_default();
    let mut all = vec![
        Part::new("view", "picture", |id, page| {
            let class = format!("{CARD} h-[150px] flex-row items-center justify-center");
            page.view(id, &class, |page| {
                let class = match has(details, "invisible") {
                    true => "text-2xl font-mono text-fg-faint",
                    false => "text-[84px] leading-none text-fg whitespace-nowrap",
                };
                page.text("picture-text", of("shown"), class);
            });
        }),
        Part::new("view", "names", |id, page| {
            page.view(id, "w-full shrink-0 flex-row items-center gap-2", |page| {
                let class = "text-base font-semibold text-fg flex-1 min-w-0";
                page.text("names-title", of("name"), class);
                if map.detail("text").is_some() {
                    copy_button(map, "text", "primary", page);
                }
            });
        }),
    ];
    let tones: Vec<_> = of("tones").lines().map(|c| (c, from_codes(c))).collect();
    if !tones.is_empty() {
        all.push(choices("tones", "tone", &tones, of("code")));
    }
    all.push(Part::new("view", "rows", |id, page| {
        page.view(id, &format!("{CARD} flex-col"), |page| {
            for (name, label, can_copy) in ROWS {
                let Some(value) = map.detail(name) else {
                    continue;
                };
                let class = "w-full flex-row items-center gap-2 px-3 py-1.5 min-h-11";
                page.view(&format!("row-{name}"), class, |page| {
                    let class = "flex-1 min-w-0 flex-col";
                    page.view(&format!("row-{name}-box"), class, |page| {
                        page.text(&format!("row-{name}-label"), label, LABEL);
                        let class = "text-sm text-fg w-full break-words";
                        page.text(&format!("row-{name}-value"), value, class);
                    });
                    if can_copy {
                        copy_button(map, name, "ghost", page);
                    }
                    if name == "block" {
                        let props = [
                            val("label", "Show"),
                            val("size", "sm"),
                            val("variant", "ghost"),
                        ];
                        page.put("button", "do-block", &props);
                    }
                });
            }
        });
    }));
    for (name, title) in [("names", "Also called"), ("words", "Found with")] {
        let words: Vec<_> = of(name).lines().collect();
        if !words.is_empty() {
            all.push(note(&format!("note-{name}"), title, words.join(", ")));
        }
    }
    let shown = of("related-shown").lines().map(str::to_owned);
    let related: Vec<_> = of("related").lines().zip(shown).collect();
    if !related.is_empty() {
        all.push(Part::new("text", "related-title", |id, page| {
            page.text(id, "Related", LABEL);
        }));
        all.push(choices("related", "rel", &related, ""));
    }
    all
}

fn menus(map: &Map) -> Vec<Part> {
    let has_one = map.detail("text").is_some();
    let is_possible = |name: &str| match name {
        "copy" | "copy-code" | "copy-html" | "copy-name" | "favor" => has_one,
        "block" => map.details.is_some(),
        "larger" => map.size + 1 < SIZES.len(),
        "smaller" => map.size > 0,
        _ => true,
    };
    let is_on = |name: &str| match name {
        "favor" => Some(map.is_favorite()),
        "info" => Some(map.has_info),
        _ => None,
    };
    let menus = MENUS.iter().map(|(title, items)| {
        Part::new("menu-item", format!("title-{title}"), |id, page| {
            page.put_with("menu-item", id, &byo_kit::bar::title(title), |page| {
                for (i, (name, label, keys)) in items.iter().enumerate() {
                    if *name == "-" {
                        let line = [val("type", "separator")];
                        page.put("menu-item", &format!("line-{title}-{i}"), &line);
                        continue;
                    }
                    let mut props = vec![val("label", *label)];
                    props.extend((!keys.is_empty()).then(|| val("shortcut", *keys)));
                    props.extend(byo_kit::bar::standard(title, name));
                    flag_if(&mut props, "disabled", !is_possible(name));
                    if let Some(is_on) = is_on(name) {
                        props.push(val("type", "checkbox"));
                        flag_if(&mut props, "checked", is_on);
                    }
                    page.put("menu-item", &format!("menu-{name}"), &props);
                }
            });
        })
    });
    menus.collect()
}
