//! What the window looks like.

use byo::Prop;
use byo_kit::activity::{self, Activity};
use byo_kit::dialog::Actions;
use byo_kit::empty::Empty;
use byo_kit::lists::{detail, label};
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::{Page, Part, Parts, Sent, Sheet, cut, flag_if};
use byo_kit::{formats, here, language, ranges, split, titles};
use byo_kit::{tr, tr_later, trc, trc_later, trn};
use byo_strings::checks::Kind;
use byo_strings::document::Entry;

use crate::doc::{Doc, State, name_of, state_of};
use crate::{APP, App, FILTERS, Filter, KEYS, LanguageSheet, SORTS, plurals, words};

/// Narrower windows have either the list or the rest. `navigation-view` does that by itself, at the same width.
pub const NARROW: f64 = 672.0;

/// How high a row of the list is
const ROW: &str = "52";

/// The menu bar: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
pub const MENUS: [(&str, &[Item]); 5] = [
    (
        trc_later!("menu", "File"),
        &[
            ("template", tr_later!("New from Template…"), "Ctrl+N"),
            ("open", tr_later!("Open…"), "Ctrl+O"),
            ("recent", tr_later!("Open Recent"), ""),
            LINE,
            ("close", tr_later!("Close"), "Ctrl+W"),
            ("save", tr_later!("Save"), "Ctrl+S"),
            ("save-as", tr_later!("Save As…"), "Ctrl+Shift+S"),
            ("revert", tr_later!("Revert to Saved"), ""),
            LINE,
            ("update", tr_later!("Update from Template…"), ""),
            ("source", tr_later!("Update from Source Code…"), ""),
            LINE,
            ("language", tr_later!("Language and Plural Forms…"), ""),
            ("glossary", tr_later!("Choose Glossary…"), ""),
            LINE,
            ("settings", tr_later!("Settings…"), "Ctrl+,"),
        ],
    ),
    (
        trc_later!("menu", "Edit"),
        &[
            // What can be done with the text is what the field says, see `DESKTOP.md`.
            ("undo", tr_later!("Undo"), "Ctrl+Z"),
            ("redo", tr_later!("Redo"), "Ctrl+Shift+Z"),
            ("find", tr_later!("Find…"), "Ctrl+F"),
            LINE,
            ("copy-source", tr_later!("Copy Original"), "Ctrl+B"),
            ("clear", tr_later!("Clear Translation"), "Ctrl+Shift+K"),
            ("needs-work", tr_later!("Needs Work"), "Ctrl+U"),
        ],
    ),
    (
        trc_later!("menu", "View"),
        &[
            ("show-all", tr_later!("All"), "Ctrl+Alt+1"),
            // Translators: Shows only texts without a translation
            (
                "show-untranslated",
                tr_later!("filter", "Untranslated"),
                "Ctrl+Alt+2",
            ),
            ("show-needs-work", tr_later!("Needs Work"), "Ctrl+Alt+3"),
            ("show-problems", tr_later!("With Problems"), "Ctrl+Alt+4"),
            LINE,
            ("by-file", tr_later!("Sort by Order in File"), ""),
            ("by-state", tr_later!("Sort by Untranslated First"), ""),
            ("by-text", tr_later!("Sort Alphabetically"), ""),
            LINE,
            ("toolbar", tr_later!("Customize Toolbar…"), ""),
            ("full", tr_later!("Full Screen"), "F11"),
        ],
    ),
    (
        trc_later!("menu", "Go"),
        &[
            ("next", tr_later!("Next"), "Ctrl+ArrowDown"),
            ("previous", tr_later!("Previous"), "Ctrl+ArrowUp"),
            LINE,
            ("approve", tr_later!("Approve and Continue"), "Ctrl+Enter"),
            ("next-unfinished", tr_later!("Next Unfinished"), "Ctrl+J"),
            (
                "previous-unfinished",
                tr_later!("Previous Unfinished"),
                "Ctrl+Shift+J",
            ),
        ],
    ),
    (
        trc_later!("menu", "Translation"),
        &[
            ("take-0", tr_later!("Use First Suggestion"), "Ctrl+1"),
            ("take-1", tr_later!("Use Second Suggestion"), "Ctrl+2"),
            ("take-2", tr_later!("Use Third Suggestion"), "Ctrl+3"),
            LINE,
            ("suggest", tr_later!("Suggest Translation"), "Ctrl+T"),
            // Translators: The verb: has mistakes in a text corrected
            ("proofread", tr_later!("Proofread"), ""),
            (
                "translate",
                tr_later!("Translate Untranslated"),
                "Ctrl+Shift+T",
            ),
            ("stop", tr_later!("Stop Translating"), ""),
            LINE,
            ("hand-over", tr_later!("Hand Over to Agent…"), ""),
            ("provider", tr_later!("Writing Tools Settings…"), ""),
        ],
    ),
];

