//! What the window looks like.

use byo::Prop;
use byo_kit::empty::Empty;
use byo_kit::formats::initials;
use byo_kit::letters::Sections;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts, flag_if, shorten};
use byo_kit::ranges;
use byo_kit::share;
use byo_kit::split::{self, Panes};
use byo_kit::{tr, tr_later, tr_now, trc, trc_later, trn};

use super::{APP, Contacts, Form, LARGE, Place, SMALL, Side, Step, VCARD};
use crate::card::{self, Card, KINDS, NAMES, PARTS, Person, Row};

/// A `navigation-view` has only one of its two parts below that.
pub const NARROW: f64 = 672.0;

/// There is space for groups, people and a card from here on. Themes with small text open the window
/// at 875, which still has to be enough.
pub const WIDE: f64 = 860.0;

/// What the menu of labels says for one that someone writes
pub const OWN: &str = "+own";

/// For fields of which everything that is typed is kept
const TYPED: &str = "input,change";

/// Behind initials
const COLORS: [&str; 8] = [
    "#3478f6", "#12a5b8", "#34a853", "#c08a1e", "#f2994a", "#e5484d", "#e0569b", "#a259d9",
];

/// The menu bar: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
pub const MENUS: [(&str, &[Item]); 4] = [
    (
        trc_later!("menu", "File"),
        &[
            ("new", tr_later!("New Contact"), "Ctrl+N"),
            ("newgroup", tr_later!("New Group"), "Ctrl+Shift+N"),
            LINE,
            ("import", tr_later!("Import…"), "Ctrl+O"),
            ("export", tr_later!("Export…"), "Ctrl+Shift+E"),
            ("exportall", tr_later!("Export All…"), ""),
            ("share", tr_later!("Share…"), ""),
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
            ("copy", tr_later!("Copy"), "Ctrl+C"),
            ("delete", tr_later!("Delete"), "Ctrl+Backspace"),
            LINE,
            ("find", tr_later!("Find…"), "Ctrl+F"),
        ],
    ),
    (
        trc_later!("menu", "Card"),
        &[
            ("edit", tr_later!("Edit"), "Ctrl+E"),
            ("done", tr_later!("Save"), "Ctrl+S"),
            LINE,
            ("write", tr_later!("Send Email"), "Ctrl+Shift+M"),
            ("groups-of", tr_later!("Groups"), ""),
            LINE,
            ("merge", tr_later!("Merge Selected"), "Ctrl+Shift+L"),
            ("duplicates", tr_later!("Show Duplicates"), ""),
            LINE,
            ("renamegroup", tr_later!("Rename Group"), ""),
            ("deletegroup", tr_later!("Delete Group"), ""),
        ],
    ),
    (
        trc_later!("menu", "View"),
        &[
            ("sort-family", tr_later!("Sort by Last Name"), ""),
            ("sort-given", tr_later!("Sort by First Name"), ""),
            LINE,
            ("toolbar", tr_later!("Customize Toolbar…"), ""),
            ("full", tr_later!("Full Screen"), "Ctrl+Alt+F"),
        ],
    ),
];

/// What the right button shows for people
pub const FOR_PERSON: [Item; 10] = [
    ("edit", tr_later!("Edit"), ""),
    ("write", tr_later!("Send Email"), ""),
    ("groups-of", tr_later!("Groups"), ""),
    LINE,
    ("merge", tr_later!("Merge Selected"), ""),
    ("copy", tr_later!("Copy"), ""),
    ("export", tr_later!("Export…"), ""),
    ("share", tr_later!("Share…"), ""),
    LINE,
    ("delete", tr_later!("Delete"), ""),
];

pub const FOR_GROUP: [Item; 3] = [
    ("write", tr_later!("Email All"), ""),
    ("renamegroup", tr_later!("Rename"), ""),
    ("deletegroup", tr_later!("Delete"), ""),
];

pub const FOR_ENTRY: [Item; 2] = [
    ("openvalue", tr_later!("Open"), ""),
    ("copyvalue", tr_later!("Copy"), ""),
];

/// What the window got last, so that only what is different is sent
#[derive(Default)]
pub struct Drawn {
    /// Which of the two lists there is space for
    panes: Option<Panes>,
    sent: byo_kit::page::Sent,
    bar: Parts,
    places: Parts,
    head: Parts,
    people: Parts,
    no_people: Parts,
    card: Parts,
    titles: Parts,
}

pub fn window(page: &mut Page) {
    let window = [
        val("title", tr!("Contacts")),
        val("app-id", APP),
        val("width", "980"),
        val("height", "660"),
        val("min-width", "360"),
        val("min-height", "360"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
    ];
    let body = [
        val("class", byo_kit::page::WINDOW),
        val("events", "keydown,resize"),
    ];
    let rest = byo_kit::page::below_toolbar();
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |page| {
            let class =
                "w-full h-safe-top-or-toolbar px-safe-top-or-toolbar shrink-0 border-b border-line-faint";
            let bar = [val("name", APP), val("window", "w"), val("class", class)];
            page.put("toolbar", "bar-top", &bar);
            page.put_with("view", "rest", &rest, |page| {
                page.put_with("navigation-view", "nav", &navigation(None), |page| {
                    page.slot("sidebar", sidebar);
                    page.view("paper", "relative w-full h-full flex-col", |_| ());
                });
            });
        });
    });
    page.put("menu", "bar", &[val("window", "w")]);
}

