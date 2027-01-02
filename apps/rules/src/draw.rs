//! What the window looks like.

use byo_kit::empty::Empty;
use byo_kit::find::simplify;
use byo_kit::form;
use byo_kit::objects::{is, text};
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts, cut, flag_if};
use byo_kit::split::{self, Panes, Route};
use byo_kit::trc;
use byo_kit::{formats, tr, tr_later, tr_now, trc_later};
use byo_orchestrator::journal::Entry;
use byo_orchestrator::people;

use super::{APP, App, NAME, Place, Row};
use crate::model::{Group, Line, Source, neighbor};
use crate::network_draw;
use crate::words::{self, Pieces};

/// Narrower windows have either the sidebar or what is chosen there.
pub const NARROW: f64 = 680.0;

/// A name, a label and keys for each item. A dash is a line.
pub type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");

pub const MENUS: [(&str, &[Item]); 2] = [
    (
        trc_later!("menu", "File"),
        &[
            ("new", tr_later!("New Rule…"), "Ctrl+N"),
            LINE,
            ("apply", tr_later!("Apply Changes"), "Ctrl+S"),
            ("revert", tr_later!("Revert Changes"), ""),
            LINE,
            ("close", tr_later!("Close"), "Ctrl+W"),
        ],
    ),
    (
        trc_later!("menu", "Edit"),
        &[
            ("undo", tr_later!("Undo"), "Ctrl+Z"),
            ("redo", tr_later!("Redo"), "Ctrl+Shift+Z"),
            LINE,
            ("find", tr_later!("Find…"), "Ctrl+F"),
        ],
    ),
];

/// Of a rule that someone has added
const RULE_MENU: [Item; 7] = [
    ("edit", tr_later!("Edit…"), ""),
    ("copy", tr_later!("Duplicate"), ""),
    LINE,
    ("up", tr_later!("Move Up"), ""),
    ("down", tr_later!("Move Down"), ""),
    LINE,
    ("delete", "Delete", ""),
];

pub const SMALL: &str = "text-xs text-fg-muted";

/// What was drawn where
#[derive(Default)]
pub struct Places {
    bar: Parts,
    side: Parts,
    list: Parts,
    notice: Parts,
    pub middle: Parts,
    pub items: Parts,
    bottom: Parts,
    titles: Parts,
    pub sheet: Parts,
}

pub fn window(page: &mut Page) {
    let window = [
        val("title", tr_now!(NAME)),
        val("app-id", APP),
        val("width", "980"),
        val("height", "680"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
        val("min-width", "380"),
        val("min-height", "380"),
    ];
    let body = byo_kit::page::window("row", "keydown,resize");
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |page| {
            let side = |page: &mut Page| {
                split::phone_bar(page, "w", tr_now!(NAME));
                page.view("side-top", split::ABOVE_LIST, |_| ());
                let list = [val("class", "w-full flex-1 min-h-0")];
                page.put("source-list", "places", &list);
            };
            split::split_at(page, APP, 250, Route::At("/"), side, |page| {
                page.view("right", "w-full flex-1 min-h-0 flex-col", |page| {
                    let class = "w-full h-safe-top-or-toolbar px-safe-top-or-toolbar shrink-0";
                    let bar = [val("name", APP), val("window", "w"), val("class", class)];
                    page.put("toolbar", "bar-top", &bar);
                    page.view("notice", "w-full shrink-0 flex-col", |_| ());
                    page.view("middle", "w-full flex-1 min-h-0 flex-col", |_| ());
                    page.view("bottom", "w-full shrink-0 flex-col", |_| ());
                });
            });
        });
    });
    page.put("menu", "bar", &[val("window", "w")]);
}

