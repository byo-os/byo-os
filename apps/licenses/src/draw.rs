//! What the windows look like.

use crate::catalog::{License, Package, Place, Source};
use crate::data;
use crate::spdx::Kind;
use byo::Prop;
use byo_kit::empty::Empty;
use byo_kit::formats;
use byo_kit::letters;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts, cut, flag_if};
use byo_kit::split::{self, Panes, Route};
use byo_kit::{tr, tr_later, trc_later, trn};

use super::rows::What;
use super::{APP, App, Body, NAME, Own, Pane};

/// Narrower windows show either what there is at the side, or the list, or one of it.
pub const NARROW: f64 = 620.0;
/// Those that are at least that wide show everything.
pub const WIDE: f64 = 960.0;

/// How much of a text is shown, in bytes. Only a few are longer, and a field with one is slow.
pub const LONGEST: usize = 300_000;

/// How many names there are in the overview, and at a package
const TOP: usize = 10;
const NAMES: usize = 8;

/// The menu bar: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
pub const MENUS: [(&str, &[Item]); 3] = [
    (
        trc_later!("menu", "File"),
        &[
            ("website", tr_later!("Open Website"), "Ctrl+O"),
            ("file", tr_later!("Show in Files"), "Ctrl+R"),
            LINE,
            ("close", tr_later!("Close"), "Ctrl+W"),
        ],
    ),
    (
        trc_later!("menu", "Edit"),
        &[
            ("copy", tr_later!("Copy"), "Ctrl+C"),
            ("copy-text", tr_later!("Copy License Text"), "Ctrl+Shift+C"),
            ("select-all", tr_later!("Select All"), "Ctrl+A"),
            LINE,
            ("find", tr_later!("Find…"), "Ctrl+F"),
        ],
    ),
    (
        trc_later!("menu", "View"),
        &[
            ("overview", tr_later!("Overview"), "Ctrl+I"),
            ("clear", tr_later!("Clear All Filters"), "Ctrl+Shift+F"),
            LINE,
            ("toolbar", tr_later!("Customize Toolbar…"), ""),
        ],
    ),
];

/// Those for the right button, on the text
const POPUP: [Item; 5] = [
    ("copy", tr_later!("Copy"), "Ctrl+C"),
    ("copy-text", tr_later!("Copy License Text"), "Ctrl+Shift+C"),
    ("select-all", tr_later!("Select All"), "Ctrl+A"),
    LINE,
    ("file", tr_later!("Show in Files"), "Ctrl+R"),
];

const SMALL: &str = "text-xs text-fg-muted";

/// What was drawn where
#[derive(Default)]
pub struct Places {
    bar: Parts,
    top: Parts,
    rows: Parts,
    chips: Parts,
    middle: Parts,
    items: Parts,
    details: Parts,
    titles: Parts,
    about: Parts,
}

impl Places {
    /// The window is gone, with all that was in it.
    pub fn forget_window(&mut self) {
        let about = std::mem::take(&mut self.about);
        *self = Self {
            about,
            ..Self::default()
        };
    }

    pub fn forget_about(&mut self) {
        self.about.clear();
    }
}

pub fn window(page: &mut Page) {
    let window = [
        val("title", NAME),
        val("app-id", APP),
        val("width", "1120"),
        val("height", "720"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
        val("min-width", "380"),
        val("min-height", "380"),
    ];
    let body = byo_kit::page::window("row", "keydown,resize");
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |page| {
            let side = |page: &mut Page| {
                split::phone_bar(page, "w", NAME);
                page.view("side-top", split::ABOVE_LIST, |_| ());
                let list = [
                    val("count", "0"),
                    // Several can be chosen at once, one of each kind.
                    val("class", "w-full flex-1 min-h-0"),
                ];
                page.put("source-list", "rows", &list);
            };
            split::split_at(page, APP, 232, Route::At("/"), side, |page| {
                page.view("right", "w-full flex-1 min-h-0 flex-col", |page| {
                    let class = "w-full h-safe-top-or-toolbar px-safe-top-or-toolbar shrink-0";
                    let bar = [val("name", APP), val("window", "w"), val("class", class)];
                    page.put("toolbar", "bar-top", &bar);
                    let pages = [
                        // The other one has the route.
                        flag("private"),
                        val("sidebar-width", "320"),
                        val("resizable", "false"),
                        val("class", "w-full flex-1 min-h-0"),
                    ];
                    page.put_with("navigation-view", "pages", &pages, |page| {
                        page.slot("sidebar", |page| {
                            page.view("middle", "w-full h-full flex-col", |page| {
                                page.view("middle-top", "w-full shrink-0 flex-col", |_| ());
                                page.view("middle-rest", "w-full flex-1 min-h-0 flex-col", |_| ());
                            });
                        });
                        page.view("details", "w-full h-full flex-col", |_| ());
                    });
                });
            });
        });
    });
    page.put("menu", "bar", &[val("window", "w")]);
}