/// What is only drawn once, in another language
pub fn translate(page: &mut Page) {
    page.patch("app-window", "w", &[val("title", tr!("Contacts"))]);
    page.patch("button", "do-newgroup", &[val("label", tr!("New Group"))]);
}

/// The two lists
fn sidebar(page: &mut Page) {
    let places = |page: &mut Page| {
        let list = [val("count", "0"), val("class", "w-full flex-1 min-h-0")];
        page.put("source-list", "places", &list);
        let class = "w-full px-sidebar pt-1 pb-safe-or-2 shrink-0 flex-row";
        page.view("places-end", class, |page| {
            let props = [
                val("label", tr!("New Group")),
                val("icon", "sf:plus fd:list-add"),
                val("variant", "ghost"),
                val("size", "sm"),
                val("class", "phone:h-control"),
            ];
            page.put("button", "do-newgroup", &props);
        });
    };
    // The other one has the route.
    split::split_below_at(page, APP, 190, split::Route::Private, places, |page| {
        let people = [
            val("class", split::LIST_AREA),
            // Files with contacts can be dropped anywhere in the list.
            val("events", "dragover"),
        ];
        page.put_with("view", "people-box", &people, |page| {
            page.view("head", HEAD, |_| ());
            let list = [
                val("count", "0"),
                val("item-height", "44"),
                val("selection", "multiple"),
                val("class", "w-full h-full"),
                flag("draggable"),
                flag("headings"),
            ];
            page.view("people-rest", "relative w-full flex-1 min-h-0", |page| {
                page.put("list-view", "people", &list);
                page.view("no-people", "absolute inset-0 pointer-events-none", |_| ());
            });
        });
    });
}

/// What is above the list if there is space for the groups next to it
const HEAD: &str = split::LIST_HEAD;

fn head_class(contacts: &Contacts) -> &'static str {
    match (
        contacts.is_stepping(),
        contacts.is_narrow() || can_merge(contacts),
    ) {
        (false, _) => HEAD,
        (true, true) => split::ABOVE_LIST,
        // The toolbar has the title.
        (true, false) => "hidden",
    }
}

/// The groups and the list of people are pages of their own if they aren't next to each other. The toolbar has the title
/// of the one that is there, and the button to go back to the groups.
fn lists(contacts: &Contacts) -> [Prop; 5] {
    [
        val("toolbar", "bar-top"),
        val("inside", "sidebar"),
        val("title", title_of_place(contacts)),
        val("sidebar-title", tr!("Groups")),
        val("can-go-back", contacts.is_stepping().to_string()),
    ]
}

fn navigation(contacts: Option<&Contacts>) -> [Prop; 7] {
    let shows_card = contacts.is_some_and(|c| c.step == Step::Card);
    let is_stepping = contacts.is_some_and(Contacts::is_stepping);
    [
        val(
            "route",
            contacts.map_or_else(|| "/".into(), Contacts::route),
        ),
        val("toolbar", "bar-top"),
        val("class", "w-full h-full"),
        val("showing", if shows_card { "content" } else { "sidebar" }),
        val(
            "name",
            format!("{APP}/{}", if is_stepping { "list" } else { "lists" }),
        ),
        val("sidebar-width", if is_stepping { "280" } else { "470" }),
        val("min-sidebar-width", if is_stepping { "220" } else { "390" }),
    ]
}

impl Drawn {
    pub fn update(&mut self, contacts: &Contacts, page: &mut Page) {
        self.sent
            .patch("navigation-view", "nav", &navigation(Some(contacts)), page);
        let panes = match contacts.is_stepping() {
            true => Panes::of(contacts.step == Step::Groups, contacts.step != Step::Groups),
            false => Panes::Both,
        };
        if self.panes != Some(panes) {
            self.panes = Some(panes);
            split::show_below(page, panes);
        }
        self.sent
            .patch("navigation-view", "split", &lists(contacts), page);

        let bar = split::with_toggle(toolbar(contacts), panes);
        self.bar.update_in("toolbar", "bar-top", bar, page);
        self.place_list(contacts, page);
        self.sent
            .patch("view", "head", &[val("class", head_class(contacts))], page);
        self.head.update("head", head(contacts), page);
        self.people_list(contacts, page);
        self.card.update("paper", vec![paper(contacts)], page);
        self.titles.update_in("menu", "bar", titles(contacts), page);
    }

    fn place_list(&mut self, contacts: &Contacts, page: &mut Page) {
        let sides = contacts.sides();
        let here = Side::Place(contacts.place.clone());
        let at = sides.iter().position(|s| *s == here);
        let at = at.map_or(String::new(), |i| i.to_string());
        self.sent
            .patch("source-list", "places", &list(sides.len(), at), page);
        let range = contacts.side_range;
        let range = range.0.min(sides.len())..range.1.min(sides.len());
        let items = range.map(|i| side(contacts, i, &sides[i])).collect();
        self.places.update_in("source-list", "places", items, page);
    }

    fn people_list(&mut self, contacts: &Contacts, page: &mut Page) {
        let count = contacts.rows.len();
        let selected = ranges::show(&contacts.at());
        let mut sections = Sections::default();
        for (i, row) in contacts.rows.iter().enumerate() {
            if let Row::Heading(letter) = row {
                sections.add(i, letter);
            }
        }
        let [count_of, selected] = list(count, selected);
        let props = [count_of, selected, sections.prop(count)];
        self.sent.patch("list-view", "people", &props, page);
        let range = contacts.range.0.min(count)..contacts.range.1.min(count);
        let items = range.map(|i| row(contacts, i)).collect();
        self.people.update_in("list-view", "people", items, page);
        // With more space, the card next to the list says it.
        let none = (count == 0 && contacts.is_stepping()).then(|| no_people(contacts, "none"));
        self.no_people
            .update("no-people", none.into_iter().collect(), page);
    }
}

