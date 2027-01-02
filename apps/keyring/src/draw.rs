//! What the window looks like.

use std::time::Instant;

use byo::Prop;
use byo_kit::empty::Empty;
use byo_kit::letters;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, flag_if};
use byo_kit::share;
use byo_kit::split::{self, Panes, Route};
use byo_kit::titles;
use byo_kit::{tr, tr_later, trc, trc_later};

use super::{APP, Details, Entry, Form, Keyring, Vault};

/// Narrower windows have either the list or what is in one.
pub const NARROW: f64 = 620.0;

/// The menu bar, as in Files: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
/// Only that is shared.
pub const SHARE: &str = tr_later!("Share Website…");
const NEW: &str = "sf:plus fd:list-add";
const LINE: Item = ("-", "", "");
pub const MENUS: [(&str, &[Item]); 3] = [
    (
        trc_later!("menu", "File"),
        &[
            ("new", tr_later!("New Password"), "Ctrl+N"),
            LINE,
            ("vault", tr_later!("New Vault…"), ""),
            ("add", tr_later!("Open KeePass File…"), "Ctrl+O"),
            ("import", tr_later!("Import Passwords…"), ""),
            LINE,
            ("share", SHARE, ""),
            LINE,
            ("password", tr_later!("Change Vault Password…"), ""),
            // Translators: The verb, such as on a button
            ("lock", tr_later!("Lock"), "Ctrl+L"),
            LINE,
            ("settings", tr_later!("Settings…"), "Ctrl+,"),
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
            ("edit", tr_later!("Edit"), "Ctrl+E"),
            ("save", tr_later!("Save"), "Ctrl+S"),
            LINE,
            ("copy-username", tr_later!("Copy User Name"), "Ctrl+B"),
            ("copy-password", tr_later!("Copy Password"), "Ctrl+C"),
            ("copy-code", tr_later!("Copy Code"), "Ctrl+T"),
            ("open", tr_later!("Open Website"), "Ctrl+U"),
            LINE,
            ("delete", tr_later!("Delete"), ""),
            LINE,
            ("find", tr_later!("Find…"), "Ctrl+F"),
        ],
    ),
    (
        trc_later!("menu", "View"),
        &[("toolbar", tr_later!("Customize Toolbar…"), "")],
    ),
];

const COLORS: [&str; 8] = [
    "#3478f6", "#12a5b8", "#34a853", "#c08a1e", "#e8833a", "#e5484d", "#e0569b", "#a259d9",
];

const CARD: &str = "w-full flex-col rounded-xl border border-line-faint bg-raised overflow-clip";
const ROW: &str = "w-full flex-row items-center gap-3 px-4 py-2";
const LABEL: &str = "text-xs text-fg-muted";
const VALUE: &str = "text-sm text-fg";

pub fn window(page: &mut Page) {
    let window = [
        val("title", tr!("Passwords")),
        val("app-id", APP),
        val("width", "900"),
        val("height", "600"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
        val("min-width", "380"),
        val("min-height", "360"),
    ];
    let body = byo_kit::page::window("row", "keydown,resize");
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |page| {
            let side = |page: &mut Page| {
                let new = ["do-new-bar", NEW, tr!("New Password")];
                split::phone_bar_and(page, "w", tr!("Passwords"), new);
                page.view("side-top", split::ABOVE_LIST, |_| ());
                let list = [
                    val("count", "0"),
                    val("item-height", "52"),
                    val("class", "w-full flex-1 min-h-0 px-sidebar"),
                ];
                let around = [
                    val("class", "w-full flex-1 min-h-0 flex-col"),
                    val("events", "pointerdown"),
                ];
                page.put_with("view", "list-box", &around, |page| {
                    page.put("list-view", "list", &list);
                });
            };
            // Which passwords someone looks at is nothing for addresses, which are kept.
            split::split_at(page, APP, 280, Route::Private, side, |page| {
                page.view("right", "w-full flex-1 min-h-0 flex-col", |page| {
                    let class = "w-full h-safe-top-or-toolbar px-safe-top-or-toolbar shrink-0";
                    let bar = [val("name", APP), val("window", "w"), val("class", class)];
                    page.put("toolbar", "bar-top", &bar);
                    let stage = [val("class", "w-full flex-1 min-h-0"), val("events", "none")];
                    page.put("scroll-view", "stage", &stage);
                });
            });
        });
    });
    page.put("menu", "bar", &[val("window", "w")]);
}