pub fn all(app: &mut App, page: &mut Page) {
    let has_side = app.is_seen(Pane::Side);
    let has_right = app.is_seen(Pane::List) || app.is_seen(Pane::Details);
    let panes = Panes::of(has_side, has_right);
    split::show(page, panes);
    split::go(page, &app.route());
    // It starts with the list, even if that can't be seen yet.
    let has_details = app.is_seen(Pane::Details);
    let pages = Panes::of(app.is_seen(Pane::List) || !has_details, has_details);
    split::show_in(page, "pages", pages);

    // While something slides away, it stays as it was.
    if panes != Panes::Sidebar {
        let parts = split::with_toggle(bar(app), panes);
        app.parts.bar.update_in("toolbar", "bar-top", parts, page);
    }
    let parts = top(app);
    app.parts.top.update("side-top", parts, page);
    rows(app, page);
    let parts = chips(app);
    app.parts.chips.update("middle-top", parts, page);
    middle(app, page);
    if has_details {
        let parts = match app.package() {
            Some(package) => details(app, package),
            None => vec![overview(app)],
        };
        app.parts.details.update("details", parts, page);
    }
    let parts = menus(app);
    app.parts.titles.update_in("menu", "bar", parts, page);
}

fn thousands(n: usize) -> String {
    formats::number(n as f64, 0)
}

fn packages(n: usize) -> String {
    trn!("{count} package", "{count} packages", n)
}

/// Whether there may be more in a moment
fn is_loading(app: &App) -> bool {
    !app.has_looked || app.own == Own::Reading
}

fn place_label(app: &App, place: Place) -> &str {
    match place {
        Place::Everything => tr!("Everything"),
        Place::Shipped => "BYO/OS",
        Place::Computer => tr!("This Computer"),
        Place::Source(source) => source.label(),
        Place::Program(at) => app.catalog.programs.get(at).map_or("", |p| &p.label),
    }
}

fn bar(app: &App) -> Vec<Part> {
    let button = |name: &'static str, icon: &'static str, label: &'static str, is_hidden: bool| {
        let mut props = vec![val("name", name), val("label", label), val("icon", icon)];
        flag_if(&mut props, "disabled", !app.can(name));
        flag_if(&mut props, "hidden", is_hidden);
        Part::new("button", format!("tb-{name}"), |id, page| {
            page.put("button", id, &props);
        })
    };
    let mut all = Vec::new();
    if !app.is_wide() && app.can("back") {
        all.push(button(
            "back",
            "sf:chevron.left fd:go-previous",
            tr!("Back"),
            false,
        ));
    }
    let title = place_label(app, app.filter.place);
    let note = match is_loading(app) {
        true => trn!(
            "{count} package, loading…",
            "{count} packages, loading…",
            app.shown.len()
        ),
        false => packages(app.shown.len()),
    };
    all.push(Part::new("toolbar-item", "title", |id, page| {
        let props = [
            val("label", tr!("Title")),
            val("min-width", "100"),
            val("class", "flex-col items-start px-1"),
            flag("flexible"),
            flag("always"),
        ];
        page.put_with("toolbar-item", id, &props, |page| {
            let class = "text-sm font-semibold text-fg truncate";
            page.text("title-name", title, class);
            page.text("title-note", &note, &format!("{SMALL} truncate"));
        });
    }));
    let icon = "sf:chart.pie fd:office-chart-pie fd:view-statistics";
    all.push(button("overview", icon, tr!("Overview"), false));
    all.push(button(
        "website",
        "sf:globe fd:web-browser",
        tr!("Website"),
        false,
    ));
    let icon = "sf:doc.on.doc fd:edit-copy";
    all.push(button("copy-text", icon, tr!("Copy License Text"), false));
    all.push(button(
        "file",
        "sf:folder fd:folder",
        tr!("Show in Files"),
        true,
    ));
    all
}

/// What is above the list at the side
fn top(app: &App) -> Vec<Part> {
    let field = Part::new("text-field", app.field(), |id, page| {
        let props = [
            val("placeholder", tr!("Search")),
            val("purpose", "search"),
            val("variant", "bubble"),
            val("spelling", "off"),
            val("events", "input,change"),
            val("class", "w-full"),
        ];
        page.put("text-field", id, &props);
    });
    let mut all = vec![split::search_row(field)];
    if app.is_narrow() {
        let label = trn!(
            "Show {count} package",
            "Show {count} packages",
            app.shown.len()
        );
        all.push(Part::new("button", "do-results", |id, page| {
            page.put("button", id, &[val("label", label), val("size", "sm")]);
        }));
    }
    all
}

/// Which rows are chosen. The list only listens if this is another text than before, so there is a space more every other
/// time. Otherwise a title that someone has pressed would stay selected.
fn selected(app: &App) -> String {
    let all = app.rows.iter().enumerate().filter(|(_, r)| r.is_chosen);
    let all: Vec<_> = all.map(|(i, _)| i.to_string()).collect();
    format!("{}{}", all.join(" "), if app.is_odd { " " } else { "" })
}

