//! What the window looks like. What is in the sheets is in `sheets.rs`.

use byo::Prop;
use byo_kit::empty::Empty;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts, Sent, flag_if};
use byo_kit::{form, formats, menus, split};

use crate::actions::{self, ACTIONS, How};
use crate::features::{Allow, End, Feature, Grant, SECTIONS};
use crate::model::{Account, Device, Group, Member, OWN, Person, State};
use crate::sheets::can_compare;
use crate::tasks::TASKS;
use crate::{APP, App, Place, family, features, sheets, words};

/// A `navigation-view` has only one of its two parts below that.
pub const NARROW: f64 = 672.0;

/// The menu bar: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
pub const MENUS: [(&str, &[Item]); 8] = [
    (
        "File",
        &[
            ("add-device", "Add Device…", "Ctrl+N"),
            ("add-person", "Add Person…", "Ctrl+Shift+N"),
            LINE,
            ("family", "Set Up Family…", ""),
            ("shared-group", "New Shared Group…", ""),
            ("new-group", "New List…", ""),
            LINE,
            ("setup", "Set Up This Device…", ""),
            ("join-child", "Set Up a Child’s Device…", ""),
            ("recover", "Get Back In to Your Account…", ""),
            ("replace", "Replace a Device…", ""),
            ("delete-account", "Delete Account…", ""),
            LINE,
            ("close", "Close", "Ctrl+W"),
        ],
    ),
    (
        "Edit",
        &[
            ("rename", "Rename…", ""),
            ("remove", "Remove…", "Ctrl+Backspace"),
        ],
    ),
    (
        "Device",
        &[
            ("send", "Send Files…", "Ctrl+Shift+S"),
            ("files", "Open Files", "Ctrl+Shift+F"),
            ("apps", "Remote Apps", ""),
            ("desktop", "Remote Desktop", ""),
            LINE,
            ("mirror", "Show My Screen There", ""),
            ("input", "Use as Trackpad and Keyboard", ""),
            ("sound", "Play Sound There", ""),
            LINE,
            ("backup", "Back Up There…", ""),
            ("ring", "Ring", ""),
            LINE,
            ("lost", "Lost Device…", ""),
        ],
    ),
    (
        "Person",
        &[
            ("compare", "Compare Numbers…", ""),
            ("contact", "Choose Contact…", ""),
            ("help", "Help Get Back In…", ""),
            LINE,
            ("block", "Block…", ""),
            ("unblock", "Unblock", ""),
        ],
    ),
    (
        "Group",
        &[
            ("invite-member", "Invite…", ""),
            ("child-device", "Add a Child’s Device…", ""),
            LINE,
            ("leave-group", "Leave…", ""),
        ],
    ),
    (
        "Sharing",
        &[
            ("pause", "Pause All Sharing", ""),
            ("visible", "Visible to Everyone", ""),
            ("receive", "Receive from Anyone Nearby", ""),
            ("guest", "Guest Pass…", ""),
            LINE,
            ("server", "Server", ""),
            ("remote", "Remote Access", ""),
            ("management", "Management", ""),
            ("back-in", "Getting Back In", ""),
        ],
    ),
    (
        "View",
        &[
            ("toolbar", "Customize Toolbar…", ""),
            ("full", "Full Screen", "Ctrl+Alt+F"),
        ],
    ),
    (
        "Help",
        &[
            ("get-help", "Get Help…", ""),
            ("help-someone", "Help Someone…", ""),
        ],
    ),
];

const PLUS: &str = "sf:plus fd:list-add";
const PERSON: &str = "sf:person.crop.circle fd:avatar-default";
const PEOPLE: &str = "sf:person.2 fd:system-users";
const ADD_PERSON: &str = "sf:person.badge.plus fd:list-add-user fd:contact-new";
const DEVICES: &str = "sf:laptopcomputer.and.iphone fd:computer-laptop fd:computer";
const PAUSE: &str = "sf:pause fd:media-playback-pause";
const WARNING: &str = "sf:exclamationmark.triangle fd:dialog-warning";
const BACK: &str = "sf:lifepreserver fd:help-browser";
const LOCK: &str = "sf:key fd:dialog-password";

const REMOTE: &str = "sf:lock.laptopcomputer fd:system-lock-screen";
const MANAGE: &str = "sf:wrench.and.screwdriver fd:preferences-system";
const FOLDERS: &str = "sf:folder.badge.person.crop fd:folder-publicshare";
const SERVER: &str = "sf:server.rack fd:network-server";

/// When the passphrase for remote access is asked for
pub const WHEN: [(&str, &str); 4] = [
    ("once", "Once for each device"),
    ("month", "After 30 days"),
    ("always", "Every time"),
    ("here", "Only at the computer itself"),
];

const MUTED: &str = "text-sm text-fg-muted shrink-0";

/// What the window got last, so that only what is different is sent
#[derive(Default)]
pub struct Drawn {
    sent: Sent,
    bar: Parts,
    places: Parts,
    page: Parts,
    titles: Parts,
    sheet: sheets::Drawn,
}

pub fn window(page: &mut Page) {
    let window = [
        val("title", "Devices"),
        val("app-id", APP),
        val("width", "860"),
        val("height", "640"),
        val("min-width", "340"),
        val("min-height", "320"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
    ];
    let body = [
        val("class", byo_kit::page::WINDOW),
        val("events", "keydown,resize"),
        flag("focusable"),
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
                    page.slot("sidebar", |page| {
                        let class = "w-full h-full flex-col bg-raised rounded-bl-concentric";
                        page.view("side", class, |page| {
                            let list = [val("count", "0"), val("class", "w-full flex-1 min-h-0")];
                            page.put("source-list", "places", &list);
                            page.view("side-below", "w-full shrink-0 p-2 pb-safe-offset-2", |page| {
                                let help = [
                                    val("label", "Get Help…"),
                                    val("variant", "ghost"),
                                    val("size", "sm"),
                                ];
                                page.put("button", "go-get-help", &help);
                            });
                        });
                    });
                    let class = "flex-col items-center px-5 pt-5 pb-safe-offset-5";
                    page.scroll("page", "w-full h-full", class, |page| {
                        // Other programs can't allow themselves anything by pressing what is in here.
                        let all = [
                            val("class", "w-full max-w-2xl flex-col gap-3 flex-1"),
                            flag("only-people"),
                        ];
                        page.put_with("view", "all", &all, |_| ());
                    });
                });
            });
        });
    });
    page.put("menu", "bar", &[val("window", "w")]);
}

fn navigation(app: Option<&App>) -> Vec<Prop> {
    let is_ready = app.is_some_and(|a| a.model.is_ready());
    let is_choosing = is_ready && app.is_some_and(|a| a.is_choosing);
    let title = app.filter(|_| is_ready).map(App::name_of_place);
    let mut props = vec![
        val("toolbar", "bar-top"),
        val("title", title.unwrap_or_else(|| "Devices".to_owned())),
        val("sidebar-title", "Devices"),
        val("class", "w-full h-full"),
        val("showing", if is_choosing { "sidebar" } else { "content" }),
        val("name", APP),
        val("sidebar-width", "220"),
        flag("collapsible"),
    ];
    // Without an account, there is nothing to choose from.
    props.extend(match is_ready {
        true => [Prop::remove("panes"), Prop::remove("can-go-back")],
        false => [val("panes", "content"), val("can-go-back", "false")],
    });
    props
}

impl Drawn {
    pub fn update(&mut self, app: &App, page: &mut Page) {
        let nav = navigation(Some(app));
        self.sent.patch("navigation-view", "nav", &nav, page);
        self.bar.update_in("toolbar", "bar-top", toolbar(app), page);
        let rows = rows(app);
        let at = rows
            .iter()
            .position(|r| r.place.as_ref() == Some(&app.place));
        let list = [
            val("count", rows.len().to_string()),
            val("selected", at.map_or(String::new(), |i| i.to_string())),
        ];
        self.sent.patch("source-list", "places", &list, page);
        let items = rows.iter().enumerate().map(|(i, row)| side(i, row));
        self.places
            .update_in("source-list", "places", items.collect(), page);
        self.page.update("all", content(app), page);
        self.titles.update_in("menu", "bar", titles(app), page);
        self.sheet.update(app, page);
    }
}

// -- The sidebar -------------------------------------------------------------------------------

/// Something at the left
struct Row {
    /// Nothing for a heading
    place: Option<Place>,
    label: String,
    icon: &'static str,
    detail: String,
    level: u8,
    badge: usize,
}

fn heading(label: &str) -> Row {
    Row {
        place: None,
        label: label.to_owned(),
        icon: "",
        detail: String::new(),
        level: 0,
        badge: 0,
    }
}

fn entry(place: Place, label: &str, icon: &'static str) -> Row {
    Row {
        place: Some(place),
        icon,
        ..heading(label)
    }
}

