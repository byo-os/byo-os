//! What the windows look like.

use std::collections::HashMap;

use byo::Prop;
use byo_kit::form;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts, flag_if, shorten};
use byo_kit::{tr, tr_later, tr_now, trc_later, trn};

use super::report::Kind;
use super::{APP, Form};

/// The menu File: a name, a label and keys for each item
pub const MENU: [(&str, &str, &str); 4] = [
    ("new", tr_later!("New Feedback"), "Ctrl+N"),
    ("-", "", ""),
    ("save", tr_later!("Save to File…"), "Ctrl+S"),
    ("close", tr_later!("Close"), "Ctrl+W"),
];

const TROUBLE: &str = "sf:exclamationmark.triangle.fill fd:dialog-warning";

/// What a window got last, so that only what is different is sent
#[derive(Default)]
pub struct Drawn {
    props: HashMap<&'static str, Vec<Prop>>,
    head: Parts,
    picture: Parts,
    foot: Parts,
}

/// All that doesn't change. The rest comes with [`Drawn::update`].
pub fn window(n: u32, kind: Kind, page: &mut Page) {
    let id = |name: &str| format!("{name}-{n}");
    let title = match kind {
        Kind::Crash => tr!("Problem Report"),
        Kind::Problem | Kind::Suggestion => tr!("Feedback Assistant"),
    };
    let window = [
        val("title", title),
        val("app-id", APP),
        val("width", "560"),
        val("height", "660"),
        val("min-width", "400"),
        val("min-height", "400"),
    ];
    let body = [
        val(
            "class",
            "w-full h-full flex flex-col skin-window-content dir-auto rounded-b-concentric overflow-clip",
        ),
        val("events", "keydown"),
        flag("focusable"),
    ];
    page.put_with("app-window", &id("w"), &window, |page| {
        page.put_with("view", &id("body"), &body, |page| {
            let class = "flex flex-col gap-4 px-5 pb-5";
            page.scroll(&id("all"), "w-full flex-1 min-h-0", class, |page| {
                page.view(&id("head"), "w-full shrink-0 flex flex-col", |_| ());
                if kind != Kind::Crash {
                    choices(n, page);
                }
                fields(n, page);
                page.view(&id("picture"), "w-full shrink-0 flex flex-col", |_| ());
            });
            let class = "w-full shrink-0 flex flex-col gap-2 px-5 py-3 border-t border-line-faint";
            page.view(&id("foot"), class, |_| ());
        });
    });
    page.put_with("menu", &id("bar"), &[val("window", id("w"))], |page| {
        let file = byo_kit::bar::title(byo_kit::here!(), trc_later!("menu", "File"));
        page.put_with("menu-item", &id("file"), &file, |page| {
            for (name, label, keys) in MENU {
                let props = match name {
                    "-" => vec![val("type", "separator")],
                    _ => vec![val("label", tr_now!(label)), val("shortcut", keys)],
                };
                let name = if name == "-" { "line" } else { name };
                page.put("menu-item", &id(&format!("menu_{name}")), &props);
            }
        });
    });
}

fn choices(n: u32, page: &mut Page) {
    form::card(&format!("choices-{n}"), "", page, |page| {
        for (name, label) in [("kind", tr!("Type")), ("about", tr!("Related to"))] {
            let id = format!("{name}-{n}");
            form::row(&id, label, "", page, |page| {
                let props = [val("class", "w-52"), val("events", "change")];
                page.put("select", &id, &props);
            });
        }
    });
}

fn fields(n: u32, page: &mut Page) {
    let mut field = |name: &str, label: &str, note: &str, more: Vec<Prop>| {
        let id = format!("{name}-{n}");
        page.view(
            &format!("{name}box-{n}"),
            "w-full shrink-0 flex flex-col gap-1",
            |page| {
                let class = "text-sm font-medium text-fg w-full";
                page.text(&format!("{name}label-{n}"), label, class);
                let mut props = vec![
                    val("events", "input"),
                    val("aria-label", label),
                    val("class", "w-full shrink-0"),
                ];
                props.extend(more);
                page.put("text-field", &id, &props);
                if !note.is_empty() {
                    let class = "text-xs text-fg-muted w-full";
                    page.text(&format!("{name}note-{n}"), note, class);
                }
            },
        );
    };
    field("title", tr!("Title"), "", vec![flag("autofocus")]);
    let several = |rows: &str| vec![flag("multiline"), val("rows", rows)];
    field("text", tr!("Description"), "", several("5"));
    let mut details = several("8");
    details.push(val("spelling", "off"));
    details.push(val("text-class", "font-mono text-xs"));
    let note = tr!("Included in the report. You can change or delete anything here.");
    field("details", tr!("Details"), note, details);
}

/// What a description should have in it
fn placeholder(kind: Kind) -> &'static str {
    match kind {
        Kind::Crash => tr!("What you were doing when it happened"),
        Kind::Problem => tr!("What you did, what you expected, and what happened instead"),
        Kind::Suggestion => tr!("What you want to do, and what could be better"),
    }
}