fn list(count: usize, selected: String) -> [Prop; 2] {
    [val("count", count.to_string()), val("selected", selected)]
}

fn icon(id: &str, name: &str, size: &str, class: &str, page: &mut Page) {
    let props = [val("name", name), val("size", size), val("class", class)];
    page.put("icon", id, &props);
}

/// The picture of someone, or the first letters in a color that stays the same. Without a name,
/// there is only a sign.
fn badge(contacts: &Contacts, id: &str, who: &str, name: &str, size: u32, page: &mut Page) {
    let (view, look) = match size {
        LARGE => ("w-24 h-24", "text-3xl font-semibold text-white"),
        _ => ("w-8 h-8", "text-xs font-semibold text-white"),
    };
    let class =
        format!("{view} shrink-0 rounded-full flex-row items-center justify-center overflow-clip");
    let small = || contacts.picture(who, SMALL);
    if let Some(picture) = contacts.picture(who, size).or_else(small) {
        let props = [val("class", class), picture.prop("background-image")];
        return page.put("view", id, &props);
    }
    if name.is_empty() {
        let size = if size == LARGE { "48" } else { "16" };
        let class = format!("{class} bg-control");
        return page.view(id, &class, |page| {
            let name = "sf:person.fill fd:avatar-default";
            icon(&format!("{id}-sign"), name, size, "shrink-0", page);
        });
    }
    let add = |sum: u32, b: u8| sum.wrapping_mul(31).wrapping_add(u32::from(b));
    let sum = who.bytes().fold(7, add);
    let color = COLORS[(sum >> 3) as usize % COLORS.len()];
    let props = [val("class", class), val("background-color", color)];
    page.put_with("view", id, &props, |page| {
        page.text(
            &format!("{id}-letters"),
            &initials(name).unwrap_or("•".into()),
            look,
        );
    });
}

fn button(name: &str, label: &str, variant: &str) -> Part {
    let props = [
        val("label", label),
        val("variant", variant),
        val("size", "sm"),
    ];
    Part::new("button", format!("do-{name}"), |id, page| {
        page.put("button", id, &props);
    })
}

// -- The toolbar ----------------------------------------------------------------

fn toolbar(contacts: &Contacts) -> Vec<Part> {
    let button = |name: &'static str, icon: &str, label: &str| {
        let mut props = vec![val("name", name), val("label", label), val("icon", icon)];
        flag_if(&mut props, "disabled", !can(contacts, name));
        Part::new("button", format!("do-{name}"), |id, page| {
            page.put("button", id, &props);
        })
    };
    let search = Part::new("toolbar-item", "search", |id, page| {
        let props = [
            val("label", tr!("Search")),
            val("name", "search"),
            flag("field"),
            flag("always"),
        ];
        page.put_with("toolbar-item", id, &props, |page| {
            search_field(contacts, "w-36 shrink-0 grow").draw(page);
        });
    });
    let new = button(
        "new",
        "sf:person.badge.plus fd:list-add-user fd:contact-new",
        tr!("New Contact"),
    );
    let edit = button("edit", "sf:square.and.pencil fd:document-edit", tr!("Edit"));
    let write = button(
        "write",
        "sf:envelope fd:mail-message-new",
        tr!("Send Email"),
    );
    let delete = button("delete", "sf:trash fd:edit-delete", tr!("Delete"));
    let share = share::button("do-share", can(contacts, "share"));
    let space = Part::new("toolbar-space", "space", |id, page| {
        page.put("toolbar-space", id, &[flag("flexible")]);
    });
    if contacts.is_narrow() {
        // Only what is about the page that is there
        return match contacts.step {
            Step::Card => vec![space, edit, write, share, delete],
            _ => vec![space, new],
        };
    }
    vec![new, edit, write, delete, share, space, search]
}

fn search_field(contacts: &Contacts, class: &str) -> Part {
    Part::new(
        "text-field",
        format!("find-{}", contacts.finder),
        |id, page| {
            let props = [
                val("placeholder", tr!("Search")),
                val("purpose", "search"),
                val("spelling", "off"),
                val("events", "input"),
                val("variant", "bubble"),
                val("class", class),
            ];
            page.put("text-field", id, &props);
        },
    )
}

// -- The lists ------------------------------------------------------------------

fn about<'a>(contacts: &'a Contacts, place: &'a Place) -> (&'a str, &'static str) {
    match place {
        Place::All => (
            tr!("All Contacts"),
            "sf:person.crop.circle fd:x-office-address-book",
        ),
        Place::Group(group) => (group, "sf:person.2 fd:system-users"),
        Place::Book(id) => {
            let book = contacts.books.iter().find(|b| b.id == *id);
            let label = book.map_or(tr!("Address book"), |b| b.label.as_str());
            (label, "sf:book fd:x-office-address-book")
        }
        Place::Duplicates => (
            tr!("Duplicates"),
            "sf:person.2.crop.square.stack fd:edit-copy",
        ),
    }
}