pub fn all(app: &mut App, page: &mut Page) {
    let has_side = !app.is_narrow() || !app.is_in_content;
    let has_right = !app.is_narrow() || app.is_in_content;
    let panes = Panes::of(has_side, has_right);
    split::show(page, panes);
    split::go(page, &app.route());

    // While it slides away, it stays as it was.
    if panes != Panes::Sidebar {
        let parts = split::with_toggle(bar(app), panes);
        app.parts.bar.update_in("toolbar", "bar-top", parts, page);
    }
    let field = search("filter", "w-full", tr!("Search programs"), false);
    let parts = vec![split::search_row(field)];
    app.parts.side.update("side-top", parts, page);
    side(app, page);
    let parts = notice(app);
    app.parts.notice.update("notice", parts, page);
    middle(app, page);
    let parts = bottom(app);
    app.parts.bottom.update("bottom", parts, page);
    let parts = menus(app);
    app.parts.titles.update_in("menu", "bar", parts, page);
    let can_help = app.opener.is_some();
    let about = move |address| can_help.then_some(address);
    if let Some(form) = &app.form {
        let rows = rule_form(app, form);
        let ok = if form.at.is_some() {
            tr!("Save")
        } else {
            tr!("Add")
        };
        let parts = crate::fields::body(
            form.title(),
            rows,
            ok,
            about("help:rules#add-a-rule-for-an-app"),
        );
        app.parts.sheet.update("sheet-body", parts, page);
    } else if let Some(add) = &app.network.add {
        let rows = network_draw::form(app, add);
        let parts = crate::fields::body(
            tr_now!(crate::network::ALLOW),
            rows,
            tr!("Allow"),
            about(crate::network_draw::ALLOWING),
        );
        app.parts.sheet.update("sheet-body", parts, page);
    }
}

fn search(id: &str, class: &str, hint: &str, is_off: bool) -> Part {
    Part::new("text-field", id, |id, page| {
        let mut props = vec![
            val("placeholder", hint),
            val("spelling", "off"),
            val("events", "input"),
            val("variant", "bubble"),
            val("class", class),
        ];
        flag_if(&mut props, "disabled", is_off);
        page.put("text-field", id, &props);
    })
}

fn bar(app: &App) -> Vec<Part> {
    let put = |page: &mut Page, name: &str, icon: &str, label: &str| {
        let mut props = vec![val("name", name), val("label", label)];
        props.extend((!icon.is_empty()).then(|| val("icon", icon)));
        flag_if(&mut props, "disabled", !app.can(name));
        if name == "apply" {
            props.extend([val("tone", "accent"), flag("always")]);
        }
        page.put("button", &format!("tb-{name}"), &props);
    };
    let button = |name: &'static str, icon: &'static str, label: &'static str| {
        Part::new("button", format!("tb-{name}"), |_, page| {
            put(page, name, icon, label);
        })
    };
    let mut all = Vec::new();
    if app.is_narrow() {
        all.push(button(
            "back",
            "sf:chevron.left fd:go-previous",
            tr!("Back"),
        ));
    }
    let is_network = app.place.is_network();
    if !is_network || app.place == Place::Incoming {
        all.push(button("new", "sf:plus fd:list-add", tr!("New Rule")));
    }
    if !is_network {
        all.push(Part::new("button-group", "steps", |id, page| {
            let props = [val("label", tr!("Undo and Redo")), flag("separators")];
            page.put_with("button-group", id, &props, |page| {
                put(
                    page,
                    "undo",
                    "sf:arrow.uturn.backward fd:edit-undo",
                    tr!("Undo"),
                );
                put(
                    page,
                    "redo",
                    "sf:arrow.uturn.forward fd:edit-redo",
                    tr!("Redo"),
                );
            });
        }));
    }
    all.push(Part::new("toolbar-space", "space", |id, page| {
        page.put("toolbar-space", id, &[flag("flexible")]);
    }));
    let is_off = !app.can("find");
    all.push(Part::new("toolbar-item", "search", |id, page| {
        let props = [
            val("label", tr!("Search")),
            flag("field"),
            val("priority", "1"),
        ];
        page.put_with("toolbar-item", id, &props, |page| {
            search("find", "w-40 shrink-0", tr!("Search"), is_off).draw(page);
        });
    }));
    // What isn't applied yet shouldn't be forgotten.
    if !is_network || app.draft.is_changed() {
        all.push(button("revert", "", tr!("Revert")));
        all.push(button("apply", "", tr!("Apply")));
    }
    all
}

fn do_button(name: &str, label: &str, page: &mut Page) {
    let props = [val("label", label), val("size", "sm")];
    page.put("button", &format!("do-{name}"), &props);
}

