use byo::Prop;
use byo_kit::form;
use byo_kit::menus::{self, Items};
use byo_kit::out::{flag, val};
use byo_kit::page::{self, Page, Part, below_toolbar};
use byo_kit::{device, lists, split};
use byo_kit::{tr, tr_later, trc, trc_later};

use crate::{APP, App, Place, Values};

pub const MENUS: [(&str, Items); 2] = [
    (
        trc_later!("menu", "File"),
        &[
            ("open-question", tr_later!("Ask a Question…"), "Ctrl+O"),
            ("-", "", ""),
            ("close", tr_later!("Close Window"), "Ctrl+W"),
        ],
    ),
    (
        trc_later!("menu", "View"),
        &[
            ("last", tr_later!("Show Last Action"), ""),
            ("none", tr_later!("Not Available"), ""),
        ],
    ),
];

fn fruits() -> String {
    let all = [
        ("apple", tr!("Apple")),
        ("banana", tr!("Banana")),
        ("cherry", tr!("Cherry")),
    ];
    all.map(|(name, label)| format!("{name}={label}"))
        .join("\n")
}

pub fn window(page: &mut Page, place: Place) {
    let window = [
        // Translators: An app that shows buttons, switches, sliders and so on
        val("title", tr!("Control Gallery")),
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
                    // Translators: An app that shows buttons, switches, sliders and so on
                    val("sidebar-title", tr!("Control Gallery")),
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
    let class = "w-full h-full flex-col skin-sidebar-back rounded-es-concentric";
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
    let menus = menus::draw(byo_kit::here!(), &MENUS, |item| match item.name {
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
        let group = [val("label", trc!("menu", "Go")), val("name", "steps")];
        page.put_with("button-group", id, &group, |page| {
            for (name, label, icon) in [
                ("back", tr!("Back"), "sf:chevron.left fd:go-previous"),
                ("next", tr!("Forward"), "sf:chevron.right fd:go-next"),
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
        let item = [
            val("label", tr!("Search")),
            val("name", "search"),
            flag("field"),
        ];
        page.put_with("toolbar-item", id, &item, |page| {
            let props = [
                val("placeholder", tr!("Search")),
                val("purpose", "search"),
                val("variant", "bubble"),
                val("class", "w-36 shrink-0 grow"),
            ];
            page.put("text-field", "find", &props);
        });
    });
    let fruit = Part::new("toolbar-item", "fruit", |id, page| {
        let item = [val("label", tr!("Fruit")), val("name", "fruit")];
        page.put_with("toolbar-item", id, &item, |page| {
            let mut props = vec![val("options", fruits()), val("variant", "bubble")];
            props.push(value(values, "bar-fruit", "apple"));
            page.put("select", "bar-fruit", &props);
        });
    });
    let add = button("add", tr!("Add"), "sf:plus fd:list-add");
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
    Part::new(
        "view",
        format!("page-{}", &place.route()[1..]),
        move |id, page| {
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
                        Place::Numbers => numbers(&values, page),
                        Place::Buttons => buttons(page),
                        Place::Fields => {
                            fields(&values, page);
                            formats(page);
                        }
                        Place::Maps => maps(&values, page),
                        Place::Dialogs => dialogs(page),
                        Place::Lists => {}
                    }
                    if !last.is_empty() && is_on(&values, "menu-last", true) {
                        page.text("last", &last, "text-sm text-fg-muted px-1");
                    }
                });
            });
        },
    )
}

/// What someone has chosen, or `usual`
fn value(values: &Values, id: &str, usual: &str) -> Prop {
    val("value", values.get(id).map_or(usual, String::as_str))
}

fn is_on(values: &Values, id: &str, usual: bool) -> bool {
    values.get(id).map_or(usual, |value| value == "true")
}

/// Several things in one row of a form
const IN_ROW: &str = "flex-row flex-wrap items-center gap-4";

/// A `checkbox` or `switch`
fn toggle(kind: &str, id: &str, label: &str, is_checked: bool, more: &[Prop], page: &mut Page) {
    let mut props = vec![val("label", label)];
    props.extend(is_checked.then(|| flag("checked")));
    props.extend_from_slice(more);
    page.put(kind, id, &props);
}