/// What was sent
#[derive(Default)]
pub struct Drawn {
    window: Sent,
    pub doing: Activity,
    menus: Parts,
    bar: Parts,
    /// The page for a file, or the one without any
    page: Parts,
    nav: Sent,
    top: Parts,
    list: Parts,
    foot: Parts,
    text: Parts,
    pub sheet: Parts,
}

impl Drawn {
    /// Another file is shown, or none, so everything below the toolbar is made again.
    pub fn clear_page(&mut self, out: &SharedOut) {
        out.page(|page| self.page.update("rest", Vec::new(), page));
        for parts in [
            &mut self.top,
            &mut self.list,
            &mut self.foot,
            &mut self.text,
        ] {
            parts.clear();
        }
        self.nav = Sent::default();
    }
}

pub fn window(page: &mut Page) {
    let window = [
        val("title", tr!("Translations")),
        val("app-id", APP),
        val("width", "1080"),
        val("height", "720"),
        val("min-width", "340"),
        val("min-height", "360"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
    ];
    let body = [
        val("class", byo_kit::page::WINDOW),
        // Keys such as those for the next text aren't for the field. Files that are dropped on it would be inserted otherwise.
        val("events", "keydown capture, resize, dragover capture"),
        flag("focusable"),
    ];
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |page| {
            let class = "w-full h-safe-top-or-toolbar px-safe-top-or-toolbar shrink-0 \
                         border-b border-line-faint";
            let bar = [val("name", APP), val("window", "w"), val("class", class)];
            page.put("toolbar", "bar-top", &bar);
            page.put("view", "rest", &byo_kit::page::below_toolbar());
        });
    });
    page.put("menu", "bar", &[val("window", "w")]);
}

pub fn all(app: &mut App, page: &mut Page) {
    let mut drawn = std::mem::take(&mut app.drawn);
    title(app, &mut drawn, page);
    drawn
        .bar
        .update_in("toolbar", "bar-top", toolbar(app), page);
    drawn.menus.update_in("menu", "bar", menus(app), page);
    match &app.doc {
        None => drawn.page.update("rest", vec![welcome(app)], page),
        Some(doc) => {
            drawn.page.update("rest", vec![frame()], page);
            navigation(app, doc, &mut drawn, page);
            drawn.top.update("side-top", above_list(app, doc), page);
            list(app, doc, &mut drawn, page);
            drawn
                .foot
                .update("side-foot", vec![progress(app, doc)], page);
            drawn.text.update("text", text(app, doc), page);
        }
    }
    let sheet = app.sheet.iter().map(language_sheet);
    drawn.sheet.update_top(sheet.collect(), page);
    app.drawn = drawn;
}

fn title(app: &App, drawn: &mut Drawn, page: &mut Page) {
    let name = app.doc.as_ref().map(Doc::name);
    let title = match (&app.doc, name) {
        (Some(doc), Some(name)) if doc.is_changed() => tr!("{name} — Edited", name),
        (_, Some(name)) => name,
        _ => tr!("Translations").to_owned(),
    };
    let path = place(app);
    let props = [val("title", title), titles::path(path)];
    drawn.window.patch("app-window", "w", &props, page);
    let about = path.map(activity::document).unwrap_or_default();
    drawn.doing.show("w", about, page);
}

/// Where the file is, as long as it is there
fn place(app: &App) -> Option<&std::path::Path> {
    let doc = app.doc.as_ref().filter(|d| !d.is_gone)?;
    doc.path.as_deref()
}

fn menus(app: &App) -> Vec<Part> {
    byo_kit::menus::draw(here!(), &MENUS, |item| {
        let name = item.name;
        if name == "recent" {
            let all = app.recent.iter().enumerate();
            item.inside = all
                .map(|(i, path)| {
                    let label = name_of(path.as_ref());
                    let folder = path.rsplit('/').nth(1).unwrap_or_default();
                    let label = format!("{label} — {folder}");
                    (format!("menu-recent-{i}"), vec![val("label", label)])
                })
                .collect();
            if app.recent.is_empty() {
                return item.disable(true);
            }
            let clear = vec![val("label", tr!("Clear Menu"))];
            item.inside.push(("menu-forget".to_owned(), clear));
            return;
        }
        let filter = name.strip_prefix("show-");
        let filter = filter.and_then(|n| FILTERS.iter().find(|(f, _)| *f == n));
        if let Some((_, filter)) = filter {
            item.choose(app.filter == *filter);
        } else if let Some((_, sort)) = SORTS.iter().find(|(n, _)| *n == name) {
            item.choose(app.sort == *sort);
        } else if name == "needs-work" {
            let entry = app.current.and_then(|i| app.doc.as_ref()?.entry(i));
            item.check(entry.is_some_and(|e| e.is_fuzzy));
        }
        item.disable(!app.can(name));
    })
}

// -- The toolbar --------------------------------------------------------------------------

fn button(name: &str, icon: &str, label: &str, can: bool) -> Part {
    Part::new("button", format!("do-{name}"), |id, page| {
        let mut props = vec![val("name", name), val("label", label), val("icon", icon)];
        flag_if(&mut props, "disabled", !can);
        page.put("button", id, &props);
    })
}

