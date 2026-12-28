//! What the window looks like.

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, cut, flag_if};
use byo_kit::{bar, share, split};

use super::{APP, Entry, List, State, Translate};
use crate::words::PHRASES;

/// Narrower windows have either the list or the rest. `navigation-view` does that by itself, at the same width.
pub const NARROW: f64 = 672.0;

/// The value for finding out the language
pub const DETECT: &str = "auto";

/// The menu bar: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
pub const MENUS: [(&str, &[Item]); 3] = [
    (
        "File",
        &[
            ("new", "New", "Ctrl+N"),
            ("open", "Open…", "Ctrl+O"),
            LINE,
            ("share", share::LABEL, ""),
            LINE,
            ("close", "Close", "Ctrl+W"),
        ],
    ),
    (
        "View",
        &[
            ("history", "History", "Ctrl+1"),
            ("favorites", "Favorites", "Ctrl+2"),
            ("phrases", "Phrases", "Ctrl+3"),
            LINE,
            ("toolbar", "Customize Toolbar…", ""),
        ],
    ),
    (
        "Translation",
        &[
            ("translate", "Translate", "Ctrl+Enter"),
            ("swap", "Swap Languages", "Ctrl+Shift+S"),
            LINE,
            ("copy-result", "Copy Translation", "Ctrl+Shift+C"),
            ("favorite", "Favorite", "Ctrl+D"),
            ("forget", "Delete from History", ""),
            LINE,
            ("clear", "Clear History…", ""),
            LINE,
            ("provider", "Writing Tools Settings…", ""),
        ],
    ),
];

pub fn window(page: &mut Page) {
    let window = [
        val("title", "Translate"),
        val("app-id", APP),
        val("width", "900"),
        val("height", "520"),
        val("min-width", "340"),
        val("min-height", "360"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
    ];
    let class = "w-full h-full flex-col skin-window-content rounded-concentric overflow-clip";
    let body = [
        val("class", class),
        val("events", "keydown,resize"),
        flag("focusable"),
    ];
    let rest = [
        val("class", "w-full flex-1 min-h-0 flex-col"),
        // The toolbar is below the buttons of the window already.
        val("safe-area", "0 inherit inherit"),
        val("safe-corners", "0 0 inherit inherit"),
    ];
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |page| {
            let class = "w-full h-safe-top-or-toolbar px-safe-top-or-toolbar shrink-0 \
                         border-b border-line-faint";
            let bar = [val("name", APP), val("window", "w"), val("class", class)];
            page.put("toolbar", "bar-top", &bar);
            page.put_with("view", "rest", &rest, |page| {
                page.put_with("navigation-view", "nav", &navigation(false), |page| {
                    page.slot("sidebar", |page| {
                        let class = "w-full h-full flex-col bg-raised rounded-bl-concentric";
                        page.view("side", class, |page| {
                            page.view("side-top", split::ABOVE_LIST, |_| ());
                            let list = [val("count", "0"), val("class", "w-full flex-1 min-h-0")];
                            page.put("source-list", "list", &list);
                        });
                    });
                    page.view("right", "@container w-full h-full flex-col", |_| ());
                });
            });
        });
    });
    page.put("menu", "bar", &[val("window", "w")]);
}

fn navigation(has_side: bool) -> [Prop; 8] {
    [
        val("toolbar", "bar-top"),
        val("title", "Translate"),
        val("sidebar-title", "Translations"),
        val("class", "w-full h-full"),
        val("showing", if has_side { "sidebar" } else { "content" }),
        val("name", APP),
        val("sidebar-width", "270"),
        flag("collapsible"),
    ]
}

pub fn all(app: &mut Translate, page: &mut Page) {
    page.patch("navigation-view", "nav", &navigation(app.has_side));
    let parts = toolbar(app);
    app.bar.update_in("toolbar", "bar-top", parts, page);
    list(app, page);
    let parts = vec![languages(app), panes(), foot(app)];
    app.main.update("right", parts, page);
    texts(app, page);
    let parts = menus(app);
    app.titles.update_in("menu", "bar", parts, page);
}

