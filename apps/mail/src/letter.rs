//! What the windows for writing look like.

use byo::Prop;
use byo_kit::formats;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts, flag_if, shorten};
use byo_kit::{tr, tr_later, trc_later};

use super::compose::{Composer, FIELDS};
use super::draw::{Item, LINE, icon};
use super::{APP, Account};

/// How high a row with a field is, in pixels
const ROW: usize = 34;

/// What is above the first one
const ABOVE: usize = 6;

pub const MENUS: [(&str, &[Item]); 2] = [
    (
        trc_later!("menu", "File"),
        &[
            ("send", tr_later!("Send"), "Ctrl+Enter"),
            ("keep", tr_later!("Save Draft"), "Ctrl+S"),
            ("attach", tr_later!("Attach Files…"), "Ctrl+Shift+A"),
            LINE,
            ("discard", tr_later!("Delete Draft"), ""),
            ("close", tr_later!("Close"), "Ctrl+W"),
        ],
    ),
    (
        trc_later!("menu", "Format"),
        &[
            ("rich", tr_later!("Rich Text"), "Ctrl+Shift+T"),
            LINE,
            ("bold", tr_later!("Bold"), "Ctrl+B"),
            ("italic", tr_later!("Italic"), "Ctrl+I"),
            ("underline", tr_later!("Underline"), "Ctrl+U"),
            LINE,
            ("bullets", tr_later!("Bulleted List"), ""),
            ("numbers", tr_later!("Numbered List"), ""),
            // Translators: A paragraph style for text that someone else has written
            ("quote", tr_later!("Quote"), ""),
            LINE,
            ("link", tr_later!("Add Link…"), "Ctrl+K"),
            ("unlink", tr_later!("Remove Link"), ""),
            LINE,
            ("copies", tr_later!("Show Cc and Bcc"), ""),
        ],
    ),
];

/// What a window got last
#[derive(Default)]
pub struct Drawn {
    bar: Parts,
    form: Parts,
    over: Parts,
    titles: Parts,
    title: String,
}