fn side(app: &mut App, page: &mut Page) {
    // In a narrow window, one can choose the same again.
    let is_shown = !app.is_narrow() || app.is_in_content;
    let is_it = |row: &Row| matches!(row, Row::Place(place) if *place == app.place);
    let at = app.rows.iter().position(is_it).filter(|_| is_shown);
    let props = [
        val("count", app.rows.len().to_string()),
        val("selected", at.map_or(String::new(), |i| i.to_string())),
    ];
    page.patch("source-list", "places", &props);
    let items = app.rows.iter().enumerate();
    let items = items.map(|(i, row)| {
        Part::new("source-item", format!("s-{i}"), |id, page| {
            let mut props = vec![val("index", i.to_string())];
            match row {
                Row::Heading(label) => props.extend([val("label", *label), flag("heading")]),
                Row::Place(place) => {
                    props.push(val("label", title(app, place)));
                    props.push(val("icon", icon(place)));
                    if app.is_stuck(place) {
                        props.push(val("detail", tr!("Not responding")));
                    }
                }
            }
            page.put("source-item", id, &props);
        })
    });
    let items = items.collect();
    app.parts
        .list
        .update_in("source-list", "places", items, page);
}

/// What a place is called
pub fn title(app: &App, place: &Place) -> String {
    match place {
        // Translators: What was allowed and blocked recently
        Place::Activity => tr!("Activity").to_owned(),
        // Translators: The name of a page where one can try out which rule applies
        Place::Test => tr!("Test").to_owned(),
        Place::Incoming => tr!("Incoming Connections").to_owned(),
        Place::Connections => tr!("App Connections").to_owned(),
        Place::AppRules => tr!("App Rules").to_owned(),
        Place::Profile(name) => name.clone(),
        Place::Program(key) => {
            let name = app.application(key).map(|a| text(a, "name"));
            let name = name.filter(|n| !n.is_empty());
            name.unwrap_or_else(|| key.strip_prefix("app-").unwrap_or(key))
                .to_owned()
        }
    }
}

fn icon(place: &Place) -> String {
    let name = match place {
        Place::Activity => "sf:list.bullet.rectangle fd:utilities-system-monitor",
        Place::Test => "sf:checkmark.shield fd:security-high",
        Place::Incoming => "sf:shield.lefthalf.filled fd:security-high",
        Place::Connections => "sf:network fd:network-workgroup",
        Place::AppRules => "sf:checklist fd:view-list-symbolic",
        Place::Profile(_) => "sf:person.badge.key fd:system-users",
        Place::Program(key) if key.starts_with("app-") => {
            let id = key.strip_prefix("app-").unwrap_or(key);
            return format!("app:{id} sf:app.fill fd:application-x-executable");
        }
        Place::Program(_) => "sf:gearshape fd:system-run",
    };
    name.to_owned()
}

/// Something that people should know, above everything else
pub fn note(id: &str, title: &str, more: &str, button: Option<(&str, &str)>) -> Part {
    Part::new("view", id, |id, page| {
        let class = "mx-4 mb-3 flex-row items-center gap-3 px-4 py-3 rounded-xl bg-warning/15";
        page.view(id, class, |page| {
            let class = "flex-1 min-w-0 flex-col gap-0.5";
            page.view(&format!("{id}-box"), class, |page| {
                page.text(&format!("{id}-title"), title, "text-sm text-fg");
                if !more.is_empty() {
                    page.text(&format!("{id}-more"), more, SMALL);
                }
            });
            if let Some((name, label)) = button {
                do_button(name, label, page);
            }
        });
    })
}

