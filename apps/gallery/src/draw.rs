use byo::Prop;
use byo_kit::form;
use byo_kit::menus::{self, Items};
use byo_kit::out::{flag, val};
use byo_kit::page::{self, Page, Part, below_toolbar};
use byo_kit::{device, lists, split};

use crate::{APP, App, Place, Values};

pub const MENUS: [(&str, Items); 2] = [
    (
        "File",
        &[
            ("open-question", "Ask a Question…", "Ctrl+O"),
            ("-", "", ""),
            ("close", "Close Window", "Ctrl+W"),
        ],
    ),
    (
        "View",
        &[
            ("last", "Show Last Action", ""),
            ("none", "Not Available", ""),
        ],
    ),
];

const FRUITS: &str = "apple=Apple\nbanana=Banana\ncherry=Cherry";

pub fn window(page: &mut Page, place: Place) {
    let window = [
        val("title", "Control Gallery"),
        val("app-id", APP),
        val("width", "900"),
        val("height", "680"),
        val("min-width", "340"),
        val("min-height", "360"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
    ];
    let body = [val("class", page::WINDOW), val("events", "keydown")];
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |page| {
            let class = "w-full h-safe-top-or-toolbar px-safe-top-or-toolbar shrink-0 border-b border-line-faint";
            let bar = [val("name", APP), val("window", "w"), val("class", class)];
            page.put("toolbar", "bar-top", &bar);
            page.put_with("view", "rest", &below_toolbar(), |page| {
                let nav = [
                    val("toolbar", "bar-top"),
                    val("sidebar-title", "Control Gallery"),
                    val("class", "w-full h-full"),
                    val("name", APP),
                    val("route", place.route()),
                    val("sidebar-width", "190"),
                    flag("collapsible"),
                ];
                page.put_with("navigation-view", "nav", &nav, |page| {
                    page.slot("sidebar", sidebar);
                    page.view("stage", "relative w-full h-full", |_| ());
                });
            });
        });
    });
    page.put("menu", "bar", &[val("window", "w")]);
}

fn sidebar(page: &mut Page) {
    let class = "w-full h-full flex-col skin-sidebar-back rounded-bl-concentric";
    page.view("side", class, |page| {
        let count = Place::ALL.len().to_string();
        let list = [val("count", count), val("class", "w-full flex-1 min-h-0")];
        page.put_with("source-list", "places", &list, |page| {
            for (i, place) in Place::ALL.into_iter().enumerate() {
                let item = [
                    val("index", i.to_string()),
                    val("icon", place.icon()),
                    val("label", place.name()),
                ];
                page.put("source-item", &format!("place-{i}"), &item);
            }
        });
    });
}

pub fn all(app: &mut App, page: &mut Page) {
    let nav = [
        val("title", app.place.name()),
        val(
            "showing",
            if app.is_choosing {
                "sidebar"
            } else {
                "content"
            },
        ),
        val("route", app.place.route()),
    ];
    app.sent.patch("navigation-view", "nav", &nav, page);
    let at = Place::ALL.iter().position(|place| *place == app.place);
    let selected = [val("selected", at.unwrap_or(0).to_string())];
    app.sent.patch("source-list", "places", &selected, page);

    app.bar
        .update_in("toolbar", "bar-top", toolbar(&app.values), page);
    let menus = menus::draw(&MENUS, |item| match item.name {
        "last" => item.check(is_on(&app.values, "menu-last", true)),
        "none" => item.disable(true),
        _ => {}
    });
    app.titles.update_in("menu", "bar", menus, page);
    app.page.update("stage", vec![stage(app)], page);
    let items = match app.place {
        Place::Lists => app.range.clone().filter(|i| *i < COUNT).map(item).collect(),
        _ => Vec::new(),
    };
    // They are gone with the list that they were in.
    if app.place != Place::Lists {
        app.items.clear();
        app.range = 0..0;
        return;
    }
    app.items.update_in("list-view", "items", items, page);
}