fn heading(id: &str, index: usize, label: &str, page: &mut Page, more: impl FnOnce(&mut Page)) {
    let class = "w-full h-full flex-row items-end gap-2 px-2 pb-1";
    let props = [val("index", index.to_string()), val("class", class)];
    page.put_with("list-item", id, &props, |page| {
        let class = "text-xs font-semibold text-fg-muted flex-1 min-w-0 truncate";
        page.text(&format!("{id}-label"), label, class);
        more(page);
    });
}

fn side(contacts: &Contacts, i: usize, side: &Side) -> Part {
    let id = format!("place-{i}");
    let place = match side {
        Side::Place(place) => place,
        Side::Heading(label) => {
            return Part::new("source-item", id, |id, page| {
                let props = [
                    val("index", i.to_string()),
                    val("label", *label),
                    flag("heading"),
                    flag("collapsible"),
                ];
                page.put("source-item", id, &props);
            });
        }
    };
    let is_renamed = match place {
        Place::Group(group) => contacts.renaming.as_ref() == Some(group),
        _ => false,
    };
    let (label, name) = about(contacts, place);
    Part::new("source-item", id, |id, page| {
        let mut props = vec![
            val("index", i.to_string()),
            val("label", label),
            val("icon", name),
        ];
        flag_if(&mut props, "editing", is_renamed);
        flag_if(&mut props, "highlighted", contacts.over == Some(i));
        page.put_with("source-item", id, &props, |page| {
            if is_renamed {
                page.slot("label", |page| {
                    let props = [
                        val("value", contacts.refused.as_deref().unwrap_or(label)),
                        val("variant", "inline"),
                        val("spelling", "off"),
                        val("events", "change"),
                        val("class", "flex-1 min-w-0"),
                    ];
                    page.put("text-field", "place-name", &props);
                });
                return;
            }
            let over = [
                val("class", "absolute inset-0"),
                val("events", "dragover,pointerdown"),
            ];
            page.put("view", &format!("{id}-in"), &over);
        });
    })
}

/// What the list of people is called
fn title_of_place(contacts: &Contacts) -> &str {
    match contacts.text.is_empty() {
        true => about(contacts, &contacts.place).0,
        false => tr!("Results"),
    }
}

/// Whether all that are there twice are shown, which can be made one at once
fn can_merge(contacts: &Contacts) -> bool {
    contacts.place == Place::Duplicates && can(contacts, "mergeall")
}

fn head(contacts: &Contacts) -> Vec<Part> {
    let mut all = Vec::new();
    let merge = || button("mergeall", tr!("Merge All"), "default");
    if contacts.is_stepping() {
        if contacts.is_narrow() {
            all.push(split::search_row_beside(search_field(contacts, "w-full")));
        }
        all.extend(can_merge(contacts).then(merge));
        return all;
    }
    let label = title_of_place(contacts);
    all.push(Part::new("text", "head-name", |id, page| {
        let class = "text-sm font-semibold text-fg truncate flex-1 min-w-0";
        page.text(id, label, class);
    }));
    if can_merge(contacts) {
        all.push(merge());
        return all;
    }
    let is_person = |r: &&Row| matches!(r, Row::Person(_));
    let count = contacts.rows.iter().filter(is_person).count();
    all.push(Part::new("text", "head-count", |id, page| {
        page.text(id, &count.to_string(), "text-xs text-fg-muted shrink-0");
    }));
    all
}

fn row(contacts: &Contacts, i: usize) -> Part {
    let id = format!("row-{i}");
    let person = match &contacts.rows[i] {
        Row::Heading(letter) => {
            return Part::new("list-item", id, |id, page| {
                heading(id, i, letter, page, |_| ());
            });
        }
        Row::Same(set, count) => {
            let label = trn!("{count} card", "{count} cards", *count);
            return Part::new("list-item", id, |id, page| {
                heading(id, i, &label, page, |page| {
                    // Translators: Makes one contact out of several
                    let props = [val("label", tr!("Merge")), val("size", "sm")];
                    page.put("button", &format!("do-same-{set}"), &props);
                });
            });
        }
        Row::Person(at) => &contacts.people[*at],
    };
    // The company is the name if there is no other.
    let company = Some(&*person.company).filter(|c| !c.is_empty() && *c != person.name);
    Part::new("list-item", id, |id, page| {
        let props = [val("index", i.to_string()), val("class", "w-full h-full")];
        page.put_with("list-item", id, &props, |page| {
            let inside = [
                val("class", "w-full h-full flex-row items-center gap-2.5 px-2"),
                val("events", "pointerdown"),
            ];
            page.put_with("view", &format!("{id}-in"), &inside, |page| {
                name_of(contacts, id, person, company, page);
            });
        });
    })
}

fn name_of(contacts: &Contacts, id: &str, person: &Person, company: Option<&str>, page: &mut Page) {
    let title = person.title();
    badge(
        contacts,
        &format!("{id}-badge"),
        &person.id,
        person.name.trim(),
        SMALL,
        page,
    );
    page.view(&format!("{id}-text"), "flex-1 min-w-0 flex-col", |page| {
        page.text(
            &format!("{id}-name"),
            title,
            "text-sm text-fg truncate w-full",
        );
        if let Some(company) = company {
            let class = "text-xs text-fg-muted truncate w-full";
            page.text(&format!("{id}-company"), company, class);
        }
    });
}

// -- The card -------------------------------------------------------------------