pub fn all(keyring: &mut Keyring, page: &mut Page) {
    let is_locked = keyring.is_locked();
    let has_one = keyring.chosen.is_some() || keyring.form.is_some();
    let is_narrow = keyring.is_narrow();
    let has_side = !is_locked && (!is_narrow || !has_one);
    let panes = Panes::of(has_side, is_locked || !is_narrow || has_one);
    split::show(page, panes);
    split::allow_back(page, !is_locked && keyring.form.is_none());
    let path = titles::path(keyring.current().and_then(Vault::file));
    page.patch("app-window", "w", &[path]);
    let bar = split::with_toggle(bar(keyring), panes);
    keyring.bar.update_in("toolbar", "bar-top", bar, page);
    let side = side(keyring);
    keyring.side.update("side-top", side, page);
    list(keyring, page);
    let (name, rows) = stage(keyring);
    if !keyring.stage.has(name) {
        keyring.rows.clear();
    }
    let place = Part::new("view", name, |id, page| {
        let class = match id {
            "empty" => "w-full h-full flex-col",
            _ => "w-full max-w-2xl mx-auto self-start flex-col gap-3 px-6 pt-1 pb-safe-or-6",
        };
        page.view(id, class, |_| ());
    });
    keyring
        .stage
        .update_in("scroll-view", "stage", vec![place], page);
    keyring.rows.update(name, rows, page);
    let menus = menus(keyring);
    keyring.titles.update_in("menu", "bar", menus, page);
}

fn button(name: &str, label: &str, variant: &str, is_disabled: bool) -> Part {
    let mut props = vec![val("label", label), val("variant", variant)];
    flag_if(&mut props, "disabled", is_disabled);
    Part::new("button", format!("do-{name}"), |id, page| {
        page.put("button", id, &props);
    })
}

fn bar(keyring: &Keyring) -> Vec<Part> {
    let icon = |name: &str, icon: &str, label: &str, is_disabled: bool| {
        let mut props = vec![val("name", name), val("label", label), val("icon", icon)];
        flag_if(&mut props, "disabled", is_disabled);
        Part::new("button", format!("do-{name}"), |id, page| {
            page.put("button", id, &props);
        })
    };
    let vault = keyring.current();
    let label = vault.map_or("", |v| &v.label);
    let title = titles::item("w", vault.and_then(Vault::file), label, "");
    let is_locked = keyring.is_locked();
    let mut all = Vec::new();
    if keyring.is_narrow() && keyring.chosen.is_some() && keyring.form.is_none() {
        all.push(icon(
            "back",
            "sf:chevron.left fd:go-previous",
            tr!("Back"),
            false,
        ));
    }
    all.push(title);
    if keyring.form.is_some() {
        // They are below, too, but not everyone wants to scroll there.
        all.push(button("cancel", tr!("Cancel"), "default", false));
        all.push(button("save", tr!("Save"), "primary", false));
        return all;
    }
    let is_removed = keyring.details.as_ref().is_some_and(|d| d.is_removed);
    let has_one = keyring.details.is_some();
    all.push(icon(
        "edit",
        "sf:pencil fd:document-edit",
        tr!("Edit"),
        !has_one || is_removed,
    ));
    all.push(icon(
        "delete",
        "sf:trash fd:edit-delete",
        tr!("Delete"),
        !has_one,
    ));
    all.push(share::button("do-share", keyring.website().is_some()));
    all.push(icon(
        "lock",
        "sf:lock fd:system-lock-screen",
        // Translators: The verb, such as on a button
        tr!("Lock"),
        is_locked,
    ));
    all.push(icon("new", NEW, tr!("New Password"), is_locked));
    all
}

fn select(id: &str, options: &str, value: &str, page: &mut Page) {
    let props = [
        val("options", options),
        val("value", value),
        val("class", "w-full"),
    ];
    page.put("select", id, &props);
}