fn toolbar(values: &Values) -> Vec<Part> {
    let button = |name: &'static str, label: &'static str, icon: &'static str| {
        Part::new("button", format!("bar-{name}"), |id, page| {
            let props = [val("name", name), val("label", label), val("icon", icon)];
            page.put("button", id, &props);
        })
    };
    let steps = Part::new("button-group", "steps", |id, page| {
        let group = [val("label", "Go"), val("name", "steps")];
        page.put_with("button-group", id, &group, |page| {
            for (name, label, icon) in [
                ("back", "Back", "sf:chevron.left fd:go-previous"),
                ("next", "Forward", "sf:chevron.right fd:go-next"),
            ] {
                let props = [val("label", label), val("icon", icon), flag("navigation")];
                page.put("button", &format!("bar-{name}"), &props);
            }
        });
    });
    let space = Part::new("toolbar-space", "space", |id, page| {
        page.put("toolbar-space", id, &[flag("flexible")]);
    });
    let search = Part::new("toolbar-item", "search", |id, page| {
        let item = [val("label", "Search"), val("name", "search"), flag("field")];
        page.put_with("toolbar-item", id, &item, |page| {
            let props = [
                val("placeholder", "Search"),
                val("purpose", "search"),
                val("variant", "bubble"),
                val("class", "w-36 shrink-0"),
            ];
            page.put("text-field", "find", &props);
        });
    });
    let fruit = Part::new("toolbar-item", "fruit", |id, page| {
        let item = [val("label", "Fruit"), val("name", "fruit")];
        page.put_with("toolbar-item", id, &item, |page| {
            let mut props = vec![val("options", FRUITS), val("variant", "bubble")];
            props.push(value(values, "bar-fruit", "apple"));
            page.put("select", "bar-fruit", &props);
        });
    });
    let add = button("add", "Add", "sf:plus fd:list-add");
    if device::is_phone("w") {
        return vec![space, add];
    }
    vec![split::toggle("nav"), steps, add, fruit, space, search]
}

// -- The pages -------------------------------------------------------------------

/// What is in the middle of the window. Each page has its own ID, so none scrolls to where the one before was.
fn stage(app: &App) -> Part {
    let values = app.values.clone();
    let last = app.last.clone();
    let place = app.place;
    Part::new("view", format!("page-{}", place.name()), move |id, page| {
        if place == Place::Lists {
            page.view(id, "w-full h-full flex-col", |page| {
                lists_page(&values, page)
            });
            return;
        }
        page.view(id, "w-full h-full flex-col", |page| {
            let inside = "w-full flex-col p-5 pb-safe-or-5";
            page.scroll("scroll", "w-full flex-1 min-h-0", inside, |page| {
                match place {
                    Place::Controls => controls(&values, page),
                    Place::Buttons => buttons(page),
                    Place::Fields => fields(&values, page),
                    Place::Dialogs => dialogs(page),
                    Place::Lists => {}
                }
                if !last.is_empty() && is_on(&values, "menu-last", true) {
                    page.text("last", &last, "text-sm text-fg-muted px-1");
                }
            });
        });
    })
}

/// What someone has chosen, or `usual`
fn value(values: &Values, id: &str, usual: &str) -> Prop {
    val("value", values.get(id).map_or(usual, String::as_str))
}

fn is_on(values: &Values, id: &str, usual: bool) -> bool {
    values.get(id).map_or(usual, |value| value == "true")
}

/// A `checkbox` or `switch`
fn toggle(kind: &str, id: &str, label: &str, is_checked: bool, more: &[Prop], page: &mut Page) {
    let mut props = vec![val("label", label)];
    props.extend(is_checked.then(|| flag("checked")));
    props.extend_from_slice(more);
    page.put(kind, id, &props);
}

