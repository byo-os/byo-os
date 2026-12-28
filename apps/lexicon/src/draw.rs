//! What the window looks like.

use byo::Prop;
use byo_kit::alert::Alert;
use byo_kit::component::list::megabytes;
use byo_kit::dictionary::{self, Installed, Size};
use byo_kit::form::{self, Moves};
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, flag_if};
use byo_kit::{bar, share, split};

use super::{APP, Found, Lexicon, Place};

/// Narrower windows have either the list or the rest. `navigation-view` does that by itself, at the same width.
pub const NARROW: f64 = 672.0;

/// The menu bar, as in Files: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
pub const MENUS: [(&str, &[Item]); 4] = [
    (
        "File",
        &[
            ("share", share::LABEL, ""),
            LINE,
            ("close", "Close", "Ctrl+W"),
        ],
    ),
    (
        "Edit",
        &[
            ("copy", "Copy", "Ctrl+C"),
            LINE,
            ("find", "Find…", "Ctrl+F"),
        ],
    ),
    (
        "View",
        &[
            ("dictionaries", "Dictionaries", "Ctrl+D"),
            LINE,
            ("toolbar", "Customize Toolbar…", ""),
        ],
    ),
    (
        "Go",
        &[
            ("back", "Back", "Alt+Left"),
            ("forward", "Forward", "Alt+Right"),
        ],
    ),
];

pub fn window(page: &mut Page) {
    let window = [
        val("title", "Dictionary"),
        val("app-id", APP),
        val("width", "860"),
        val("height", "620"),
        val("min-width", "360"),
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
                page.put_with(
                    "navigation-view",
                    "nav",
                    &navigation(false, "Dictionary"),
                    |page| {
                        page.slot("sidebar", |page| {
                            let class = "w-full h-full flex-col bg-raised rounded-bl-concentric";
                            page.view("side", class, |page| {
                                let list =
                                    [val("count", "0"), val("class", "w-full flex-1 min-h-0")];
                                page.put("source-list", "words", &list);
                            });
                        });
                        page.view("right", "w-full h-full flex-col", |_| ());
                    },
                );
            });
        });
    });
    page.put("menu", "bar", &[val("window", "w")]);
}

/// What the page is called
fn title(lexicon: &Lexicon) -> &str {
    match &lexicon.place {
        Place::Word(word) => word,
        Place::Start => "Dictionary",
        Place::Dictionaries => "Dictionaries",
    }
}

fn navigation(has_side: bool, title: &str) -> [Prop; 8] {
    [
        val("toolbar", "bar-top"),
        val("title", title),
        val("sidebar-title", "Dictionary"),
        val("class", "w-full h-full"),
        val("showing", if has_side { "sidebar" } else { "content" }),
        val("name", APP),
        val("sidebar-width", "210"),
        flag("collapsible"),
    ]
}

pub fn all(lexicon: &mut Lexicon, page: &mut Page) {
    page.patch(
        "navigation-view",
        "nav",
        &navigation(lexicon.has_side, title(lexicon)),
    );
    let parts = toolbar(lexicon);
    lexicon.bar.update_in("toolbar", "bar-top", parts, page);
    list(lexicon, page);
    let (part, links) = content(lexicon);
    lexicon.links = links;
    lexicon.main.update("right", vec![part], page);
    let parts = menus(lexicon);
    lexicon.titles.update_in("menu", "bar", parts, page);
}

fn can(lexicon: &Lexicon, name: &str) -> bool {
    match name {
        "share" | "copy" => lexicon.article().is_some(),
        "back" => !lexicon.past.is_empty(),
        "forward" => !lexicon.future.is_empty(),
        _ => true,
    }
}

fn past(lexicon: &Lexicon) -> Part {
    Part::new("button-group", "past", |id, page| {
        let props = [
            val("name", "past"),
            val("label", "Back and Forward"),
            flag("separators"),
        ];
        page.put_with("button-group", id, &props, |page| {
            for (name, icon, label) in [
                ("back", "sf:chevron.left fd:go-previous", "Back"),
                ("forward", "sf:chevron.right fd:go-next", "Forward"),
            ] {
                let mut props = vec![val("name", name), val("label", label), val("icon", icon)];
                flag_if(&mut props, "disabled", !can(lexicon, name));
                page.put("button", &format!("do-{name}"), &props);
            }
        });
    })
}