fn notice(app: &App) -> Vec<Part> {
    if app.place.is_network() {
        return network_draw::notice(app);
    }
    let mut all = Vec::new();
    if let Some((title, text)) = &app.trouble {
        all.push(note(
            "trouble",
            title,
            text,
            // Translators: The verb: hide a message
            Some(("dismiss", tr!("Dismiss"))),
        ));
    }
    if app.is_waiting() {
        let text = tr!("Your changes apply once you allow them.");
        all.push(note(
            "waiting",
            tr!("Waiting for confirmation…"),
            text,
            None,
        ));
    }
    let Some(report) = &app.report else {
        return all;
    };
    if report.log_only {
        let text = tr!(
            "“log-only” is on in system.toml. Rules are checked and shown under Activity, but not enforced."
        );
        all.push(note("log-only", tr!("Nothing is blocked"), text, None));
    }
    if report.is_safe {
        let text = tr!(
            "The session was started with --safe. Your rules apply again after the next normal start."
        );
        all.push(note("safe", tr!("Your rules are turned off"), text, None));
    }
    if !report.trouble.is_empty() {
        let text = format!("{}: {}", report.file, report.trouble);
        let title = tr!("Some of your rules couldn’t be read and aren’t used");
        all.push(note("file", title, &text, None));
    }
    all
}

/// Something in the middle of an empty page
pub fn empty(title: &str, more: &str) -> Part {
    Empty::new(title).note(more).part("empty")
}

pub fn loading() -> Part {
    Empty::busy(tr!("Loading…")).part("empty")
}

fn middle(app: &mut App, page: &mut Page) {
    if app.place.is_network() {
        return network_draw::middle(app, page);
    }
    let nothing = match (&app.report, &app.place) {
        (None, _) if app.trouble.is_none() => Some(loading()),
        (None, _) => Some(empty(tr!("No Rules"), "")),
        (_, Place::Activity) if app.shown.is_empty() => Some(match app.query.trim() {
            "" => empty(
                tr!("No Activity"),
                tr!("Actions that rules block appear here."),
            ),
            query => empty(&tr!("No results for “{query}”", query = cut(query, 60)), ""),
        }),
        _ => None,
    };
    if let Some(part) = nothing {
        app.parts.items.clear();
        app.range = (0, 0);
        return app.parts.middle.update("middle", vec![part], page);
    }
    if app.place == Place::Activity {
        return activity(app, page);
    }
    let parts = match &app.place {
        Place::Test => test(app),
        _ => rules(app),
    };
    scrolling(app, parts, page);
}

/// A page that scrolls, with these below each other
pub fn scrolling(app: &mut App, parts: Vec<Part>, page: &mut Page) {
    let id = format!("page-{}", app.page);
    let scroll = format!("{id}-scroll");
    if !app.parts.middle.has(&scroll) {
        app.parts.items.clear();
    }
    let part = Part::new("scroll-view", scroll, |_, page| {
        let inside = "flex-col gap-3 p-5 pb-safe-or-5";
        page.scroll(&id, "w-full flex-1 min-h-0", inside, |_| ());
    });
    app.parts.middle.update("middle", vec![part], page);
    app.parts.items.update(&id, parts, page);
}

// Rules

fn source(from: &Source) -> (String, String) {
    match from {
        Source::Yours => (tr!("Your rules").into(), String::new()),
        Source::YoursFor(name) => (
            tr!("Your rules for the profile “{name}”", name),
            tr!("Apply to all programs with this profile").into(),
        ),
        Source::Program => (
            tr!("Rules for this program").into(),
            tr!("From system.toml").into(),
        ),
        Source::Profile(name) => (tr!("Profile “{name}”", name), String::new()),
    }
}

/// The heading, and the rules of a program or profile
fn rules(app: &App) -> Vec<Part> {
    let groups = app.groups();
    let mut all = vec![head(app)];
    let words = simplify(&app.query);
    let mut has_any = false;
    for (n, (from, lines)) in groups.iter().enumerate() {
        let lines: Vec<&Line> = lines.iter().filter(|l| finds(&l.rule, &words)).collect();
        if lines.is_empty() {
            continue;
        }
        has_any = true;
        all.push(Part::new("form-group", format!("group-{n}"), |id, page| {
            let (title, note) = source(from);
            form::card_with_note(id, &title, &note, page, |page| {
                for (i, line) in lines.iter().enumerate() {
                    let id = match line.own {
                        Some(own) => format!("own-{n}-{own}"),
                        None => format!("rule-{n}-{i}"),
                    };
                    form::plain_row(&id, page, |page| rule(app, &id, line, page));
                }
            });
        }));
    }
    if !has_any {
        let text = match app.query.trim() {
            "" => tr!("No Rules").to_owned(),
            query => tr!("No results for “{query}”", query = cut(query, 60)),
        };
        all.push(Part::new("text", "no-rules", |id, page| {
            let class = "w-full text-sm text-fg-muted text-center p-6";
            page.text(id, &text, class);
        }));
    }
    all
}