fn paper(contacts: &Contacts) -> Part {
    if let Some(form) = &contacts.form {
        return fields(contacts, form);
    }
    match (&contacts.card, contacts.chosen.len()) {
        (_, 2..) => several(contacts),
        (Some(card), 1) => shown(contacts, card),
        (None, 1) => Part::new("view", "waiting", |id, page| page.view(id, "", |_| ())),
        _ if contacts.service.is_some() && !contacts.rows.is_empty() => {
            nothing(tr!("No Contact Selected"), "nothing")
        }
        _ => no_people(contacts, "nothing"),
    }
}

fn no_people(contacts: &Contacts, id: &str) -> Part {
    let text = match (&contacts.service, contacts.text.is_empty()) {
        (None, _) => tr!("The contacts service isn’t running"),
        (_, false) => tr!("No Results"),
        (_, true) => tr!("No Contacts"),
    };
    nothing(text, id)
}

fn nothing(text: &str, id: &str) -> Part {
    let nothing = Empty::new(text).icon("sf:person.crop.circle fd:x-office-address-book");
    nothing.part(id)
}

fn several(contacts: &Contacts) -> Part {
    let text = trn!("{count} contact", "{count} contacts", contacts.chosen.len());
    Part::new("view", "several", |id, page| {
        let class = "w-full h-full flex-col items-center justify-center gap-4 p-6";
        page.view(id, class, |page| {
            let name = "sf:person.2.crop.square.stack fd:system-users";
            icon("several-icon", name, "56", "opacity-50", page);
            page.text("several-text", &text, "text-lg font-semibold text-fg");
            page.view(
                "several-row",
                "flex-row flex-wrap justify-center gap-2",
                |page| {
                    for (name, label) in [
                        ("write", tr!("Email All")),
                        // Translators: Makes one contact out of several
                        ("merge", tr!("Merge")),
                        ("delete", tr!("Delete")),
                    ] {
                        let mut props = vec![val("label", label)];
                        flag_if(&mut props, "disabled", !can(contacts, name));
                        page.put("button", &format!("do-several-{name}"), &props);
                    }
                },
            );
        });
    })
}

/// The first letter is large, unless someone has written it like that themselves.
fn label_of(label: &str) -> String {
    let known = match label {
        "iphone" => "iPhone",
        // Translators: The phone number of a mobile phone
        "mobile" => tr!("Mobile"),
        // Translators: A phone number or address at home
        "home" => trc!("contact", "Home"),
        // Translators: A phone number or address at work
        "work" => trc!("contact", "Work"),
        "work mobile" => tr!("Work mobile"),
        // Translators: The main phone number
        "main" => trc!("contact", "Main"),
        "fax" => tr!("Fax"),
        "home fax" => tr!("Home fax"),
        "work fax" => tr!("Work fax"),
        // Translators: A small device for messages, and its number
        "pager" => tr!("Pager"),
        // Translators: A phone number in a car
        "car" => tr!("Car"),
        "other" => tr!("Other"),
        _ => "",
    };
    if !known.is_empty() {
        return known.to_owned();
    }
    let mut letters = label.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => String::new(),
    }
}

fn shown(contacts: &Contacts, card: &Card) -> Part {
    let title = card.title();
    let company = card.text("company");
    let job = [card.text("job"), card.text("department"), company];
    let job = job.into_iter().filter(|t| !t.is_empty() && *t != title);
    let job = job.collect::<Vec<_>>().join("  ·  ");
    let nickname = card.text("nickname");
    // What a button is about: the first number, address or place that there is
    let quick = [
        // Translators: The verb, on a button: call this phone number
        (tr!("Call"), 0, "sf:phone fd:call-start"),
        (trc!("button", "Mail"), 1, "sf:envelope fd:mail-message-new"),
        // Translators: Shows the address on a map
        (trc!("button", "Map"), 2, "sf:map fd:mark-location"),
    ];
    Part::new("scroll-view", "card-scroll", |_, page| {
        let class = "flex-col items-center px-6 pt-6 pb-safe-or-6 gap-1";
        page.scroll("card", "w-full h-full", class, |page| {
            badge(
                contacts,
                "card-badge",
                &card.id,
                &card.shown_name(),
                LARGE,
                page,
            );
            let class = "text-2xl font-bold text-fg text-center pt-2 shrink-0";
            page.text("card-name", &title, class);
            if !nickname.is_empty() {
                let class = "text-sm text-fg-muted text-center shrink-0";
                page.text("card-nickname", &format!("“{nickname}”"), class);
            }
            if !job.is_empty() {
                page.text(
                    "card-job",
                    &job,
                    "text-sm text-fg-muted text-center shrink-0",
                );
            }
            page.view("card-quick", "shrink-0 flex-row gap-2 py-3", |page| {
                if contacts.linked().is_some() {
                    let props = [
                        // Translators: Writes a message to this person
                        val("label", trc!("button", "Message")),
                        val("icon", "sf:message fd:chat-message-new"),
                        val("variant", "bubble"),
                    ];
                    page.put("button", "do-message", &props);
                }
                for (label, kind, icon) in quick {
                    let mut props = vec![
                        val("label", label),
                        val("icon", icon),
                        val("variant", "bubble"),
                    ];
                    flag_if(&mut props, "disabled", card.entries[kind].is_empty());
                    page.put("button", &format!("do-reach-{kind}-0"), &props);
                }
            });
            page.view(
                "card-all",
                "w-full max-w-[480px] shrink-0 flex-col",
                |page| {
                    for (kind, entries) in card.entries.iter().enumerate() {
                        for (i, entry) in entries.iter().enumerate() {
                            shown_entry(kind, i, &entry.label, &entry.value, page);
                        }
                    }
                    if contacts.linked().is_some() {
                        line("linked", tr!("Devices"), page, |page| {
                            page.view("linked-row", "w-full flex-row items-center", |page| {
                                page.text(
                                    "linked-text",
                                    tr!("Connected"),
                                    "text-sm text-fg flex-1",
                                );
                                let props = [
                                    val("label", tr!("Show")),
                                    val("variant", "ghost"),
                                    val("size", "sm"),
                                    val("class", "shrink-0"),
                                ];
                                page.put("button", "do-linked", &props);
                            });
                        });
                    }
                    if !card.birthday.is_empty() {
                        let mut text = card::show_birthday(&card.birthday);
                        if let Some(age) = card::age(&card.birthday, contacts.today) {
                            let age = trn!("{count} year old", "{count} years old", age);
                            text += &format!("  ·  {age}");
                        }
                        shown_text("birthday", tr!("Birthday"), &text, page);
                    }
                    if !card.groups.is_empty() {
                        shown_text("groups", tr!("Groups"), &card.groups.join(", "), page);
                    }
                    if !card.notes.trim().is_empty() {
                        let props = [
                            val("content", card.notes.trim_end()),
                            val("class", "text-sm text-fg w-full"),
                        ];
                        line("notes", trc!("remarks", "Notes"), page, |page| {
                            page.put("text", "shown-notes", &props)
                        });
                    }
                },
            );
        });
    })
}