fn side(keyring: &Keyring) -> Vec<Part> {
    let find = Part::new("text-field", "find", |id, page| {
        let props = [
            val("placeholder", tr!("Search")),
            val("purpose", "search"),
            val("spelling", "off"),
            val("events", "input"),
            val("variant", "bubble"),
            val("class", "w-full"),
        ];
        page.put("text-field", id, &props);
    });
    let mut options = [
        // Translators: All passwords
        ("all", tr!("All")),
        ("\ncodes", tr!("With codes")),
        ("\nissues", tr!("Weak or reused")),
    ]
    .map(|(name, label)| format!("{name}={label}"))
    .concat();
    for group in &keyring.groups {
        // A line for each, and what is before the first = is the value.
        let label = group.replace('/', " › ");
        if !group.contains('=') {
            options += &format!("\nin {group}={label}");
        }
    }
    options += &format!("\nremoved={}", tr!("Deleted"));
    let filter = Part::new("select", "filter", |id, page| {
        select(id, &options, &keyring.filter, page);
    });
    let mut all = vec![split::search_row(find), filter];
    if keyring.vaults.len() > 1 {
        all.insert(1, vaults(keyring));
    }
    if keyring.is_narrow() {
        let props = [
            val("label", tr!("New Password")),
            val("class", "phone:hidden"),
        ];
        all.push(Part::new("button", "do-new-too", |id, page| {
            page.put("button", id, &props);
        }));
    }
    all
}

/// Which file
fn vaults(keyring: &Keyring) -> Part {
    let line = |v: &super::Vault| format!("{}={}", v.id, v.label.replace('\n', " "));
    let options: Vec<_> = keyring.vaults.iter().map(line).collect();
    Part::new("select", "vaults", |id, page| {
        select(id, &options.join("\n"), &keyring.vault, page);
    })
}

/// The first letter, in a color that stays the same
fn badge(id: &str, title: &str, size: &str, page: &mut Page) {
    let sum = title
        .bytes()
        .fold(7u32, |sum, b| sum.wrapping_mul(31) + u32::from(b));
    let color = COLORS[(sum >> 3) as usize % COLORS.len()];
    let letter = title.chars().find(|c| c.is_alphanumeric());
    let letter = letter.map_or("•".to_owned(), |c| c.to_uppercase().collect());
    let (view, look) = match size {
        "lg" => ("w-14 h-14 rounded-2xl", "text-2xl font-semibold text-white"),
        _ => ("w-8 h-8 rounded-lg", "text-sm font-semibold text-white"),
    };
    let props = [
        val(
            "class",
            format!("{view} shrink-0 flex-row items-center justify-center"),
        ),
        val("background-color", color),
    ];
    page.put_with("view", id, &props, |page| {
        page.text(&format!("{id}-t"), &letter, look);
    });
}

fn title_of(entry: &Entry) -> &str {
    match (&*entry.title, &*entry.url, &*entry.username) {
        ("", "", "") => tr!("Untitled"),
        ("", "", name) => name,
        ("", url, _) => url,
        (title, ..) => title,
    }
}

fn list(keyring: &mut Keyring, page: &mut Page) {
    let shown = keyring.shown();
    let at = shown
        .iter()
        .position(|e| Some(&e.id) == keyring.chosen.as_ref());
    let props = [
        val("count", shown.len().to_string()),
        val("selected", at.map_or(String::new(), |i| i.to_string())),
        match keyring.text.is_empty() {
            true => letters::sections(shown.iter().map(|e| title_of(e))),
            false => letters::none(),
        },
    ];
    let range = keyring.range.0.min(shown.len())..keyring.range.1.min(shown.len());
    let items = range.map(|i| {
        let entry = shown[i];
        Part::new("list-item", format!("item-{i}"), |id, page| {
            let class = "w-full h-full flex-row items-center px-side-item gap-2.5";
            let props = [val("index", i.to_string()), val("class", class)];
            page.put_with("list-item", id, &props, |page| {
                badge(&format!("{id}-badge"), title_of(entry), "sm", page);
                page.view(&format!("{id}-text"), "flex-1 min-w-0 flex-col", |page| {
                    let class = "text-sm font-medium text-fg truncate w-full";
                    page.text(&format!("{id}-title"), title_of(entry), class);
                    let class = "text-xs text-fg-muted truncate w-full";
                    page.text(&format!("{id}-name"), &entry.username, class);
                });
                if !entry.issue.is_empty() {
                    let icon = [
                        val("name", "sf:exclamationmark.triangle fd:dialog-warning"),
                        val("size", "16"),
                        val("class", "shrink-0 opacity-70"),
                    ];
                    page.put("icon", &format!("{id}-issue"), &icon);
                }
            });
        })
    });
    let items = items.collect();
    page.patch("list-view", "list", &props);
    keyring.items.update_in("list-view", "list", items, page);
}