/// The list at the side
fn rows(app: &mut App, page: &mut Page) {
    let props = [
        val("count", app.rows.len().to_string()),
        val("selected", selected(app)),
    ];
    page.patch("source-list", "rows", &props);
    let count = app.rows.len();
    let range = app.side_range.0.min(count)..app.side_range.1.min(count);
    let items = range.map(|i| {
        let row = &app.rows[i];
        Part::new("source-item", format!("r-{i}"), |id, page| {
            // What belongs to something else is below its name, not its icon.
            let level = match &row.what {
                What::Place(Place::Source(_)) => "1",
                What::License(License::Id(_)) | What::AllHolders => "2",
                _ => "0",
            };
            let mut props = vec![
                val("index", i.to_string()),
                val("level", level),
                val("label", &*row.label),
            ];
            flag_if(&mut props, "heading", row.what == What::Heading);
            props.extend(icon_of_row(app, row).map(|name| val("icon", name)));
            props.extend(row.count.map(|count| val("count", thousands(count))));
            page.put("source-item", id, &props);
        })
    });
    let items = items.collect();
    app.parts.rows.update_in("source-list", "rows", items, page);
}

/// The color of a kind of licenses, as a class and for a `share-bar`
fn color(kind: Kind) -> (&'static str, &'static str) {
    match kind {
        Kind::Permissive => ("bg-sky-500", "blue"),
        Kind::Weak => ("bg-amber-500", "orange"),
        Kind::Copyleft => ("bg-violet-500", "purple"),
        Kind::PublicDomain => ("bg-emerald-500", "green"),
        Kind::Other => ("bg-fg-faint", "gray"),
    }
}

fn dot(id: &str, kind: Kind, page: &mut Page) {
    let class = format!("w-2.5 h-2.5 shrink-0 rounded-full {}", color(kind).0);
    page.view(id, &class, |_| ());
}

fn icon(id: &str, name: &str, size: u32, page: &mut Page) {
    let props = [
        val("name", name),
        val("size", size.to_string()),
        val("class", "shrink-0"),
    ];
    page.put("icon", id, &props);
}

fn icon_of_kind(kind: Kind) -> &'static str {
    match kind {
        Kind::Permissive => "fd:license-permissive sf:hand.thumbsup.fill",
        Kind::Weak => "fd:license-weak-copyleft sf:arrow.triangle.branch",
        Kind::Copyleft => {
            "fd:license-strong-copyleft fd:license-copyleft sf:arrow.triangle.2.circlepath"
        }
        Kind::PublicDomain => "fd:license-public-domain sf:globe",
        Kind::Other => "fd:license-other sf:questionmark.circle.fill",
    }
}

/// The picture for a license, if the theme has those. See `assets/nudge/WANTED.md`.
fn icon_of_license(id: &str) -> Option<String> {
    use std::sync::LazyLock;
    static HAS_ANY: LazyLock<bool> =
        LazyLock::new(|| byo_kit::icons::file_of("license-mit", 16).is_some());
    HAS_ANY.then(|| {
        format!(
            "{} {}",
            pictures_of(id),
            icon_of_kind(crate::spdx::kind_of(id))
        )
    })
}

/// Names for the picture, the most exact one first: for `LGPL-2.1-or-later`, those with 2.1, with 2 and without a version.
fn pictures_of(id: &str) -> String {
    let id = id.to_lowercase().replace([' ', '.'], "-");
    let id = id.trim_end_matches("-or-later").trim_end_matches("-only");
    let id = match id.split('-').next() {
        Some("expat") => "mit",
        Some("boost") => "bsl",
        Some("libpng") => "zlib",
        Some("mozilla") => "mpl",
        Some("perl") => "artistic",
        _ => id,
    };
    let names = std::iter::successors(Some(id), |id: &&str| {
        let (start, _) = id.rsplit_once('-')?;
        (*id != "public-domain").then_some(start)
    });
    let names: Vec<_> = names.map(|n| format!("fd:license-{n}")).collect();
    names.join(" ")
}

fn icon_of_source(source: Source) -> &'static str {
    match source {
        Source::Code => "sf:chevron.left.forwardslash.chevron.right fd:text-x-script",
        Source::Art => "sf:photo.on.rectangle.angled fd:image-x-generic",
        Source::Data => "sf:books.vertical.fill fd:x-office-address-book",
        Source::Extra => "sf:puzzlepiece.extension.fill",
        // What one brews
        Source::Homebrew => "emoji:🍺",
        _ => "sf:shippingbox.fill fd:package-x-generic",
    }
}