fn rows(app: &App) -> Vec<Row> {
    let model = &app.model;
    if !model.is_ready() {
        return Vec::new();
    }
    let person = |p: &Person, level| Row {
        level,
        ..entry(Place::Person(p.id.clone()), &p.name, PERSON)
    };
    let this = model.this();
    let icon = words::icon(this.map_or("", |d| &*d.kind));
    let mut all = vec![
        entry(Place::This, "This Device", icon),
        entry(Place::Folders, "Shared Folders", FOLDERS),
        entry(Place::BackIn, "Getting Back In", BACK),
    ];
    if model.is_child() {
        all.push(entry(Place::Rules, "What Adults Can Decide", PEOPLE));
    }

    let requests = requests(app);
    if !requests.is_empty() {
        all.push(Row {
            badge: requests.len(),
            ..heading("Requests")
        });
        all.extend(requests);
    }

    all.push(heading("My Devices"));
    let own = model.devices.iter().filter(|d| d.is_own && !d.is_this);
    all.extend(own.map(|d| Row {
        icon: if d.is_unconfirmed {
            WARNING
        } else {
            words::icon(&d.kind)
        },
        detail: match d.state {
            _ if d.is_unconfirmed => "Not confirmed".to_owned(),
            _ if d.has_not_rejoined => "Not rejoined".to_owned(),
            State::Online => "Online".to_owned(),
            State::Asleep => "Asleep".to_owned(),
            State::Offline => String::new(),
        },
        ..entry(Place::Device(d.id.clone()), &d.name, "")
    }));
    all.push(entry(
        Place::Group(OWN.to_owned()),
        "All My Devices",
        DEVICES,
    ));

    all.push(entry(Place::Remote, "Remote Access", REMOTE));
    all.push(entry(Place::Management, "Management", MANAGE));

    let mut hosts = model.hosts().peekable();
    if hosts.peek().is_some() {
        all.push(heading("Guest Passes"));
        all.extend(
            hosts.map(|h| entry(Place::Device(h.id.clone()), &h.name, words::icon(&h.kind))),
        );
    }

    // Each person is only there once, in the first of their groups.
    let of = |state: &'static str| model.people.iter().filter(move |p| p.state == state);
    let shared: Vec<_> = model
        .groups
        .iter()
        .filter(|g| g.is_shared && !g.is_invitation())
        .collect();
    let is_in = |p: &Person, g: &Group| match g.is_shared {
        true => model
            .members
            .iter()
            .any(|m| m.group == g.id && m.person == p.id),
        false => p.groups.contains(&g.id),
    };
    let lists = model.lists();
    let in_order: Vec<_> = shared.iter().chain(&lists).copied().collect();
    let group_of = |p: &Person| in_order.iter().position(|g| is_in(p, g));
    all.push(heading("Groups"));
    for (i, group) in in_order.iter().enumerate() {
        if i == shared.len() {
            if !model.has_family() && !model.is_child() {
                all.push(entry(Place::NoFamily, "Set Up Family…", PEOPLE));
            }
            all.push(heading("People"));
        }
        let place = Place::Group(group.id.clone());
        all.push(entry(place, &group.name, PEOPLE));
        let members = of("accepted").filter(|p| group_of(p) == Some(i));
        all.extend(members.map(|p| person(p, 1)));
    }
    all.extend(
        of("accepted")
            .filter(|p| group_of(p).is_none())
            .map(|p| person(p, 0)),
    );

    if of("blocked").next().is_some() {
        all.push(heading("Blocked"));
        all.extend(of("blocked").map(|p| person(p, 0)));
    }
    all
}

/// Who wants something, or was asked. They never open a sheet by themselves, so nobody agrees to something that has just
/// come up below the pointer.
fn requests(app: &App) -> Vec<Row> {
    let model = &app.model;
    let shown = match &app.sheet {
        Some(sheets::Sheet::Pair(pair)) => pair.invite.as_deref(),
        _ => None,
    };
    let people = model.people.iter().filter_map(|p| {
        let detail = match &*p.state {
            "asks" => "",
            "asked" => "Asked",
            "accepted" if p.is_recovering => "Needs help",
            "accepted" if p.was_recovered => "Recovered",
            _ => return None,
        };
        Some(Row {
            detail: detail.to_owned(),
            ..entry(Place::Person(p.id.clone()), &p.name, PERSON)
        })
    });
    let invites = model.invites.iter().filter(|i| {
        matches!(&*i.state, "compare" | "asks") && !i.is_for_guest && shown != Some(&*i.id)
    });
    let invites = invites.map(|i| {
        let icon = if i.is_for_person { PERSON } else { DEVICES };
        entry(Place::Invite(i.id.clone()), sheets::name_of(i), icon)
    });
    let groups = model.groups.iter().filter(|g| g.has_question());
    let groups = groups.map(|g| Row {
        detail: if g.is_invitation() {
            "Invitation"
        } else {
            "New role"
        }
        .to_owned(),
        ..entry(Place::Group(g.id.clone()), &g.name, PEOPLE)
    });
    let questions = model.questions.iter().map(|q| {
        let child = model.person(&q.child).map_or("Child", |p| &*p.name);
        Row {
            detail: "Asks you".to_owned(),
            ..entry(Place::Question(q.id.clone()), child, PERSON)
        }
    });
    people
        .chain(invites)
        .chain(groups)
        .chain(questions)
        .collect()
}

/// What is chosen with a line of the sidebar
pub fn place_at(app: &App, at: usize) -> Option<Place> {
    rows(app).into_iter().nth(at)?.place
}

fn side(i: usize, row: &Row) -> Part {
    Part::new("source-item", format!("place-{i}"), |id, page| {
        let mut props = vec![val("index", i.to_string()), val("label", &*row.label)];
        flag_if(&mut props, "heading", row.place.is_none());
        let more = [("icon", row.icon), ("detail", &*row.detail)];
        let more = more.into_iter().filter(|(_, value)| !value.is_empty());
        props.extend(more.map(|(name, value)| val(name, value)));
        props.extend((row.level > 0).then(|| val("level", row.level.to_string())));
        props.extend((row.badge > 0).then(|| val("badge", row.badge.to_string())));
        page.put("source-item", id, &props);
    })
}

// -- The toolbar and the menus -------------------------------------------------------------------

fn toolbar(app: &App) -> Vec<Part> {
    let is_ready = app.model.is_ready();
    let button = |name: &'static str, icon: &str, label: &str, is_on: bool| {
        let mut props = vec![val("name", name), val("label", label), val("icon", icon)];
        flag_if(&mut props, "selected", is_on);
        flag_if(&mut props, "disabled", !can(app, name));
        Part::new("button", format!("do-{name}"), |id, page| {
            page.put("button", id, &props);
        })
    };
    let is_paused = app.model.account.as_ref().is_some_and(|a| a.is_paused);
    let toggle = (is_ready && !app.is_narrow()).then(|| split::toggle("nav"));
    let rest = [
        button("add-device", PLUS, "Add Device", false),
        button("add-person", ADD_PERSON, "Add Person", false),
        Part::new("toolbar-space", "space", |id, page| {
            page.put("toolbar-space", id, &[flag("flexible")]);
        }),
        button("pause", PAUSE, "Pause All Sharing", is_paused),
    ];
    toggle.into_iter().chain(rest).collect()
}

