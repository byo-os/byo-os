//! What the window looks like.

use byo::Prop;
use byo_kit::device;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, flag_if};
use byo_kit::props::{get, has};
use byo_kit::share;
use byo_kit::split::{self, Panes, Route};
use byo_kit::{tr, tr_later, tr_now, trc, trc_later, trn};

use super::{APP, Map, Row, SIZES};

/// Narrower windows have either the list or the characters.
pub const NARROW: f64 = 620.0;

/// In wider ones, what there is to know is at the right, and not below. Themes with small text open the window
/// at 893, which still has to be enough.
const WIDE: f64 = 860.0;

/// The menu bar, as in Files: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
pub const MENUS: [(&str, &[Item]); 3] = [
    (
        trc_later!("menu", "File"),
        &[
            ("share", share::LABEL, ""),
            LINE,
            ("close", tr_later!("Close"), "Ctrl+W"),
        ],
    ),
    (
        trc_later!("menu", "Edit"),
        &[
            ("copy", tr_later!("Copy"), "Ctrl+C"),
            ("copy-code", tr_later!("Copy Code Point"), "Ctrl+Shift+C"),
            ("copy-html", tr_later!("Copy for HTML"), "Ctrl+Alt+C"),
            ("copy-name", tr_later!("Copy Name"), ""),
            LINE,
            // Translators: Adds this to the favorites, or removes it
            ("favor", tr_later!("Favorite"), "Ctrl+D"),
            LINE,
            ("find", tr_later!("Find…"), "Ctrl+F"),
        ],
    ),
    (
        trc_later!("menu", "View"),
        &[
            ("larger", tr_later!("Zoom In"), "Ctrl++"),
            ("smaller", tr_later!("Zoom Out"), "Ctrl+-"),
            ("usual", tr_later!("Actual Size"), "Ctrl+0"),
            LINE,
            ("block", tr_later!("Show in Block"), "Ctrl+Shift+B"),
            ("info", tr_later!("Show Info"), "Ctrl+I"),
            LINE,
            ("toolbar", tr_later!("Customize Toolbar…"), ""),
        ],
    ),
];

/// What is said about a character: the name of the prop, what it is, and whether one can copy it
const ROWS: [(&str, &str, bool); 9] = [
    ("points", tr_later!("Code point"), true),
    ("block", trc_later!("characters", "Block"), false),
    // Translators: A writing system, such as Latin or Arabic
    ("script", tr_later!("Script"), false),
    ("category", tr_later!("Category"), false),
    ("version", tr_later!("Emoji version"), false),
    ("html", "HTML", true),
    ("escape", tr_later!("Escape sequence"), true),
    ("utf-8", "UTF-8", true),
    ("utf-16", "UTF-16", true),
];

const CARD: &str = "w-full shrink-0 rounded-xl border border-line-faint bg-raised overflow-clip";
const LABEL: &str = "text-xs text-fg-muted";

pub fn window(map: &Map, page: &mut Page) {
    let window = [
        val("title", tr!("Character Map")),
        val("app-id", APP),
        val("width", "1000"),
        val("height", "660"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
        val("min-width", "360"),
        val("min-height", "420"),
    ];
    let body = byo_kit::page::window("row", "keydown,resize");
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |page| {
            let side = |page: &mut Page| {
                split::phone_bar(page, "w", tr!("Character Map"));
                page.view("side-top", split::ABOVE_ALL, |_| ());
                let list = [val("count", "0"), val("class", "w-full flex-1 min-h-0")];
                page.put("source-list", "cats", &list);
            };
            split::split_at(page, APP, 230, Route::At("/"), side, |page| {
                page.view("right", "w-full flex-1 min-h-0 flex-col", |page| {
                    let class = "w-full h-safe-top-or-toolbar px-safe-top-or-toolbar shrink-0";
                    let bar = [val("name", APP), val("window", "w"), val("class", class)];
                    page.put("toolbar", "bar-top", &bar);
                    page.view("middle", "flex-1 min-h-0 w-full flex-row", |page| {
                        let props = [
                            val("category", &*map.category),
                            val("size", SIZES[map.size].to_string()),
                            val("class", "flex-1 min-w-0 min-h-0 px-3 pb-2"),
                            flag("can-share"),
                        ];
                        page.put("character-view", "chars", &props);
                        page.scroll("info", "hidden", "", |_| ());
                    });
                });
            });
        });
    });
    page.put("menu", "bar", &[val("window", "w")]);
}

/// On a phone, what there is to know about a character comes from below.
fn sheet(page: &mut Page) {
    let window = [
        val("title", tr!("Info")),
        val("parent", "w"),
        val("width", "360"),
        flag("fit-height"),
        flag("sheet"),
    ];
    page.put_with("app-window", "details", &window, |page| {
        let body = [
            val("class", byo_kit::page::WINDOW),
            val("events", "keydown"),
            flag("focusable"),
        ];
        page.put_with("view", "details-body", &body, |page| {
            let inside = "flex-col gap-3 px-4 pt-2 pb-safe-offset-4";
            page.scroll_fit("about", "w-full flex-1 min-h-0", inside, |_| ());
        });
    });
}