/// One with only an icon
fn button(id: &str, icon: &str, label: &str, can: bool, page: &mut Page) {
    let mut props = vec![
        val("label", label),
        val("icon", icon),
        val("variant", "bubble"),
        val("size", "sm"),
    ];
    flag_if(&mut props, "disabled", !can);
    page.put("button", id, &props);
}

fn toolbar(app: &Translate) -> Vec<Part> {
    let mut all = Vec::new();
    // In a narrow window, the toolbar has the title and a button to go back already.
    if !app.is_narrow() {
        all.push(split::toggle("nav"));
        all.push(Part::new("toolbar-item", "title", |id, page| {
            let props = [
                val("label", "Title"),
                val("min-width", "60"),
                val("class", "flex-row items-center px-1"),
                flag("flexible"),
                flag("always"),
            ];
            page.put_with("toolbar-item", id, &props, |page| {
                let class = "text-sm font-semibold text-fg truncate w-full";
                page.text("title-name", "Translate", class);
            });
        }));
    } else {
        all.push(Part::new("toolbar-space", "space", |id, page| {
            page.put("toolbar-space", id, &[flag("flexible")]);
        }));
    }
    all.push(Part::new("button", "do-open", |id, page| {
        let props = [
            val("name", "open"),
            val("label", "Open"),
            val("icon", "sf:doc.text fd:document-open"),
        ];
        page.put("button", id, &props);
    }));
    all.push(share::button("do-share", app.can("share")));
    all
}