pub fn window(c: &Composer, page: &mut Page) {
    let id = c.name("");
    let window = [
        val("title", title(c)),
        val("app-id", APP),
        val("width", "680"),
        val("height", "600"),
        val("min-width", "360"),
        val("min-height", "360"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
    ];
    let class = byo_kit::page::WINDOW;
    // Files can be dropped anywhere.
    let body = [val("class", class), val("events", "keydown,dragover")];
    let rest = [
        val("class", "relative w-full flex-1 min-h-0 flex-col"),
        val("safe-area", "0 inherit inherit"),
        val("safe-corners", "0 0 inherit inherit"),
    ];
    page.put_with("app-window", &id, &window, |page| {
        page.put_with("view", &c.name("body"), &body, |page| {
            let class =
                "w-full h-safe-top-or-toolbar px-safe-top-or-toolbar shrink-0 border-b border-line-faint";
            let bar = [
                val("name", format!("{APP}.Compose")),
                val("window", &*id),
                val("class", class),
            ];
            page.put("toolbar", &c.name("bar"), &bar);
            page.put_with("view", &c.name("rest"), &rest, |page| {
                page.view(
                    &c.name("form"),
                    "w-full flex-1 min-h-0 flex-col pt-1.5",
                    |_| (),
                );
                page.view(&c.name("over"), "absolute top-0 start-0 end-0 h-0", |_| ());
            });
        });
    });
    page.put("menu", &c.name("menus"), &[val("window", id)]);
}

pub fn title(c: &Composer) -> String {
    match c.subject().trim() {
        "" => tr!("New Message").to_owned(),
        subject => shorten(subject, 80),
    }
}

impl Drawn {
    pub fn update(&mut self, c: &Composer, accounts: &[Account], page: &mut Page) {
        let title = title(c);
        if self.title != title {
            page.patch("app-window", &c.name(""), &[val("title", &*title)]);
            self.title = title;
        }
        self.bar
            .update_in("toolbar", &c.name("bar"), toolbar(c), page);
        self.form.update(&c.name("form"), form(c, accounts), page);
        let mut over = Vec::new();
        over.extend(c.found.as_ref().map(|_| found(c)));
        over.extend(c.link.as_ref().map(|link| link_card(c, link)));
        self.over.update(&c.name("over"), over, page);
        self.titles
            .update_in("menu", &c.name("menus"), titles(c), page);
    }
}

// -- The toolbar ----------------------------------------------------------------

fn tool(c: &Composer, name: &str, sign: &str, label: &str) -> Vec<Prop> {
    let mut props = vec![val("name", name), val("label", label), val("icon", sign)];
    flag_if(&mut props, "disabled", !can(c, name));
    flag_if(&mut props, "selected", is_on(c, name) == Some(true));
    props
}

fn toolbar(c: &Composer) -> Vec<Part> {
    let button = |name: &str, sign: &str, label: &str| {
        let props = tool(c, name, sign, label);
        Part::new("button", c.name(&format!("do-{name}")), |id, page| {
            page.put("button", id, &props);
        })
    };
    let group = |name: &str, label: &str, buttons: &[(&str, &str, &str)]| {
        Part::new("button-group", c.name(name), |id, page| {
            // Its ID has the number of the window in it.
            let props = [val("name", name), val("label", label)];
            page.put_with("button-group", id, &props, |page| {
                for (name, sign, label) in buttons {
                    let props = tool(c, name, sign, label);
                    page.put("button", &c.name(&format!("do-{name}")), &props);
                }
            });
        })
    };
    let mut insert = vec![(
        "attach",
        "sf:paperclip fd:mail-attachment",
        tr!("Attach Files"),
    )];
    if c.is_rich {
        insert.push(("link", "sf:link fd:insert-link", tr!("Add Link")));
    }
    let mut all = vec![
        button("send", "sf:paperplane fd:mail-send", tr!("Send")),
        Part::new("toolbar-space", c.name("space"), |id, page| {
            page.put("toolbar-space", id, &[flag("flexible")]);
        }),
    ];
    if c.is_rich {
        let letters = [
            ("bold", "sf:bold fd:format-text-bold", tr!("Bold")),
            ("italic", "sf:italic fd:format-text-italic", tr!("Italic")),
            (
                "underline",
                "sf:underline fd:format-text-underline",
                tr!("Underline"),
            ),
        ];
        let lists = [
            (
                "bullets",
                "sf:list.bullet fd:view-list-bullet",
                tr!("Bulleted List"),
            ),
            (
                "numbers",
                "sf:list.number fd:view-list-ordered",
                tr!("Numbered List"),
            ),
        ];
        all.push(group("letters", tr!("Text Style"), &letters));
        all.push(group("lists", tr!("Lists"), &lists));
    }
    // Translators: The name of a group of buttons that put something into an email
    all.push(group("insert", tr!("Insert"), &insert));
    all.push(button(
        "rich",
        "sf:textformat fd:preferences-desktop-font",
        tr!("Rich Text"),
    ));
    all
}

// -- The fields -----------------------------------------------------------------

/// Which fields there are now
pub fn rows(c: &Composer) -> impl Iterator<Item = &'static str> {
    FIELDS
        .into_iter()
        .filter(|name| c.has_copies || !matches!(*name, "cc" | "bcc"))
}

fn form(c: &Composer, accounts: &[Account]) -> Vec<Part> {
    let mut all = Vec::new();
    all.extend(rows(c).map(|name| field(c, name)));
    if accounts.len() > 1 {
        all.push(from(c, accounts));
    }
    if !c.files.is_empty() || c.is_attaching {
        all.push(files(c));
    }
    all.push(Part::new("view", c.name("line"), |id, page| {
        page.view(id, "w-full h-px mt-1.5 shrink-0 bg-line-faint", |_| ());
    }));
    if !c.problem.is_empty() {
        all.push(Part::new("view", c.name("problem"), |id, page| {
            let class = "w-full px-4 py-2 shrink-0 flex-row items-center gap-2 bg-raised border-b border-line-faint";
            page.view(id, class, |page| {
                let sign = "sf:exclamationmark.triangle fd:dialog-warning";
                icon(&format!("{id}-sign"), sign, "16", "shrink-0", page);
                page.text(&format!("{id}-text"), &c.problem, "text-sm text-fg flex-1 min-w-0");
            });
        }));
    }
    all.push(body(c));
    all
}

fn row(id: &str, label: &str, page: &mut Page, inside: impl FnOnce(&mut Page)) {
    let class = format!("w-full h-[{ROW}px] px-4 shrink-0 flex-row items-center gap-2");
    page.view(id, &class, |page| {
        let class = "w-14 shrink-0 text-sm text-fg-muted truncate";
        page.text(&format!("{id}-label"), label, class);
        inside(page);
    });
}