fn title_item(lexicon: &Lexicon) -> Part {
    Part::new("toolbar-item", "title", |id, page| {
        let props = [
            val("label", "Title"),
            val("min-width", "60"),
            val("class", "flex-row items-center px-1"),
            flag("flexible"),
            flag("always"),
        ];
        page.put_with("toolbar-item", id, &props, |page| {
            let class = "text-sm font-semibold text-fg truncate w-full";
            page.text("title-name", title(lexicon), class);
        });
    })
}

fn toolbar(lexicon: &Lexicon) -> Vec<Part> {
    // In a narrow window, there is only the list or the rest, and the toolbar already has the title and a button to go back.
    let mut all = match lexicon.is_narrow() {
        true => vec![Part::new("toolbar-space", "space", |id, page| {
            page.put("toolbar-space", id, &[flag("flexible")]);
        })],
        false => vec![split::toggle("nav"), past(lexicon), title_item(lexicon)],
    };
    all.push(share::button("do-share", can(lexicon, "share")));
    all.push(Part::new("button", "do-dictionaries", |id, page| {
        let mut props = vec![
            val("name", "dictionaries"),
            val("label", "Dictionaries"),
            val("icon", "sf:books.vertical fd:accessories-dictionary"),
        ];
        let is_on = lexicon.place == Place::Dictionaries;
        flag_if(&mut props, "selected", is_on);
        page.put("button", id, &props);
    }));
    all.push(Part::new("toolbar-item", "search", |id, page| {
        let props = [
            val("label", "Search"),
            val("sample", "Search"),
            flag("field"),
            flag("always"),
        ];
        page.put_with("toolbar-item", id, &props, |page| {
            let class = match lexicon.is_narrow() {
                true => "w-[130px]",
                false => "w-[200px]",
            };
            // The arrow down leads to the list, and Enter looks up what is in the field.
            let props = [val("class", class), val("events", "keydown capture")];
            page.put_with("view", "find-box", &props, |page| {
                let props = [
                    val("placeholder", "Search"),
                    val("purpose", "search"),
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

fn list(lexicon: &mut Lexicon, page: &mut Page) {
    // If there is only the list, a press on the word that is shown has to count, too, to get back.
    let row = lexicon.row().filter(|_| !lexicon.is_narrow());
    let words = lexicon.list();
    let props = [
        val("count", words.len().to_string()),
        val("selected", row.map_or(String::new(), |r| r.to_string())),
    ];
    let end = lexicon.range.1.min(words.len());
    let range = lexicon.range.0.min(end)..end;
    let items = range.map(|i| {
        Part::new("source-item", format!("word-{i}"), |id, page| {
            let props = [val("index", i.to_string()), val("label", &*words[i])];
            page.put("source-item", id, &props);
        })
    });
    let items = items.collect();
    page.patch("source-list", "words", &props);
    lexicon.side.update_in("source-list", "words", items, page);
}

/// What the IDs of all in the article start with
pub fn article_id(lexicon: &Lexicon) -> String {
    format!("art{}", lexicon.round)
}

/// What is next to the list, and the words in it that can be pressed
fn content(lexicon: &Lexicon) -> (Part, Vec<String>) {
    if lexicon.place == Place::Dictionaries {
        return (dictionaries(lexicon), Vec::new());
    }
    if lexicon.service.is_none() {
        return (nothing("The dictionary service isn’t running"), Vec::new());
    }
    if lexicon.is_empty() {
        return (first(lexicon), Vec::new());
    }
    match (&lexicon.found, &lexicon.place) {
        // The last one stays until there is an answer, which takes no time to speak of.
        (Some(found), Place::Word(_)) => article(lexicon, found),
        (None, Place::Word(_)) => (nothing(""), Vec::new()),
        (_, Place::Start | Place::Dictionaries) => {
            (nothing("Type a word to look it up"), Vec::new())
        }
    }
}

fn nothing(text: &str) -> Part {
    Part::new("view", "nothing", |id, page| {
        let class = "w-full h-full flex-col items-center justify-center p-6 pb-safe-offset-6";
        page.view(id, class, |page| {
            if !text.is_empty() {
                page.text("nothing-text", text, "text-sm text-fg-muted text-center");
            }
        });
    })
}

/// There is no dictionary yet.
fn first(lexicon: &Lexicon) -> Part {
    Part::new("scroll-view", "first-scroll", |_, page| {
        let class = "flex-col items-center justify-center gap-3 p-6 pb-safe-offset-6";
        page.scroll("first", "w-full h-full", class, |page| {
            lexicon.downloads.draw_first(page);
        });
    })
}

fn article(lexicon: &Lexicon, found: &Found) -> (Part, Vec<String>) {
    let start = article_id(lexicon);
    let mut links = Vec::new();
    let part = Part::new("scroll-view", format!("{start}-scroll"), |_, page| {
        let class = "flex-col items-center px-6 pt-5 pb-safe-offset-5";
        page.scroll(
            &start,
            "w-full h-full rounded-br-concentric skin-document",
            class,
            |page| {
                // Lines that are too long are hard to follow.
                page.view(
                    &format!("{start}-all"),
                    "w-full max-w-2xl flex-col",
                    |page| {
                        if !found.articles.is_empty() {
                            links = dictionary::draw(&start, &found.articles, Size::Full, page);
                            return;
                        }
                        let class = "w-full flex-col items-center gap-2 pt-16";
                        page.view(&format!("{start}-none"), class, |page| {
                            let text = byo_kit::page::shorten(&found.word, 40);
                            let text = format!("No results for “{text}”");
                            let class = "text-lg font-semibold text-fg text-center";
                            page.text(&format!("{start}-none-text"), &text, class);
                            page.view(&format!("{start}-near-box"), "flex-row", |page| {
                                dictionary::draw_near(&start, &found.near, page);
                            });
                        });
                        links = found.near.clone();
                    },
                );
            },
        );
    });
    (part, links)
}

// -- Dictionaries -------------------------------------------------------------------

fn dictionaries(lexicon: &Lexicon) -> Part {
    let installed = lexicon.installed.as_deref().unwrap_or_default();
    Part::new("scroll-view", "dicts-scroll", |_, page| {
        let class = "flex-col items-center px-6 pt-5 pb-safe-offset-5";
        page.scroll("dicts", "w-full h-full", class, |page| {
            page.view("dicts-all", "w-full max-w-2xl flex-col gap-3", |page| {
                if let Some(trouble) = &lexicon.trouble {
                    let class = "text-sm text-danger w-full break-words";
                    page.text("dicts-trouble", trouble, class);
                }
                if !installed.is_empty() {
                    let ids: Vec<_> = installed.iter().map(|d| format!("dict-{}", d.id)).collect();
                    form::card_in_order("installed", "Installed", &ids, page, |page| {
                        installed.iter().for_each(|d| installed_row(d, page));
                    });
                }
                lexicon.downloads.draw(&lexicon.languages, installed, page);
            });
        });
    })
}

/// Where it is from, its license and its size, as far as that is known
fn about(of: &Installed) -> String {
    let site = of.website.split_once("://").map_or("", |(_, rest)| rest);
    let site = site.split('/').next().unwrap_or_default();
    let size = megabytes(of.size);
    let parts = [site, &*of.license, &*size];
    let parts: Vec<&str> = parts.into_iter().filter(|p| !p.is_empty()).collect();
    parts.join(" · ")
}

fn installed_row(of: &Installed, page: &mut Page) {
    let id = format!("dict-{}", of.id);
    let about = about(of);
    form::movable_row(&id, Moves::Yes, ("", &*of.name, &*about), page, |page| {
        form::switch(&format!("use-{}", of.id), of.is_on, page);
        // Those of the system are up to its package manager.
        if of.is_own {
            form::remove(&format!("drop-{}", of.id), &of.name, false, page);
        }
    });
}

pub fn ask_to_remove(name: &str, page: &mut Page) {
    Alert::new(&format!("Remove “{name}”?"))
        .text("Its files will be deleted.")
        .danger("remove", "Remove")
        .cancel()
        .parent("w")
        .put("ask", page);
}

fn menus(lexicon: &Lexicon) -> Vec<Part> {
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
                    flag_if(&mut props, "disabled", !can(lexicon, name));
                    if *name == "dictionaries" {
                        props.push(val("type", "checkbox"));
                        let is_on = lexicon.place == Place::Dictionaries;
                        flag_if(&mut props, "checked", is_on);
                    }
                    page.put("menu-item", &format!("menu-{name}"), &props);
                }
            });
        })
    });
    menus.collect()
}