fn controls(values: &Values, page: &mut Page) {
    let in_row = "flex-row flex-wrap items-center gap-4";
    form::card("toggles", "On or off", page, |page| {
        form::row("checks", "Checkboxes", "", page, |page| {
            page.view("check-row", in_row, |page| {
                let is_first = is_on(values, "check-1", true);
                toggle("checkbox", "check-1", "On", is_first, &[], page);
                let is_second = is_on(values, "check-2", false);
                toggle("checkbox", "check-2", "Off", is_second, &[], page);
                let mixed = match values.contains_key("check-3") {
                    false => vec![val("checked", "mixed")],
                    true => Vec::new(),
                };
                let is_third = is_on(values, "check-3", false);
                toggle("checkbox", "check-3", "Mixed", is_third, &mixed, page);
                let off = [flag("disabled")];
                toggle("checkbox", "check-4", "Disabled", true, &off, page);
            });
        });
        form::row("switch", "Switch", "It is on at the start.", page, |page| {
            form::switch("switch-1", is_on(values, "switch-1", true), page);
        });
        form::row("switch-off", "Another switch", "", page, |page| {
            form::switch("switch-2", is_on(values, "switch-2", false), page);
        });
    });
    form::card("choices", "One of several", page, |page| {
        for (kind, label) in [
            ("select", "Pop-up menu"),
            ("segmented", "Segments"),
            ("radio-group", "Radio buttons"),
        ] {
            let id = format!("fruit-{kind}");
            form::row(&format!("about-{kind}"), label, "", page, |page| {
                let mut props = vec![val("options", FRUITS), value(values, &id, "banana")];
                props.extend((kind == "radio-group").then(|| flag("inline")));
                page.put(kind, &id, &props);
            });
        }
        form::row("about-none", "Nothing chosen yet", "", page, |page| {
            let mut props = vec![val("options", FRUITS), val("placeholder", "Choose a fruit")];
            let chosen = values.get("fruit-none");
            props.extend(chosen.map(|fruit| val("value", fruit)));
            page.put("select", "fruit-none", &props);
        });
    });
    form::card("numbers", "Numbers", page, |page| {
        form::row("about-slider", "Slider", "", page, |page| {
            let class = val("class", "w-48");
            let most = val("max", "100");
            let value = value(values, "volume", "40");
            page.put("slider", "volume", &[val("min", "0"), most, value, class]);
        });
        form::row("about-stepper", "Stepper", "", page, |page| {
            let value = value(values, "copies", "2");
            page.put(
                "stepper",
                "copies",
                &[val("min", "1"), val("max", "9"), value],
            );
        });
        form::row("about-progress", "Progress", "", page, |page| {
            let class = val("class", "w-48");
            page.put("progress-bar", "progress", &[val("value", "0.6"), class]);
        });
        form::row("about-busy", "Nobody knows how long", "", page, |page| {
            page.put("progress-bar", "busy", &[val("class", "w-48")]);
        });
    });
}

fn buttons(page: &mut Page) {
    let all: [(&str, &str, &[Prop]); 6] = [
        ("ordinary", "Ordinary", &[]),
        ("primary", "Most Important", &[val("variant", "primary")]),
        ("danger", "Delete", &[val("variant", "danger")]),
        ("ghost", "Without a Border", &[val("variant", "ghost")]),
        ("off", "Disabled", &[flag("disabled")]),
        (
            "icon",
            "With an Icon",
            &[val("icon", "sf:plus fd:list-add")],
        ),
    ];
    let put = |id: &str, label: &str, more: &[Prop], page: &mut Page| {
        let mut props = vec![val("label", label)];
        props.extend_from_slice(more);
        page.put("button", id, &props);
    };
    let wrap = "w-full flex-row flex-wrap items-center gap-3 p-3";
    form::card("kinds", "Kinds", page, |page| {
        form::plain_row("kinds-row", page, |page| {
            page.view("kinds-in", wrap, |page| {
                for (name, label, more) in &all {
                    put(&format!("button-{name}"), label, more, page);
                }
            });
        });
    });
    form::card("sizes", "Sizes", page, |page| {
        form::plain_row("sizes-row", page, |page| {
            page.view("sizes-in", wrap, |page| {
                for (size, label) in [
                    ("sm", "Small"),
                    ("md", "Medium"),
                    ("lg", "Large"),
                    ("xl", "Extra Large"),
                ] {
                    let size = [val("size", size)];
                    put(
                        &format!("button-{label}").replace(' ', ""),
                        label,
                        &size,
                        page,
                    );
                }
            });
        });
    });
    // As in a calculator
    form::card("stretched", "As large as their place", page, |page| {
        form::plain_row("stretched-row", page, |page| {
            let class = "w-full flex-row flex-wrap gap-3 p-3";
            page.view("stretched-in", class, |page| {
                let fills = val("class", "flex-1 basis-28 h-14");
                put(
                    "button-tall",
                    "Ordinary",
                    std::slice::from_ref(&fills),
                    page,
                );
                let primary = [val("variant", "primary"), fills.clone()];
                put("button-tall-primary", "Most Important", &primary, page);
                let bubble = [val("variant", "bubble"), fills.clone()];
                put("button-tall-bubble", "Bubble", &bubble, page);
                let accent = [val("variant", "bubble"), val("tone", "accent"), fills];
                put("button-tall-accent", "Bubble", &accent, page);
            });
        });
    });
}