/// Whether something can be done now
pub fn can(app: &App, name: &str) -> bool {
    let model = &app.model;
    let is_ready = model.is_ready();
    let person = match &app.place {
        Place::Person(id) => model.person(id).filter(|_| is_ready),
        _ => None,
    };
    let device = match &app.place {
        Place::Device(id) => model.device(id).filter(|_| is_ready),
        _ => None,
    };
    let group = match &app.place {
        Place::Group(id) => model.group(id).filter(|_| is_ready),
        _ => None,
    };
    let is_person = |states: &[&str]| person.is_some_and(|p| states.contains(&&*p.state));
    match name {
        "close" | "toolbar" | "full" => true,
        "add-device" | "add-person" => model.account.is_some(),
        "setup" | "join" | "join-child" | "recover" => model.account.is_some() && !is_ready,
        "new-group" | "server" | "change-server" | "remote" | "pause" | "visible" | "back-in"
        | "trust" | "print-kit" | "save-kit" | "passphrase" | "management" | "get-help"
        | "help-someone" | "allow-management" | "setup-code" => is_ready,
        // Whom a child lets in is up to the adults.
        "receive" | "guest" => is_ready && !model.is_child(),
        // Children need an adult to leave their family.
        "delete-account" => is_ready && !model.is_child(),
        "replace" => is_ready && !sheets::old_devices(app).is_empty(),
        "lost" => device.is_some_and(|d| d.is_own && !d.is_unconfirmed),
        "found" => device.is_some_and(|d| d.is_own && !d.lost.is_empty()),
        "team-code" => {
            group.is_some_and(|g| g.is_shared && g.role == "administrator" && !g.is_invitation())
        }
        _ if name.starts_with("task-") => {
            let devices = app.managed();
            let can = |d: &Device| {
                d.state == State::Online
                    && !d.is_unconfirmed
                    && d.tasks.iter().any(|t| *t == name["task-".len()..])
            };
            let is_possible = |id: &String| model.device(id).is_some_and(can);
            is_ready && !devices.is_empty() && devices.iter().all(is_possible)
        }
        "remove-server" => is_ready && model.account.as_ref().is_some_and(|a| !a.server.is_empty()),
        "password" => {
            let is_offered = model.account.as_ref().is_some_and(|a| a.has_passwords);
            is_ready && (is_offered || model.has_password())
        }
        "forget-password" => is_ready && model.has_password(),
        "forget-passphrase" => is_ready && model.account.as_ref().is_some_and(|a| a.has_passphrase),
        "review" => is_ready && model.unconfirmed().next().is_some(),
        "confirm-device" => device.is_some_and(|d| d.is_own && d.is_unconfirmed),
        "family" => is_ready && !model.has_family() && !model.is_child(),
        "shared-group" => is_ready && !model.is_child(),
        "invite-member" => group.is_some_and(Group::can_invite),
        "child-device" => group.is_some_and(|g| g.is_organizer() && g.kind != "team"),
        "join-group" => group.is_some_and(Group::has_question),
        "decline-group" => group.is_some_and(Group::is_invitation),
        "refuse-role" => group.is_some_and(|g| g.has_question() && !g.is_invitation()),
        "leave-group" => group.is_some_and(|g| model.can_leave(g)),
        "children" => app.children().is_some(),
        "allow" | "deny" => match &app.place {
            // Nobody should allow what this version can't explain.
            Place::Question(id) => {
                let question = model.question(id);
                question.is_some_and(|q| name == "deny" || family::is_known(&q.what))
            }
            _ => false,
        },
        "refuse" => is_ready && model.account.as_ref().is_some_and(|a| a.is_recovering),
        "rename" | "remove" => match &app.place {
            _ if !is_ready => false,
            Place::This => model.this().is_some(),
            Place::Device(_) => device.is_some_and(|d| d.is_own),
            Place::Group(id) => model
                .group(id)
                .is_some_and(|g| g.is_own_list() || name == "rename" && g.is_organizer()),
            // The name is that of the contact, or what they call themselves.
            Place::Person(_) => name == "remove" && person.is_some(),
            _ => false,
        },
        "block" => is_person(&["accepted", "asks"]),
        "unblock" => is_person(&["blocked"]),
        "accept" | "decline" => is_person(&["asks"]),
        "compare" => person.is_some_and(can_compare),
        "help" => is_person(&["accepted"]),
        "contact" => is_person(&["accepted"]) && app.contacts.is_some(),
        "open-invite" | "refuse-invite" => matches!(app.place, Place::Invite(_)),
        _ => {
            let action = actions::find(name).zip(device);
            action.is_some_and(|(action, device)| {
                let has_opener = action.how != How::Folder || app.opener.is_some();
                action.is_possible(device)
                    && has_opener
                    && !device.is_unconfirmed
                    && !device.has_not_rejoined
            })
        }
    }
}

fn titles(app: &App) -> Vec<Part> {
    let account = app.model.account.as_ref();
    menus::draw(&MENUS, |item| {
        item.disable(!can(app, item.name));
        match item.name {
            "pause" => item.check(account.is_some_and(|a| a.is_paused)),
            "visible" => item.check(account.is_some_and(|a| left(app, a.visible).is_some())),
            "receive" => item.check(account.is_some_and(|a| left(app, a.receiving).is_some())),
            _ => {}
        }
    })
}

/// For how many seconds something still is so, such as that everyone sees this device
fn left(app: &App, until: Option<i64>) -> Option<i64> {
    let left = until?.saturating_sub(app.now);
    (left > 0).then_some(left)
}

// -- The page ------------------------------------------------------------------------------------

/// `variant` and `size` can be nothing.
fn button(name: &str, label: &str, variant: &str, size: &str, is_possible: bool, page: &mut Page) {
    let mut props = vec![val("label", label), val("class", "shrink-0")];
    props.extend((!variant.is_empty()).then(|| val("variant", variant)));
    props.extend((!size.is_empty()).then(|| val("size", size)));
    flag_if(&mut props, "disabled", !is_possible);
    page.put("button", name, &props);
}

/// One in a row of a card
fn small(app: &App, name: &str, label: &str, page: &mut Page) {
    button(&format!("go-{name}"), label, "", "sm", can(app, name), page);
}

/// Buttons below all cards
fn buttons(id: &str, all: &[(&str, &str)]) -> Part {
    Part::new("view", id, |id, page| {
        let class = "w-full shrink-0 flex-row flex-wrap justify-end gap-buttons";
        page.view(id, class, |page| {
            for (name, label) in all {
                button(&format!("go-{name}"), label, "", "", true, page);
            }
        });
    })
}

fn card(id: &str, title: &str, rows: impl FnOnce(&mut Page)) -> Part {
    Part::new("form-group", id, |id, page| {
        form::card(id, title, page, rows)
    })
}

/// A row whose buttons go below the text if there isn't enough space next to it
fn icon_row(
    id: &str,
    icon: &str,
    label: &str,
    note: &str,
    page: &mut Page,
    control: impl FnOnce(&mut Page),
) {
    form::row_with_icon(id, icon, label, note, page, control);
    page.patch("form-row", &format!("{id}-row"), &[val("stacked", "auto")]);
}

fn content(app: &App) -> Vec<Part> {
    let Some(account) = &app.model.account else {
        let nothing = Empty::new("The service for connected devices isn’t running").icon(DEVICES);
        return vec![nothing.part("nothing")];
    };
    if account.state != "ready" {
        let hosts = hosts(app);
        return std::iter::once(begin(app, account)).chain(hosts).collect();
    }
    let model = &app.model;
    let page = match &app.place {
        Place::This => Some(this_device(app, account)),
        Place::Folders => Some(app.folders.parts()),
        Place::BackIn => Some(back_in(app, account)),
        Place::Server => Some(server(app, account)),
        Place::Remote => Some(remote(account)),
        Place::Management => Some(management(app)),
        Place::NoFamily => Some(vec![no_family()]),
        Place::Rules => Some(rules(app)),
        Place::Question(id) => model.question(id).map(|q| vec![question(app, q)]),
        Place::Device(id) => model.device(id).map(|d| other_device(app, d)),
        Place::Group(id) if id == OWN => Some(own_devices(app)),
        Place::Group(id) => model.group(id).map(|g| group(app, g)),
        Place::Person(id) => model.person(id).map(|p| person(app, p)),
        Place::Invite(id) => model.invite(id).map(|i| {
            let what = match i.is_for_person {
                _ if i.is_confirmed => "Waiting for the other device…",
                _ if i.is_for_child => "This is the new device of a child.",
                true => "This person wants to connect with you.",
                false => "This device wants to be added to your devices.",
            };
            vec![card("invite", "", |page| {
                form::wide_row("invite-name", sheets::name_of(i), what, page, |page| {
                    let no = if i.is_confirmed { "Cancel" } else { "Decline" };
                    small(app, "refuse-invite", no, page);
                    if !i.is_confirmed {
                        small(app, "open-invite", "Continue…", page);
                    }
                });
            })]
        }),
    };
    page.unwrap_or_default()
}

/// A guest pass can be used without an account, so there is no page for each device then.
fn hosts(app: &App) -> Option<Part> {
    app.model.hosts().next()?;
    Some(card("hosts", "Guest passes", |page| {
        for (i, host) in app.model.hosts().enumerate() {
            let what = sheets::names_of(&host.may);
            let icon = words::icon(&host.kind);
            icon_row(
                &format!("host-{i}"),
                icon,
                &host.name,
                &what,
                page,
                |page| {
                    page.text(
                        &format!("host-until-{i}"),
                        &words::state(host, app.now),
                        MUTED,
                    );
                },
            );
        }
    }))
}

/// Before there is an account
fn begin(app: &App, account: &Account) -> Part {
    if let Some(wait) = account.wait.filter(|w| *w > app.now) {
        let title = format!("You Can Use Your Account From {}", words::at(wait));
        return Empty::new(title)
            .icon(DEVICES)
            .note(sheets::WHY_WAIT)
            .button("go-recover", "Use Another Way…", "")
            .part("nothing");
    }
    let was_removed = account.state == "removed";
    let title = match was_removed {
        true => "This Device Was Removed",
        false => "Connect Your Devices",
    };
    let note = match was_removed {
        true => "It is no longer one of your devices. You can add it again from another one.",
        false => {
            "Share files, the clipboard, and more between your devices, and with family and friends. \
             To begin, open Devices on two of them."
        }
    };
    Empty::new(title)
        .icon(DEVICES)
        .note(note)
        .button("go-join", "Connect a Device…", "primary")
        .button("go-add-person", "Connect with a Person…", "")
        .button("go-join-child", "Set Up a Child’s Device…", "ghost")
        .button("go-recover", "Get Back In…", "ghost")
        .part("nothing")
}