fn controls(values: &Values, page: &mut Page) {
    form::card("toggles", tr!("On or off"), page, |page| {
        form::row("checks", tr!("Checkboxes"), "", page, |page| {
            page.view("check-row", IN_ROW, |page| {
                let is_first = is_on(values, "check-1", true);
                toggle("checkbox", "check-1", tr!("On"), is_first, &[], page);
                let is_second = is_on(values, "check-2", false);
                toggle("checkbox", "check-2", tr!("Off"), is_second, &[], page);
                let mixed = match values.contains_key("check-3") {
                    false => vec![val("checked", "mixed")],
                    true => Vec::new(),
                };
                let is_third = is_on(values, "check-3", false);
                // Translators: A checkbox that is neither on nor off
                toggle("checkbox", "check-3", tr!("Mixed"), is_third, &mixed, page);
                let off = [flag("disabled")];
                // Translators: An example of a button or checkbox that can’t be used
                toggle("checkbox", "check-4", tr!("Disabled"), true, &off, page);
            });
        });
        form::row(
            "switch",
            // Translators: A control that is on or off
            tr!("Switch"),
            tr!("It is on at the start."),
            page,
            |page| {
                form::switch("switch-1", is_on(values, "switch-1", true), page);
            },
        );
        form::row("switch-off", tr!("Another switch"), "", page, |page| {
            form::switch("switch-2", is_on(values, "switch-2", false), page);
        });
    });
    form::card("choices", tr!("One of several"), page, |page| {
        for (kind, label) in [
            ("select", tr!("Pop-up menu")),
            // Translators: A control with a few choices next to each other
            ("segmented", tr!("Segments")),
            ("radio-group", tr!("Radio buttons")),
        ] {
            let id = format!("fruit-{kind}");
            form::row(&format!("about-{kind}"), label, "", page, |page| {
                let mut props = vec![val("options", fruits()), value(values, &id, "banana")];
                props.extend((kind == "radio-group").then(|| flag("inline")));
                page.put(kind, &id, &props);
            });
        }
        form::row("about-none", tr!("Nothing chosen yet"), "", page, |page| {
            let mut props = vec![
                val("options", fruits()),
                val("placeholder", tr!("Choose a fruit")),
            ];
            let chosen = values.get("fruit-none");
            props.extend(chosen.map(|fruit| val("value", fruit)));
            page.put("select", "fruit-none", &props);
        });
    });
    // Translators: What only shows something, or leads somewhere else
    form::card("signs", tr!("Lights, links and help"), page, |page| {
        form::row("about-lights", tr!("Status lights"), "", page, |page| {
            page.view("lights", IN_ROW, |page| {
                for (state, label) in [
                    ("good", tr!("Connected")),
                    ("warning", tr!("Slow")),
                    ("bad", tr!("Failed")),
                    ("info", tr!("New")),
                    ("off", tr!("Off")),
                ] {
                    let props = [val("state", state), val("label", label)];
                    page.put("status-light", &format!("light-{state}"), &props);
                }
            });
        });
        form::row("about-links", tr!("Links"), "", page, |page| {
            page.view("links", IN_ROW, |page| {
                let url = val("url", "https://example.org");
                let link = [val("label", tr!("Website")), url.clone()];
                page.put("hyperlink", "link-1", &link);
                // Translators: A link that someone has followed before
                let visited = [val("label", tr!("Visited")), url, flag("visited")];
                page.put("hyperlink", "link-2", &visited);
                // Translators: A word that is explained when one presses it
                let term = [val("label", tr!("Term")), val("variant", "term")];
                page.put("hyperlink", "link-3", &term);
            });
        });
        form::row("about-help", tr!("Help button"), "", page, |page| {
            page.put("help-button", "help", &[]);
        });
    });
}

fn numbers(values: &Values, page: &mut Page) {
    form::card("numbers", tr!("Numbers"), page, |page| {
        form::row("about-slider", tr!("Slider"), "", page, |page| {
            let class = val("class", "w-48");
            let most = val("max", "100");
            let value = value(values, "volume", "40");
            page.put("slider", "volume", &[val("min", "0"), most, value, class]);
        });
        // Translators: A control with a plus and a minus to change a number
        form::row("about-stepper", tr!("Stepper"), "", page, |page| {
            let value = value(values, "copies", "2");
            page.put(
                "stepper",
                "copies",
                &[val("min", "1"), val("max", "9"), value],
            );
        });
        form::row("about-progress", tr!("Progress"), "", page, |page| {
            let class = val("class", "w-48");
            page.put("progress-bar", "progress", &[val("value", "0.6"), class]);
        });
        form::row(
            "about-busy",
            tr!("Nobody knows how long"),
            "",
            page,
            |page| {
                page.put("progress-bar", "busy", &[val("class", "w-48")]);
            },
        );
        // Translators: A wheel that turns while something goes on
        form::row("about-spinner", tr!("Spinner"), "", page, |page| {
            page.view("spinners", IN_ROW, |page| {
                for size in ["sm", "md", "lg"] {
                    page.put("spinner", &format!("spinner-{size}"), &[val("size", size)]);
                }
            });
        });
        // Translators: A round control that one turns, as on a stereo
        form::row("about-dial", tr!("Dials"), "", page, |page| {
            page.view("dials", IN_ROW, |page| {
                let volume = value(values, "dial-volume", "40");
                // Translators: How loud something is
                let label = val("label", tr!("Volume"));
                page.put("dial", "dial-volume", &[label, volume]);
                let props = [
                    // Translators: Whether sound comes from the left or the right
                    val("label", tr!("Balance")),
                    value(values, "dial-balance", "0"),
                    val("min", "-50"),
                    val("max", "50"),
                    val("from", "0"),
                    val("mark", "0"),
                ];
                page.put("dial", "dial-balance", &props);
            });
        });
    });
}