/// Whether a rule has all of what someone searches for in it, also in words
pub fn finds(rule: &str, words: &str) -> bool {
    let all = simplify(&format!("{rule} {}", Pieces::read(rule).sentence()));
    words.split_whitespace().all(|w| all.contains(w))
}

fn head(app: &App) -> Part {
    let mut lines = Vec::new();
    let mut is_kept = false;
    match &app.place {
        Place::Program(key) => {
            if let Some(program) = app.programs.iter().find(|p| p.key == *key) {
                let runs = &program.runs;
                let state = if runs.is_running {
                    // Translators: The state of a program
                    tr!("Running")
                } else {
                    tr!("Not running")
                };
                let mut facts = vec![state.to_owned(), formats::list(&program.processes)];
                facts.extend(runs.is_configured.then(|| tr!("In system.toml").to_owned()));
                lines.push(facts.join(" · "));
                lines.push(runs.program.clone());
                if !runs.matched.is_empty() {
                    let names = formats::list(&runs.matched);
                    lines.push(tr!("Profiles assigned by name: {names}", names));
                }
                is_kept = runs.is_kept;
            }
        }
        Place::Profile(name) => {
            let report = app.report.iter().flat_map(|r| &r.profile);
            let profile = report.into_iter().find(|p| p.name == *name);
            let include = profile.map_or(String::new(), |p| formats::list(&p.include));
            if !include.is_empty() {
                lines.push(tr!("Includes the profiles {include}", include));
            }
            let has = |p: &&crate::model::Program| p.runs.profiles.contains(name);
            let users: Vec<String> = app
                .programs
                .iter()
                .filter(has)
                .map(|p| title(app, &Place::Program(p.key.clone())))
                .collect();
            lines.push(match users.is_empty() {
                true => tr!("Not used by any program").to_owned(),
                false => tr!(
                    "Used by {programs}",
                    programs = cut(&formats::list(&users), 200)
                ),
            });
        }
        _ => {}
    }
    lines.push(tr!("Rules higher in the list take precedence.").to_owned());
    if is_kept {
        let text =
            tr!("The desktop depends on this program, so your rules can’t deny it anything.");
        lines.push(text.to_owned());
    }
    lines.retain(|l| !l.is_empty());
    let (title, icon) = (title(app, &app.place), icon(&app.place));
    Part::new("view", "head", |id, page| {
        page.view(
            id,
            "w-full shrink-0 flex-row items-center gap-4 pb-1",
            |page| {
                let props = [
                    val("name", icon),
                    val("size", "48"),
                    val("class", "shrink-0"),
                ];
                page.put("icon", "head-icon", &props);
                page.view("head-text", "flex-1 min-w-0 flex-col gap-0.5", |page| {
                    page.text("head-title", &title, "text-xl font-semibold text-fg");
                    for (i, line) in lines.iter().enumerate() {
                        page.text(&format!("head-{i}"), line, &format!("{SMALL} break-words"));
                    }
                });
            },
        );
    })
}

/// Whether a rule allows something, in a color
pub fn verdict(id: &str, allows: bool, page: &mut Page) {
    let (label, color) = match allows {
        true => (tr!("Allow"), "text-success"),
        false => (tr!("Deny"), "text-danger"),
    };
    let class = format!("w-12 shrink-0 text-sm font-medium {color}");
    page.text(id, label, &class);
}