fn this_device(app: &App, account: &Account) -> Vec<Part> {
    let mut all = Vec::new();
    if let Some(this) = app.model.this() {
        all.push(card("head", "", |page| {
            let icon = words::icon(&this.kind);
            let mut note = what(this);
            let others = app.model.others_on(this);
            if !others.is_empty() {
                note = format!("{note}, also used by {}", others.join(", "));
            }
            form::row_with_icon("head", icon, &this.name, &note, page, |page| {
                small(app, "rename", "Rename…", page);
            });
        }));
    }
    all.extend(someone_wants_in(account));
    all.extend(changes(app));
    let waiting: Vec<_> = app
        .model
        .devices
        .iter()
        .filter(|d| d.is_own && d.has_not_rejoined)
        .collect();
    if !waiting.is_empty() {
        all.push(card("rejoin", "Your account was recovered", |page| {
            for (i, device) in waiting.iter().enumerate() {
                let title = format!("“{}” hasn’t rejoined", device.name);
                let icon = words::icon(&device.kind);
                form::row_with_icon(&format!("rejoin-{i}"), icon, &title, REJOIN, page, |_| ());
            }
        }));
    }
    if let Some(device) = app.model.unconfirmed().next() {
        all.push(card("review", "", |page| {
            let title = format!("“{}” {}", device.name, words::joined(&device.joined));
            let note = "It gets nothing from this device until you have confirmed it here.";
            icon_row("review", WARNING, &title, note, page, |page| {
                small(app, "review", "Review…", page);
            });
        }));
    }
    if app.model.is_at_risk() {
        all.push(card("risk", "", |page| {
            let note = "Someone you trust can help you then.";
            let title = "If you lose this device, you can’t get back in";
            icon_row("risk", WARNING, title, note, page, |page| {
                small(app, "trust", "Choose a Person…", page);
            });
        }));
    }
    all.extend(helping(app));
    if !app.model.managers.is_empty() {
        all.push(card("managed", "", |page| {
            let names: Vec<_> = app.model.managers.iter().map(|m| &*m.name).collect();
            let title = "Others can manage this device";
            icon_row("managed", MANAGE, title, &names.join(", "), page, |page| {
                small(app, "management", "Show", page);
            });
        }));
    }
    all.push(card("sharing", "Sharing", |page| {
        let note = "No other device can use anything on this one, or send anything to it.";
        form::row("pause", "Pause all sharing", note, page, |page| {
            form::switch("pause", account.is_paused, page);
        });
        // It is only on the page while it counts. Someone who wants it finds it in the menu.
        if let Some(left) = left(app, account.visible) {
            let left = formats::left(left as f64).unwrap_or_default();
            let note = format!("Others in this network can find it, {left}.");
            form::wide_row("visible", "Visible to everyone", &note, page, |page| {
                small(app, "visible", "Stop", page);
            });
        }
        let (note, label) = match left(app, account.receiving) {
            Some(left) => (formats::left(left as f64).unwrap_or_default(), "Stop"),
            None => (
                "For files from someone who isn’t one of your contacts. You’re always asked."
                    .to_owned(),
                "Allow for 10 Minutes",
            ),
        };
        form::wide_row(
            "receive",
            "Receive from anyone nearby",
            &note,
            page,
            |page| {
                small(app, "receive", label, page);
            },
        );
    }));
    let passes = app.model.passes();
    if !passes.is_empty() {
        all.push(card("passes", "Guest passes", |page| {
            for (i, pass) in passes.iter().enumerate() {
                let until = pass.until.map(|u| format!("Until {}", words::at(u)));
                let what = sheets::for_what(pass);
                form::wide_row(
                    &format!("pass-{i}"),
                    &what,
                    &until.unwrap_or_default(),
                    page,
                    |page| {
                        button(&format!("pass-{i}"), "Show", "", "sm", true, page);
                        button(&format!("end-pass-{i}"), "End", "", "sm", true, page);
                    },
                );
            }
        }));
    }
    all.push(card("account", "You", |page| {
        if !account.name.is_empty() {
            form::row("account-name", "Your name", "", page, |page| {
                page.text(
                    "account-name",
                    &account.name,
                    "text-sm text-fg-muted truncate",
                );
            });
        }
        let state = words::server(account);
        form::row("server", "Server", &account.server, page, |page| {
            page.text("server-state", state, MUTED);
            small(app, "server", "Show", page);
        });
        let ways = words::back_in(&app.model);
        form::row("back-in", "Getting back in", &ways, page, |page| {
            small(app, "back-in", "Show", page);
        });
    }));
    if !app.model.uses.is_empty() {
        all.push(card("uses", "Used recently", |page| {
            for (i, used) in app.model.uses.iter().enumerate() {
                let device = app.model.device(&used.device);
                let who = device.map_or("Removed device", |d| &*d.name);
                // Newer versions may have more.
                let what = features::find(&used.feature).map_or(
                    match &*used.feature {
                        "manage" => "Managed this device",
                        _ => "Used something else",
                    },
                    |f| f.used,
                );
                form::row(&format!("use-{i}"), who, what, page, |page| {
                    let ago = words::ago(app.now, used.time);
                    page.text(&format!("use-{i}"), &ago, MUTED);
                });
            }
        }));
    }
    if !app.model.refusals.is_empty() {
        all.push(card("refusals", "Not allowed", |page| {
            for (i, refusal) in app.model.refusals.iter().enumerate() {
                let device = app.model.device(&refusal.device);
                let who = device.map_or("Removed device", |d| &*d.name);
                let what = features::find(&refusal.feature).map_or("Something else", |f| f.label);
                let note = format!("{what}, {}", words::ago(app.now, refusal.time));
                form::wide_row(&format!("refused-{i}"), who, &note, page, |page| {
                    button(&format!("refused-{i}"), "Allow…", "", "sm", true, page);
                });
            }
        }));
    }
    all.push(buttons("below", &[("remove", "Remove This Device…")]));
    all
}

/// All devices say this, as it could be somebody else.
fn someone_wants_in(account: &Account) -> Option<Part> {
    account.is_recovering.then(|| {
        card("wants-in", "", |page| {
            let title = "A new device wants to get in to your account";
            let note = "Refuse it, unless you are doing this yourself right now.";
            icon_row("wants-in", WARNING, title, note, page, |page| {
                button("go-refuse", "Refuse…", "", "sm", true, page);
            });
        })
    })
}

/// Ways to get back in that someone has changed. Whoever has picked up an unlocked phone can't do that unnoticed.
fn changes(app: &App) -> Option<Part> {
    if app.model.changes.is_empty() {
        return None;
    }
    Some(card("changes", "Changes to getting back in", |page| {
        for (i, change) in app.model.changes.iter().enumerate() {
            let what = match &*change.what {
                "password" => "Email and password",
                "people" => "Trusted people",
                "kit" => "Recovery kit",
                _ => "Something else",
            };
            let on = match app.model.device(&change.device) {
                Some(device) if device.is_this => "Changed on this device".to_owned(),
                Some(device) => format!("Changed on “{}”", device.name),
                None => "Changed on another device".to_owned(),
            };
            let from = change.until.map_or("tomorrow".to_owned(), words::at);
            let note = format!("{on}. It counts from {from}. Refuse it if this wasn’t you.");
            icon_row(&format!("change-{i}"), WARNING, what, &note, page, |page| {
                button(
                    &format!("refuse-change-{i}"),
                    "Refuse…",
                    "",
                    "sm",
                    true,
                    page,
                );
            });
        }
    }))
}

/// How someone gets back in to their account, and what else they can do for that
fn back_in(app: &App, account: &Account) -> Vec<Part> {
    let mut all: Vec<_> = someone_wants_in(account)
        .into_iter()
        .chain(changes(app))
        .collect();
    let has_others = app
        .model
        .devices
        .iter()
        .any(|d| d.is_own && !d.is_this && !d.is_shared);
    all.push(card("back-devices", "Your devices", |page| {
        let (title, note) = match has_others {
            true => (
                "Your other devices can add a new one",
                "If you lose one, remove it on another one. There is nothing to set up.",
            ),
            false => (
                "You only have this device",
                "Once you have another one, it can add a new one if you lose this one.",
            ),
        };
        form::wide_row("back-devices", title, note, page, |page| {
            if !has_others {
                button("go-add-device", "Add Device…", "", "sm", true, page);
            }
        });
    }));
    all.push(Part::new("form-group", "back-people", |id, page| {
        let note = "If you lose all of your devices, they can confirm that it’s you. They can’t see your files, or use your account.";
        let trusted = app.model.trusted();
        form::card_with_note(id, "Trusted people", note, page, |page| {
            for (i, person) in trusted.iter().enumerate() {
                form::row_with_icon(&format!("trusted-{i}"), PERSON, &person.name, "", page, |page| {
                    button(&format!("distrust-{i}"), "Remove", "", "sm", true, page);
                });
            }
            let (title, note) = match (trusted.len(), account.server.is_empty()) {
                (0, _) => ("Nobody chosen", ""),
                // One alone can't do anything.
                (1, true) => (
                    "Choose a second person",
                    "Without a server, one person isn’t enough.",
                ),
                (1, false) => (
                    "Choose a second person",
                    "With only one, getting back in can take 3 days.",
                ),
                _ => return,
            };
            form::wide_row("trust-more", title, note, page, |page| {
                button("go-trust", "Choose…", "", "sm", true, page);
            });
        });
    }));
    if can(app, "password") {
        all.push(card("back-password", "Email and password", |page| {
            let (title, label) = match app.model.has_password() {
                true if !account.email.is_empty() => (&*account.email, "Change…"),
                true => ("A password is set", "Change…"),
                false => ("No password is set", "Set…"),
            };
            form::wide_row("back-password", title, sheets::GUESS, page, |page| {
                if app.model.has_password() {
                    small(app, "forget-password", "Remove…", page);
                }
                small(app, "password", label, page);
            });
        }));
    }
    all.push(card("back-kit", "Recovery kit", |page| {
        let note =
            "Anyone who has this page can take over your account, so keep it in a safe place.";
        let title = "A page with a code that gets you back in";
        form::wide_row("back-kit", title, note, page, |page| {
            button("go-print-kit", "Print…", "", "sm", true, page);
            button("go-save-kit", "Save…", "", "sm", true, page);
        });
    }));
    all
}

