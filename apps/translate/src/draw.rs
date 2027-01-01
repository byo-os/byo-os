//! What the window looks like.

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, cut, flag_if};
use byo_kit::{share, split};
use byo_kit::{tr, tr_later, tr_now, trc, trc_later};

use super::{APP, Entry, List, State, Translate};
use crate::words::{self, PHRASES};

/// Narrower windows have either the list or the rest. `navigation-view` does that by itself, at the same width.
pub const NARROW: f64 = 672.0;

/// The value for finding out the language
pub const DETECT: &str = "auto";

/// The menu bar: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
pub const MENUS: [(&str, &[Item]); 3] = [
    (
        trc_later!("menu", "File"),
        &[
            ("new", tr_later!("New"), "Ctrl+N"),
            ("open", tr_later!("Open…"), "Ctrl+O"),
            LINE,
            ("share", share::LABEL, ""),
            LINE,
            ("close", tr_later!("Close"), "Ctrl+W"),
        ],
    ),
    (
        trc_later!("menu", "View"),
        &[
            ("history", tr_later!("History"), "Ctrl+1"),
            ("favorites", tr_later!("Favorites"), "Ctrl+2"),
            ("phrases", tr_later!("Phrases"), "Ctrl+3"),
            LINE,
            ("toolbar", tr_later!("Customize Toolbar…"), ""),
        ],
    ),
    (
        trc_later!("menu", "Translation"),
        &[
            ("translate", tr_later!("button", "Translate"), "Ctrl+Enter"),
            ("swap", tr_later!("Swap Languages"), "Ctrl+Shift+S"),
            LINE,
            ("copy-result", tr_later!("Copy Translation"), "Ctrl+Shift+C"),
            // Translators: Adds this to the favorites, or removes it
            ("favorite", tr_later!("Favorite"), "Ctrl+D"),
            ("forget", tr_later!("Delete from History"), ""),
            LINE,
            ("clear", tr_later!("Clear History…"), ""),
            LINE,
            ("provider", tr_later!("Writing Tools Settings…"), ""),
        ],
    ),
];

pub fn window(page: &mut Page) {
    let window = [
        val("title", tr!("Translate")),
        val("app-id", APP),
        val("width", "900"),
        val("height", "520"),
        val("min-width", "340"),
        val("min-height", "360"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
    ];
    let class = byo_kit::page::WINDOW;
    let body = [
        val("class", class),
        val("events", "keydown,resize"),
        flag("focusable"),
    ];
    let rest = byo_kit::page::below_toolbar();
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |page| {
            let class = "w-full h-safe-top-or-toolbar px-safe-top-or-toolbar shrink-0 \
                         border-b border-line-faint";
            let bar = [val("name", APP), val("window", "w"), val("class", class)];
            page.put("toolbar", "bar-top", &bar);
            page.put_with("view", "rest", &rest, |page| {
                page.put_with("navigation-view", "nav", &navigation(false), |page| {
                    page.slot("sidebar", |page| {
                        let class =
                            "w-full h-full flex-col skin-sidebar-back rounded-es-concentric";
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

fn navigation(has_side: bool) -> [Prop; 9] {
    [
        // What someone has translated is nothing for addresses, which are kept.
        flag("private"),
        val("toolbar", "bar-top"),
        val("title", tr!("Translate")),
        val("sidebar-title", tr!("Translations")),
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
                val("label", tr!("Title")),
                val("min-width", "60"),
                val("class", "flex-row items-center px-1"),
                flag("flexible"),
                flag("always"),
            ];
            page.put_with("toolbar-item", id, &props, |page| {
                let class = "text-sm font-semibold text-fg truncate w-full";
                page.text("title-name", tr!("Translate"), class);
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
            val("label", tr!("Open")),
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
                format!(
                    "history={}\nfavorites={}\nphrases={}",
                    tr!("History"),
                    tr!("Favorites"),
                    tr!("Phrases")
                ),
            ),
            val("value", which),
            // Translators: A label for what the sidebar shows, such as the history
            val("aria-label", trc!("label", "Show")),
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
                Row::Heading(title) => (tr_now!(title), true),
                Row::Phrase(phrase) => (words::phrase(phrase).0, false),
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
        (None, Some(name)) => tr!("{language} (Detected)", language = words::shown(name)),
        _ => tr!("Detect Language").to_owned(),
    };
    let names = app.languages();
    let mut from = vec![format!("{DETECT}={detected}")];
    let option = |name: &str| format!("{name}={}", words::shown(name));
    let known = byo_kit::language::LANGUAGES.iter();
    from.extend(known.map(|(_, name)| option(name)));
    let mut to: Vec<_> = names.iter().map(|n| option(n)).collect();
    if !names.contains(&app.to) {
        to.insert(0, option(&app.to));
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
                    val("aria-label", tr!("Translate from")),
                    val("class", "w-full"),
                ];
                page.put("select", "from", &props);
            });
            let icon = "sf:arrow.left.arrow.right fd:object-flip-horizontal";
            button(
                "do-swap",
                icon,
                tr!("Swap Languages"),
                app.can("swap"),
                page,
            );
            page.view("to-box", "flex-1 min-w-0 flex-row", |page| {
                let props = [
                    val("options", to.as_str()),
                    val("value", app.to.as_str()),
                    val("aria-label", tr!("Translate to")),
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
                    val("placeholder", tr!("Enter text")),
                    val("aria-label", tr!("Text")),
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
                    val("placeholder", tr!("Translation")),
                    val("aria-label", tr!("Translation")),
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
        true => ("sf:stop.fill fd:media-playback-stop", tr!("Stop Speaking")),
        // Translators: A button that reads the text aloud
        false => ("sf:speaker.wave.2 fd:audio-volume-high", tr!("Speak")),
    };
    button(id, icon, label, app.can(name), page);
}

fn copier(id: &str, can: bool, page: &mut Page) {
    let icon = "sf:doc.on.doc fd:edit-copy";
    button(id, icon, tr!("Copy"), can, page);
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
                let mut props = vec![
                    val("label", trc!("button", "Translate")),
                    val("variant", "primary"),
                ];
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
                true => ("sf:star.fill fd:starred", tr!("Remove from Favorites")),
                false => ("sf:star fd:non-starred", tr!("Add to Favorites")),
            };
            button("do-favorite", icon, label, app.can("favorite"), page);
            let status = match app.state {
                State::Working(_) if app.who.is_empty() => tr!("Translating…"),
                _ => &app.who,
            };
            let class = "flex-1 min-w-0 text-xs text-fg-muted text-end truncate";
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
        (_, false, _) => tr!("To translate, choose a provider for Writing Tools.").to_owned(),
        (_, _, Some(who)) => tr!("Text you translate is sent to {who}.", who),
        _ if app.leaves => tr!("This model isn’t on this computer.").to_owned(),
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
                let props = [val("label", tr!("Open Settings…")), val("size", "sm")];
                page.put("button", "do-provider", &props);
            }
        });
    })
}

fn menus(app: &Translate) -> Vec<Part> {
    let is_favorite = app.finished().is_some_and(|e| app.store.is_favorite(&e));
    byo_kit::menus::draw(byo_kit::here!(), &MENUS, |item| {
        let name = item.name;
        item.disable(!app.can(name));
        if name == "favorite" {
            item.check(is_favorite);
        }
    })
}