fn space(id: &str) -> Part {
    Part::new("toolbar-space", id, |id, page| {
        page.put("toolbar-space", id, &[flag("flexible")]);
    })
}

fn toolbar(app: &App) -> Vec<Part> {
    let open = button(
        "open",
        "sf:folder fd:document-open",
        tr!("Open"),
        app.can("open"),
    );
    let Some(doc) = &app.doc else {
        return match app.is_narrow() {
            true => vec![space("space"), open],
            false => vec![titles::item("w", None, tr!("Translations"), ""), open],
        };
    };
    let previous = button(
        "previous",
        "sf:chevron.up fd:go-up",
        tr!("Previous"),
        app.can("previous"),
    );
    let next = button(
        "next",
        "sf:chevron.down fd:go-down",
        tr!("Next"),
        app.can("next"),
    );
    let save = button(
        "save",
        "sf:square.and.arrow.down fd:document-save",
        tr!("Save"),
        doc.is_changed() && app.can("save"),
    );
    let suggest = button(
        "suggest",
        "sf:sparkles fd:tools-wizard fd:star-new",
        tr!("Suggest Translation"),
        app.can("suggest"),
    );
    if app.is_narrow() {
        // The title and a button to go back are there already.
        return match app.has_side {
            true => vec![space("space"), save, open],
            false => vec![space("space"), suggest, previous, next],
        };
    }
    let note = match &*doc.language {
        "" => String::new(),
        code => language::shown(code),
    };
    vec![
        split::toggle("nav"),
        titles::item("w", place(app), &doc.name(), &note),
        suggest,
        button(
            "next-unfinished",
            "sf:arrow.right.to.line fd:go-last",
            tr!("Next Unfinished"),
            app.can("next-unfinished"),
        ),
        previous,
        next,
        save,
        open,
    ]
}

// -- Without a file -------------------------------------------------------------------------

fn welcome(app: &App) -> Part {
    let empty = Empty::new(tr!("No Translation Open"))
        .icon("sf:character.bubble fd:preferences-desktop-locale")
        .note(tr!(
            "Open a PO file, or start a translation from a template."
        ))
        .button("go-open", tr!("Open…"), "primary")
        .button("go-template", tr!("New from Template…"), "");
    let recent: Vec<(String, String)> = app
        .recent
        .iter()
        .take(5)
        .map(|path| {
            let folder = path.rsplit_once('/').map_or("", |(f, _)| f);
            (name_of(path.as_ref()), folder.to_owned())
        })
        .collect();
    Part::new("view", "welcome", |id, page| {
        let class = "w-full h-full flex-col items-center justify-center gap-6 p-6 pb-safe-offset-6";
        page.view(id, class, |page| {
            let class = "w-full shrink-0 flex-col items-center gap-3";
            page.view("welcome-top", class, |page| {
                empty.draw_inside("welcome", page);
            });
            if recent.is_empty() {
                return;
            }
            let class = "w-full max-w-[420px] shrink-0";
            let props = [val("class", class), val("title", tr!("Recent"))];
            page.put_with("form-group", "recent", &props, |page| {
                for (i, (name, folder)) in recent.iter().enumerate() {
                    byo_kit::form::row(&format!("recent-{i}"), name, folder, page, |page| {
                        let props = [val("label", tr!("Open")), val("size", "sm")];
                        page.put("button", &format!("do-recent-{i}"), &props);
                    });
                }
            });
        });
    })
}

// -- The list -------------------------------------------------------------------------------

/// What is in the window with a file. What is in its parts is up to others, so that it never has to be made again.
fn frame() -> Part {
    Part::new("navigation-view", "nav", |id, page| {
        let props = [
            // A file is nothing for addresses, which are kept.
            flag("private"),
            val("class", "w-full h-full"),
        ];
        page.put_with("navigation-view", id, &props, |page| {
            page.slot("sidebar", |page| {
                let class = "w-full h-full flex-col skin-sidebar-back rounded-es-concentric";
                page.view("side", class, |page| {
                    page.view("side-top", split::ABOVE_LIST, |_| ());
                    let list = [
                        val("count", "0"),
                        val("item-height", ROW),
                        val("selection", "multiple"),
                        val("class", "w-full flex-1 min-h-0"),
                    ];
                    page.put("list-view", "list", &list);
                    page.view("side-foot", "w-full shrink-0", |_| ());
                });
            });
            let outside = "w-full h-full";
            let inside = "w-full max-w-[760px] mx-auto flex-col gap-4 p-4 pb-safe-offset-6";
            page.scroll("text", outside, inside, |_| ());
        });
    })
}