/// A label at the left, and something next to it
fn line(name: &str, label: &str, page: &mut Page, inside: impl FnOnce(&mut Page)) {
    let class = "w-full flex-row items-start gap-3 py-2 border-b border-line-faint";
    page.view(&format!("line-{name}"), class, |page| {
        let class = "text-xs text-fg-muted w-20 shrink-0 text-end pt-0.5 truncate";
        page.text(&format!("line-{name}-label"), label, class);
        page.view(
            &format!("line-{name}-in"),
            "flex-1 min-w-0 flex-col",
            inside,
        );
    });
}

fn shown_text(name: &str, label: &str, text: &str, page: &mut Page) {
    line(name, label, page, |page| {
        page.text(&format!("shown-{name}"), text, "text-sm text-fg w-full");
    });
}

fn shown_entry(kind: usize, i: usize, label: &str, value: &str, page: &mut Page) {
    let (name, _) = KINDS[kind];
    let lines = match name {
        "addresses" => card::show_address(value),
        _ => vec![value.to_owned()],
    };
    if lines.iter().all(|l| l.trim().is_empty()) {
        return;
    }
    let class = "w-full flex-row items-center gap-3 py-1.5 border-b border-line-faint";
    let props = [val("class", class), val("events", "pointerdown")];
    let id = format!("entry-{kind}-{i}");
    page.put_with("view", &id, &props, |page| {
        let class = "text-xs text-fg-muted w-20 shrink-0 text-end truncate";
        page.text(&format!("{id}-label"), &label_of(label), class);
        let url = card::url_of(name, value);
        if name == "urls" && url.is_some() {
            page.view(&format!("{id}-lines"), "flex-1 min-w-0 flex-row", |page| {
                let props = [
                    val("label", value),
                    val("size", "sm"),
                    val("class", "max-w-full"),
                    val("url", url.unwrap_or_default()),
                ];
                page.put("hyperlink", &format!("pop-reach-{kind}-{i}"), &props);
            });
            return;
        }
        page.view(&format!("{id}-lines"), "flex-1 min-w-0 flex-col", |page| {
            for (n, line) in lines.iter().enumerate() {
                page.text(
                    &format!("{id}-{n}"),
                    line,
                    "text-sm text-fg truncate w-full",
                );
            }
        });
        if url.is_some() {
            // Translators: The verb, on a button: call this phone number
            let label = [
                tr!("Call"),
                trc!("button", "Email"),
                trc!("button", "Map"),
                tr!("Open"),
            ][kind];
            let props = [
                val("label", label),
                val("variant", "ghost"),
                val("size", "sm"),
                val("class", "shrink-0"),
            ];
            page.put("button", &format!("pop-reach-{kind}-{i}"), &props);
        }
    });
}

// -- The form -------------------------------------------------------------------

