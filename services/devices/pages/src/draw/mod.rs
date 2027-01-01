//! What the pages look like. Each function draws one page or one card of it. What is in the sheets is in `sheets.rs`.

mod account;
mod allowed;
mod devices;
mod groups;
mod help;
mod people;

use byo::Prop;
use byo_kit::empty::Empty;
use byo_kit::out::val;
use byo_kit::page::{Page, Part, flag_if};
use byo_kit::{form, formats};
use byo_kit::{tr, tr_later};

use crate::actions::ACTIONS;
use crate::features::{self, Allow, End, Feature, Grant, SECTIONS};
use crate::model::{self, Account, Device, Group, Member, OWN, Person};
use crate::sheets::{self, DEVICES, PEOPLE, PERSON, can_compare};
use crate::tasks::TASKS;
use crate::{Home, Pages, Place, family, words};

const WARNING: &str = "sf:exclamationmark.triangle fd:dialog-warning";
const RECOVERY: &str = "sf:key fd:dialog-password";
const SHARED: &str = "sf:arrow.triangle.2.circlepath fd:emblem-synchronizing fd:view-refresh";
const FOLDERS: &str = "sf:folder.badge.person.crop fd:folder-publicshare fd:folder";
const LOCK: &str = "sf:lock fd:changes-prevent";
const MANAGE: &str = "sf:wrench.and.screwdriver fd:applications-system";
pub const SERVER: &str = "sf:server.rack fd:network-server";

/// When the passphrase for remote access is asked for
pub const WHEN: [(&str, &str); 4] = [
    ("once", tr_later!("Once for each device")),
    ("month", tr_later!("After 30 days")),
    ("always", tr_later!("Every time")),
    ("here", tr_later!("Only at the computer itself")),
];

const MUTED: &str = "text-sm text-fg-muted shrink-0";

impl Pages {
    /// What is on the page now. The app puts it below each other, into something with the flag `only-people`.
    pub fn parts(&self) -> Vec<Part> {
        let model = &self.model;
        let Some(account) = &model.account else {
            let nothing =
                Empty::new(tr!("The service for connected devices isn’t running")).icon(DEVICES);
            return vec![nothing.part("dp-nothing")];
        };
        if account.state != "ready" {
            let begin = devices::begin(self, account);
            return std::iter::once(begin).chain(devices::hosts(self)).collect();
        }
        let page = match &self.place {
            Place::This => Some(devices::this_device(self, account)),
            Place::Account => Some(account::account(self, account)),
            Place::Recovery => Some(account::recovery(self, account)),
            Place::Folders => self.folders.as_ref().map(|f| f.parts()),
            Place::Family => Some(groups::family_page(self)),
            Place::People => Some(people::everyone(self)),
            Place::Management => Some(help::management(self)),
            Place::Rules => Some(groups::rules(self)),
            Place::Question(id) => model.question(id).map(|q| vec![groups::question(self, q)]),
            Place::Device(id) => model.device(id).map(|d| devices::other_device(self, d)),
            Place::Group(id) => model.group(id).map(|g| groups::group(self, g)),
            Place::Person(id) => model.person(id).map(|p| people::person(self, p)),
            Place::Invite(id) => model.invite(id).map(|i| vec![people::invite(self, i)]),
            Place::Allowed(to) => Some(allowed::allowed(self, to)),
        };
        page.unwrap_or_default()
    }

    pub fn is_paused(&self) -> bool {
        self.model.account.as_ref().is_some_and(|a| a.is_paused)
    }

    /// The switch that pauses everything between this device and others. For a card of the app
    pub fn pause_row(&self, page: &mut Page) {
        let label = tr!("Pause sharing with this device");
        let note = tr!("It appears offline to all others, which can still share with each other");
        form::row("dp-pause", label, note, page, |page| {
            form::switch("dp-pause", self.is_paused(), page);
        });
    }

    /// On which own devices notifications of this one appear. For a card of the app
    pub fn notices_rows(&self, page: &mut Page) {
        for (i, device) in self.model.own_devices().iter().enumerate() {
            // Those that say nothing about it haven't answered yet.
            let Some(is_on) = self.notices.get(&device.id).filter(|_| !device.is_this) else {
                continue;
            };
            let mut props = vec![val("label", &*device.name)];
            flag_if(&mut props, "checked", *is_on);
            flag_if(&mut props, "disabled", self.is_paused());
            form::plain_row(&format!("dp-notices-{i}-row"), page, |page| {
                page.put("checkbox", &format!("dp-notices-{i}"), &props);
            });
        }
    }

    /// Whether anyone nearby can send something here. For a card of the app
    pub fn receiving_row(&self, page: &mut Page) {
        let Some(account) = self.model.account.as_ref().filter(|a| a.state == "ready") else {
            return;
        };
        let (note, label) = match left(self, account.receiving) {
            Some(left) => (formats::left(left as f64).unwrap_or_default(), tr!("Stop")),
            None => (
                tr!("For files from someone who isn’t one of your contacts. You’re always asked.")
                    .to_owned(),
                tr!("Allow for 10 Minutes"),
            ),
        };
        let title = tr!("Receive from anyone nearby");
        form::wide_row("dp-receive", title, &note, page, |page| {
            small(self, "receive", label, page);
        });
    }
}

/// For how many seconds something still is so
fn left(app: &Pages, until: Option<i64>) -> Option<i64> {
    let left = until?.saturating_sub(app.now);
    (left > 0).then_some(left)
}