/// What a server does and doesn't get to know, and how to have another one or none
fn server(app: &App, account: &Account) -> Vec<Part> {
    let has_one = !account.server.is_empty();
    let head = card("server", "", |page| {
        let title = if has_one {
            &*account.server
        } else {
            "No server"
        };
        let state = words::server(account);
        icon_row("server", SERVER, title, state, page, |page| {
            if has_one {
                small(app, "remove-server", "Remove…", page);
            }
            let label = if has_one {
                "Change…"
            } else {
                "Use a Server…"
            };
            small(app, "change-server", label, page);
        });
    });
    let note = match (has_one, app.model.has_password()) {
        (false, _) => {
            "Your devices only find each other in the same network. With a server, they do everywhere."
        }
        (true, false) => {
            "The server sees the network addresses of your devices, which of them connect, when, and how much they send. \
             It can’t read what they send, or add a device to your account."
        }
        // It has what is needed for that.
        (true, true) => {
            "The server sees the network addresses of your devices, which of them connect, when, and how much they send. \
             It can’t read what they send, or add a device to your account, unless whoever runs it guesses your password."
        }
    };
    let note = Part::new("text", "server-note", |id, page| {
        page.text(id, note, "text-sm text-fg-muted w-full");
    });
    vec![head, note]
}

/// Who sees this screen right now, or was asked to
fn helping(app: &App) -> Option<Part> {
    if app.model.help.is_empty() {
        return None;
    }
    Some(card("help", "Help", |page| {
        for (i, help) in app.model.help.iter().enumerate() {
            let name = if help.name.is_empty() {
                "Whoever has your code"
            } else {
                &*help.name
            };
            let state = match (help.is_active, help.is_elevated, help.can_control) {
                (false, ..) => "Waiting for an answer",
                (true, true, _) => "Can make administrator changes",
                (true, false, true) => "Sees and controls this device",
                (true, false, false) => "Sees your screen",
            };
            icon_row(&format!("help-{i}"), PERSON, name, state, page, |page| {
                button(&format!("stop-help-{i}"), "Stop", "", "sm", true, page);
            });
        }
    }))
}

/// Who may manage this device, which is only decided here, and what they did
fn management(app: &App) -> Vec<Part> {
    let managers = Part::new("form-group", "managers", |id, page| {
        let note = "They can change settings, install apps, and restart this device, also when nobody is here.";
        form::card_with_note(id, "Who can manage this device", note, page, |page| {
            for (i, manager) in app.model.managers.iter().enumerate() {
                let what = match manager.to.split_once(':') {
                    Some(("device", _)) => "Your device",
                    Some(("group", _)) => "Administrators of this team",
                    _ => "",
                };
                form::wide_row(&format!("allowed-{i}"), &manager.name, what, page, |page| {
                    button(&format!("forbid-{i}"), "Remove…", "", "sm", true, page);
                });
            }
            let title = if app.model.managers.is_empty() {
                "Nobody"
            } else {
                "Someone else"
            };
            form::wide_row("allow-management", title, "", page, |page| {
                small(app, "setup-code", "Enter Setup Code…", page);
                small(app, "allow-management", "Allow Management By…", page);
            });
        });
        page.patch("form-group", id, &[sheets::here()]);
    });
    let log = card("log", "What administrators did here", |page| {
        match &app.log {
            None => {}
            Some(Err(why)) => form::row("log-failed", "Can’t show this", why, page, |_| ()),
            Some(Ok(log)) if log.is_empty() => {
                form::row("log-empty", "Nothing yet", "", page, |_| ())
            }
            Some(Ok(log)) => {
                for (i, entry) in log.iter().enumerate() {
                    let did = match entry.did.is_empty() {
                        true => "Connected".to_owned(),
                        false => entry.did.join(", "),
                    };
                    form::row(&format!("log-{i}"), &entry.who, &did, page, |page| {
                        let when = words::ago(app.now, entry.time);
                        page.text(&format!("log-when-{i}"), &when, MUTED);
                    });
                }
            }
        }
    });
    let erase = Part::new("form-group", "erase", |id, page| {
        form::card(id, "If this device is lost", page, |page| {
            let note = "Your other devices can always make it ring, lock it, and sign it out.";
            form::row(
                "allow-erase",
                "Allow erasing it from your other devices",
                note,
                page,
                |page| {
                    let is_on = app.model.this().is_some_and(|d| d.can_be_erased);
                    form::switch("allow-erase", is_on, page);
                },
            );
        });
        page.patch("form-group", id, &[sheets::here()]);
    });
    vec![managers, erase, log]
}

/// What an administrator can do, for the device that is shown or those that are selected
fn tasks(app: &App, there: &[&Device]) -> Part {
    Part::new("view", "tasks", |id, page| {
        let class = "w-full shrink-0 flex-row flex-wrap gap-buttons pb-3";
        page.view(id, class, |page| {
            for task in &TASKS {
                if there.iter().any(|d| d.tasks.iter().any(|t| t == task.name)) {
                    let name = format!("task-{}", task.name);
                    button(
                        &format!("go-{name}"),
                        task.label,
                        "",
                        "",
                        can(app, &name),
                        page,
                    );
                }
            }
        });
    })
}

/// The devices of a team that this account may manage
fn managed(app: &App, group: &Group) -> Vec<Part> {
    let devices = app.model.managed_in(&group.id);
    if devices.is_empty() {
        return Vec::new();
    }
    let list = card("managed-devices", "Devices that you manage", |page| {
        for (i, device) in devices.iter().enumerate() {
            let owner = app.model.person(&device.person).map_or("", |p| &*p.name);
            let state = words::state(device, app.now);
            // Each keeps a row of its own, as only the device itself says which computer it is on.
            let owners: Vec<_> = std::iter::once(owner)
                .chain(app.model.others_on(device))
                .filter(|o| !o.is_empty())
                .collect();
            let note = match &*owners.join(", ") {
                "" => state,
                owners => format!("{owners}. {state}"),
            };
            let icon = words::icon(&device.kind);
            form::row_with_icon(
                &format!("managed-{i}"),
                icon,
                &device.name,
                &note,
                page,
                |page| {
                    let is_on = app.selected.contains(&device.id).to_string();
                    let props = [val("checked", is_on), val("aria-label", &*device.name)];
                    button(&format!("show-{i}"), "Show", "", "sm", true, page);
                    page.put("checkbox", &format!("managed-{i}"), &props);
                },
            );
        }
    });
    vec![list, tasks(app, &devices)]
}

/// Which devices the others in a group can see
fn known(app: &App, group: &Group) -> Option<Part> {
    if !group.has_choice_of_devices() {
        return None;
    }
    Some(Part::new("form-group", "known", |id, page| {
        let title = "Devices that this group knows";
        let note = "Of the others, members only see that there are more.";
        form::card_with_note(id, title, note, page, |page| {
            for (i, device) in app.model.own_devices().iter().enumerate() {
                let icon = words::icon(&device.kind);
                form::row_with_icon(
                    &format!("known-{i}"),
                    icon,
                    &device.name,
                    "",
                    page,
                    |page| {
                        form::switch(
                            &format!("known-{i}"),
                            group.known.contains(&device.id),
                            page,
                        );
                    },
                );
            }
        });
    }))
}