fn rule(app: &App, id: &str, line: &Line, page: &mut Page) {
    let pieces = Pieces::read(&line.rule);
    let own = line.own.and_then(|i| Some((i, app.draft.rules().get(i)?)));
    let mistake = own.and_then(|(_, own)| app.firewall.check_own(own).err());
    let faint = if line.counts && mistake.is_none() {
        ""
    } else {
        "opacity-50"
    };
    let class = format!("flex-1 min-w-0 flex-row items-start gap-3 {faint}");
    page.view(&format!("{id}-box"), &class, |page| {
        verdict(&format!("{id}-verdict"), pieces.allows, page);
        let class = "flex-1 min-w-0 flex-col gap-0.5";
        page.view(&format!("{id}-words"), class, |page| {
            let sentence = cut(&pieces.sentence(), 300);
            let class = "w-full text-sm text-fg break-words";
            page.text(&format!("{id}-sentence"), &sentence, class);
            let class = "w-full text-xs font-mono text-fg-muted break-words";
            page.text(&format!("{id}-text"), &line.rule, class);
            let mut more = Vec::new();
            if let Some((_, own)) = own {
                if own.process.contains('*') {
                    more.push(tr!("For all programs named {name}", name = own.process));
                }
                if !line.counts && !own.off {
                    more.push(tr!("Has no effect on this program").to_owned());
                }
            }
            for (i, text) in more.iter().enumerate() {
                page.text(&format!("{id}-more-{i}"), text, SMALL);
            }
            if let Some(why) = &mistake {
                let class = "w-full text-xs text-danger break-words";
                page.text(&format!("{id}-mistake"), &words::mistake(why), class);
            }
        });
    });
    let Some((i, own)) = own else {
        return;
    };
    let class = "shrink-0 flex-row items-center gap-2";
    page.view(&format!("{id}-do"), class, |page| {
        form::switch(&format!("on-{i}"), !own.off, page);
        let props = [
            val("label", tr!("More")),
            val("icon", "sf:ellipsis fd:view-more"),
            val("variant", "bubble"),
            val("size", "sm"),
        ];
        page.put("button", &format!("more-{i}"), &props);
    });
}

/// The menu of a rule, below its button
pub fn rule_menu(groups: &[Group], at: usize, seat: &str, page: &mut Page) {
    let mut props = vec![val("at", format!("more-{at}"))];
    props.extend((!seat.is_empty()).then(|| val("seat", seat)));
    page.put_with("popup", "popup", &props, |page| {
        for (i, (name, label, _)) in RULE_MENU.iter().enumerate() {
            if *name == "-" {
                let line = [val("type", "separator")];
                page.put("menu-item", &format!("pop-line-{i}"), &line);
                continue;
            }
            let can = match *name {
                "up" | "down" => neighbor(groups, at, *name == "up").is_some(),
                _ => true,
            };
            let mut props = vec![val("label", tr_now!(label))];
            flag_if(&mut props, "disabled", !can);
            flag_if(&mut props, "danger", *name == "delete");
            page.put("menu-item", &format!("pop-{name}"), &props);
        }
    });
}

/// What is in the sheet for a rule
fn rule_form(app: &App, form: &crate::fields::Form) -> Vec<Part> {
    let own = form.own();
    let is_new = form.at.is_none();
    let subject = match (own.profile.as_str(), is_new) {
        ("", _) if own.process.contains('*') => {
            let name = &own.process;
            match is_new {
                true => tr!("New rule for all programs named {name}", name),
                false => tr!("Rule for all programs named {name}", name),
            }
        }
        ("", _) => {
            let name = title(app, &Place::Program(own.process.clone()));
            match is_new {
                true => tr!("New rule for “{name}”", name),
                false => tr!("Rule for “{name}”", name),
            }
        }
        (name, true) => tr!("New rule for all programs with the profile “{name}”", name),
        (name, false) => tr!("Rule for all programs with the profile “{name}”", name),
    };
    let mut all = vec![Part::new("text", "sheet-subject", |id, page| {
        page.text(id, &subject, "text-base font-semibold text-fg");
    })];
    all.push(form.draw_verdict());
    all.extend(form.fields.draw("rule", true, &app.names));
    all.push(form.draw_text());
    let mut say = |id: &str, text: &str, color: &str| {
        all.push(Part::new("text", id, |id, page| {
            let class = format!("w-full ps-[108px] text-xs break-words {color}");
            page.text(id, text, &class);
        }));
    };
    if let Some(mistake) = &form.mistake {
        say("sheet-mistake", mistake, "text-danger");
    }
    for (i, risk) in people::risks_of(&own, true, &app.firewall)
        .iter()
        .enumerate()
    {
        say(&format!("risk-{i}"), words::risk(risk), "text-warning");
    }
    // These are only asked for once.
    if form.allows && matches!(&*form.fields.action, "claim" | "handle" | "observe" | "tap") {
        let text = tr!("Programs that are already running have to be reopened for this rule.");
        say("sheet-reopen", text, "text-fg-muted");
    }
    if form.allows && !own.program.is_empty() {
        let text = tr!("Only applies to {program}", program = own.program);
        say("sheet-program", &text, "text-fg-muted");
    }
    all
}