/// Where the details are has changed, so all of them are put there again.
fn place_details(map: &mut Map, page: &mut Page) {
    let wants = device::is_phone("w") && map.has_sheet;
    if wants == map.is_in_sheet {
        return;
    }
    map.is_in_sheet = wants;
    map.info.clear();
    match wants {
        true => sheet(page),
        false => page.remove("app-window", "details"),
    }
}

pub fn all(map: &mut Map, page: &mut Page) {
    let is_narrow = map.is_narrow();
    let panes = Panes::of(!is_narrow || map.has_side, !is_narrow || !map.has_side);
    split::show(page, panes);
    split::go(page, &map.route());
    let is_wide = map.width >= WIDE;
    let main = match is_wide {
        true => "flex-row",
        false => "flex-col",
    };
    let main = val("class", format!("flex-1 min-h-0 w-full {main}"));
    page.patch("view", "middle", &[main]);
    let info = match (map.has_info && !device::is_phone("w"), is_wide) {
        (false, _) => "hidden",
        (_, true) => "w-[290px] h-full shrink-0",
        (_, false) => "w-full h-[45%] shrink-0 border-t border-line-faint",
    };
    let inside = match is_wide {
        true => "flex-col gap-3 px-4 pb-safe-offset-4",
        false => "flex-col gap-3 p-4 pb-safe-offset-4",
    };
    page.patch_scroll("info", info, inside);

    let parts = split::with_toggle(bar(map), panes);
    map.bar.update_in("toolbar", "bar-top", parts, page);
    categories(map, page);
    place_details(map, page);
    let parts = info_parts(map);
    let place = if map.is_in_sheet { "about" } else { "info" };
    map.info.update(place, parts, page);
    let parts = menus(map);
    map.titles.update_in("menu", "bar", parts, page);
}

/// What the service calls a group is also a key, so it is always in English.
fn group_name(group: &str) -> &str {
    match group {
        "Emoji" => tr!("Emoji"),
        "Symbols" => tr!("Symbols"),
        // Translators: Writing systems, such as Latin and Arabic
        "Scripts" => tr!("Scripts"),
        // Translators: The blocks of Unicode
        "Blocks" => tr!("Blocks"),
        group => group,
    }
}