/// What is next to the list, and the view that it is in
fn stage(keyring: &Keyring) -> (&'static str, Vec<Part>) {
    if let Some(form) = &keyring.form {
        return ("form", form_rows(form, keyring));
    }
    if let Some(details) = keyring.details.as_ref().filter(|_| !keyring.is_locked()) {
        return ("details", details_rows(details, keyring));
    }
    ("empty", empty(keyring))
}

fn empty(keyring: &Keyring) -> Vec<Part> {
    if keyring.service.is_none() {
        return Vec::new();
    }
    let key = "sf:key.fill fd:dialog-password";
    let empty = match keyring.current() {
        None => Empty::new(tr!("Keep your passwords in one place"))
            .icon(key)
            .note(tr!(
                "Your passwords are kept in an encrypted file on this computer that only you can \
                 unlock. Other apps that support KeePass files can use it, too."
            ))
            .button("do-vault", tr!("Create Vault"), "primary")
            .button("do-add", tr!("Open Existing File…"), ""),
        Some(vault) if vault.is_locked => Empty::new(tr!("“{name}” is locked", name = vault.label))
            .icon("sf:lock.fill fd:dialog-password")
            .button("do-unlock", tr!("Unlock"), "primary"),
        Some(_) if keyring.entries.is_empty() && keyring.text.is_empty() => {
            Empty::new(tr!("No Passwords"))
                .icon(key)
                .button("page-new", tr!("New Password"), "primary")
                .button("do-import", tr!("Import Passwords…"), "ghost")
        }
        Some(_) => Empty::new(tr!("No Password Selected")),
    };
    vec![empty.part("nothing")]
}

/// Digits and symbols look different, so that nobody mistakes them for letters.
fn spans(secret: &str) -> String {
    let mut spans: Vec<(usize, usize, &str)> = Vec::new();
    for (i, c) in secret.char_indices() {
        let class = match c {
            '0'..='9' => "text-accent",
            c if c.is_alphabetic() => continue,
            _ => "text-danger",
        };
        let end = i + c.len_utf8();
        match spans.last_mut() {
            Some(last) if last.1 == i && last.2 == class => last.1 = end,
            _ => spans.push((i, end, class)),
        }
    }
    let show = |(from, to, class): &(usize, usize, &str)| format!("{from}-{to} {class}");
    spans.iter().map(show).collect::<Vec<_>>().join(", ")
}

/// A name and a value, and what one can do with it. The buttons have names, labels and what they are for.
fn row(id: String, label: &str, value: &str, spans: &str, buttons: &[(String, &str)]) -> Part {
    Part::new("view", id, |id, page| {
        page.view(id, ROW, |page| {
            page.view(
                &format!("{id}-box"),
                "flex-1 min-w-0 flex-col gap-0.5",
                |page| {
                    page.text(&format!("{id}-label"), label, LABEL);
                    let mut props = vec![
                        val("content", value),
                        val("class", format!("{VALUE} w-full break-words")),
                    ];
                    props.extend((!spans.is_empty()).then(|| val("spans", spans)));
                    page.put("text", &format!("{id}-value"), &props);
                },
            );
            for (name, label) in buttons {
                let props = [
                    val("label", *label),
                    val("size", "sm"),
                    val("variant", "ghost"),
                ];
                page.put("button", name, &props);
            }
        });
    })
}