/// Fields that only take something of one form
fn formats(page: &mut Page) {
    let mut card = |name: &str, label: &str, all: &[(&str, &str, &[Prop])]| {
        form::card(name, label, page, |page| {
            for (name, label, props) in all {
                form::row(&format!("about-{name}"), label, "", page, |page| {
                    let mut props = props.to_vec();
                    props.push(val("class", "w-56"));
                    props.push(val("aria-label", *label));
                    page.put("text-field", &format!("format-{name}"), &props);
                });
            }
        });
    };
    let amount = val("default-value", "-1234.5");
    card(
        "number-fields",
        tr!("Numbers"),
        &[
            (
                "number",
                tr!("Number"),
                &[val("format", "number"), amount.clone()],
            ),
            (
                "currency",
                // Translators: An amount of money
                tr!("Currency"),
                &[val("format", "currency"), amount.clone()],
            ),
            (
                "accounting",
                // Translators: How amounts of money are written in accounting: the sign at the start, and parentheses for what is negative
                tr!("Accounting"),
                &[val("format", "accounting"), amount],
            ),
            (
                "percent",
                tr!("Percent"),
                &[
                    val("format", "percent"),
                    val("default-value", "12.5"),
                    val("min", "0"),
                    val("max", "100"),
                ],
            ),
        ],
    );
    card(
        "mask-fields",
        // Translators: Fields for phone numbers and so on, which check what one types
        tr!("With a format"),
        &[
            ("phone", tr!("Phone"), &[val("format", "phone")]),
            ("email", tr!("Email"), &[val("format", "email")]),
            // Translators: The number of a credit card
            ("card", tr!("Card number"), &[val("format", "card")]),
            ("ip", tr!("IP address"), &[val("format", "ipv4 ipv6")]),
            (
                "mac",
                tr!("MAC address"),
                &[
                    val("format", "mac"),
                    val("default-value", "00:00:5e:00:53:01"),
                ],
            ),
            (
                "serial",
                tr!("Serial number"),
                &[val("mask", "AAA-0000"), flag("required")],
            ),
        ],
    );
    form::card("choice-fields", tr!("With choices"), page, |page| {
        let class = val("class", "w-56");
        // Translators: A field with a list of values, where one can also type something else
        form::row("about-combo", tr!("Combo box"), "", page, |page| {
            let props = [
                val("options", fruits()),
                val("default-value", "banana"),
                class.clone(),
            ];
            page.put("combo-box", "combo", &props);
        });
        // Translators: A field where each value is a small box of its own, such as people that a mail goes to
        form::row("about-tokens", tr!("Token field"), "", page, |page| {
            let props = [
                val("options", fruits()),
                val("default-values", format!("apple={}", tr!("Apple"))),
                class,
            ];
            page.put("token-field", "tokens", &props);
        });
    });
}