// Activity

pub fn when(at: i64) -> String {
    let time = jiff::Timestamp::from_second(at).ok();
    let zone = jiff::tz::TimeZone::system();
    time.map_or(String::new(), |t| {
        formats::time(&t.to_zoned(zone), "%H:%M:%S")
    })
}

fn result(entry: &Entry) -> (&'static str, &'static str) {
    match (entry.allowed, entry.log_only) {
        (true, _) => (tr!("Allowed"), "text-success"),
        (_, true) => (tr!("Logged only"), "text-warning"),
        _ => (tr!("Blocked"), "text-danger"),
    }
}

fn pieces(entry: &Entry) -> Pieces<'_> {
    Pieces {
        allows: true,
        action: &entry.action,
        what: &entry.what,
        part: &entry.part,
        of: &entry.of,
    }
}

/// What an entry is about, in words
pub fn sentence(entry: &Entry) -> String {
    cut(&pieces(entry).sentence(), 200)
}

/// How high the rows of tables are
pub fn row_height() -> &'static str {
    match byo_kit::device::is_phone("w") {
        true => "44",
        false => "26",
    }
}

fn activity(app: &mut App, page: &mut Page) {
    let list = app.list_id();
    // Translators: The title of a column that says whether something was allowed or blocked
    let (program, action, outcome) = (tr!("Program"), tr!("Action"), tr!("Result"));
    let columns = match app.is_narrow() {
        true => format!("program={program} 100\naction={action}\nresult={outcome} 80"),
        false => format!(
            "program={program} 150\naction={action}\nresult={outcome} 90\ncount={} 60 right\ntime={} 80",
            // Translators: Column: how often something has happened
            tr!("Count"),
            tr!("Time")
        ),
    };
    let table = Part::new("list-view", list.clone(), |id, page| {
        let props = [
            val("columns", columns),
            val("item-height", row_height()),
            val("class", "w-full flex-1 min-h-0"),
        ];
        page.put("list-view", id, &props);
    });
    if !app.parts.middle.has(&list) {
        app.parts.items.clear();
    }
    app.parts.middle.update("middle", vec![table], page);
    let count = app.shown.len();
    let at = app.at().map_or(String::new(), |i| i.to_string());
    let props = [val("count", count.to_string()), val("selected", at)];
    page.patch("list-view", &list, &props);
    let range = app.range.0.min(count)..app.range.1.min(count);
    let is_narrow = app.is_narrow();
    let items = range.map(|i| {
        let entry = &app.entries[app.shown[i]];
        let program = app.title_of(&entry.process);
        Part::new("list-item", format!("e-{i}"), |id, page| {
            page.put_with("list-item", id, &[val("index", i.to_string())], |page| {
                let mut cell = |slot: &str, text: &str, color: &str| {
                    page.slot(slot, |page| {
                        let class = format!("text-sm truncate {color}");
                        page.text(&format!("{id}-{slot}"), text, &class);
                    });
                };
                cell("program", &program, "text-fg");
                cell("action", &sentence(entry), "text-fg");
                let (label, color) = result(entry);
                cell("result", label, color);
                if !is_narrow {
                    cell("count", &entry.count.to_string(), "text-fg-muted");
                    cell("time", &when(entry.at), "text-fg-muted");
                }
            });
        })
    });
    let items = items.collect();
    app.parts.items.update_in("list-view", &list, items, page);
}