fn navigation(app: &App, doc: &Doc, drawn: &mut Drawn, page: &mut Page) {
    let (at, count) = (app.place(), app.shown.len());
    let title = match at {
        Some(at) => tr!("{number} of {count}", number = at + 1, count),
        None => doc.name(),
    };
    let props = [
        flag("private"),
        val("class", "w-full h-full"),
        val("toolbar", "bar-top"),
        val("title", title),
        val("sidebar-title", doc.name()),
        val("showing", if app.has_side { "sidebar" } else { "content" }),
        val("name", APP),
        val("sidebar-width", "380"),
        flag("collapsible"),
    ];
    drawn.nav.patch("navigation-view", "nav", &props, page);
}

fn filter_name(filter: Filter) -> &'static str {
    match filter {
        Filter::All => tr!("All"),
        Filter::Untranslated => trc!("filter", "Untranslated"),
        Filter::NeedsWork => tr!("Needs Work"),
        Filter::Problems => tr!("With Problems"),
    }
}

fn above_list(app: &App, doc: &Doc) -> Vec<Part> {
    let search = Part::new("text-field", format!("find-{}", app.finder), |id, page| {
        let props = [
            val("placeholder", tr!("Search")),
            val("default-value", app.query.as_str()),
            val("purpose", "search"),
            val("spelling", "off"),
            val("events", "input"),
            val("class", "w-full"),
        ];
        page.put("text-field", id, &props);
    });
    let count = |filter| {
        let all = doc.document.entries.iter().enumerate();
        let all = all.filter(|(i, e)| {
            !e.is_obsolete
                && match filter {
                    Filter::All => true,
                    Filter::Untranslated => state_of(e) == State::Untranslated,
                    Filter::NeedsWork => state_of(e) == State::NeedsWork,
                    Filter::Problems => !doc.problems[*i].is_empty(),
                }
        });
        all.count()
    };
    let mut filters = String::new();
    let mut filter = "all";
    for (name, which) in FILTERS {
        let label = filter_name(which);
        let number = formats::number(count(which) as f64, 0);
        filters += &format!("{name}={label} ({number})\n");
        if which == app.filter {
            filter = name;
        }
    }
    let sort = SORTS.iter().find(|(_, s)| *s == app.sort);
    let sort = sort.map_or("by-file", |(n, _)| n);
    let choices = Part::new("view", "choices", |id, page| {
        page.view(id, "w-full flex-row gap-2", |page| {
            let filter = [
                val("options", filters.trim_end()),
                val("value", filter),
                // Translators: A label for which texts are shown
                val("aria-label", trc!("label", "Show")),
                val("class", "flex-1 min-w-0"),
            ];
            page.put("select", "filter", &filter);
            let options = format!(
                "by-file={}\nby-state={}\nby-text={}",
                tr!("Order in File"),
                tr!("Untranslated First"),
                // Translators: How texts are sorted
                tr!("Alphabetical")
            );
            let sort = [
                val("options", options),
                val("value", sort),
                // Translators: A label for the order of the texts
                val("aria-label", tr!("Sort")),
                val("class", "flex-1 min-w-0"),
            ];
            page.put("select", "sort", &sort);
        });
    });
    vec![split::search_row(search), choices]
}

fn one_line(text: &str) -> String {
    let words: Vec<_> = text.split_whitespace().take(40).collect();
    cut(&words.join(" "), 160)
}

/// The sign for where a text is, its color, and what it means
fn sign(doc: &Doc, i: usize, entry: &Entry) -> [&'static str; 3] {
    let is_wrong = doc.problems[i].iter().any(|p| p.kind == Kind::Error);
    match state_of(entry) {
        State::Untranslated => [
            "sf:circle fd:draw-ellipse fd:radio",
            "text-fg-muted opacity-50",
            tr!("Untranslated"),
        ],
        _ if is_wrong => [
            "sf:exclamationmark.triangle.fill fd:dialog-warning",
            "text-danger",
            tr!("With Problems"),
        ],
        State::NeedsWork => [
            "sf:pencil.circle.fill fd:document-edit",
            "text-warning",
            tr!("Needs Work"),
        ],
        State::Done => [
            "sf:checkmark.circle.fill fd:emblem-default fd:emblem-ok",
            "text-success",
            // Translators: The state of a text
            tr!("Translated"),
        ],
    }
}

fn icon(id: &str, name: &str, size: &str, class: &str, page: &mut Page) {
    let props = [val("name", name), val("size", size), val("class", class)];
    page.put("icon", id, &props);
}