fn fields(contacts: &Contacts, form: &Form) -> Part {
    let start = format!("in{}", form.number);
    let field =
        |page: &mut Page, name: &str, value: &str, hint: &str, events: &str, class: &str| {
            let props = [
                val("value", value),
                val("placeholder", hint),
                val("events", events),
                val("spelling", "off"),
                val("class", class),
            ];
            page.put("text-field", &format!("{start}-{name}"), &props);
        };
    let is_new = form.card.id.is_empty();
    Part::new("view", "form", |id, page| {
        page.view(id, "w-full h-full flex-col", |page| {
            let class =
                "w-full px-4 py-2 shrink-0 flex-row items-center gap-2 border-b border-line-faint";
            page.view("form-head", class, |page| {
                let title = if is_new {
                    tr!("New contact")
                } else {
                    tr!("Edit contact")
                };
                let class = "text-sm font-semibold text-fg truncate flex-1 min-w-0";
                page.text("form-title", title, class);
                button("cancel", tr!("Cancel"), "default").draw(page);
                button("done", tr!("Save"), "primary").draw(page);
            });
            let class = "flex-col items-center px-4 pt-4 pb-safe-or-6";
            page.scroll("form-all", "w-full flex-1 min-h-0", class, |page| {
                page.view(
                    "form-in",
                    "w-full max-w-[480px] shrink-0 flex-col gap-2",
                    |page| {
                        photo(contacts, form, page);
                        for (name, label, is_usual) in NAMES {
                            if is_usual || form.has_more {
                                let value = form.first.text(name);
                                let label = tr_now!(label);
                                field(page, name, value, label, TYPED, "w-full shrink-0");
                            }
                        }
                        if !form.has_more {
                            page.view("form-more", "w-full shrink-0 flex-row", |page| {
                                button("more", tr!("More Fields"), "ghost").draw(page);
                            });
                        }
                        for (kind, (_, title)) in KINDS.iter().enumerate() {
                            let class = "text-xs font-semibold text-fg-muted pt-2 shrink-0";
                            page.text(&format!("kind-{kind}"), tr_now!(title), class);
                            for i in 0..form.card.entries[kind].len() {
                                entry(form, kind, i, page);
                            }
                        }
                        let class = "text-xs font-semibold text-fg-muted pt-2 shrink-0";
                        page.text("form-birthday", tr!("Birthday"), class);
                        let day = &form.first.birthday;
                        let day = if day.is_empty() {
                            String::new()
                        } else {
                            card::show_birthday(day)
                        };
                        let (day_of_year, whole) = ("--04-12", "1985-04-12");
                        let hint = tr!(
                            "{date} or {short_date}",
                            date = card::show_birthday(whole),
                            short_date = card::show_birthday(day_of_year)
                        );
                        field(page, "birthday", &day, &hint, "change", "w-full shrink-0");
                        page.text("form-notes", trc!("remarks", "Notes"), class);
                        let notes = [
                            val("value", &*form.first.notes),
                            val("placeholder", trc!("remarks", "Notes")),
                            val("events", TYPED),
                            val("class", "w-full shrink-0"),
                            flag("multiline"),
                            flag("grow"),
                            val("rows", "3"),
                        ];
                        page.put("text-field", &format!("{start}-notes"), &notes);
                        if is_new && contacts.books.len() > 1 {
                            page.text("form-book", tr!("Address book"), class);
                            book(contacts, form, page);
                        }
                    },
                );
            });
        });
    })
}

fn photo(contacts: &Contacts, form: &Form, page: &mut Page) {
    let has_photo = form.card.has_photo || form.photo.as_ref().is_some_and(|p| !p.is_empty());
    // Until it is saved, only its name is known here.
    let new = form.photo.as_deref().filter(|p| !p.is_empty());
    let new = new.map(|path| shorten(path.rsplit('/').next().unwrap_or(path), 30));
    page.view(
        "form-photo",
        "w-full pb-2 shrink-0 flex-row items-center gap-4",
        |page| {
            // A picture that is about to be gone isn't shown any more.
            let who = if form.photo.is_some() {
                ""
            } else {
                &*form.card.id
            };
            badge(
                contacts,
                "form-badge",
                who,
                &form.card.shown_name(),
                LARGE,
                page,
            );
            page.view(
                "form-photo-in",
                "flex-1 min-w-0 flex-col items-start gap-1.5",
                |page| {
                    if let Some(new) = &new {
                        page.text(
                            "form-photo-name",
                            new,
                            "text-xs text-fg-muted truncate w-full",
                        );
                    }
                    button("photo", tr!("Choose Photo…"), "default").draw(page);
                    if has_photo {
                        button("remove-photo", tr!("Remove Photo"), "ghost").draw(page);
                    }
                },
            );
        },
    );
}

/// Options for a `select`, without what would end their labels
fn options<'a>(all: impl IntoIterator<Item = (&'a str, String)>) -> Prop {
    let line =
        |(name, label): (&str, String)| format!("{name}={}", label.replace(['\n', '='], " "));
    let all: Vec<_> = all.into_iter().map(line).collect();
    val("options", all.join("\n"))
}

fn book(contacts: &Contacts, form: &Form, page: &mut Page) {
    let own = contacts.books.iter().filter(|b| !b.is_read_only);
    let first = own.clone().next().map_or("", |b| &*b.id);
    let now = match &*form.card.book {
        "" => first,
        book => book,
    };
    let props = [
        options(own.map(|b| (&*b.id, b.label.clone()))),
        val("value", now),
        val("events", "change"),
        val("class", "w-full shrink-0"),
    ];
    page.put("select", &format!("in{}-book", form.number), &props);
}