/// What is shown now, and how much there is of it
fn title(map: &Map) -> (String, String) {
    let count = trn!("{count} character", "{count} characters", map.count);
    match map.text.trim() {
        "" => {
            let category = map.categories.iter().find(|c| c.id == map.category);
            // This is always in the language that is used now.
            let name = category.map_or(&map.name, |c| &c.label);
            (name.clone(), count)
        }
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
        all.push(icon("side", look, tr!("Categories"), vec![flag("always")]));
    }
    let (name, count) = title(map);
    all.push(Part::new("toolbar-item", "title", |id, page| {
        let props = [
            val("label", tr!("Title")),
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
        true => ("sf:star.fill fd:starred", tr!("Remove from Favorites")),
        false => ("sf:star fd:non-starred", tr!("Add to Favorites")),
    };
    all.push(icon("favor", look, label, unless(has_one)));
    let look = "sf:doc.on.doc fd:edit-copy";
    all.push(icon("copy", look, tr!("Copy"), unless(has_one)));
    all.push(share::button("do-share", has_one));
    let look = "sf:info.circle fd:dialog-information";
    let is_shown = device::is_phone("w") && has_one;
    let hidden = (!is_shown).then(|| flag("hidden"));
    all.push(icon(
        "info",
        look,
        tr!("Info"),
        hidden.into_iter().collect(),
    ));
    all.push(Part::new("toolbar-item", "search", |id, page| {
        let props = [
            val("label", tr!("Search")),
            val("sample", tr!("Search")),
            flag("field"),
            flag("always"),
        ];
        page.put_with("toolbar-item", id, &props, |page| {
            let props = [
                val("class", "w-[180px] grow"),
                // The arrow down leads to the characters.
                val("events", "keydown capture"),
            ];
            page.put_with("view", "find-box", &props, |page| {
                let props = [
                    val("placeholder", tr!("Name, code or character")),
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
    page.patch("source-list", "cats", &props);
    let end = map.range.1.min(rows.len());
    let range = map.range.0.min(end)..end;
    let items = range.map(|i| match &rows[i] {
        Row::Heading(group, is_open) => {
            Part::new("source-item", format!("head-{group}"), |id, page| {
                let mut props = vec![
                    val("index", i.to_string()),
                    val("label", group_name(group)),
                    flag("heading"),
                    flag("collapsible"),
                ];
                flag_if(&mut props, "collapsed", !is_open);
                page.put("source-item", id, &props);
            })
        }
        Row::One(at) => Part::new("source-item", format!("cat-{i}"), |id, page| {
            let category = &map.categories[*at];
            let props = [val("index", i.to_string()), val("label", &*category.label)];
            page.put_with("source-item", id, &props, |page| {
                page.slot("start", |page| {
                    let class = "w-5 shrink-0 flex-row items-center justify-center \
                                     pointer-events-none";
                    page.view(&format!("{id}-box"), class, |page| {
                        let writing = byo_kit::mirror::writing_of(&category.glyph);
                        let class =
                            format!("text-sm leading-none text-fg whitespace-nowrap {writing}");
                        page.text(&format!("{id}-glyph"), &category.glyph, class.trim_end());
                    });
                });
            });
        }),
    });
    let items = items.collect();
    map.side.update_in("source-list", "cats", items, page);
}

/// `1F44B-1F3FD` as text
fn from_codes(codes: &str) -> String {
    let code = |c| char::from_u32(u32::from_str_radix(c, 16).ok()?);
    codes.split('-').filter_map(code).collect()
}

fn copy_button(map: &Map, name: &str, variant: &str, page: &mut Page) {
    let label = match map.copied.as_deref() == Some(name) {
        true => tr!("Copied"),
        false => tr!("Copy"),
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

/// What the character looks like when it is large
pub(crate) fn picture_class(details: &[Prop]) -> &'static str {
    // One that was chosen in its block is told as a character, not as an emoji.
    let code = get(details, "code").and_then(|c| u32::from_str_radix(c, 16).ok());
    let is_in_block = matches!(
        code,
        Some(0x1f300..=0x1f6ff | 0x1f900..=0x1f9ff | 0x1fa70..=0x1faff)
    );
    if has(details, "invisible") {
        "text-2xl font-mono text-fg-faint"
    } else if has(details, "version") || is_in_block {
        // Emoji are pictures with 128 pixels, 109 of them for the size of the font. They are
        // sharp up to this size on a display with two pixels per point.
        "text-[54.5px] leading-none text-fg whitespace-nowrap"
    } else {
        "text-[84px] leading-none text-fg whitespace-nowrap"
    }
}

fn info_parts(map: &Map) -> Vec<Part> {
    let Some(details) = &map.details else {
        let text = tr!("Select a character to see its details");
        return vec![Part::new("text", "nothing", |id, page| {
            page.text(id, text, "text-sm text-fg-muted w-full text-center p-6");
        })];
    };
    let of = |name| get(details, name).unwrap_or_default();
    let mut all = vec![
        Part::new("view", "picture", |id, page| {
            let class = format!("{CARD} h-[150px] flex-row items-center justify-center");
            page.view(id, &class, |page| {
                let shown = of("shown");
                let class = picture_class(details);
                let class = format!("{class} {}", byo_kit::mirror::writing_of(shown));
                page.text("picture-text", shown, class.trim_end());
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
                        page.text(&format!("row-{name}-label"), tr_now!(label), LABEL);
                        let class = "text-sm text-fg w-full break-words";
                        page.text(&format!("row-{name}-value"), value, class);
                    });
                    if can_copy {
                        copy_button(map, name, "ghost", page);
                    }
                    if name == "block" {
                        let props = [
                            val("label", tr!("Show")),
                            val("size", "sm"),
                            val("variant", "ghost"),
                        ];
                        page.put("button", "do-block", &props);
                    }
                });
            }
        });
    }));
    for (name, title) in [("names", tr!("Also known as")), ("words", tr!("Keywords"))] {
        let words: Vec<_> = of(name).lines().collect();
        if !words.is_empty() {
            all.push(note(&format!("note-{name}"), title, words.join(", ")));
        }
    }
    let shown = of("related-shown").lines().map(str::to_owned);
    let related: Vec<_> = of("related").lines().zip(shown).collect();
    if !related.is_empty() {
        all.push(Part::new("text", "related-title", |id, page| {
            // Translators: A heading above characters that are related to this one
            page.text(id, trc!("characters", "Related"), LABEL);
        }));
        all.push(choices("related", "rel", &related, ""));
    }
    all
}

fn menus(map: &Map) -> Vec<Part> {
    let has_one = map.detail("text").is_some();
    let is_possible = |name: &str| match name {
        "copy" | "copy-code" | "copy-html" | "copy-name" | "favor" | "share" => has_one,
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
    byo_kit::menus::draw(byo_kit::here!(), &MENUS, |item| {
        let name = item.name;
        item.disable(!is_possible(name));
        if let Some(is_on) = is_on(name) {
            item.check(is_on);
        }
    })
}