/// A person, several, or a company
fn icon_of_holder(name: &str) -> &'static str {
    let name = name.to_lowercase();
    let has = |all: &[&str]| {
        let mut words = name.split(|c: char| !c.is_alphanumeric());
        words.any(|w| all.contains(&w))
    };
    if has(&[
        "inc",
        "corp",
        "corporation",
        "ltd",
        "limited",
        "llc",
        "gmbh",
        "ag",
        "ab",
        "foundation",
        "company",
        "co",
        "university",
        "institute",
        "laboratories",
        "s",
        "bv",
        "oy",
    ]) {
        "sf:building.2.fill"
    } else if has(&[
        "authors",
        "contributors",
        "developers",
        "project",
        "team",
        "others",
        "community",
        "members",
    ]) {
        "sf:person.2.fill"
    } else {
        "sf:person.fill"
    }
}

/// Those with a window have one of their own.
fn icon_of_program(app: &App, at: usize) -> String {
    let own = app
        .catalog
        .programs
        .get(at)
        .filter(|p| !p.app_id.is_empty());
    let found = own.and_then(|p| app.apps.iter().find(|(_, a)| a.app_id == p.app_id));
    match found {
        Some((id, _)) => format!("app:{}", id.rsplit(':').next().unwrap_or(id)),
        None => "sf:gearshape.fill fd:application-x-executable".to_owned(),
    }
}

fn icon_of_row(app: &App, row: &crate::rows::Row) -> Option<String> {
    let name = match &row.what {
        What::Place(Place::Everything) => "sf:square.stack.3d.up.fill",
        What::Place(Place::Shipped) => "sf:square.grid.2x2.fill",
        What::Place(Place::Computer) => "sf:desktopcomputer fd:computer",
        What::Place(Place::Source(source)) => icon_of_source(*source),
        What::Place(Place::Program(at)) => return Some(icon_of_program(app, *at)),
        What::License(License::Kind(kind)) => icon_of_kind(*kind),
        What::Holder(_) => icon_of_holder(&row.label),
        What::License(License::Id(id)) => return icon_of_license(id),
        What::AllHolders | What::Heading => return None,
    };
    Some(name.to_owned())
}

/// What is above the list: the filters, and whether something is missing
fn chips(app: &App) -> Vec<Part> {
    let mut all = Vec::new();
    let filter = &app.filter;
    if !filter.is_empty() {
        let mut chips: Vec<(&str, String)> = Vec::new();
        if filter.place != Place::Everything {
            let label = place_label(app, filter.place).to_owned();
            chips.push(("chip-place", label));
        }
        match &filter.license {
            Some(License::Kind(kind)) => chips.push(("chip-license", kind.label().to_owned())),
            Some(License::Id(id)) => chips.push(("chip-license", id.clone())),
            None => {}
        }
        if let Some(key) = &filter.holder {
            chips.push(("chip-holder", app.catalog.holder(key).to_owned()));
        }
        all.push(Part::new("view", "chips", |id, page| {
            let class = "w-full shrink-0 flex-row flex-wrap items-center gap-1.5 px-3 pt-1 pb-2";
            page.view(id, class, |page| {
                for (id, label) in &chips {
                    let props = [
                        val("label", format!("{}  ×", cut(label, 28))),
                        val("size", "sm"),
                        val("class", "rounded-full"),
                    ];
                    page.put("button", id, &props);
                }
                if chips.len() > 1 {
                    let props = [
                        val("label", tr!("Clear All")),
                        val("size", "sm"),
                        val("variant", "ghost"),
                    ];
                    page.put("button", "do-clear", &props);
                }
            });
        }));
    }
    let missing = match &app.own {
        Own::Missing => Some(tr!("The list of BYO/OS components is missing.").to_owned()),
        Own::Making => Some(tr!("Creating the list of BYO/OS components…").to_owned()),
        Own::Failed(error) => Some(tr!("Couldn’t create the list: {error}", error)),
        _ => None,
    };
    if let Some(text) = missing {
        let can_make = data::checkout().is_some();
        all.push(Part::new("view", "missing", |id, page| {
            let class = "shrink-0 flex-col items-start gap-2 mx-3 mt-1 mb-2 p-3 rounded-xl border \
                         border-line-faint bg-raised";
            page.view(id, class, |page| {
                page.text("missing-text", &text, "text-sm text-fg w-full break-words");
                if can_make {
                    let mut props = vec![val("label", tr!("Create List")), val("size", "sm")];
                    flag_if(&mut props, "disabled", app.own == Own::Making);
                    page.put("button", "do-make", &props);
                } else {
                    let text = tr!("To create it, run byo-licenses-collect in the source folder.");
                    page.text("missing-how", text, &format!("{SMALL} w-full"));
                }
            });
        }));
    }
    all
}

fn license_label(package: &Package) -> String {
    match (package.license.as_str(), package.is_guess) {
        ("", _) => tr!("License unknown").to_owned(),
        (license, true) => tr!("Probably {license}", license),
        (license, false) => license.to_owned(),
    }
}