fn field(c: &Composer, name: &'static str) -> Part {
    let label = match name {
        // Translators: The people who get an email
        "to" => tr!("To"),
        "cc" => tr!("Cc"),
        "bcc" => tr!("Bcc"),
        // Translators: The subject line of an email
        _ => tr!("Subject"),
    };
    Part::new("view", c.name(&format!("row-{name}")), |id, page| {
        row(id, label, page, |page| {
            let is_first = name == "to" && c.is_new;
            let mut props = vec![
                val("value", c.first(name)),
                val("events", "input,change"),
                val("class", "flex-1 min-w-0"),
            ];
            if name != "subject" {
                props.push(val("spelling", "off"));
            }
            flag_if(&mut props, "autofocus", is_first);
            page.put("text-field", &c.name(name), &props);
            if name == "to" && !c.has_copies {
                let props = [
                    val("label", tr!("Cc, Bcc")),
                    val("variant", "ghost"),
                    val("size", "sm"),
                ];
                page.put("button", &c.name("do-copies"), &props);
            }
        });
    })
}

fn from(c: &Composer, accounts: &[Account]) -> Part {
    Part::new("view", c.name("row-from"), |id, page| {
        // Translators: Who sends an email, in front of the address
        row(id, tr!("From"), page, |page| {
            let option = |a: &Account| format!("{}={} ({})", a.id, a.address, a.label);
            let options: Vec<_> = accounts.iter().map(option).collect();
            let props = [
                val("options", options.join("\n")),
                val("value", &*c.account),
                val("class", "min-w-0"),
            ];
            page.put("select", &c.name("from"), &props);
        });
    })
}

fn files(c: &Composer) -> Part {
    let id = c.name("files");
    Part::new("scroll-view", format!("{id}-scroll"), |_, page| {
        let class = "w-full max-h-32 shrink-0 border-b border-line-faint";
        page.scroll(&id, class, "px-4 py-2 flex-row flex-wrap items-center gap-2", |page| {
            for file in &c.files {
                let id = c.name(&format!("file-{}", file.number));
                let class = "max-w-full flex-row items-center gap-2 ps-2 pe-1 py-1 rounded-card bg-raised \
                             border border-line-faint";
                page.view(&id, class, |page| {
                    let kind = byo_kit::types::by_name(&file.name).unwrap_or("application/octet-stream");
                    let props = [val("type", kind), val("size", "16"), val("class", "shrink-0")];
                    page.put("file-icon", &format!("{id}-icon"), &props);
                    let class = "text-xs text-fg truncate max-w-[220px]";
                    page.text(&format!("{id}-name"), &shorten(&file.name, 60), class);
                    let class = "text-xs text-fg-muted shrink-0 whitespace-nowrap";
                    page.text(&format!("{id}-size"), &formats::bytes(file.size), class);
                    let props = [
                        val("label", tr!("Remove")),
                        val("variant", "ghost"),
                        val("size", "sm"),
                    ];
                    page.put("button", &c.name(&format!("do-detach-{}", file.number)), &props);
                });
            }
            if c.is_attaching {
                page.text(&c.name("busy"), tr!("Attaching…"), "text-xs text-fg-muted");
            }
        });
    })
}

fn body(c: &Composer) -> Part {
    Part::new("text-field", c.body(), |id, page| {
        let mut props = vec![
            flag("multiline"),
            val("variant", "plain"),
            val("value", c.first("text")),
            val("events", "input,format"),
            val(
                "class",
                "w-full flex-1 min-h-0 rounded-b-concentric skin-document",
            ),
        ];
        if c.is_rich {
            let (spans, paragraphs) = c.first_styles();
            props.extend([
                flag("rich"),
                val("spans", spans),
                val("paragraphs", paragraphs),
            ]);
        }
        // The answer goes above what is quoted.
        flag_if(&mut props, "autofocus", !c.is_new);
        page.put("text-field", id, &props);
    })
}