fn list(app: &App, doc: &Doc, drawn: &mut Drawn, page: &mut Page) {
    let end = app.range.end.min(app.shown.len());
    let start = app.range.start.min(end);
    let items = (start..end).filter_map(|place| {
        let i = app.shown[place];
        let entry = doc.entry(i)?;
        let is_selected = app.selected.contains(&place);
        let [name, color, _] = sign(doc, i, entry);
        let done = entry.texts.iter().find(|t| !t.is_empty());
        let done = done.map_or(String::new(), |t| one_line(t));
        let source = one_line(&entry.id);
        Some(Part::new(
            "list-item",
            format!("row-{place}"),
            |id, page| {
                let class = "w-full h-full flex-row items-center px-2 gap-2.5";
                let props = [val("index", place.to_string()), val("class", class)];
                page.put_with("list-item", id, &props, |page| {
                    let class = format!("shrink-0 {color}");
                    icon(&format!("{id}-sign"), name, "15", &class, page);
                    let class = "flex-1 min-w-0 h-full flex-col justify-center gap-0.5";
                    page.view(&format!("{id}-texts"), class, |page| {
                        let class = format!("text-sm truncate w-full {}", label(is_selected));
                        page.text(&format!("{id}-source"), &source, &class);
                        if !done.is_empty() {
                            let class = format!("text-xs truncate w-full {}", detail(is_selected));
                            page.text(&format!("{id}-done"), &done, &class);
                        }
                    });
                });
            },
        ))
    });
    let items: Vec<Part> = items.collect();
    let mut props = vec![
        val("count", app.shown.len().to_string()),
        val("selected", ranges::show(&app.selected)),
    ];
    // Someone else may have another one by now.
    props.push(val("aria-label", tr!("Texts")));
    drawn.nav.patch("list-view", "list", &props, page);
    drawn.list.update_in("list-view", "list", items, page);
}

/// How much is done, or how far the writing tools are
fn progress(app: &App, doc: &Doc) -> Part {
    let (done, total) = doc.progress();
    let part = if total == 0 {
        0.0
    } else {
        done as f64 / total as f64
    };
    let work = app.work.as_ref().filter(|w| w.total > 1);
    let (name, value, max) = match work {
        Some(work) => (
            tr!(
                "Translating {number} of {count}…",
                number = (work.done + 1).min(work.total),
                count = work.total
            ),
            work.done,
            work.total,
        ),
        None => (
            tr!(
                "{number} of {count} translated",
                number = done,
                count = total
            ),
            done,
            total,
        ),
    };
    let percent = formats::percent(match work {
        Some(work) => work.done as f64 / work.total as f64,
        None => part,
    });
    let is_working = work.is_some();
    Part::new("view", "progress", |id, page| {
        let class =
            "w-full flex-row items-center gap-3 px-4 pt-2 pb-safe-or-3 border-t border-line-faint";
        page.view(id, class, |page| {
            let props = [
                val("value", value.to_string()),
                val("max", max.max(1).to_string()),
                val("label", name),
                val("detail", percent),
                val("class", "flex-1 min-w-0"),
            ];
            page.put("progress-bar", "progress-bar", &props);
            if is_working {
                let props = [val("label", tr!("Stop")), val("size", "sm")];
                page.put("button", "do-stop", &props);
            }
        });
    })
}

// -- The text -------------------------------------------------------------------------------

const HEADING: &str = "text-xs font-semibold text-fg-muted";
const CARD: &str = "w-full flex-col gap-2 p-3 rounded-lg bg-raised border border-line-faint";
const ROWS: &str = "w-full flex-row flex-wrap items-center gap-2";

fn text(app: &App, doc: &Doc) -> Vec<Part> {
    let found = app.current.and_then(|i| Some((i, doc.entry(i)?)));
    let mut all = Vec::new();
    if doc.is_template() {
        all.push(banner());
    }
    let Some((i, entry)) = found else {
        let text = match app.shown.is_empty() {
            true => tr!("No Results"),
            false => tr!("No Text Selected"),
        };
        all.push(Empty::new(text).part("nothing"));
        return all;
    };
    all.push(source(doc, i, entry));
    if doc.is_template() {
        return all;
    }
    all.push(arguments(app, entry));
    for form in 0..entry.texts.len().max(1) {
        all.push(field(app, doc, i, entry, form));
    }
    all.extend(problems(app, doc, i, entry));
    all.push(buttons(app, entry));
    all.extend(suggestions(app, doc));
    all.extend(preview(app, doc, entry));
    all.push(note(i, entry));
    all
}

fn banner() -> Part {
    Part::new("view", "banner", |id, page| {
        let class = "w-full flex-row flex-wrap items-center gap-3 p-3 rounded-lg bg-raised border border-line-faint";
        page.view(id, class, |page| {
            let text =
                tr!("This is a template. Create a translation from it to translate its texts.");
            page.text("banner-text", text, "flex-1 min-w-[200px] text-sm text-fg");
            let props = [
                val("label", tr!("New Translation…")),
                val("variant", "primary"),
            ];
            page.put("button", "do-new", &props);
        });
    })
}

/// A text that can have several lines, with arguments that stand out
fn message(id: &str, text: &str, entry: &Entry, class: &str, page: &mut Page) {
    let mut props = vec![val("content", text), val("class", class)];
    let spans = words::spans(text, entry);
    props.extend((!spans.is_empty()).then(|| val("spans", spans)));
    page.put("text", id, &props);
}