fn middle(app: &mut App, page: &mut Page) {
    if app.shown.is_empty() {
        let text = match (is_loading(app), app.catalog.is_empty()) {
            (true, _) => tr!("Loading…"),
            (_, true) => tr!("No license information was found on this computer."),
            _ => tr!("No packages match the filters."),
        };
        app.parts.items.clear();
        app.range = (0, 0);
        let parts = vec![Empty::line(text).part("nothing")];
        return app.parts.middle.update("middle-rest", parts, page);
    }
    let list = Part::new("list-view", "list", |id, page| {
        let props = [
            val("item-height", "48"),
            val("class", "w-full flex-1 min-h-0 px-2"),
        ];
        page.put("list-view", id, &props);
    });
    if !app.parts.middle.has("list") {
        app.parts.items.clear();
    }
    app.parts.middle.update("middle-rest", vec![list], page);
    let at = app
        .at()
        .and_then(|at| app.shown.iter().position(|s| *s == at));
    let props = [
        val("count", app.shown.len().to_string()),
        val("selected", at.map_or(String::new(), |i| i.to_string())),
        match app.filter.text.is_empty() {
            true => {
                let names = app.shown.iter().filter_map(|at| app.catalog.get(*at));
                letters::sections(names.map(|p| &p.name))
            }
            false => letters::none(),
        },
    ];
    page.patch("list-view", "list", &props);
    let count = app.shown.len();
    let range = app.range.0.min(count)..app.range.1.min(count);
    let items = range.filter_map(|i| {
        let package = app.catalog.get(app.shown[i])?;
        Some(Part::new("list-item", format!("i-{i}"), |id, page| {
            let class = "w-full h-full flex-row items-center gap-2.5 px-2";
            let props = [val("index", i.to_string()), val("class", class)];
            page.put_with("list-item", id, &props, |page| {
                icon(
                    &format!("{id}-icon"),
                    icon_of_source(package.source),
                    24,
                    page,
                );
                let class = "flex-1 min-w-0 flex-col gap-0.5";
                page.view(&format!("{id}-texts"), class, |page| {
                    let class = "w-full flex-row items-center gap-2";
                    page.view(&format!("{id}-row"), class, |page| {
                        let class = "text-sm text-fg truncate flex-1 min-w-0";
                        page.text(&format!("{id}-name"), &package.name, class);
                        if !package.version.is_empty() {
                            let class = "text-xs text-fg-faint shrink-0";
                            let version = cut(&package.version, 14);
                            page.text(&format!("{id}-version"), &version, class);
                        }
                    });
                    let class = "w-full flex-row items-center gap-1.5";
                    page.view(&format!("{id}-about"), class, |page| {
                        dot(&format!("{id}-dot"), package.kind, page);
                        let class = format!("{SMALL} truncate flex-1 min-w-0");
                        page.text(&format!("{id}-license"), &license_label(package), &class);
                    });
                });
            });
        }))
    });
    let items = items.collect();
    app.parts.items.update_in("list-view", "list", items, page);
}

/// The field with a text
pub fn text_field(body: &Body) -> String {
    format!("text-{}", body.number)
}

fn details(app: &App, package: &Package) -> Vec<Part> {
    let mut all = vec![head(app, package)];
    if package.texts.len() > 1 {
        all.push(which(app, package));
    }
    let Some(body) = &app.body else {
        let text = match package.texts.is_empty() {
            true => tr!("This package doesn’t include a license text."),
            false => tr!("The license file can’t be read."),
        };
        all.push(Empty::line(text).part("no-text"));
        return all;
    };
    let users = package
        .texts
        .get(app.which)
        .map_or(0, |t| app.catalog.users(t));
    let mut notes = Vec::new();
    if users > 1 {
        notes.push(trn!(
            "{count} package uses this text.",
            "{count} packages use this text.",
            users
        ));
    }
    if body.is_cut {
        notes.push(tr!("Only the beginning is shown because the text is very long.").to_owned());
    }
    if !notes.is_empty() {
        all.push(Part::new("text", "users", |id, page| {
            page.text(id, &notes.join(" "), &format!("{SMALL} shrink-0 px-5 pb-1"));
        }));
    }
    all.push(Part::new("view", "text-area", |id, page| {
        let props = [
            val(
                "class",
                "w-full flex-1 min-h-0 flex-col border-t border-line-faint",
            ),
            val("events", "pointerdown"),
        ];
        page.put_with("view", id, &props, |page| {
            let font = match body.is_mono {
                true => "font-mono text-xs",
                false => "text-sm",
            };
            let props = [
                val("value", &*body.shown),
                val("variant", "plain"),
                val("spelling", "off"),
                val("menu", "none"),
                flag("read-only"),
                val("text-class", font),
                flag("multiline"),
            ];
            page.put("text-field", &text_field(body), &props);
        });
    }));
    all
}