fn buttons(page: &mut Page) {
    let all: [(&str, &str, &[Prop]); 6] = [
        ("ordinary", tr!("Ordinary"), &[]),
        (
            "primary",
            tr!("Most Important"),
            &[val("variant", "primary")],
        ),
        ("danger", tr!("Delete"), &[val("variant", "danger")]),
        ("ghost", tr!("Without a Border"), &[val("variant", "ghost")]),
        // Translators: An example of a button or checkbox that can’t be used
        ("off", tr!("Disabled"), &[flag("disabled")]),
        (
            "icon",
            tr!("With an Icon"),
            &[val("icon", "sf:plus fd:list-add")],
        ),
    ];
    let put = |id: &str, label: &str, more: &[Prop], page: &mut Page| {
        let mut props = vec![val("label", label)];
        props.extend_from_slice(more);
        page.put("button", id, &props);
    };
    let wrap = "w-full flex-row flex-wrap items-center gap-3 p-3";
    form::card("kinds", tr!("Kinds"), page, |page| {
        form::plain_row("kinds-row", page, |page| {
            page.view("kinds-in", wrap, |page| {
                for (name, label, more) in &all {
                    put(&format!("button-{name}"), label, more, page);
                }
            });
        });
    });
    form::card("sizes", tr!("Sizes"), page, |page| {
        form::plain_row("sizes-row", page, |page| {
            page.view("sizes-in", wrap, |page| {
                for (size, label) in [
                    ("sm", tr!("Small")),
                    ("md", tr!("Medium")),
                    ("lg", tr!("Large")),
                    ("xl", tr!("Extra Large")),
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
    form::card("stretched", tr!("As large as their place"), page, |page| {
        form::plain_row("stretched-row", page, |page| {
            let class = "w-full flex-row flex-wrap gap-3 p-3";
            page.view("stretched-in", class, |page| {
                let fills = val("class", "flex-1 basis-28 h-14");
                let large = val("size", "lg");
                put(
                    "button-tall",
                    tr!("Ordinary"),
                    &[large.clone(), fills.clone()],
                    page,
                );
                let primary = [val("variant", "primary"), large.clone(), fills.clone()];
                put("button-tall-primary", tr!("Most Important"), &primary, page);
                let bubble = [val("variant", "bubble"), large.clone(), fills.clone()];
                put("button-tall-bubble", tr!("Bubble"), &bubble, page);
                let accent = [
                    val("variant", "bubble"),
                    val("tone", "accent"),
                    large,
                    fills,
                ];
                put("button-tall-accent", tr!("Bubble"), &accent, page);
            });
        });
    });
}

fn fields(values: &Values, page: &mut Page) {
    // Translators: Where one enters text
    form::card("fields", tr!("Fields"), page, |page| {
        for (name, label, more) in [
            ("plain", tr!("Text"), vec![val("value", tr!("Some text"))]),
            (
                "empty",
                trc!("state", "Empty"),
                vec![val("placeholder", tr!("Your name"))],
            ),
            (
                "password",
                tr!("Password"),
                vec![val("purpose", "password")],
            ),
            ("search", tr!("Search"), vec![val("purpose", "search")]),
            (
                "off",
                // Translators: An example of a button or checkbox that can’t be used
                tr!("Disabled"),
                vec![val("value", tr!("Nobody can change it")), flag("disabled")],
            ),
        ] {
            form::row(&format!("about-{name}"), label, "", page, |page| {
                let mut props = vec![val("class", "w-56")];
                props.extend(more);
                page.put("text-field", &format!("field-{name}"), &props);
            });
        }
        form::stacked_row("about-long", tr!("Several lines"), "", page, |page| {
            let text = val("value", tr!("One line\nAnd another one"));
            let props = [flag("multiline"), text, val("class", "w-full h-24")];
            page.put("text-field", "field-long", &props);
        });
    });
    form::card("panels", tr!("With a panel"), page, |page| {
        form::row("about-color", tr!("Color"), "", page, |page| {
            let color = value(values, "color", "#336699");
            page.put("color-well", "color", &[val("label", tr!("Color")), color]);
        });
        form::row("about-font", tr!("Font"), "", page, |page| {
            let of = |key: &str, other: &str| values.get(key).map_or(other, |v| v).to_owned();
            let (family, size) = (of("font", ""), of("font-size", "14"));
            let props = [
                val("label", tr!("Font")),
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
        val(
            "options",
            format!("list={}\nother={}", tr!("List"), tr!("Other")),
        ),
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
            page.text("other", tr!("Another page"), "p-4 text-fg-muted");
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
                    page.text(
                        &format!("{id}-label"),
                        &tr!("Item {number}", number = i + 1),
                        &class,
                    );
                    let detail = byo_kit::formats::bytes((i as u64 * 7 % 90 + 1) * 1000);
                    let class = format!("text-sm {}", lists::detail(false));
                    page.text(&format!("{id}-detail"), &detail, &class);
                },
            );
        });
    })
}

fn dialogs(page: &mut Page) {
    form::card("dialogs", tr!("Alerts and sheets"), page, |page| {
        for (name, label, what) in [
            ("message", tr!("Something went wrong"), tr!("One button")),
            (
                "question",
                tr!("A dangerous question"),
                tr!("Delete and Cancel"),
            ),
            // Translators: An example of an alert that asks whether to save
            ("save", tr!("Saving"), tr!("Three buttons")),
            ("name", tr!("A question for a name"), tr!("With a field")),
            (
                "password",
                tr!("A question for a password"),
                tr!("With a field and a checkbox"),
            ),
            (
                "sheet",
                tr!("A sheet"),
                tr!("With fields and buttons of its own"),
            ),
        ] {
            form::row(&format!("about-{name}"), label, what, page, |page| {
                let props = [val("label", tr!("Show…"))];
                page.put("button", &format!("open-{name}"), &props);
            });
        }
    });
}

/// What is said about a place
pub const SPOT: [&str; 4] = ["name", "address", "latitude", "longitude"];

fn maps(values: &Values, page: &mut Page) {
    let is_still = is_on(values, "map-still", false);
    let spot = |id: &str, usual: [&str; 4]| -> Vec<Prop> {
        let all = SPOT.into_iter().zip(usual);
        let of = |(name, usual): (&str, &str)| {
            let value = values.get(&format!("{id}-{name}"));
            val(name, value.map_or(usual, |v| v))
        };
        all.map(of).collect()
    };
    form::card("map-card", tr!("Map"), page, |page| {
        let mut map = vec![
            val("default-latitude", "38.7115"),
            val("default-longitude", "-9.1365"),
            val("default-zoom", "14"),
            val("class", "w-full h-80"),
            val("events", "click"),
        ];
        match is_still {
            true => map.extend(
                ["scroll", "zoom", "rotate", "tilt"].map(|n| val(&format!("can-{n}"), "false")),
            ),
            false => map.push(val("controls", "zoom compass tilt locate scale")),
        }
        if is_on(values, "map-quiet", false) {
            map.extend([val("look", "quiet"), val("points", "none")]);
        }
        if is_on(values, "map-houses", false) {
            map.push(val("buildings", "3d"));
        }
        page.put_with("map-view", "map", &map, |page| {
            let mut pin = spot("pin", ["", "", "38.7139", "-9.1335"]);
            pin.extend([
                val("label", tr!("Plan")),
                val("color", "red"),
                flag("draggable"),
            ]);
            page.put("map-pin", "pin", &pin);
            let way = [
                val("points", "38.7077,-9.1365 38.7100,-9.1390 38.7139,-9.1335"),
                flag("dashed"),
            ];
            page.put("map-line", "way", &way);
            let zone = [
                val("latitude", "38.7150"),
                val("longitude", "-9.1420"),
                val("radius", "250"),
                val("color", "orange"),
            ];
            page.put("map-area", "zone", &zone);
        });
        for (id, label, is_on) in [
            // Translators: The map can’t be moved, zoomed or turned.
            ("map-still", tr!("Fixed"), is_still),
            // Translators: A look of a map with fewer colors
            ("map-quiet", tr!("Muted"), is_on(values, "map-quiet", false)),
            (
                "map-houses",
                tr!("3D buildings"),
                is_on(values, "map-houses", false),
            ),
        ] {
            form::row(&format!("about-{id}"), label, "", page, |page| {
                toggle("switch", id, "", is_on, &[], page)
            });
        }
    });
    form::card("places-card", tr!("Location"), page, |page| {
        form::row("about-location", tr!("Location"), "", page, |page| {
            let mut props = spot(
                "location",
                ["Praça do Comércio", "", "38.70775", "-9.13659"],
            );
            props.extend([val("label", tr!("Location")), val("class", "w-56")]);
            page.put("location-well", "location", &props);
        });
        form::row("about-where", tr!("A sheet"), "", page, |page| {
            page.put("button", "open-where", &[val("label", tr!("Show…"))]);
        });
    });
}

/// What is in the sheet
pub fn sheet(page: &mut Page) {
    form::card("sheet-card", "", page, |page| {
        form::row("sheet-about-name", tr!("Name"), "", page, |page| {
            let props = [
                val("placeholder", tr!("Lunch")),
                val("class", "w-56"),
                flag("autofocus"),
            ];
            page.put("text-field", "sheet-name", &props);
        });
        form::row("sheet-about-all", tr!("All day"), "", page, |page| {
            form::switch("sheet-all", false, page);
        });
        form::row("sheet-about-fruit", tr!("Fruit"), "", page, |page| {
            let props = [val("options", fruits()), val("value", "cherry")];
            page.put("select", "sheet-fruit", &props);
        });
    });
}