/// The same with a link, if it is an address that a browser can open
fn website_row(url: String, (copy, label): (String, &'static str)) -> Part {
    Part::new("view", "row-url", |id, page| {
        page.view(id, ROW, |page| {
            let class = "flex-1 min-w-0 flex-col items-start gap-0.5";
            page.view("row-url-box", class, |page| {
                page.text("row-url-label", tr!("Website"), LABEL);
                let props = [
                    val("label", &*url),
                    val("url", &*url),
                    val("size", "sm"),
                    val("class", "max-w-full"),
                ];
                page.put("hyperlink", "do-open", &props);
            });
            let props = [
                val("label", label),
                val("size", "sm"),
                val("variant", "ghost"),
            ];
            page.put("button", &copy, &props);
        });
    })
}

fn details_rows(details: &Details, keyring: &Keyring) -> Vec<Part> {
    let entry = &details.entry;
    let head = Part::new("view", "head", |id, page| {
        page.view(id, "w-full flex-row items-center gap-4 py-2", |page| {
            badge("head-badge", title_of(entry), "lg", page);
            page.view("head-text", "flex-1 min-w-0 flex-col", |page| {
                let class = "text-xl font-semibold text-fg truncate w-full";
                page.text("head-title", title_of(entry), class);
                let group = entry.group.replace('/', " › ");
                let note = match details.is_removed {
                    true => tr!("Deleted"),
                    false => &group,
                };
                if !note.is_empty() {
                    page.text("head-note", note, "text-sm text-fg-muted truncate w-full");
                }
            });
        });
    });
    let mut all = vec![head];
    let issue = match &*entry.issue {
        "weak" => {
            tr!(
                "This password is easy to guess. Change it on the website or in the app, then update it here."
            )
        }
        "reused" => {
            tr!(
                "You also use this password elsewhere. If someone finds it out, all of these accounts are at risk."
            )
        }
        _ => "",
    };
    if !issue.is_empty() {
        all.push(Part::new("view", "issue", |id, page| {
            let class = "w-full flex-row items-center gap-3 px-4 py-3 rounded-xl bg-warning/15";
            page.view(id, class, |page| {
                let icon = [
                    val("name", "sf:exclamationmark.triangle fd:dialog-warning"),
                    val("size", "20"),
                    val("class", "shrink-0"),
                ];
                page.put("icon", "issue-icon", &icon);
                page.text("issue-text", issue, "text-sm text-fg flex-1 min-w-0");
            });
        }));
    }
    let is_copied = |field: &str| keyring.copied.as_ref().is_some_and(|c| c.0 == field);
    let copy = |name: &str, field: &str| {
        let label = if is_copied(field) {
            tr!("Copied")
        } else {
            tr!("Copy")
        };
        (format!("copy-{name}"), label)
    };
    // The name in the ID, that of the field, its label, and what it is if it isn't secret
    let secret = |name: &str, field: &str, label: &str| {
        let seen = keyring.seen.get(field);
        let look = seen.map_or(String::new(), |s| spans(s));
        let show = if seen.is_some() {
            // Translators: The button that hides a password that is shown
            tr!("Hide")
        } else {
            tr!("Show")
        };
        let value = seen.map_or("••••••••••", |s| s.as_str());
        let buttons = [(format!("show-{name}"), show), copy(name, field)];
        row(format!("row-{name}"), label, value, &look, &buttons)
    };
    let open = |name: &str, field: &str, label: &str, value: &str| {
        let buttons = [copy(name, field)];
        row(format!("row-{name}"), label, value, "", &buttons)
    };
    let mut rows = Vec::new();
    if !entry.username.is_empty() {
        rows.push(open(
            "username",
            "username",
            tr!("User name"),
            &entry.username,
        ));
    }
    if details.has_password {
        rows.push(secret("password", "password", tr!("Password")));
    }
    if entry.has_code {
        rows.push(code_row(keyring, copy("code", "code")));
    }
    if !entry.url.is_empty() {
        let (url, copy) = (entry.url.clone(), copy("url", "url"));
        rows.push(match keyring.website().is_some() {
            true => website_row(url, copy),
            false => row("row-url".into(), tr!("Website"), &url, "", &[copy]),
        });
    }
    for (i, (name, value)) in details.fields.iter().enumerate() {
        rows.push(match value {
            Some(value) => open(&i.to_string(), name, name, value),
            None => secret(&i.to_string(), name, name),
        });
    }
    if !details.notes.is_empty() {
        rows.push(row(
            "row-notes".into(),
            trc!("remarks", "Notes"),
            &details.notes,
            "",
            &[],
        ));
    }
    if !rows.is_empty() {
        all.push(card("card", rows));
    }
    if keyring.copied.is_some() {
        let note = tr!("You can paste it for 30 seconds.");
        all.push(Part::new("text", "hint", |id, page| {
            page.text(id, note, "text-xs text-fg-muted px-4");
        }));
    }
    let time = details.modified.parse::<jiff::civil::DateTime>();
    if let Ok(time) = time {
        let text = tr!(
            "Changed on {time}",
            time = byo_kit::formats::time(time, "%-d %B %Y at %H:%M")
        );
        all.push(Part::new("text", "changed", |id, page| {
            page.text(id, &text, "text-xs text-fg-faint px-4");
        }));
    }
    all
}

/// Rows with lines between them
fn card(id: &'static str, rows: Vec<Part>) -> Part {
    Part::new("view", id, |id, page| {
        page.view(id, CARD, |page| {
            for (i, row) in rows.into_iter().enumerate() {
                if i > 0 {
                    let class = "w-full h-px bg-line shrink-0";
                    page.view(&format!("{id}-line-{i}"), class, |_| ());
                }
                row.draw(page);
            }
        });
    })
}

fn code_row(keyring: &Keyring, copy: (String, &str)) -> Part {
    let (text, left, period) = keyring.code.as_ref().map_or_else(
        || ("…".to_owned(), 0.0, 1.0),
        |code| {
            let left = code.until.saturating_duration_since(Instant::now());
            // 123 456 is easier to read than 123456.
            let half = code.text.len().div_ceil(2);
            let (a, b) = code.text.split_at_checked(half).unwrap_or((&code.text, ""));
            (
                format!("{a} {b}"),
                left.as_secs_f64().ceil(),
                code.period as f64,
            )
        },
    );
    Part::new("view", "row-code", |id, page| {
        page.view(id, ROW, |page| {
            page.view("code-box", "flex-1 min-w-0 flex-col gap-0.5", |page| {
                // Translators: A one-time code to sign in
                page.text("code-label", trc!("one-time code", "Code"), LABEL);
                page.text("code-value", &text, "text-xl font-medium text-fg");
            });
            page.view("code-time", "w-20 flex-col items-end gap-1", |page| {
                let class = if left <= 5.0 {
                    "text-danger"
                } else {
                    "text-fg-muted"
                };
                page.text(
                    "code-left",
                    // Translators: Seconds that are left
                    &tr!("{count} s", count = left),
                    &format!("text-xs {class}"),
                );
                let class = "w-full h-1 rounded-full bg-control overflow-clip";
                page.view("code-track", class, |page| {
                    let props = [
                        val("class", "h-full rounded-full bg-accent"),
                        val("width", format!("{:.1}%", 100.0 * left / period)),
                    ];
                    page.put("view", "code-bar", &props);
                });
            });
            let props = [
                val("label", copy.1),
                val("size", "sm"),
                val("variant", "ghost"),
            ];
            page.put("button", &copy.0, &props);
        });
    })
}

fn form_rows(form: &Form, keyring: &Keyring) -> Vec<Part> {
    let title = match form.id {
        Some(_) => tr!("Edit Password"),
        None => tr!("New Password"),
    };
    let head = Part::new("text", "form-head", |id, page| {
        page.text(id, title, "text-xl font-semibold text-fg py-2");
    });
    let is_waiting = form.missing > 0;
    let field = |name: &'static str, label: &str, hint: &str, more: &[Prop]| {
        let mut props = vec![
            val("value", form.values[name].0.as_str()),
            val("placeholder", hint),
            val("spelling", "off"),
            val("events", "input,change"),
            val("class", "flex-1 min-w-0"),
        ];
        props.extend_from_slice(more);
        flag_if(&mut props, "disabled", is_waiting);
        Part::new("view", format!("form-{name}"), |id, page| {
            page.view(id, "w-full flex-row items-center gap-3", |page| {
                page.text(
                    &format!("{id}-label"),
                    label,
                    "text-sm text-fg-muted w-24 shrink-0",
                );
                page.put("text-field", &format!("in-{name}"), &props);
                if name == "password" {
                    // Translators: The button that makes a random password
                    let props = [val("label", tr!("Generate")), val("variant", "default")];
                    page.put("button", "do-generate", &props);
                }
            });
        })
    };
    let groups = match keyring.groups.first() {
        Some(group) => tr!("For example, {group}", group),
        None => tr!("For example, Work").to_owned(),
    };
    let long = [flag("multiline"), flag("grow"), val("rows", "3")];
    let mut all = vec![
        head,
        field("title", tr!("Title"), tr!("Website or app"), &[]),
        field("username", tr!("User name"), tr!("Or email address"), &[]),
        field("password", tr!("Password"), "", &[]),
        field("url", tr!("Website"), "https://", &[]),
        field(
            "otp",
            tr!("Setup key"),
            tr!("Shown by the website with its QR code"),
            &[],
        ),
        field("group", tr!("Group"), &groups, &[]),
        field("notes", trc!("remarks", "Notes"), "", &long),
    ];
    for (i, extra) in form.extras.iter().enumerate().filter(|(_, e)| !e.is_gone) {
        let name = [
            val("value", extra.old.as_deref().unwrap_or_default()),
            val("placeholder", tr!("Name")),
            val("spelling", "off"),
            val("events", "input,change"),
            val("class", "w-36 shrink-0"),
        ];
        let mut value = vec![
            val("value", extra.shown.as_str()),
            val(
                "placeholder",
                if extra.is_secret {
                    // Translators: A placeholder in a field for a value that is hidden, such as a PIN
                    tr!("Secret")
                } else {
                    tr!("Value")
                },
            ),
            val("spelling", "off"),
            val("events", "input,change"),
            val("class", "flex-1 min-w-0"),
        ];
        flag_if(&mut value, "disabled", is_waiting);
        all.push(Part::new("view", format!("extra-{i}"), |id, page| {
            page.view(id, "w-full flex-row items-center gap-3", |page| {
                page.put("text-field", &format!("xname-{i}"), &name);
                page.put("text-field", &format!("xval-{i}"), &value);
                let props = [val("label", tr!("Remove")), val("variant", "ghost")];
                page.put("button", &format!("xdel-{i}"), &props);
            });
        }));
    }
    all.push(Part::new("view", "form-more", |id, page| {
        page.view(id, "w-full flex-row gap-2 pt-1", |page| {
            for (name, label) in [
                ("field", tr!("Add Field")),
                ("secret-field", tr!("Add Secret Field")),
            ] {
                let props = [
                    val("label", label),
                    val("size", "sm"),
                    val("variant", "ghost"),
                ];
                page.put("button", &format!("do-{name}"), &props);
            }
        });
    }));
    all
}