/// Which text of several
fn which(app: &App, package: &Package) -> Part {
    let labels = package.texts.iter().enumerate();
    let options = labels.map(|(i, t)| format!("{i}={}", cut(&t.label.replace('\n', " "), 60)));
    let options: Vec<_> = options.collect();
    let is_short = options.iter().map(|o| o.chars().count()).sum::<usize>() < 36;
    let kind = match options.len() {
        ..=3 if is_short => "segmented",
        _ => "select",
    };
    // The control is another one for another package, as it may be of another type.
    Part::new("view", "which-row", |id, page| {
        page.view(id, "w-full shrink-0 flex-row px-5 pb-2", |page| {
            let props = [
                val("options", options.join("\n")),
                val("value", app.which.to_string()),
                val("class", "max-w-full"),
            ];
            page.put(kind, "which", &props);
        });
    })
}

/// The programs that something is in
fn users(app: &App, package: &Package) -> Option<String> {
    if !package.source.is_shipped() || package.source == Source::Extra {
        return None;
    }
    let label = |at: &usize| app.catalog.programs.get(*at).map(|p| p.label.as_str());
    let mut names: Vec<_> = package.programs.iter().filter_map(label).collect();
    names.sort_unstable();
    match names.len() {
        0 => None,
        n if n == app.catalog.programs.len() => Some(tr!("Used in all BYO/OS programs").to_owned()),
        1..=4 => Some(tr!("Used in {programs}", programs = formats::list(&names))),
        n => Some(trn!(
            "Used in {programs} and {count} other",
            "Used in {programs} and {count} others",
            n - 3,
            programs = names[..3].join(", ")
        )),
    }
}

fn head(app: &App, package: &Package) -> Part {
    Part::new("scroll-view", "head-scroll", |_, page| {
        // The text needs space, too.
        let class = "w-full shrink-0 max-h-[50%]";
        page.scroll("head", class, "flex-col gap-1.5 px-5 pt-1 pb-3", |page| {
            let class = "w-full shrink-0 flex-row items-center gap-3";
            page.view("head-top", class, |page| {
                icon("head-icon", icon_of_source(package.source), 48, page);
                page.view("head-names", "flex-1 min-w-0 flex-col", |page| {
                    let class = "text-lg font-semibold text-fg w-full break-words";
                    let title = format!("{} {}", package.name, package.version);
                    page.text("head-name", title.trim(), class);
                    if !package.summary.is_empty() {
                        let class = "text-sm text-fg-muted w-full break-words";
                        page.text("head-summary", &package.summary, class);
                    }
                });
            });
            page.view(
                "head-license",
                "w-full flex-row items-center gap-2 shrink-0",
                |page| {
                    dot("head-dot", package.kind, page);
                    let class = "text-sm text-fg flex-1 min-w-0 break-words";
                    page.text("head-license-text", &license_label(package), class);
                },
            );
            if let Some(users) = users(app, package) {
                page.text("head-users", &users, &format!("{SMALL} w-full shrink-0"));
            }
            if !package.note.is_empty() {
                let class = "text-sm text-fg-muted w-full break-words shrink-0";
                page.text("head-note", &package.note, class);
            }
            if !package.holders.is_empty() {
                page.text(
                    "head-by",
                    tr!("Copyright"),
                    &format!("{SMALL} pt-1 shrink-0"),
                );
                let class = "w-full flex-row flex-wrap items-center gap-1 shrink-0";
                page.view("head-holders", class, |page| {
                    for (i, name) in package.holders.iter().take(NAMES).enumerate() {
                        let props = [val("label", cut(name, 44)), val("size", "sm")];
                        page.put("button", &format!("by-{i}"), &props);
                    }
                    if package.holders.len() > NAMES {
                        let more = trn!(
                            "and {count} more",
                            "and {count} more",
                            package.holders.len() - NAMES
                        );
                        page.text("by-more", &more, SMALL);
                    }
                });
            }
            if app.can("website") {
                page.view("head-links", "w-full flex-row shrink-0", |page| {
                    let link = package.homepage.trim_end_matches('/');
                    let link = link.split_once("://").map_or(link, |(_, l)| l);
                    let props = [
                        val("label", link),
                        val("url", &*package.homepage),
                        val("size", "sm"),
                        val("class", "max-w-full"),
                    ];
                    page.put("hyperlink", "page-website", &props);
                });
            }
        });
    })
}