/// The passphrase that new devices need before they can control others
fn remote(account: &Account) -> Vec<Part> {
    let passphrase = Part::new("form-group", "passphrase", |id, page| {
        let note = "Even someone who gets a device into your account can’t control the others without it. It is never sent to a server.";
        form::card_with_note(id, "Passphrase", note, page, |page| {
            let state = if account.has_passphrase {
                "Set"
            } else {
                "Not set"
            };
            form::wide_row(
                "passphrase",
                "Passphrase for remote access",
                state,
                page,
                |page| {
                    if account.has_passphrase {
                        button("go-forget-passphrase", "Remove…", "", "sm", true, page);
                    }
                    let label = if account.has_passphrase {
                        "Change…"
                    } else {
                        "Set…"
                    };
                    button("go-passphrase", label, "", "sm", true, page);
                },
            );
            if !account.has_passphrase {
                return;
            }
            form::wide_row("passphrase-when", "Ask for it", "", page, |page| {
                let options = WHEN
                    .map(|(name, label)| format!("{name}={label}"))
                    .join("\n");
                let value = match &*account.passphrase_when {
                    "" => "once",
                    value => value,
                };
                form::select_as_wide("passphrase-when", &options, value, "w-64", page);
            });
            let note = "If you forget it, your backups are lost.";
            form::row(
                "lock-backups",
                "Also require it for backups",
                note,
                page,
                |page| {
                    form::switch("lock-backups", account.has_locked_backups, page);
                },
            );
        });
        page.patch("form-group", id, &[sheets::here()]);
    });
    let note = Part::new("text", "remote-note", |id, page| {
        let note = "Each computer asks once before another device of yours can control it. With the passphrase, you can answer that from afar. It doesn’t help after your account was recovered: that has to be confirmed on each device.";
        page.text(id, note, "text-sm text-fg-muted w-full");
    });
    vec![passphrase, note]
}

const REJOIN: &str = "Confirm it there. Until then, it doesn’t share anything with this one.";

/// What kind of device it is
fn what(device: &Device) -> String {
    let kind = words::kind(&device.kind);
    match &*device.system {
        "" => kind.to_owned(),
        system => format!("{kind}, {system}"),
    }
}

fn other_device(app: &App, device: &Device) -> Vec<Part> {
    let mut note = what(device);
    if device.is_guest {
        note = format!("You’re a guest here: {}", sheets::names_of(&device.may));
    }
    if device.is_shared {
        note += ", used by several people";
    }
    if let Some(owner) = app.model.person(&device.person).filter(|_| !device.is_own) {
        note = format!("{note}, belongs to {}", owner.name);
    }
    let others = app.model.others_on(device);
    if !others.is_empty() {
        note = format!("{note}, also used by {}", others.join(", "));
    }
    let mut state = words::state(device, app.now);
    if let Some(rtt) = device.rtt.filter(|_| device.state == State::Online) {
        state += &format!(", {rtt} ms");
    }
    let mut all = vec![card("head", "", |page| {
        let icon = words::icon(&device.kind);
        form::row_with_icon("head", icon, &device.name, &note, page, |page| {
            page.text("head-state", &state, MUTED);
            if device.is_own {
                small(app, "rename", "Rename…", page);
            }
        });
    })];
    if device.is_own && device.is_unconfirmed {
        all.push(card("unconfirmed", "", |page| {
            let title = format!("“{}” {}", device.name, words::joined(&device.joined));
            let note = "It gets nothing from this device until you confirm it here, at this device. If this wasn’t you, someone else is in your account. Remove it.";
            form::row_with_icon("unconfirmed", WARNING, &title, note, page, |_| ());
        }));
        all.push(Part::new("view", "below", |id, page| {
            let class = "w-full shrink-0 flex-row flex-wrap justify-end gap-buttons";
            page.view(id, class, |page| {
                button(
                    "go-confirm-device",
                    "Confirm This Device…",
                    "",
                    "",
                    true,
                    page,
                );
                page.patch("button", "go-confirm-device", &[sheets::here()]);
                button("go-remove", "Remove This Device…", "danger", "", true, page);
            });
        }));
        return all;
    }
    if !device.lost.is_empty() {
        all.push(card("lost", "", |page| {
            let title = match &*device.lost {
                "locked" => "Locked, because it’s lost",
                _ => "It’s locked as soon as it is online",
            };
            icon_row("lost", LOCK, title, "", page, |page| {
                small(app, "found", "I Found It", page);
            });
        }));
    }
    if device.has_not_rejoined {
        all.push(card("rejoin", "", |page| {
            let title = format!("“{}” hasn’t rejoined", device.name);
            form::row_with_icon("rejoin", WARNING, &title, REJOIN, page, |_| ());
        }));
    }
    let actions: Vec<_> = ACTIONS.iter().filter(|a| a.is_there(device)).collect();
    if !actions.is_empty() {
        all.push(Part::new("view", "actions", |id, page| {
            let class = "w-full shrink-0 flex-row flex-wrap gap-buttons pb-3";
            page.view(id, class, |page| {
                for action in &actions {
                    let is_possible = can(app, action.name);
                    let id = format!("go-{}", action.name);
                    button(&id, action.label, "", "", is_possible, page);
                }
            });
        }));
    }
    if !device.tasks.is_empty() {
        all.push(card("manage", "", |page| {
            let title = "You can manage this device";
            let note = "What you do is in a log that its users can read.";
            form::row_with_icon("manage", MANAGE, title, note, page, |_| ());
        }));
        all.push(tasks(app, &[device]));
    }
    if device.is_guest {
        // It gets nothing from this one.
        return all;
    }
    all.extend(allowed(
        app,
        &device.name,
        device.is_own && !device.is_shared,
    ));
    if device.is_own {
        all.push(buttons(
            "below",
            &[("lost", "Lost Device…"), ("remove", "Remove…")],
        ));
    }
    all
}

/// The buttons of those rows are `show-` and the number in [`shown_there`].
fn devices<'a>(app: &App, title: &str, all: impl Iterator<Item = &'a Device>) -> Option<Part> {
    let all: Vec<_> = all.collect();
    if all.is_empty() {
        return None;
    }
    Some(card("devices", title, |page| {
        for (i, device) in all.iter().enumerate() {
            let (icon, state) = (words::icon(&device.kind), words::state(device, app.now));
            let id = format!("device-{i}");
            form::row_with_icon(&id, icon, &device.name, &state, page, |page| {
                button(&format!("show-{i}"), "Show", "", "sm", true, page);
            });
        }
    }))
}

/// Where the buttons “Show” on this page go
pub fn shown_there(app: &App) -> Vec<Place> {
    let model = &app.model;
    let device = |d: &Device| Place::Device(d.id.clone());
    match &app.place {
        Place::Person(id) => model.devices_of(id).into_iter().map(device).collect(),
        Place::Group(id) if model.group(id).is_some_and(|g| !g.is_shared) => {
            let members = model.in_list(id).into_iter();
            members.map(|p| Place::Person(p.id.clone())).collect()
        }
        Place::Group(id) => model.managed_in(id).into_iter().map(device).collect(),
        _ => Vec::new(),
    }
}

fn own_devices(app: &App) -> Vec<Part> {
    let mut all = vec![card("head", "", |page| {
        let note = "What counts for each of them, unless you choose something else for one";
        form::row_with_icon("head", DEVICES, "All My Devices", note, page, |_| ());
    })];
    all.extend(allowed(app, "All My Devices", true));
    all
}

fn group(app: &App, group: &Group) -> Vec<Part> {
    match group.is_shared {
        _ if group.is_invitation() => invitation(app, group),
        true => shared(app, group),
        false => list(app, group),
    }
}

/// People that someone has put together, which nobody else hears about
fn list(app: &App, group: &Group) -> Vec<Part> {
    let members = app.model.in_list(&group.id);
    let note = "Only you can see this list.";
    let mut all = vec![card("head", "", |page| {
        form::row_with_icon("head", PEOPLE, &group.name, note, page, |page| {
            if group.is_own_list() {
                small(app, "rename", "Rename…", page);
            }
        });
    })];
    if !members.is_empty() {
        all.push(card("members", "People", |page| {
            for (i, person) in members.iter().enumerate() {
                let id = format!("member-{i}");
                form::row_with_icon(&id, PERSON, &person.name, "", page, |page| {
                    button(&format!("show-{i}"), "Show", "", "sm", true, page);
                });
            }
        }));
    }
    all.extend(allowed(app, &group.name, false));
    if group.is_own_list() {
        all.push(buttons("below", &[("remove", "Remove…")]));
    }
    all
}

fn no_family() -> Part {
    let note = "Everyone in a family sees the same members, and knows who is an adult or a child. What the others can do on your devices is still up to you.";
    Empty::new("No Family Yet")
        .icon(PEOPLE)
        .note(note)
        .button("go-family", "Set Up Family…", "primary")
        .part("nothing")
}

/// How one is called in a group, for a sentence
fn as_what(role: &str) -> &'static str {
    family::role(role).map_or("a member", |r| r.article)
}