fn menus(keyring: &Keyring) -> Vec<Part> {
    let details = keyring.details.as_ref();
    let is_locked = keyring.is_locked();
    let is_possible = |name: &str| match name {
        "new" | "lock" | "password" | "import" => !is_locked,
        "save" => keyring.form.is_some(),
        "edit" => details.is_some_and(|d| !d.is_removed) && keyring.form.is_none(),
        "delete" => details.is_some(),
        "undo" => !keyring.undo.is_empty() && keyring.form.is_none(),
        "redo" => !keyring.redo.is_empty() && keyring.form.is_none(),
        "share" => keyring.website().is_some(),
        "copy-username" => details.is_some_and(|d| !d.entry.username.is_empty()),
        "copy-password" => details.is_some_and(|d| d.has_password),
        "copy-code" => details.is_some_and(|d| d.entry.has_code),
        "open" => details.is_some_and(|d| !d.entry.url.is_empty()),
        _ => true,
    };
    byo_kit::menus::draw(byo_kit::here!(), &MENUS, |item| {
        let name = item.name;
        item.label = match (name, is_possible(name)) {
            ("undo", true) => tr!("Undo Delete"),
            ("redo", true) => tr!("Redo Delete"),
            _ => item.label,
        };
        item.standard = match name {
            "copy-password" => "copy",
            name => name,
        };
        item.disable(!is_possible(name));
    })
}