/// A line of the form, for a number or an address
fn entry(form: &Form, kind: usize, i: usize, page: &mut Page) {
    let (name, title) = KINDS[kind];
    let title = tr_now!(title);
    let start = format!("in{}", form.number);
    let label = &*form.card.entries[kind][i].label;
    // Those that came later were empty at first.
    let first = form.first.entries[kind].get(i);
    let value = first.map_or("", |e| &*e.value);
    let class = "w-full shrink-0 flex-row items-start gap-2";
    page.view(&format!("form-{kind}-{i}"), class, |page| {
        if form.naming == Some((kind, i)) {
            let props = [
                val("value", label),
                // Translators: What an address or number of a contact is called, such as “Home” or “Work”
                val("placeholder", tr!("Label")),
                val("events", "change"),
                val("class", "w-[120px] shrink-0"),
                flag("autofocus"),
            ];
            page.put("text-field", &format!("{start}-name-{kind}-{i}"), &props);
        } else {
            let known = card::labels(name);
            let mut all: Vec<_> = known.iter().map(|l| (*l, label_of(l))).collect();
            if !known.contains(&label) {
                all.push((label, label_of(label)));
            }
            all.push((OWN, tr!("Custom…").to_owned()));
            let props = [
                options(all),
                val("value", label),
                val("events", "change"),
                val("class", "w-[120px] shrink-0"),
            ];
            page.put("select", &format!("{start}-label-{kind}-{i}"), &props);
        }
        // What else is in a file stays as it is, see `FIELDS.md`.
        let format = match name {
            "phones" => "phone",
            "emails" => "email",
            "urls" => "website",
            _ => "",
        };
        let field = |page: &mut Page, id: &str, value: &str, hint: &str| {
            let mut props = vec![
                val("value", value),
                val("placeholder", hint),
                val("spelling", "off"),
                val("events", "input,change"),
                val("class", "w-full"),
            ];
            props.extend((!format.is_empty()).then(|| val("format", format)));
            page.put("text-field", id, &props);
        };
        page.view(
            &format!("form-{kind}-{i}-in"),
            "flex-1 min-w-0 flex-col gap-1.5",
            |page| {
                if name != "addresses" {
                    return field(page, &format!("{start}-value-{kind}-{i}"), value, title);
                }
                let parts = card::split_address(value);
                for (hint, part) in PARTS {
                    let id = format!("{start}-part-{kind}-{i}-{part}");
                    field(page, &id, &parts[part], tr_now!(hint));
                }
            },
        );
    });
}

// -- Menus ----------------------------------------------------------------------

/// Whether something can be done now
pub fn can(contacts: &Contacts, name: &str) -> bool {
    let count = contacts.chosen.len();
    let is_there = contacts.service.is_some();
    let has_form = contacts.form.is_some();
    let is_group = matches!(contacts.place, Place::Group(_));
    match name.split_once('-').map_or(name, |(first, _)| first) {
        "new" => {
            is_there
                && (contacts.books.is_empty() || contacts.books.iter().any(|b| !b.is_read_only))
        }
        "edit" => count == 1 && !has_form && contacts.card.is_some() && contacts.can_change(),
        "done" | "cancel" => has_form,
        "delete" | "groups" if name != "groups" => contacts.can_change(),
        "in" => contacts.can_change(),
        "merge" => count > 1 && contacts.can_change(),
        "mergeall" => !contacts.rows.is_empty(),
        "copy" | "export" | "share" => count > 0,
        "write" => match count {
            0 => is_group && !contacts.rows.is_empty(),
            1 => contacts
                .card
                .as_ref()
                .is_some_and(|c| !c.entries[1].is_empty()),
            _ => true,
        },
        "exportall" | "newgroup" | "import" | "undo" | "redo" | "duplicates" => is_there,
        "renamegroup" | "deletegroup" => is_group,
        "message" | "linked" => contacts.linked().is_some(),
        "openvalue" => contacts.menu.is_some_and(|(kind, at)| {
            let entry = contacts
                .card
                .as_ref()
                .and_then(|c| c.entries.get(kind)?.get(at));
            entry.is_some_and(|e| card::url_of(KINDS[kind].0, &e.value).is_some())
        }),
        _ => true,
    }
}

/// `start` is in all IDs, as the same can be in several menus.
fn items(contacts: &Contacts, start: &str, title: &str, items: &[Item], page: &mut Page) {
    byo_kit::menus::items(byo_kit::here!(), page, start, title, items, |item| {
        if let Some(sort) = item.name.strip_prefix("sort-") {
            item.choose(contacts.sort == sort);
        }
        let mut is_possible = can(contacts, item.name);
        if item.name == "groups-of" {
            let own = contacts.card.as_ref().map_or(&[][..], |c| &c.groups[..]);
            let groups = contacts.all_groups().into_iter().enumerate();
            let groups = groups.map(|(i, group)| {
                let mut props = vec![val("label", &*group), val("type", "checkbox")];
                flag_if(&mut props, "checked", own.contains(&group));
                (format!("{start}-in-{i}"), props)
            });
            item.inside = groups.collect();
            is_possible &= !item.inside.is_empty();
        }
        item.disable(!is_possible);
    });
}

fn titles(contacts: &Contacts) -> Vec<Part> {
    let menus = MENUS.iter().map(|(title, all)| {
        Part::new("menu-item", format!("title-{title}"), |id, page| {
            page.put_with(
                "menu-item",
                id,
                &byo_kit::bar::title(byo_kit::here!(), title),
                |page| {
                    items(contacts, "menu", title, all, page);
                },
            );
        })
    });
    menus.collect()
}

/// A menu where the pointer is
pub fn popup(contacts: &Contacts, all: &[Item], event: &[Prop], page: &mut Page) {
    byo_kit::context::open_with("popup", event, page, |page| {
        items(contacts, "pop", "popup", all, page);
    });
}

/// What is at the pointer while someone drags people
pub fn dragged(id: &str, title: &str, seat: &str, page: &mut Page) {
    let badge = byo_kit::drags::Badge {
        types: VCARD,
        actions: "copy,move",
        icon: "sf:person.crop.circle fd:x-office-address-book",
        title,
        more: Vec::new(),
    };
    badge.draw(id, seat, page);
}