fn source(doc: &Doc, i: usize, entry: &Entry) -> Part {
    let [name, color, state] = sign(doc, i, entry);
    let is_template = doc.is_template();
    Part::new("view", "source", |id, page| {
        page.view(id, CARD, |page| {
            page.view(
                "source-head",
                "w-full flex-row items-center gap-1.5",
                |page| {
                    page.text(
                        "source-title",
                        // Translators: The text that gets translated. A noun
                        trc!("text", "Original"),
                        &format!("{HEADING} flex-1"),
                    );
                    if !is_template {
                        icon(
                            "source-sign",
                            name,
                            "13",
                            &format!("shrink-0 {color}"),
                            page,
                        );
                        page.text("source-state", state, "text-xs text-fg-muted shrink-0");
                    }
                },
            );
            let class = "w-full text-lg text-fg whitespace-pre-wrap";
            message("source-text", &entry.id, entry, class, page);
            if let Some(plural) = &entry.plural {
                page.text("plural-title", tr!("Plural"), HEADING);
                message("source-plural", plural, entry, class, page);
            }
            let detail = "w-full text-sm text-fg-muted whitespace-pre-wrap";
            if let Some(previous) = &entry.previous {
                page.text("previous-title", tr!("Previous Original"), HEADING);
                message("source-previous", previous, entry, detail, page);
            }
            if let Some(context) = &entry.context {
                let text = tr!("Context: {context}", context);
                page.put(
                    "text",
                    "source-context",
                    &[val("content", text), val("class", detail)],
                );
            }
            if !entry.comments.is_empty() {
                let text = entry.comments.join("\n");
                page.put(
                    "text",
                    "source-comments",
                    &[val("content", text), val("class", detail)],
                );
            }
            if !entry.places.is_empty() {
                let more = entry.places.len().saturating_sub(4);
                let places: Vec<&str> = entry.places.iter().take(4).map(String::as_str).collect();
                let mut text = places.join("\n");
                if more > 0 {
                    text += "\n";
                    // Translators: Places in the source where a text is used
                    text += &trn!("{count} more", "{count} more", more);
                }
                let class = "w-full text-xs font-mono text-fg-muted opacity-80";
                page.put(
                    "text",
                    "source-places",
                    &[val("content", text), val("class", class)],
                );
            }
        });
    })
}

/// What can be put into the translation with a press: arguments, and terms of the glossary
fn arguments(app: &App, entry: &Entry) -> Part {
    let places = words::places(entry);
    let terms = app.terms();
    let terms: Vec<_> = terms
        .iter()
        .take(8)
        .map(|t| (t.source.clone(), t.translation.clone(), t.note.clone()))
        .collect();
    Part::new("view", "inserts", |id, page| {
        let class = match places.is_empty() && terms.is_empty() {
            true => "hidden",
            false => ROWS,
        };
        page.view(id, class, |page| {
            for (n, place) in places.iter().enumerate() {
                let props = [
                    val("label", place.as_str()),
                    val("size", "sm"),
                    val("tooltip", tr!("Insert into the translation")),
                ];
                page.put("button", &format!("place-{n}"), &props);
            }
            for (n, (source, translation, note)) in terms.iter().enumerate() {
                let mut props = vec![
                    val("label", format!("{source} → {translation}")),
                    val("size", "sm"),
                    val("variant", "ghost"),
                    val("icon", "sf:book fd:accessories-dictionary"),
                ];
                props.extend((!note.is_empty()).then(|| val("tooltip", note.as_str())));
                page.put("button", &format!("term-{n}"), &props);
            }
        });
    })
}

/// Such as `0, 2, 3, 4…`
fn numbers(doc: &Doc, form: usize) -> String {
    let (all, has_more) = doc.numbers_of(form);
    let all: Vec<String> = all.iter().map(|n| formats::number(*n as f64, 0)).collect();
    let all = all.join(", ");
    match has_more {
        true => format!("{all}…"),
        false => all,
    }
}

/// The class that text in a language needs around it
fn direction(code: &str) -> &'static str {
    match language::is_rtl(code) {
        true => "dir-rtl",
        false => "dir-ltr",
    }
}

fn field(app: &App, doc: &Doc, i: usize, entry: &Entry, form: usize) -> Part {
    let title = match &entry.plural {
        Some(_) => tr!("Translation for {numbers}", numbers = numbers(doc, form)),
        None => tr!("Translation").to_owned(),
    };
    let text = entry.texts.get(form).map_or("", String::as_str);
    let code = app.doc.as_ref().map_or("", |d| &d.language);
    Part::new("view", format!("box-{i}-{form}"), |id, page| {
        page.view(id, "w-full flex-col gap-1", |page| {
            page.text(&format!("{id}-title"), &title, HEADING);
            let class = format!("w-full flex-col {}", direction(code));
            page.view(&format!("{id}-in"), &class, |page| {
                let rows = if entry.plural.is_some() { "1" } else { "2" };
                let props = [
                    val("value", text),
                    val("aria-label", title.as_str()),
                    val("lang", code),
                    val("rows", rows),
                    val("events", "input,selection"),
                    val("class", "w-full"),
                    val("text-class", "text-lg"),
                    flag("multiline"),
                    flag("grow"),
                ];
                page.put("text-field", &format!("text-{i}-{form}"), &props);
            });
        });
    })
}