// -- The sidebar --------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub enum Row {
    Heading(&'static str),
    Phrase(&'static str),
}

pub fn phrases() -> impl Iterator<Item = Row> {
    PHRASES.iter().flat_map(|(title, all)| {
        let all = all.iter().map(|p| Row::Phrase(p));
        std::iter::once(Row::Heading(title)).chain(all)
    })
}

fn one_line(text: &str) -> String {
    let words: Vec<_> = text.split_whitespace().take(20).collect();
    cut(&words.join(" "), 60)
}

fn list(app: &mut Translate, page: &mut Page) {
    let which = match app.list {
        List::History => "history",
        List::Favorites => "favorites",
        List::Phrases => "phrases",
    };
    let choice = Part::new("segmented", "which", |id, page| {
        let props = [
            val(
                "options",
                "history=History\nfavorites=Favorites\nphrases=Phrases",
            ),
            val("value", which),
            val("aria-label", "Show"),
            val("class", "w-full"),
        ];
        page.put("segmented", id, &props);
    });
    (app.top).update("side-top", vec![split::search_row(choice)], page);

    let mut items = Vec::new();
    let mut selected = None;
    if app.list == List::Phrases {
        for (i, row) in phrases().enumerate() {
            let (label, is_heading) = match row {
                Row::Heading(title) => (title, true),
                Row::Phrase(phrase) => (phrase, false),
            };
            if !is_heading && label == app.text {
                selected = Some(i);
            }
            items.push(Part::new("source-item", format!("row-{i}"), |id, page| {
                let mut props = vec![val("index", i.to_string()), val("label", label)];
                flag_if(&mut props, "heading", is_heading);
                page.put("source-item", id, &props);
            }));
        }
    } else {
        for (i, entry) in app.entries().into_iter().enumerate() {
            if entry.text == app.text && entry.to == app.to {
                selected = Some(i);
            }
            items.push(Part::new("source-item", format!("row-{i}"), |id, page| {
                let props = [
                    val("index", i.to_string()),
                    val("label", one_line(&entry.text)),
                    val("detail", one_line(&entry.result)),
                ];
                page.put("source-item", id, &props);
            }));
        }
    }
    // If there is only the list, a press on what is shown has to count, too, to get back.
    let selected = selected.filter(|_| !app.is_narrow());
    let props = [
        val("count", items.len().to_string()),
        val(
            "selected",
            selected.map_or(String::new(), |i| i.to_string()),
        ),
    ];
    page.patch("source-list", "list", &props);
    app.side.update_in("source-list", "list", items, page);
}

// -- The two texts --------------------------------------------------------------------------

fn languages(app: &Translate) -> Part {
    let detected = match (&app.from, app.source()) {
        (None, Some(name)) => format!("{name} (Detected)"),
        _ => "Detect Language".to_owned(),
    };
    let names = app.languages();
    let mut from = vec![format!("{DETECT}={detected}")];
    let known = byo_kit::language::LANGUAGES.iter();
    from.extend(known.map(|(_, name)| format!("{name}={name}")));
    let mut to: Vec<_> = names.iter().map(|n| format!("{n}={n}")).collect();
    if !names.contains(&app.to) {
        to.insert(0, format!("{0}={0}", app.to));
    }
    let (from, to) = (from.join("\n"), to.join("\n"));
    Part::new("view", "languages", |id, page| {
        let class =
            "w-full shrink-0 flex-row items-center gap-2 px-3 py-2 border-b border-line-faint";
        page.view(id, class, |page| {
            page.view("from-box", "flex-1 min-w-0 flex-row", |page| {
                let props = [
                    val("options", from.as_str()),
                    val("value", app.from.as_deref().unwrap_or(DETECT)),
                    val("aria-label", "Translate from"),
                    val("class", "w-full"),
                ];
                page.put("select", "from", &props);
            });
            let icon = "sf:arrow.left.arrow.right fd:object-flip-horizontal";
            button("do-swap", icon, "Swap Languages", app.can("swap"), page);
            page.view("to-box", "flex-1 min-w-0 flex-row", |page| {
                let props = [
                    val("options", to.as_str()),
                    val("value", app.to.as_str()),
                    val("aria-label", "Translate to"),
                    val("class", "w-full"),
                ];
                page.put("select", "to", &props);
            });
        });
    })
}

/// It never changes, so nothing that is typed is lost. What is in it is up to [`texts`].
fn panes() -> Part {
    Part::new("view", "panes", |id, page| {
        let class = "w-full flex-1 min-h-0 flex-col @md:flex-row";
        page.view(id, class, |page| {
            let pane = "w-full flex-1 min-w-0 min-h-0 flex-col";
            page.view("source-pane", pane, |page| {
                let props = [
                    val("placeholder", "Enter text"),
                    val("aria-label", "Text"),
                    val("events", "input"),
                    val("variant", "plain"),
                    val("class", "w-full flex-1 min-h-0"),
                    val("text-class", "text-lg"),
                    flag("multiline"),
                ];
                page.put("text-field", "source", &props);
                page.view("source-foot", "w-full shrink-0", |_| ());
            });
            let line = "shrink-0 bg-line-faint w-full h-px @md:w-px @md:h-full";
            page.view("between", line, |_| ());
            page.view("result-pane", pane, |page| {
                let props = [
                    val("placeholder", "Translation"),
                    val("aria-label", "Translation"),
                    val("variant", "plain"),
                    val("spelling", "off"),
                    val("class", "w-full flex-1 min-h-0"),
                    val("text-class", "text-lg"),
                    flag("multiline"),
                    flag("read-only"),
                ];
                page.put("text-field", "result", &props);
                page.view("result-foot", "w-full shrink-0", |_| ());
            });
        });
    })
}

const FOOT: &str = "w-full flex-row items-center gap-2 px-3 py-2";

fn speaker(app: &Translate, id: &str, name: &str, page: &mut Page) {
    let (icon, label) = match app.tools.is_speaking() {
        true => ("sf:stop.fill fd:media-playback-stop", "Stop Speaking"),
        false => ("sf:speaker.wave.2 fd:audio-volume-high", "Speak"),
    };
    button(id, icon, label, app.can(name), page);
}

fn copier(id: &str, can: bool, page: &mut Page) {
    let icon = "sf:doc.on.doc fd:edit-copy";
    button(id, icon, "Copy", can, page);
}

fn texts(app: &mut Translate, page: &mut Page) {
    if app.shown_result != app.result {
        app.shown_result.clone_from(&app.result);
        let value = [val("value", app.result.as_str())];
        page.patch("text-field", "result", &value);
    }
    let source = Part::new("view", "source-buttons", |id, page| {
        page.view(id, FOOT, |page| {
            speaker(app, "do-speak-source", "speak-source", page);
            copier("do-copy-source", app.can("copy-source"), page);
            page.view("source-space", "flex-1", |_| ());
            if !app.is_live() || app.can_translate() && app.due.is_none() {
                let mut props = vec![val("label", "Translate"), val("variant", "primary")];
                flag_if(&mut props, "disabled", !app.can("translate"));
                page.put("button", "do-translate", &props);
            }
        });
    });
    let finished = app.finished();
    let is_favorite = finished
        .as_ref()
        .is_some_and(|e: &Entry| app.store.is_favorite(e));
    let result = Part::new("view", "result-buttons", |id, page| {
        page.view(id, FOOT, |page| {
            speaker(app, "do-speak-result", "speak-result", page);
            copier("do-copy-result", app.can("copy-result"), page);
            let (icon, label) = match is_favorite {
                true => ("sf:star.fill fd:starred", "Remove from Favorites"),
                false => ("sf:star fd:non-starred", "Add to Favorites"),
            };
            button("do-favorite", icon, label, app.can("favorite"), page);
            let status = match app.state {
                State::Working(_) if app.who.is_empty() => "Translating…",
                _ => &app.who,
            };
            let class = "flex-1 min-w-0 text-xs text-fg-muted text-right truncate";
            page.text("status", status, class);
        });
    });
    app.source_foot.update("source-foot", vec![source], page);
    app.result_foot.update("result-foot", vec![result], page);
}

/// Who does it, or why nobody does
fn foot(app: &Translate) -> Part {
    let failed = match &app.state {
        State::Failed(why) => Some(why.as_str()),
        _ => None,
    };
    let trouble = app.trouble.as_deref().or(failed);
    let is_there = app.tools.writer().is_some();
    let who = app.who_gets_it();
    let text = match (trouble, is_there, who) {
        (Some(why), ..) => why.to_owned(),
        (_, false, _) => "To translate, choose a provider for Writing Tools.".to_owned(),
        (_, _, Some(who)) => format!("Text you translate is sent to {who}."),
        _ if app.leaves => "This model isn’t on this computer.".to_owned(),
        _ => String::new(),
    };
    Part::new("view", "foot", |id, page| {
        let class = match text.is_empty() {
            true => "w-full shrink-0 pb-safe",
            false => {
                "w-full shrink-0 flex-row items-center gap-3 px-4 pt-2 pb-safe-offset-2 border-t border-line-faint"
            }
        };
        page.view(id, class, |page| {
            if text.is_empty() {
                return;
            }
            let color = if trouble.is_some() {
                "text-danger"
            } else {
                "text-fg-muted"
            };
            page.text(
                "foot-text",
                &text,
                &format!("flex-1 min-w-0 text-xs {color}"),
            );
            if !is_there {
                let props = [val("label", "Open Settings…"), val("size", "sm")];
                page.put("button", "do-provider", &props);
            }
        });
    })
}

fn menus(app: &Translate) -> Vec<Part> {
    let is_favorite = app.finished().is_some_and(|e| app.store.is_favorite(&e));
    let menus = MENUS.iter().map(|(title, items)| {
        Part::new("menu-item", format!("title-{title}"), |id, page| {
            page.put_with("menu-item", id, &bar::title(title), |page| {
                for (i, (name, label, keys)) in items.iter().enumerate() {
                    if *name == "-" {
                        let line = [val("type", "separator")];
                        page.put("menu-item", &format!("line-{title}-{i}"), &line);
                        continue;
                    }
                    let mut props = vec![val("label", *label)];
                    props.extend((!keys.is_empty()).then(|| val("shortcut", *keys)));
                    props.extend(bar::standard(title, name));
                    flag_if(&mut props, "disabled", !app.can(name));
                    if *name == "favorite" {
                        props.push(val("type", "checkbox"));
                        flag_if(&mut props, "checked", is_favorite);
                    }
                    page.put("menu-item", &format!("menu-{name}"), &props);
                }
            });
        })
    });
    menus.collect()
}