/// Who is in a shared group. Everyone in it sees the same.
fn members(app: &App, group: &Group) -> Part {
    let label = |role: &str| family::role(role).map_or("Member", |r| r.label);
    let is_organizer = group.is_organizer();
    let options = family::roles(&group.kind)
        .iter()
        .map(|r| format!("{}={}", r.name, r.label));
    let options = options.collect::<Vec<_>>().join("\n");
    let name_of = |id: &str| app.model.person(id).map(|p| &*p.name);
    let note = |member: &Member| {
        let is_known = app
            .model
            .person(&member.person)
            .is_some_and(|p| p.is_verified);
        let known = match name_of(&member.by) {
            _ if is_known => "Verified".to_owned(),
            Some(by) if member.by != member.person => format!("Verified by {by}"),
            _ => String::new(),
        };
        if member.state == "invited" {
            return "Invited".to_owned();
        }
        known
    };
    Part::new("form-group", "members", |id, page| {
        let title = "Everyone sees the same members";
        form::card(id, title, page, |page| {
            for (i, member) in app.model.members_of(&group.id).into_iter().enumerate() {
                let (id, name) = (format!("member-{i}"), app.model.name_of(member));
                icon_row(&id, PERSON, name, &note(member), page, |page| {
                    if !is_organizer {
                        return page.text(&format!("role-{i}"), label(&member.role), MUTED);
                    }
                    let role = format!("role-{i}");
                    form::select_as_wide(&role, &options, &member.role, "w-32", page);
                    button(&format!("expel-{i}"), "Remove…", "", "sm", true, page);
                });
            }
            // With an invitation, one isn't in it yet.
            if !group.is_invitation() {
                form::row_with_icon("member-own", PERSON, "You", "", page, |page| {
                    page.text("role-own", label(&group.role), MUTED);
                });
            }
        });
    })
}

/// What someone should know before they become a member, or a child
fn before(group: &Group, role: &str) -> Vec<&'static str> {
    let mut all = vec![
        "Everyone in it sees who else is. What the others can do on your devices is still up to you.",
    ];
    all.push(match &*group.kind {
        "family" => "The others see which devices you have.",
        _ => "You choose which of your devices the others know.",
    });
    let more: &[&'static str] = match role {
        "child" => &[
            "As a child, adults in it decide who you get to know outside of it, and you need one of them to leave.",
            "You always see in Devices what they have decided. Nobody can secretly see your screen, files, or messages.",
        ],
        "adult" | "organizer" if group.kind != "team" => &[
            "You help to decide who the children in it get to know.",
            "You can leave at any time.",
        ],
        _ => &["You can leave at any time."],
    };
    all.extend(more);
    all
}

fn asked(
    app: &App,
    group: &Group,
    title: &str,
    role: &str,
    buttons: [(&str, &str); 2],
) -> Vec<Part> {
    let mut all = vec![card("invitation", "", |page| {
        form::row_with_icon("invitation", PEOPLE, title, "", page, |_| ());
    })];
    let notes = before(group, role).into_iter().enumerate();
    all.extend(notes.map(|(i, note)| {
        Part::new("text", format!("before-{i}"), |id, page| {
            page.text(id, note, "text-sm text-fg w-full");
        })
    }));
    all.push(Part::new("view", "answer", |id, page| {
        page.view(
            id,
            "w-full shrink-0 flex-row justify-end gap-buttons",
            |page| {
                let [(no, no_label), (yes, yes_label)] = buttons;
                button(&format!("go-{no}"), no_label, "", "", can(app, no), page);
                button(
                    &format!("go-{yes}"),
                    yes_label,
                    "primary",
                    "",
                    can(app, yes),
                    page,
                );
            },
        );
    }));
    all
}

fn invitation(app: &App, group: &Group) -> Vec<Part> {
    let by = app.model.person(&group.by).map_or("Someone", |p| &*p.name);
    let title = format!(
        "{by} invites you to the {} “{}” as {}",
        family::word(&group.kind),
        group.name,
        as_what(&group.role)
    );
    let answers = [("decline-group", "Decline"), ("join-group", "Join")];
    let mut all = asked(app, group, &title, &group.role, answers);
    // Who is in it is what one should see first.
    all.insert(1, members(app, group));
    all
}

fn shared(app: &App, group: &Group) -> Vec<Part> {
    let kind = family::title(&group.kind);
    let role = format!("{kind}. You’re {} in it.", as_what(&group.role));
    let mut all = vec![card("head", "", |page| {
        form::row_with_icon("head", PEOPLE, &group.name, &role, page, |page| {
            if group.is_organizer() {
                small(app, "rename", "Rename…", page);
            }
        });
    })];
    if group.has_question() {
        let title = format!(
            "An organizer wants you to be {}",
            as_what(&group.asked_role)
        );
        let answers = [("refuse-role", "Decline"), ("join-group", "Accept")];
        all.extend(asked(app, group, &title, &group.asked_role, answers));
    }
    if app.model.needs_organizer(group) {
        all.push(card("second", "", |page| {
            let title = "Make another adult an organizer";
            let note = "You’re the only one. If you lose your account, nobody could invite or remove people.";
            form::row_with_icon("second", WARNING, title, note, page, |_| ());
        }));
    }
    all.push(members(app, group));
    let invite = [
        ("child-device", "Set Up a Child’s Device…"),
        ("team-code", "Create Setup Code…"),
        ("invite-member", "Invite…"),
    ];
    let invite: Vec<_> = invite
        .into_iter()
        .filter(|(name, _)| can(app, name))
        .collect();
    if !invite.is_empty() {
        all.push(buttons("invite", &invite));
    }
    all.extend(managed(app, group));
    all.extend(known(app, group));
    all.extend(allowed(app, &group.name, false));
    let leave = format!("Leave {kind}…");
    let is_possible = can(app, "leave-group");
    all.push(Part::new("view", "below", |id, page| {
        let class = "w-full shrink-0 flex-row flex-wrap items-center justify-end gap-buttons";
        page.view(id, class, |page| {
            if !is_possible {
                let note = "To leave, make someone else an organizer first.";
                page.text("leave-note", note, "text-sm text-fg-muted");
            }
            button("go-leave-group", &leave, "", "", is_possible, page);
        });
    }));
    all
}

// -- Children --------------------------------------------------------------------------------------

/// What a child wants to do
fn question(app: &App, question: &crate::model::Question) -> Part {
    let child = app
        .model
        .person(&question.child)
        .map_or("A child", |p| &*p.name);
    let title = family::question(child, &question.what, &question.about);
    let note = match family::is_known(&question.what) {
        true => "The child sees what you decide.",
        false => "Update BYO/OS to allow this.",
    };
    card("question", "", |page| {
        icon_row("question", PERSON, &title, note, page, |page| {
            small(app, "deny", "Don’t Allow", page);
            small(app, "allow", "Allow", page);
        });
    })
}

/// What was decided for a child, by whom
fn decisions(app: &App, child: &str) -> Option<Part> {
    let all = app.model.decisions.iter().filter(|d| d.child == child);
    let all: Vec<_> = all.take(20).collect();
    if all.is_empty() {
        return None;
    }
    Some(card("decisions", "Decided", |page| {
        for (i, decision) in all.iter().enumerate() {
            let what = if decision.is_allowed {
                "Allowed"
            } else {
                "Not allowed"
            };
            let by = match app.model.person(&decision.by) {
                Some(person) => format!(" by {}", person.name),
                None if decision.by.is_empty() && !child.is_empty() => " by you".to_owned(),
                None => String::new(),
            };
            let when = words::ago(app.now, decision.time);
            let note = format!("{}. {what}{by}, {when}.", family::label(&decision.what));
            form::row(
                &format!("decision-{i}"),
                &decision.about,
                &note,
                page,
                |_| (),
            );
        }
    }))
}

/// For adults, on the page of a child
fn limits(app: &App, child: &Person) -> Vec<Part> {
    let options = family::ANSWERS
        .map(|(name, label)| format!("{name}={label}"))
        .join("\n");
    let mut all = vec![Part::new("form-group", "limits", |id, page| {
        let title = format!("What “{}” can do", child.name);
        let note = "The child sees all of this. If the child is in two families, the stricter answer counts. Someone who can reinstall the device can get around it.";
        form::card_with_note(id, &title, note, page, |page| {
            for limit in &family::LIMITS {
                form::row(
                    &format!("limit-{}", limit.name),
                    limit.label,
                    "",
                    page,
                    |page| {
                        let value = app.model.limit(&child.id, limit.name);
                        let id = format!("limit-{}", limit.name);
                        form::select_as_wide(&id, &options, value, "w-40", page);
                    },
                );
            }
        });
    })];
    all.extend(decisions(app, &child.id));
    all
}

/// The same for the child, who can only read it
fn rules(app: &App) -> Vec<Part> {
    let model = &app.model;
    let mine = model
        .groups
        .iter()
        .filter(|g| g.role == "child" && !g.is_invitation());
    let adults: Vec<&Member> = mine
        .flat_map(|g| model.members_of(&g.id))
        .filter(|m| matches!(&*m.role, "organizer" | "adult") && m.state != "invited")
        .collect();
    let answer = |what: &str| {
        let answer = model.limit("", what);
        family::ANSWERS
            .iter()
            .find(|a| a.0 == answer)
            .map_or("", |a| a.1)
    };
    let mut all = vec![
        card("adults", "Adults who decide", |page| {
            for (i, adult) in adults.iter().enumerate() {
                let name = model.name_of(adult);
                form::row_with_icon(&format!("adult-{i}"), PERSON, name, "", page, |_| ());
            }
        }),
        card("limits", "What you can do", |page| {
            for limit in &family::LIMITS {
                form::row(
                    &format!("limit-{}", limit.name),
                    limit.label,
                    "",
                    page,
                    |page| {
                        let id = format!("limit-text-{}", limit.name);
                        page.text(&id, answer(limit.name), MUTED);
                    },
                );
            }
        }),
    ];
    all.extend(decisions(app, ""));
    let note = "Adults can also help you get back in to your account. They can’t see your screen, files, or messages without this device showing it while it happens.";
    all.push(Part::new("text", "rules-note", |id, page| {
        page.text(id, note, "text-sm text-fg-muted w-full");
    }));
    all
}