impl Drawn {
    /// `apps` are the options of what it can be about.
    pub fn update(&mut self, n: u32, form: &Form, apps: &str, page: &mut Page) {
        let id = |name: &str| format!("{name}-{n}");
        if form.kind != Kind::Crash {
            let kind = match form.kind {
                Kind::Suggestion => "suggestion",
                Kind::Problem | Kind::Crash => "problem",
            };
            let kinds = format!(
                "problem={}\nsuggestion={}",
                tr!("Problem"),
                tr!("Suggestion")
            );
            self.patch("select", "kind", n, choice(&kinds, kind), page);
            let apps = form::with_own(apps, &form.app, || form.name.clone());
            self.patch("select", "about", n, choice(&apps, &form.app), page);
        }
        // Only what we have put there. What someone types is there already.
        let title = vec![val("value", form.title.given.as_str())];
        self.patch("text-field", "title", n, title, page);
        let text = vec![val("placeholder", placeholder(form.kind))];
        self.patch("text-field", "text", n, text, page);
        let waiting = if form.is_waiting() {
            tr!("Collecting details…")
        } else {
            ""
        };
        let details = vec![
            val("value", form.details.given.as_str()),
            val("placeholder", waiting),
        ];
        self.patch("text-field", "details", n, details, page);
        let head = (form.kind == Kind::Crash).then(|| head(n, form));
        self.head
            .update(&id("head"), head.into_iter().collect(), page);
        self.picture
            .update(&id("picture"), vec![picture(n, form)], page);
        self.foot.update(&id("foot"), foot(n, form), page);
    }

    fn patch(&mut self, kind: &str, name: &'static str, n: u32, props: Vec<Prop>, page: &mut Page) {
        if self.props.get(name) != Some(&props) {
            page.patch(kind, &format!("{name}-{n}"), &props);
            self.props.insert(name, props);
        }
    }
}

fn choice(options: &str, value: &str) -> Vec<Prop> {
    vec![val("options", options), val("value", value)]
}

/// What has crashed
fn head(n: u32, form: &Form) -> Part {
    let icon = match form.app.as_str() {
        "" => TROUBLE.to_owned(),
        app => format!("app:{app} {TROUBLE}"),
    };
    let title = match form.is_service {
        true => tr!("The service “{name}” quit unexpectedly", name = form.name),
        false => tr!("“{app}” quit unexpectedly", app = form.name),
    };
    Part::new("view", format!("crash-{n}"), |id, page| {
        page.view(id, "w-full flex flex-row items-center gap-3", |page| {
            let props = [
                val("name", icon),
                val("size", "48"),
                val("class", "shrink-0"),
            ];
            page.put("icon", &format!("crashicon-{n}"), &props);
            let class = "flex-1 min-w-0 flex flex-col gap-0.5";
            page.view(&format!("crashtext-{n}"), class, |page| {
                let class = "text-base font-semibold text-fg w-full";
                page.text(&format!("crashtitle-{n}"), &title, class);
                let text = tr!("Describe what happened to help fix this problem.");
                page.text(
                    &format!("crashnote-{n}"),
                    text,
                    "text-sm text-fg-muted w-full",
                );
            });
        });
    })
}

fn picture(n: u32, form: &Form) -> Part {
    let note = tr!("Included only if you save the report to a file");
    Part::new("form-group", format!("picturecard-{n}"), |id, page| {
        form::card(id, "", page, |page| {
            let row = format!("shot-{n}");
            let Some(path) = &form.picture else {
                form::row(&row, tr!("Screenshot"), note, page, |page| {
                    page.put("button", &row, &[val("label", tr!("Add…"))]);
                });
                return;
            };
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            form::row(&row, &shorten(&name, 40), note, page, |page| {
                let props = [val("path", path.to_string_lossy()), val("size", "40")];
                page.put("thumbnail", &format!("shotpicture-{n}"), &props);
                form::remove_as(
                    &format!("unshot-{n}"),
                    tr!("Remove Screenshot"),
                    false,
                    page,
                );
            });
        });
    })
}

/// What is going on, and the buttons
fn foot(n: u32, form: &Form) -> Vec<Part> {
    let excess = form.report().excess();
    let note = match excess {
        _ if !form.note.is_empty() => form.note.clone(),
        Some(count) => trn!(
            "This report is too long for GitHub. Shorten it by about {count} character, or save it to a file.",
            "This report is too long for GitHub. Shorten it by about {count} characters, or save it to a file.",
            count
        ),
        None => tr!("Nothing is sent until you confirm.").to_owned(),
    };
    let button = |name: &str, label: &str, more: Vec<Prop>, page: &mut Page| {
        let mut props = vec![val("label", label), val("class", "shrink-0")];
        props.extend(more);
        page.put("button", &format!("{name}-{n}"), &props);
    };
    let can_report = excess.is_none() && form.has_title();
    vec![
        Part::new("text", format!("note-{n}"), |id, page| {
            page.text(id, &note, "text-xs text-fg-muted w-full");
        }),
        Part::new("view", format!("buttons-{n}"), |id, page| {
            let class = "w-full flex flex-row flex-wrap items-center gap-2";
            page.view(id, class, |page| {
                if form.can_reopen() {
                    let mut props = Vec::new();
                    flag_if(&mut props, "disabled", form.is_reopened);
                    // Translators: A button that opens the app again that has crashed
                    button("reopen", tr!("Reopen"), props, page);
                }
                page.view(&format!("between-{n}"), "flex-1", |_| ());
                let mut props = Vec::new();
                flag_if(&mut props, "disabled", !form.has_title());
                button("save", tr!("Save to File…"), props, page);
                let mut props = vec![val("variant", "primary")];
                flag_if(&mut props, "disabled", !can_report);
                button("report", tr!("Report on GitHub"), props, page);
            });
        }),
    ]
}