/// People who may be meant by what someone is typing
fn found(c: &Composer) -> Part {
    Part::new("view", c.name("found"), |id, page| {
        let Some(found) = &c.found else { return };
        let (row, around) = match byo_kit::device::is_phone(&c.name("")) {
            true => (44, 26),
            false => (28, 14),
        };
        let at = rows(c).position(|name| name == found.field).unwrap_or(0);
        let props = [
            val("class", "absolute start-20 end-4 flex-col skin-floating"),
            val("top", (ABOVE + (at + 1) * ROW).to_string()),
            val("height", (found.people.len() * row + around).to_string()),
            // The field still has the keyboard.
            flag("focus-over"),
        ];
        page.put_with("view", id, &props, |page| {
            let list = c.name("people");
            let props = [
                val("count", found.people.len().to_string()),
                val("item-height", row.to_string()),
                flag("exact"),
                val("selected", found.at.to_string()),
                val("class", "w-full flex-1 min-h-0"),
            ];
            page.put_with("list-view", &list, &props, |page| {
                for (i, (name, address)) in found.people.iter().enumerate() {
                    let id = c.name(&format!("person-{i}"));
                    let props = [val("index", i.to_string()), val("class", "w-full h-full")];
                    page.put_with("list-item", &id, &props, |page| {
                        // The first one is selected already, so the list wouldn't tell if someone clicks on it.
                        let class = "w-full h-full flex-row items-center gap-2 px-2";
                        let inside = [val("class", class), val("events", "pointerdown")];
                        page.put_with("view", &format!("{id}-in"), &inside, |page| {
                            let class = "text-sm text-fg truncate shrink min-w-0";
                            page.text(&format!("{id}-name"), name, class);
                            let class = "text-xs text-fg-muted truncate flex-1 min-w-0";
                            page.text(&format!("{id}-address"), address, class);
                        });
                    });
                }
            });
        });
    })
}

/// Where the address of a link is written
fn link_card(c: &Composer, link: &str) -> Part {
    Part::new("view", c.name("link-card"), |id, page| {
        let class = "absolute top-2 end-4 w-[320px] flex-col gap-3 p-3 rounded-xl bg-raised \
                     border border-line shadow-lg";
        // The text still knows what is selected then.
        let card = [val("class", class), flag("focus-over")];
        page.put_with("view", id, &card, |page| {
            let props = [
                val("value", link),
                val("placeholder", tr!("Link address")),
                val("spelling", "off"),
                val("events", "input,change"),
                val("class", "w-full"),
            ];
            page.put("text-field", &c.name("link"), &props);
            let row = c.name("link-row");
            page.view(&row, "w-full flex-row justify-end gap-buttons", |page| {
                let all = [
                    ("linkcancel", tr!("Cancel"), "default"),
                    ("linkset", tr!("Add"), "primary"),
                ];
                for (name, label, variant) in all {
                    let props = [
                        val("label", label),
                        val("variant", variant),
                        val("size", "sm"),
                    ];
                    page.put("button", &c.name(&format!("do-{name}")), &props);
                }
            });
        });
    })
}

// -- Menus ----------------------------------------------------------------------

pub fn can(c: &Composer, name: &str) -> bool {
    match name {
        "send" => !c.is_sending && !c.is_attaching,
        "bold" | "italic" | "underline" | "bullets" | "numbers" | "quote" | "link" => c.is_rich,
        "unlink" => c.is_rich && !c.format.link.is_empty(),
        _ => true,
    }
}

fn is_on(c: &Composer, name: &str) -> Option<bool> {
    Some(match name {
        "bold" | "italic" | "underline" => c.format.styles.iter().any(|s| s == name),
        "bullets" => c.format.paragraph == "bullet",
        "numbers" => c.format.paragraph == "number",
        "quote" => c.format.paragraph == "quote",
        "rich" => c.is_rich,
        "copies" => c.has_copies,
        _ => return None,
    })
}

fn titles(c: &Composer) -> Vec<Part> {
    let menus = MENUS.iter().map(|(title, all)| {
        Part::new(
            "menu-item",
            c.name(&format!("title-{title}")),
            |id, page| {
                page.put_with(
                    "menu-item",
                    id,
                    &byo_kit::bar::title(byo_kit::here!(), title),
                    |page| {
                        for (i, (name, label, keys)) in all.iter().enumerate() {
                            if *name == "-" {
                                let line = [val("type", "separator")];
                                page.put("menu-item", &format!("{id}-line-{i}"), &line);
                                continue;
                            }
                            let mut props = vec![val("label", *label)];
                            props.extend((!keys.is_empty()).then(|| val("shortcut", *keys)));
                            props.extend(byo_kit::bar::standard(title, name));
                            if let Some(is_on) = is_on(c, name) {
                                props.push(val("type", "checkbox"));
                                flag_if(&mut props, "checked", is_on);
                            }
                            flag_if(&mut props, "disabled", !can(c, name));
                            page.put("menu-item", &c.name(&format!("menu-{name}")), &props);
                        }
                    },
                );
            },
        )
    });
    menus.collect()
}