// -- People ----------------------------------------------------------------------------------------

fn person(app: &App, person: &Person) -> Vec<Part> {
    let mut all = vec![person_head(app, person)];
    match &*person.state {
        "asks" => {
            let note = "Accept only if you know who this is. They can then see when you’re online, and ask to send you files.";
            all.push(card("request", "", |page| {
                form::wide_row("request", "Wants to connect with you", note, page, |page| {
                    small(app, "decline", "Decline", page);
                    small(app, "accept", "Accept", page);
                });
            }));
            all.push(buttons("below", &[("block", "Block…")]));
        }
        "accepted" => {
            if person.is_recovering {
                all.push(card("needs-help", "", |page| {
                    let title = "Wants to get back in to their account";
                    let note = "They have chosen you to confirm that it’s them.";
                    icon_row("needs-help", WARNING, title, note, page, |page| {
                        small(app, "help", "Help…", page);
                    });
                }));
            }
            if person.was_recovered {
                all.push(card("was-recovered", "", |page| {
                    let title = format!("The account of “{}” was recovered", person.name);
                    let note = format!(
                        "Compare the numbers with “{}” again, in person or in a call. Until then, you’re asked about everything.",
                        person.name
                    );
                    icon_row("was-recovered", WARNING, &title, &note, page, |page| {
                        button("go-compare", "Compare Numbers…", "", "sm", true, page);
                    });
                }));
            }
            if app.model.is_child_of_mine(&person.id) {
                all.extend(limits(app, person));
            }
            all.push(about(app, person));
            all.extend(in_groups(app, person));
            all.push(groups(app, person));
            let theirs = app.model.devices_of(&person.id).into_iter();
            all.extend(devices(app, "Devices", theirs));
            all.extend(allowed(app, &person.name, false));
            let more = [("block", "Block…"), ("remove", "Remove…")];
            all.push(buttons("below", &more));
        }
        "blocked" => {
            let more = [("remove", "Remove…"), ("unblock", "Unblock")];
            all.push(buttons("below", &more));
        }
        _ => all.push(buttons("below", &[("remove", "Remove…")])),
    }
    all
}

fn person_head(app: &App, person: &Person) -> Part {
    let photo = app.photos.get(&person.contact).and_then(Option::as_ref);
    let photo = photo.map(|p| p.prop("background-image"));
    let state = match &*person.state {
        "asked" => "Waiting for an answer",
        "blocked" => "Blocked",
        _ if person.is_verified => "Verified",
        _ => "",
    };
    card("head", "", |page| {
        page.view(
            "head-row",
            "flex flex-row items-center gap-3 py-1",
            |page| {
                match photo {
                    Some(photo) => {
                        let class = "w-10 h-10 shrink-0 rounded-full overflow-clip";
                        page.put("view", "head-photo", &[val("class", class), photo]);
                    }
                    None => page.any_icon("head-photo", PERSON, 40.0, "shrink-0"),
                }
                form::label("head", &person.name, &person.address, page);
                if !state.is_empty() {
                    page.text("head-state", state, MUTED);
                }
            },
        );
    })
}

fn about(app: &App, person: &Person) -> Part {
    card("about", "", |page| {
        // That is above, with the reason.
        if can_compare(person) && !person.was_recovered {
            let note = "Make sure that these are really their devices. You both have to be there, or in a call.";
            form::wide_row("compare", "Not verified", note, page, |page| {
                small(app, "compare", "Compare Numbers…", page);
            });
        }
        let label = match &*person.contact {
            "" => "No contact chosen",
            _ => "Name and photo are from a contact",
        };
        form::wide_row("contact", label, "", page, |page| {
            small(app, "contact", "Choose Contact…", page);
        });
    })
}

/// The shared groups that someone is in, which one can't change here
fn in_groups(app: &App, person: &Person) -> Option<Part> {
    let all: Vec<_> = app
        .model
        .roles_of(&person.id)
        .filter(|(g, _)| !g.is_invitation())
        .collect();
    if all.is_empty() {
        return None;
    }
    Some(card("in-groups", "Groups", |page| {
        for (i, (group, member)) in all.iter().enumerate() {
            let role = family::role(&member.role).map_or("Member", |r| r.label);
            let role = if member.state == "invited" {
                "Invited"
            } else {
                role
            };
            form::row(&format!("shared-{i}"), &group.name, "", page, |page| {
                page.text(&format!("shared-role-{i}"), role, MUTED);
            });
        }
    }))
}

fn groups(app: &App, person: &Person) -> Part {
    Part::new("form-group", "groups", |id, page| {
        let note = "Only you can see these lists.";
        form::card_with_note(id, "Lists", note, page, |page| {
            for (i, group) in app.model.lists().iter().enumerate() {
                form::row(&format!("group-{i}"), &group.name, "", page, |page| {
                    let is_in = person.groups.contains(&group.id);
                    form::switch(&format!("in-group-{i}"), is_in, page);
                });
            }
        });
    })
}

// -- What they may do --------------------------------------------------------------------------------

/// Only for one's own devices, so others don't even have a menu for them if they are never allowed.
const PRIVATE: [&str; 5] = [
    "clipboard",
    "continue",
    "notifications",
    "settings",
    "agents",
];

fn allowed(app: &App, name: &str, is_own: bool) -> Vec<Part> {
    let Some(grants) = &app.grants else {
        if !app.has_no_grants {
            return Vec::new();
        }
        let note =
            "Can’t find out what is allowed. The service gave no answer that this app understands.";
        return vec![Part::new("text", "no-grants", |id, page| {
            page.text(id, note, "text-sm text-fg-muted w-full");
        })];
    };
    // Only for those in which there can be some. They get what all members do until someone makes a difference.
    let children = app
        .child_grants
        .as_ref()
        .filter(|_| app.children().is_some());
    let is_different = app.is_for_children || children.is_some_and(|c| c.has_own(&app.model));
    let is_shared = match &app.place {
        Place::Group(id) => app.model.group(id).is_some_and(|g| g.is_shared),
        _ => false,
    };
    let title = match is_own {
        true => "What it may do here".to_owned(),
        false if is_shared => "What members can do on my devices".to_owned(),
        false => format!("What “{name}” may do here"),
    };
    let mut all = vec![card("allowed", &title, |page| {
        form::row("allowed", "New choices last", "", page, |page| {
            let options = "0=Until changed\n1=1 hour\n24=1 day\n168=1 week\n720=30 days";
            form::select_as_wide("lasts", options, &app.hours.to_string(), "w-40", page);
        });
        if children.is_none() {
            return;
        }
        let note = "Only you decide this. The others don’t see it.";
        form::wide_row("who", "Who this is for", note, page, |page| {
            if !is_different {
                return small(app, "children", "Different for Children…", page);
            }
            let props = [
                val("options", "members=Members\nchildren=Children"),
                val(
                    "value",
                    if app.is_for_children {
                        "children"
                    } else {
                        "members"
                    },
                ),
                val("events", "change"),
            ];
            page.put("segmented", "who", &props);
        });
    })];
    let of = |feature: &Feature| match children.filter(|_| app.is_for_children) {
        Some(children) => children.of_children(feature, grants, &app.model),
        None => grants.of(feature, &app.model),
    };
    let sections = SECTIONS.iter().enumerate();
    all.extend(
        sections.filter_map(|(i, (title, features))| section(&of, i, title, features, is_own)),
    );
    all
}

fn section(
    of: &dyn Fn(&Feature) -> Grant,
    at: usize,
    title: &str,
    features: &[Feature],
    is_own: bool,
) -> Option<Part> {
    let all = features.iter().map(|f| (f, of(f)));
    let is_shown = |(feature, grant): &(&Feature, Grant)| {
        is_own
            || grant.answer != Allow::Never
            || grant.is_chosen
            || !PRIVATE.contains(&feature.name)
    };
    let all: Vec<_> = all.filter(is_shown).collect();
    if all.is_empty() {
        return None;
    }
    Some(card(&format!("section-{at}"), title, |page| {
        for (feature, grant) in &all {
            let until = grant.until.map(|end| match end {
                End::Day(day) => format!("Until {}", day.strftime(&formats::shown("%-d %B %Y"))),
                End::At(time) => format!("Until {}", words::at(time)),
            });
            let note = until.unwrap_or_else(|| feature.note.to_owned());
            form::wide_row(feature.name, feature.label, &note, page, |page| {
                let id = format!("grant-{}", feature.name);
                form::select_as_wide(&id, &grant.options(), grant.value(), "w-48", page);
            });
        }
    }))
}