fn fields(values: &Values, page: &mut Page) {
    form::card("fields", "Fields", page, |page| {
        for (name, label, more) in [
            ("plain", "Text", vec![val("value", "Some text")]),
            ("empty", "Empty", vec![val("placeholder", "Your name")]),
            ("password", "Password", vec![val("purpose", "password")]),
            ("search", "Search", vec![val("purpose", "search")]),
            (
                "off",
                "Disabled",
                vec![val("value", "Nobody can change it"), flag("disabled")],
            ),
        ] {
            form::row(&format!("about-{name}"), label, "", page, |page| {
                let mut props = vec![val("class", "w-56")];
                props.extend(more);
                page.put("text-field", &format!("field-{name}"), &props);
            });
        }
        form::stacked_row("about-long", "Several lines", "", page, |page| {
            let text = val("value", "One line\nAnd another one");
            let props = [flag("multiline"), text, val("class", "w-full h-24")];
            page.put("text-field", "field-long", &props);
        });
    });
    form::card("panels", "With a panel", page, |page| {
        form::row("about-color", "Color", "", page, |page| {
            let color = value(values, "color", "#336699");
            page.put("color-well", "color", &[val("label", "Color"), color]);
        });
        form::row("about-font", "Font", "", page, |page| {
            let of = |key: &str, other: &str| values.get(key).map_or(other, |v| v).to_owned();
            let (family, size) = (of("font", "serif"), of("font-size", "14"));
            let props = [
                val("label", "Font"),
                val("family", family),
                val("size", size),
            ];
            page.put("font-well", "font", &props);
        });
    });
}

const COUNT: usize = 200;

fn lists_page(values: &Values, page: &mut Page) {
    let tabs = [
        val("options", "list=List\nother=Other"),
        value(values, "tabs", "list"),
        val("class", "w-full flex-1 min-h-0 p-5"),
    ];
    page.put_with("tabs", "tabs", &tabs, |page| {
        page.slot("list", |page| {
            let mut list = vec![
                val("count", COUNT.to_string()),
                val("item-height", "32"),
                val("class", "w-full h-full skin-document"),
            ];
            let selected = values.get("items").map_or("1", String::as_str);
            list.push(val("selected", selected));
            page.put("list-view", "items", &list);
        });
        page.slot("other", |page| {
            page.text("other", "Another page", "p-4 text-fg-muted");
        });
    });
}

fn item(i: usize) -> Part {
    Part::new("list-item", format!("item-{i}"), |id, page| {
        page.put_with("list-item", id, &[val("index", i.to_string())], |page| {
            page.view(
                &format!("{id}-in"),
                "w-full h-full flex-row items-center px-3",
                |page| {
                    let class = format!("flex-1 text-sm truncate {}", lists::label(false));
                    page.text(&format!("{id}-label"), &format!("Item {}", i + 1), &class);
                    let detail = format!("{} KB", i * 7 % 90 + 1);
                    let class = format!("text-sm {}", lists::detail(false));
                    page.text(&format!("{id}-detail"), &detail, &class);
                },
            );
        });
    })
}

fn dialogs(page: &mut Page) {
    form::card("dialogs", "Alerts and sheets", page, |page| {
        for (name, label, what) in [
            ("message", "Something went wrong", "One button"),
            ("question", "A dangerous question", "Delete and Cancel"),
            ("save", "Saving", "Three buttons"),
            ("name", "A question for a name", "With a field"),
            (
                "password",
                "A question for a password",
                "With a field and a checkbox",
            ),
            ("sheet", "A sheet", "With fields and buttons of its own"),
        ] {
            form::row(&format!("about-{name}"), label, what, page, |page| {
                let props = [val("label", "Show…")];
                page.put("button", &format!("open-{name}"), &props);
            });
        }
    });
}

/// What is in the sheet
pub fn sheet(page: &mut Page) {
    form::card("sheet-card", "", page, |page| {
        form::row("sheet-about-name", "Name", "", page, |page| {
            let props = [
                val("placeholder", "Lunch"),
                val("class", "w-56"),
                flag("autofocus"),
            ];
            page.put("text-field", "sheet-name", &props);
        });
        form::row("sheet-about-all", "All day", "", page, |page| {
            form::switch("sheet-all", false, page);
        });
        form::row("sheet-about-fruit", "Fruit", "", page, |page| {
            let props = [val("options", FRUITS), val("value", "cherry")];
            page.put("select", "sheet-fruit", &props);
        });
    });
}