/// Where the rows of this page lead that have the IDs `dp-show-…`, in the same order
pub fn shown_there(app: &Pages) -> Vec<Place> {
    let model = &app.model;
    let device = |d: &Device| Place::Device(d.id.clone());
    match &app.place {
        Place::Account => devices::others(app).into_iter().map(device).collect(),
        Place::People => people::shown(app),
        Place::Person(id) => model.devices_of(id).into_iter().map(device).collect(),
        Place::Family | Place::Group(_) => match app.shown_group() {
            Some(group) => groups::shown(app, group),
            None => Vec::new(),
        },
        _ => Vec::new(),
    }
}

/// A row that leads to another page. `value` is what is there now, or nothing.
pub fn link(id: &str, icon: &str, label: &str, value: &str, page: &mut Page) {
    form::plain_row(&format!("{id}-row"), page, |page| {
        // It is as large as the row, and below what is in it, which lets everything through.
        let class = "absolute -left-2 -right-2 inset-y-0 w-auto h-auto";
        let props = [
            val("aria-label", label),
            val("variant", "row"),
            val("class", class),
        ];
        page.put("button", id, &props);
        let class = "relative w-full flex flex-row items-center gap-3 pointer-events-none";
        page.view(&format!("{id}-in"), class, |page| {
            if !icon.is_empty() {
                page.any_icon(&format!("{id}-icon"), icon, 24.0, "flex-none");
            }
            let class = "flex-1 min-w-0 text-sm skin-form-label truncate";
            page.text(&format!("{id}-label"), label, class);
            if !value.is_empty() {
                let class = "shrink-0 max-w-1/2 text-sm text-fg-muted truncate";
                page.text(&format!("{id}-value"), value, class);
            }
            chevron(id, page);
        });
    });
}

/// At the end of a row that leads somewhere. Lines and not an icon, as those have a color that is for what can be pressed alone.
pub fn chevron(id: &str, page: &mut Page) {
    page.view(
        &format!("{id}-more"),
        "relative flex-none w-3 h-3",
        |page| {
            let sides = match byo_kit::localized::is_mirrored() {
                true => "right-0 border-l-[1.5px] -rotate-45",
                false => "left-0 border-r-[1.5px] rotate-45",
            };
            let class =
                format!("absolute top-[2px] w-2 h-2 border-t-[1.5px] border-fg-faint {sides}");
            page.view(&format!("{id}-more-line"), &class, |_| ());
        },
    );
}

/// Own devices without this one
pub fn other_devices(app: &Pages) -> Vec<&Device> {
    devices::others(app)
}

/// The row with this number in [`shown_there`]
fn show(at: usize, icon: &str, label: &str, value: &str, page: &mut Page) {
    link(&format!("dp-show-{at}"), icon, label, value, page);
}

/// What a page is about: a picture, a name and how it is, in the middle
fn head(name: &str, state: &str, picture: impl FnOnce(&mut Page)) -> Part {
    Part::new("view", "dp-head", |id, page| {
        let class = "w-full shrink-0 flex-col items-center gap-1 pb-2";
        page.view(id, class, |page| {
            picture(page);
            let class = "text-xl font-semibold text-fg text-center max-w-full truncate";
            page.text("dp-head-name", name, class);
            if !state.is_empty() {
                let class = "text-sm text-fg-muted text-center max-w-full";
                // It can have several lines, unlike a name.
                let props = [val("content", state), val("class", class)];
                page.put("text", "dp-head-state", &props);
            }
        });
    })
}

/// Someone without a picture has the first letters of their name.
fn portrait(name: &str, photo: Option<Prop>, page: &mut Page) {
    let round = "w-16 h-16 shrink-0 rounded-full overflow-clip";
    if let Some(photo) = photo {
        return page.put("view", "dp-head-photo", &[val("class", round), photo]);
    }
    match formats::initials(name) {
        Some(letters) => {
            let class = format!("{round} flex items-center justify-center bg-accent");
            page.view("dp-head-photo", &class, |page| {
                let class = "text-2xl font-semibold text-white";
                page.text("dp-head-letters", &letters, class);
            });
        }
        None => page.any_icon("dp-head-photo", PERSON, 64.0, "shrink-0"),
    }
}

/// One line that explains something, without a card around it
fn plain(id: &str, content: &str) -> Part {
    Part::new("text", id, |id, page| {
        page.text(id, content, "text-sm text-fg-muted w-full");
    })
}

/// `variant` and `size` can be nothing.
fn button(id: &str, label: &str, variant: &str, size: &str, is_possible: bool, page: &mut Page) {
    let mut props = vec![val("label", label), val("class", "shrink-0")];
    props.extend((!variant.is_empty()).then(|| val("variant", variant)));
    props.extend((!size.is_empty()).then(|| val("size", size)));
    flag_if(&mut props, "disabled", !is_possible);
    page.put("button", id, &props);
}

/// One in a row of a card
fn small(app: &Pages, name: &str, label: &str, page: &mut Page) {
    button(
        &format!("dp-go-{name}"),
        label,
        "",
        "sm",
        app.can(name),
        page,
    );
}

/// Buttons below all cards, of which only those are there that can be used
fn buttons(app: &Pages, id: &str, all: &[(&str, &str)]) -> Option<Part> {
    let all: Vec<_> = all.iter().filter(|(name, _)| app.can(name)).collect();
    if all.is_empty() {
        return None;
    }
    Some(Part::new("view", id, |id, page| {
        // Those of this device are directly below its name, which is in the middle.
        let justify = match id {
            "dp-own" => "justify-center",
            // Another card comes after it.
            "dp-invite" => "justify-end mb-3",
            _ => "justify-end",
        };
        let class = format!("w-full shrink-0 flex-row flex-wrap {justify} gap-buttons");
        page.view(id, &class, |page| {
            for (name, label) in all {
                button(&format!("dp-go-{name}"), label, "", "", true, page);
            }
        });
    }))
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