/// How many there are of each kind, and who made the most of them
fn overview(app: &App) -> Part {
    let counts = &app.counts;
    let total: usize = counts.kinds.iter().map(|(_, n)| n).sum();
    let chosen = match &app.filter.license {
        Some(License::Kind(kind)) => Some(*kind),
        _ => None,
    };
    let share = |n: usize, of: usize| 100.0 * n as f64 / of.max(1) as f64;
    Part::new("scroll-view", "overview-scroll", |_, page| {
        let class = "flex-col gap-3 px-6 pt-2 pb-safe-or-6";
        page.scroll("overview", "w-full h-full", class, |page| {
            page.view("over-head", "w-full flex-col shrink-0", |page| {
                let class = "text-2xl font-semibold text-fg";
                page.text("over-count", &packages(app.shown.len()), class);
                let who = trn!(
                    "by {count} copyright holder",
                    "by {count} copyright holders",
                    counts.holders.len()
                );
                page.text("over-note", &who, "text-sm text-fg-muted");
            });
            if total == 0 {
                return;
            }
            let options = counts.kinds.iter();
            let options =
                options.map(|(k, n)| format!("{}={n} {} {}", k.key(), color(*k).1, k.label()));
            let options: Vec<_> = options.collect();
            let props = [
                val("options", options.join("\n")),
                val("value", chosen.map_or("", Kind::key)),
                flag("selectable"),
                val("class", "w-full shrink-0"),
            ];
            page.put("share-bar", "over-bar", &props);
            page.view("over-legend", "w-full flex-col shrink-0", |page| {
                for (kind, n) in &counts.kinds {
                    legend(*kind, *n, share(*n, total), chosen == Some(*kind), page);
                }
            });
            let Some((_, most)) = counts.holders.first() else {
                return;
            };
            let class = "text-sm font-semibold text-fg pt-2 shrink-0";
            page.text("over-title", tr!("Top copyright holders"), class);
            page.view("over-holders", "w-full flex-col shrink-0", |page| {
                for (i, (key, n)) in counts.holders.iter().take(TOP).enumerate() {
                    let is_chosen = app.filter.holder.as_ref() == Some(key);
                    let name = app.catalog.holder(key);
                    maker(i, name, *n, share(*n, *most), is_chosen, page);
                }
            });
        });
    })
}

fn line_class(is_chosen: bool) -> String {
    let back = if is_chosen {
        "skin-side-item-selected"
    } else {
        "hover:bg-hover"
    };
    format!("w-full shrink-0 flex-row items-center gap-3 px-2 py-1.5 rounded-item {back}")
}

fn legend(kind: Kind, n: usize, percent: f64, is_chosen: bool, page: &mut Page) {
    let id = format!("kind-{}", kind.key());
    page.press(&id, &line_class(is_chosen), |page| {
        icon(&format!("{id}-icon"), icon_of_kind(kind), 24, page);
        page.view(&format!("{id}-names"), "flex-1 min-w-0 flex-col", |page| {
            page.text(
                &format!("{id}-name"),
                kind.label(),
                "text-sm text-fg truncate",
            );
            page.text(
                &format!("{id}-note"),
                kind.note(),
                &format!("{SMALL} truncate"),
            );
        });
        dot(&format!("{id}-dot"), kind, page);
        let class = "text-sm text-fg shrink-0";
        page.text(&format!("{id}-count"), &thousands(n), class);
        let percent = match percent {
            p if p < 1.0 => tr!("< {percent}", percent = formats::percent(0.01)),
            p => formats::percent(p / 100.0),
        };
        page.view(
            &format!("{id}-share"),
            "w-12 shrink-0 flex-row justify-end",
            |page| {
                page.text(&format!("{id}-percent"), &percent, SMALL);
            },
        );
    });
}

/// `percent` is how many they have made of what the first one has.
fn maker(i: usize, name: &str, n: usize, percent: f64, is_chosen: bool, page: &mut Page) {
    let id = format!("top-{i}");
    page.press(&id, &line_class(is_chosen), |page| {
        icon(&format!("{id}-icon"), icon_of_holder(name), 16, page);
        let class = "text-sm text-fg truncate flex-1 min-w-0";
        page.text(&format!("{id}-name"), name, class);
        page.view(
            &format!("{id}-space"),
            "w-28 h-2 shrink-0 flex-row",
            |page| {
                let props = [
                    val("class", "h-full min-w-[4px] rounded-full bg-accent"),
                    val("width", format!("{percent:.1}%")),
                ];
                page.put("view", &format!("{id}-bar"), &props);
            },
        );
        page.view(
            &format!("{id}-end"),
            "w-12 shrink-0 flex-row justify-end",
            |page| {
                page.text(&format!("{id}-count"), &thousands(n), "text-sm text-fg");
            },
        );
    });
}

fn menus(app: &App) -> Vec<Part> {
    let menus = MENUS.iter().map(|(title, items)| {
        Part::new("menu-item", format!("title-{title}"), |id, page| {
            page.put_with(
                "menu-item",
                id,
                &byo_kit::bar::title(byo_kit::here!(), title),
                |page| {
                    draw_items(app, "menu", title, items, page);
                },
            );
        })
    });
    menus.collect()
}

fn draw_items(app: &App, start: &str, title: &str, items: &[Item], page: &mut Page) {
    byo_kit::menus::items(byo_kit::here!(), page, start, title, items, |item| {
        item.disable(!app.can(item.name));
    });
}