fn problems(app: &App, doc: &Doc, i: usize, entry: &Entry) -> Option<Part> {
    let mut all: Vec<(&str, &str, String)> = Vec::new();
    for problem in &doc.problems[i] {
        let text = words::problem(&problem.what);
        let sign = "sf:exclamationmark.triangle.fill fd:dialog-warning";
        all.push(match problem.kind {
            Kind::Error => (sign, "text-danger", text),
            Kind::Warning => (sign, "text-warning", text),
        });
    }
    if let Some((_, glossary)) = app.glossary.as_ref().filter(|_| entry.is_translated()) {
        for term in glossary.unused(&entry.id, &entry.texts.join("\n")) {
            let text = tr!(
                "The glossary has “{translation}” for “{term}”.",
                translation = term.translation,
                term = term.source
            );
            all.push(("sf:book fd:accessories-dictionary", "text-fg-muted", text));
        }
    }
    (!all.is_empty()).then(|| {
        Part::new("view", "problems", |id, page| {
            page.view(id, "w-full flex-col gap-1", |page| {
                for (n, (sign, color, text)) in all.iter().enumerate() {
                    let row = format!("problem-{n}");
                    page.view(&row, "w-full flex-row items-center gap-2", |page| {
                        icon(
                            &format!("{row}-sign"),
                            sign,
                            "13",
                            &format!("shrink-0 {color}"),
                            page,
                        );
                        page.text(
                            &format!("{row}-text"),
                            text,
                            "flex-1 min-w-0 text-sm text-fg",
                        );
                    });
                }
            });
        })
    })
}

fn buttons(app: &App, entry: &Entry) -> Part {
    let is_busy = app.work.as_ref().is_some_and(|w| w.total == 1);
    let is_narrow = app.is_narrow();
    Part::new("view", "buttons", |id, page| {
        page.view(id, ROWS, |page| {
            let mut props = vec![
                val("label", tr!("Needs Work")),
                val("checked", entry.is_fuzzy.to_string()),
            ];
            flag_if(&mut props, "disabled", !app.can("needs-work"));
            page.put("switch", "fuzzy", &props);
            page.view("buttons-space", "flex-1", |_| ());
            if is_busy {
                page.text("buttons-busy", tr!("Translating…"), "text-sm text-fg-muted");
            }
            let all = [
                ("copy-source", tr!("Copy Original"), ""),
                ("approve", tr!("Approve and Continue"), "primary"),
            ];
            for (name, label, variant) in all {
                let mut props = vec![val("label", label)];
                props.extend((!variant.is_empty()).then(|| val("variant", variant)));
                flag_if(&mut props, "disabled", !app.can(name));
                // It gets a line of its own there.
                let is_wide = is_narrow && name == "approve";
                props.extend(is_wide.then(|| val("class", "w-full")));
                page.put("button", &format!("do-{name}"), &props);
            }
        });
    })
}

fn suggestions(app: &App, doc: &Doc) -> Option<Part> {
    let all = &app.suggestions;
    (!all.is_empty()).then(|| {
        Part::new("view", "suggestions", |id, page| {
            page.view(id, CARD, |page| {
                page.text("suggestions-title", tr!("Suggestions"), HEADING);
                for (n, suggestion) in all.iter().enumerate() {
                    let row = format!("take-{n}");
                    let class = "w-full flex-col gap-0.5 px-2 py-1.5 rounded-md hover:bg-hover";
                    page.press(&row, class, |page| {
                        let text = suggestion.texts.join("\n");
                        let class = format!("w-full flex-col {}", direction(&doc.language));
                        page.view(&format!("{row}-in"), &class, |page| {
                            let class = "w-full text-sm text-fg whitespace-pre-wrap";
                            let props = [val("content", text), val("class", class)];
                            page.put("text", &format!("{row}-text"), &props);
                        });
                        let from = match &*suggestion.from {
                            "" => tr!("This file"),
                            name => name,
                        };
                        let mut about =
                            vec![formats::percent(suggestion.likeness), from.to_owned()];
                        if suggestion.likeness < 1.0 {
                            about.push(one_line(&suggestion.source));
                        }
                        let class = "w-full text-xs text-fg-muted truncate";
                        page.text(&format!("{row}-about"), &about.join(" · "), class);
                    });
                }
                if all.len() > 1 && all.len() <= KEYS {
                    // Space that the last one needs to look like the others
                    page.view("suggestions-end", "h-0", |_| ());
                }
            });
        })
    })
}