/// What can be done about the entry that is selected, and which ones are shown
fn bottom(app: &App) -> Vec<Part> {
    if app.place == Place::Connections {
        return network_draw::bottom(app);
    }
    if app.place != Place::Activity || app.report.is_none() {
        return Vec::new();
    }
    let mut all = Vec::new();
    if let Some(entry) = app.entry() {
        let own = app.rule_for(entry);
        let sentence = sentence(entry);
        let program = app.title_of(&entry.process);
        let label = if entry.allowed {
            tr!("Deny…")
        } else {
            tr!("Allow…")
        };
        let facts = match &own {
            Ok(own) => tr!("Rule: {rule}", rule = own.rule),
            Err(why) => why.clone(),
        };
        all.push(Part::new("view", "details", |id, page| {
            let class = "w-full flex-row items-center gap-3 px-4 py-2.5 border-t border-line-faint";
            page.view(id, class, |page| {
                page.view("details-text", "flex-1 min-w-0 flex-col gap-0.5", |page| {
                    let class = "w-full text-sm font-semibold text-fg truncate";
                    page.text("details-program", &program, class);
                    page.text(
                        "details-what",
                        &sentence,
                        "w-full text-xs text-fg break-words",
                    );
                    page.text(
                        "details-rule",
                        &facts,
                        &format!("{SMALL} w-full break-words"),
                    );
                });
                do_button("show", tr!("Show Rules"), page);
                if own.is_ok() {
                    do_button("answer", label, page);
                }
            });
        }));
    }
    all.push(Part::new("view", "status", |id, page| {
        let class = "w-full flex-row items-center justify-between gap-3 px-4 pt-1.5 pb-safe-or-2 \
                     border-t border-line-faint bg-raised rounded-ee-concentric";
        page.view(id, class, |page| {
            let props = [
                val("label", tr!("Include allowed actions")),
                val("checked", app.has_allowed.to_string()),
            ];
            page.put("checkbox", "with-allowed", &props);
            do_button("clear", tr!("Clear"), page);
        });
    }));
    all
}

// Trying something out

fn test(app: &App) -> Vec<Part> {
    let mut all = vec![Part::new("view", "test-head", |id, page| {
        page.view(id, "w-full shrink-0 flex-col gap-0.5", |page| {
            page.text("test-title", tr!("Test"), "text-xl font-semibold text-fg");
            let text = match app.draft.is_changed() {
                true => {
                    tr!("Shows which rule decides about an action. Your unapplied changes are included.")
                }
                false => tr!("Shows which rule decides about an action."),
            };
            page.text("test-text", text, SMALL);
        });
    })];
    let programs = app.programs.iter();
    let options: Vec<String> = programs
        .map(|p| format!("{}={}", p.key, title(app, &Place::Program(p.key.clone()))))
        .collect();
    all.push(crate::fields::line(
        "try",
        "program",
        tr!("Program"),
        |id, page| {
            let options = options.join("\n");
            form::select_as_wide(id, &options, &app.trial.program, "flex-1 min-w-0", page);
        },
    ));
    all.extend(app.trial.fields.draw("try", false, &app.names));
    all.push(Part::new("view", "test-foot", |id, page| {
        page.view(id, "w-full shrink-0 flex-row justify-end", |page| {
            let mut props = vec![
                val("label", trc!("button", "Test")),
                val("variant", "primary"),
            ];
            flag_if(&mut props, "disabled", !app.can("test"));
            page.put("button", "do-test", &props);
        });
    }));
    if let Some(outcome) = &app.trial.outcome {
        let color = outcome.color;
        all.push(Part::new("view", "outcome", |id, page| {
            let class =
                "w-full shrink-0 flex-col gap-1 p-4 rounded-card bg-raised border border-line";
            page.view(id, class, |page| {
                let class = format!("text-base font-semibold {color}");
                page.text("outcome-title", outcome.title, &class);
                page.text("outcome-text", &outcome.text, "text-sm text-fg break-words");
            });
        }));
    }
    all
}

fn menus(app: &App) -> Vec<Part> {
    byo_kit::menus::draw(byo_kit::here!(), &MENUS, |item| {
        let name = item.name;
        item.disable(!app.can(name));
    })
}

/// Whether a process doesn't answer, as the orchestrator says
pub fn is_stuck(app: &App, process: &str) -> bool {
    let object = app.objects.get(&format!("orchestrator:{process}"));
    object.is_some_and(|o| is(o, "not-responding"))
}