/// A menu for the text, where the event was
pub fn popup(app: &App, event: &[Prop], page: &mut Page) {
    byo_kit::context::open_with("popup", event, page, |page| {
        draw_items(app, "pop", "popup", &POPUP, page);
    });
}

pub fn about_window(page: &mut Page) {
    let window = [
        // Translators: Title of the window with information about an app
        val("title", tr!("About")),
        val("app-id", APP),
        val("width", "320"),
        val("buttons", "close"),
        flag("fixed"),
        flag("fit-height"),
        // It belongs to another app, so it isn't a window of this one in the dock.
        flag("unlisted"),
    ];
    let body = [
        val(
            "class",
            "w-full h-full flex-col items-center p-6 skin-window-content dir-auto rounded-b-concentric",
        ),
        val("events", "keydown"),
        flag("focusable"),
        flag("autofocus"),
    ];
    page.put_with("app-window", "about", &window, |page| {
        page.put_with("view", "about-body", &body, |_| ());
    });
}

/// The small window about an app
pub fn about(app: &mut App, page: &mut Page) {
    let Some(app_id) = app.about.clone() else {
        return;
    };
    let found = app.apps.iter().find(|(_, a)| a.app_id == app_id);
    let name = found.map(|(_, a)| a.name.clone()).filter(|n| !n.is_empty());
    let name = name.unwrap_or_else(|| super::words(&app_id));
    let comment = found.map_or("", |(_, a)| &a.comment).to_owned();
    // Its ID without the name of the program that it is from
    let object = found.map(|(id, _)| id.rsplit(':').next().unwrap_or(id));
    let icon = match object {
        Some(object) => format!("app:{object} fd:application-x-executable"),
        None => "fd:application-x-executable".to_owned(),
    };
    let own = app.catalog.program(&app_id);
    let own = own.and_then(|at| app.catalog.programs.get(at));
    let version = own.map(|p| tr!("Version {version}", version = p.version));
    // Only for ours, and only once someone has decided what it says
    let copyright = own.map_or("", |_| &app.catalog.copyright).to_owned();
    let is_ours = app_id.starts_with("org.byo.");
    let has_opener = app.opener.is_some();
    let title = [val("title", tr!("About {name}", name))];
    page.patch("app-window", "about", &title);
    let parts = vec![
        Part::new("icon", "about-icon", |id, page| {
            let props = [
                val("name", icon),
                val("size", "96"),
                val("class", "shrink-0"),
            ];
            page.put("icon", id, &props);
        }),
        Part::new("scroll-view", "about-texts-scroll", |_, page| {
            let outside = "w-full flex-1 min-h-0";
            let inside = "flex-col items-center gap-1 pt-3";
            page.scroll_fit("about-texts", outside, inside, |page| {
                let class = "text-xl font-bold text-fg text-center w-full truncate";
                page.text("about-name", &name, class);
                if let Some(version) = &version {
                    page.text("about-version", version, SMALL);
                }
                if !comment.is_empty() {
                    let class = "text-sm text-fg text-center w-full break-words pt-2";
                    page.text("about-comment", &comment, class);
                }
                if !copyright.is_empty() {
                    let class = format!("{SMALL} text-center w-full break-words pt-2");
                    page.text("about-copyright", &copyright, &class);
                }
                if is_ours && has_opener {
                    let props = [
                        val("label", tr!("Source Code")),
                        val("url", super::HOME),
                        val("size", "sm"),
                        val("class", "pt-2"),
                    ];
                    page.put("hyperlink", "about-source", &props);
                }
            });
        }),
        Part::new("view", "about-buttons", |id, page| {
            let class = "w-full shrink-0 flex-row items-center justify-center gap-2 pt-3";
            page.view(id, class, |page| {
                if is_ours {
                    let props = [val("label", tr!("Open Source Credits"))];
                    page.put("button", "about-credits", &props);
                }
                let props = [val("label", tr!("OK")), val("variant", "primary")];
                page.put("button", "about-close", &props);
            });
        }),
    ];
    app.parts.about.update("about-body", parts, page);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_of_licenses() {
        for (id, names) in [
            ("MIT-0", "mit-0 mit"),
            ("LGPL-2.1-or-later", "lgpl-2-1 lgpl-2 lgpl"),
            ("CC-BY-SA-3.0", "cc-by-sa-3-0 cc-by-sa-3 cc-by-sa cc-by cc"),
            ("Expat", "mit"),
            ("Public domain", "public-domain"),
        ] {
            let names = names.split(' ').map(|n| format!("fd:license-{n}"));
            assert_eq!(pictures_of(id), names.collect::<Vec<_>>().join(" "), "{id}");
        }
    }

    #[test]
    fn numbers() {
        assert_eq!(packages(0), "0 packages");
        assert_eq!(packages(1), "1 package");
        assert_eq!(packages(1234567), "1,234,567 packages");
    }
}