/// A text as people will see it, with what they could have in it
fn preview(app: &App, doc: &Doc, entry: &Entry) -> Option<Part> {
    if byo_strings::checks::is_printf(entry) {
        return None;
    }
    let texts = [Some(&entry.id), entry.plural.as_ref()];
    let names = texts.into_iter().flatten();
    let names: std::collections::BTreeSet<String> = names
        .flat_map(|t| byo_strings::checks::arguments(t))
        .collect();
    if names.is_empty() {
        return None;
    }
    let values: std::collections::BTreeMap<String, String> = names
        .into_iter()
        .map(|name| {
            let value = app.values.get(&name).cloned();
            let value = value.unwrap_or_else(|| words::example(&name));
            (name, value)
        })
        .collect();
    let count = values.get("count").and_then(|c| c.trim().parse().ok());
    let form = match entry.plural {
        Some(_) => doc.form_of(count.unwrap_or(0)),
        None => 0,
    };
    let text = entry.texts.get(form).filter(|t| !t.is_empty());
    let result = match text {
        Some(text) => words::preview(text, &doc.language, &values),
        None => None,
    };
    let (result, class) = match (result, text) {
        (Some(result), _) => (result, "w-full text-base text-fg whitespace-pre-wrap"),
        (None, Some(_)) => (
            tr!("The translation can’t be shown.").to_owned(),
            "w-full text-sm text-danger",
        ),
        (None, None) => (
            tr!("Not translated yet").to_owned(),
            "w-full text-sm text-fg-muted",
        ),
    };
    let around = match text {
        Some(_) => direction(&doc.language),
        None => "",
    };
    Some(Part::new("view", "preview", |id, page| {
        page.view(id, CARD, |page| {
            page.text("preview-title", tr!("Preview"), HEADING);
            page.view(
                "preview-in",
                format!("w-full flex-col {around}").trim_end(),
                |page| {
                    page.put(
                        "text",
                        "preview-text",
                        &[val("content", result), val("class", class)],
                    );
                },
            );
            page.view("preview-values", ROWS, |page| {
                for (name, value) in &values {
                    let class = "flex-row items-center gap-1.5";
                    page.view(&format!("value-{name}-box"), class, |page| {
                        page.text(&format!("value-{name}-name"), name, "text-xs text-fg-muted");
                        let props = [
                            val("value", value.as_str()),
                            val("aria-label", name.as_str()),
                            val("spelling", "off"),
                            val("events", "input"),
                            val("class", "w-28"),
                        ];
                        page.put("text-field", &format!("value-{name}"), &props);
                    });
                }
            });
        });
    }))
}

fn note(i: usize, entry: &Entry) -> Part {
    Part::new("view", format!("note-box-{i}"), |id, page| {
        page.view(id, "w-full flex-col gap-1", |page| {
            page.text("note-title", tr!("Translator’s Comment"), HEADING);
            let props = [
                val("value", entry.notes.join("\n")),
                val("placeholder", tr!("A comment for other translators")),
                val("rows", "1"),
                val("events", "input"),
                val("class", "w-full"),
                flag("multiline"),
                flag("grow"),
            ];
            page.put("text-field", &format!("note-{i}"), &props);
        });
    })
}

// -- The language ----------------------------------------------------------------------------

fn language_sheet(sheet: &LanguageSheet) -> Part {
    let mut codes = plurals::codes();
    if !sheet.code.is_empty() && !codes.contains(&sheet.code) {
        codes.push(sheet.code.clone());
    }
    let mut all: Vec<(String, String)> = codes
        .into_iter()
        .map(|code| (language::shown(&code), code))
        .collect();
    all.sort_by(|(a, _), (b, _)| byo_kit::find::compare_names(a, b));
    let options: Vec<String> = all
        .iter()
        .map(|(name, code)| format!("{code}={name} ({code})"))
        .collect();
    let (title, action) = match sheet.is_new {
        true => (tr!("New Translation"), tr!("Create")),
        false => (tr!("Language and Plural Forms"), tr!("Save")),
    };
    Part::new("app-window", "language", |id, page| {
        let actions = Actions::new()
            .cancel("language-no", tr!("Cancel"))
            .confirm("language-yes", action)
            .disabled_if(sheet.code.is_empty());
        let window = Sheet {
            id,
            parent: "w",
            ..Sheet::new("", title, 460)
        };
        window.draw(
            page,
            |page| {
                byo_kit::form::card("language-card", "", page, |page| {
                    byo_kit::form::row("language-code", tr!("Language"), "", page, |page| {
                        let props: [Prop; 5] = [
                            val("options", options.join("\n")),
                            val("value", sheet.code.as_str()),
                            val("placeholder", tr!("Choose…")),
                            val("class", "w-56"),
                            val("events", "change"),
                        ];
                        page.put("select", "language-code", &props);
                    });
                    let note = tr!("Which plural form each number has, as Gettext writes it");
                    byo_kit::form::wide_row(
                        "language-forms",
                        tr!("Plural Forms"),
                        note,
                        page,
                        |page| {
                            let props = [
                                val("value", sheet.forms.as_str()),
                                val("spelling", "off"),
                                val("events", "input"),
                                val("class", "w-full"),
                                val("text-class", "font-mono text-sm"),
                            ];
                            page.put("text-field", "language-forms", &props);
                        },
                    );
                });
                if !sheet.error.is_empty() {
                    page.text("language-error", &sheet.error, "text-sm text-danger");
                }
            },
            actions,
        );
    })
}
