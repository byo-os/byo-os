//! What the window looks like.

use byo::Prop;
use byo_kit::component::Way;
use byo_kit::dates;
use byo_kit::dialog::Actions;
use byo_kit::empty::Empty;
use byo_kit::formats::{self, bytes};
use byo_kit::menus::{self, Items};
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts, Sent, Sheet, flag_if};
use byo_kit::{form, help, split};
use byo_kit::{tr, tr_later, tr_now, trc, trc_later, trn};
use jiff::{Timestamp, Zoned};

use super::model::{Before, Device, Offer, Place, Recovery};
use super::{APP, App, Look, OWN, Offering, SetUp, Shown, Source};

const LINE: (&str, &str, &str) = ("-", "", "");
pub static MENUS: [(&str, Items); 4] = [
    (
        trc_later!("menu", "File"),
        &[
            ("add", tr_later!("Add Location…"), "Ctrl+N"),
            ("offer", tr_later!("Offer Storage…"), ""),
            LINE,
            ("kit", tr_later!("Save Backup Key…"), ""),
            ("password", tr_later!("Choose Password…"), ""),
            LINE,
            ("settings", tr_later!("Settings…"), "Ctrl+,"),
            ("close", tr_later!("Close"), "Ctrl+W"),
        ],
    ),
    (
        trc_later!("menu", "Backup"),
        &[
            ("start", tr_later!("Back Up Now"), "Ctrl+B"),
            ("stop", tr_later!("Stop"), "Ctrl+."),
            ("pause", tr_later!("Pause for a Day"), ""),
            LINE,
            ("remove", tr_later!("Remove Location…"), "Ctrl+Backspace"),
        ],
    ),
    (
        trc_later!("menu", "History"),
        &[
            ("show", tr_later!("Show Files"), "Ctrl+Shift+F"),
            // Translators: Goes to the backup before this one
            ("earlier", tr_later!("Earlier"), "Ctrl+["),
            ("later", tr_later!("Later"), "Ctrl+]"),
            LINE,
            ("restore", tr_later!("Restore"), "Ctrl+R"),
            ("restore-to", tr_later!("Restore To…"), "Ctrl+Shift+R"),
            ("restore-all", tr_later!("Restore All Files…"), ""),
        ],
    ),
    (
        trc_later!("menu", "View"),
        &[
            ("toolbar", tr_later!("Customize Toolbar…"), ""),
            ("full", tr_later!("Full Screen"), "Ctrl+Alt+F"),
        ],
    ),
];

const ADD: &str = "sf:plus fd:list-add";
const START: &str = "sf:arrow.clockwise fd:view-refresh";
const STOP: &str = "sf:stop fd:process-stop";
const REMOVE: &str = "sf:trash fd:edit-delete";
const HISTORY: &str = "sf:clock.arrow.circlepath fd:document-open-recent";
const RESTORE: &str = "sf:arrow.uturn.backward fd:edit-undo";
const BACK: &str = "sf:chevron.backward fd:go-previous";
const DISK: &str = "sf:externaldrive fd:drive-harddisk";
const FOLDER: &str = "sf:folder fd:folder";
const PEOPLE: &str = "sf:person.2 fd:system-users";
const FILES: &str = "sf:checklist fd:view-list";
const WARNING: &str = "sf:exclamationmark.triangle fd:dialog-warning";

/// How much can be offered, in GB
pub const SIZES: [u64; 7] = [50, 100, 250, 500, 1000, 2000, 4000];

const SMALL: &str = "text-sm text-fg-muted shrink-0";
const PAGE: &str = "w-full h-full";

/// What the window got last, so that only what is different is sent
#[derive(Default)]
pub struct Drawn {
    sent: Sent,
    bar: Parts,
    sides: Parts,
    page: Parts,
    time: Parts,
    titles: Parts,
    is_looking: bool,
}

/// `today at 14:05`
pub fn time(seconds: i64) -> String {
    dates::moment(seconds, &Zoned::now())
}

/// The same at the start of a line
fn time_alone(seconds: i64) -> String {
    formats::capital(&time(seconds))
}

pub fn window(page: &mut Page) {
    let window = [
        val("title", tr!("Backups")),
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
        val("events", "keydown"),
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
                        let class = "w-full h-full flex-col skin-sidebar-back rounded-es-concentric";
                        page.view("side", class, |page| {
                            let list = [val("count", "0"), val("class", "w-full flex-1 min-h-0")];
                            page.put("source-list", "places", &list);
                        });
                    });
                    page.scroll("sheet", PAGE, INSIDE, |page| {
                        // Other programs can't start or delete anything by pressing what is in here.
                        let all = [
                            val("class", "w-full max-w-2xl flex-col gap-5 flex-1"),
                            flag("only-people"),
                        ];
                        page.put_with("view", "all", &all, |_| ());
                    });
                    page.view("look", "hidden", |page| {
                        page.view("look-files", "w-full flex-1 min-h-0", |_| ());
                        let class = "w-full shrink-0 flex-col gap-1 px-5 pt-3 pb-safe-offset-3 border-t border-line-faint";
                        page.view("look-time", class, |_| ());
                    });
                });
            });
        });
    });
    page.put("menu", "bar", &[val("window", "w")]);
}

const INSIDE: &str = "flex-col items-center px-5 pt-5 pb-safe-offset-5";

fn navigation(app: Option<&App>) -> [Prop; 9] {
    let is_choosing = app.is_none_or(|a| a.is_choosing);
    let title = app.map(|a| match a.shown() {
        Shown::Place(id) => a.with_id(&id).map_or(String::new(), |p| p.name.clone()),
        Shown::Add => tr!("Add Location").to_owned(),
        Shown::Files => tr!("Backed-Up Files").to_owned(),
        Shown::Offers => tr!("Backups From Others").to_owned(),
    });
    [
        val("route", app.map_or_else(|| "/".into(), App::route)),
        val("toolbar", "bar-top"),
        val("title", title.unwrap_or_else(|| tr!("Backups").to_owned())),
        val("sidebar-title", tr!("Backups")),
        val("class", "w-full h-full"),
        val("showing", if is_choosing { "sidebar" } else { "content" }),
        val("name", APP),
        val("sidebar-width", "220"),
        flag("collapsible"),
    ]
}

impl Drawn {
    pub fn update(&mut self, app: &App, page: &mut Page) {
        self.sent
            .patch("navigation-view", "nav", &navigation(Some(app)), page);
        self.bar.update_in("toolbar", "bar-top", toolbar(app), page);
        let sides = sides(app);
        let selected = app.sides().iter().position(|s| *s == app.shown());
        let list = [
            val("count", sides.len().to_string()),
            val(
                "selected",
                selected.map_or(String::new(), |i| i.to_string()),
            ),
        ];
        self.sent.patch("source-list", "places", &list, page);
        self.sides.update_in("source-list", "places", sides, page);
        let is_looking = app.look.is_some();
        if is_looking != self.is_looking {
            self.is_looking = is_looking;
            page.patch_scroll("sheet", if is_looking { "hidden" } else { PAGE }, INSIDE);
            let class = if is_looking {
                "w-full h-full flex-col"
            } else {
                "hidden"
            };
            page.patch("view", "look", &[val("class", class)]);
        }
        let time = app.look.as_ref().map(time_line).unwrap_or_default();
        self.time.update("look-time", time, page);
        self.page.update("all", content(app), page);
        // Without anyone else, there is nobody to offer something to.
        let all = MENUS.map(|(title, items)| {
            let items = items.iter().filter(|i| i.0 != "offer" || app.has_others());
            (title, items.copied().collect::<Vec<_>>())
        });
        let all = all.each_ref().map(|(title, items)| (*title, &items[..]));
        let titles = menus::draw(byo_kit::here!(), &all, |item| {
            item.disable(!can(app, item.name));
            if item.name == "pause" && app.model.main.paused_until.is_some() {
                item.label = tr!("Resume");
            }
        });
        self.titles.update_in("menu", "bar", titles, page);
    }
}

/// `variant` and `size` can be nothing.
fn button(id: &str, label: &str, variant: &str, size: &str, page: &mut Page) {
    let mut props = vec![val("label", label), val("class", "shrink-0")];
    props.extend((!variant.is_empty()).then(|| val("variant", variant)));
    props.extend((!size.is_empty()).then(|| val("size", size)));
    page.put("button", id, &props);
}

fn toolbar(app: &App) -> Vec<Part> {
    let button = |name: &'static str, icon: &str, label: &str| {
        let mut props = vec![val("name", name), val("label", label), val("icon", icon)];
        flag_if(&mut props, "disabled", !can(app, name));
        Part::new("button", format!("do-{name}"), |id, page| {
            page.put("button", id, &props);
        })
    };
    let toggle = split::toggle("nav");
    let space = Part::new("toolbar-space", "space", |id, page| {
        page.put("toolbar-space", id, &[flag("flexible")]);
    });
    let rest = match &app.look {
        Some(_) => vec![
            button("done", BACK, tr!("Back")),
            space,
            button("restore", RESTORE, tr!("Restore")),
            button("restore-to", FOLDER, tr!("Restore To…")),
        ],
        None => vec![
            button("add", ADD, tr!("Add Location")),
            space,
            match app.place().is_some_and(Place::is_running) {
                true => button("stop", STOP, tr!("Stop")),
                false => button("start", START, tr!("Back Up Now")),
            },
            button("show", HISTORY, tr!("Show Files")),
            button("remove", REMOVE, tr!("Remove Location")),
        ],
    };
    [toggle].into_iter().chain(rest).collect()
}

/// The same names as in Devices
fn device_icon(app: &App, id: &str) -> &'static str {
    match app.model.device(id).map_or("", |d| &d.kind) {
        "laptop" => "sf:laptopcomputer fd:computer-laptop fd:computer",
        "phone" => "sf:iphone fd:phone",
        "tablet" => "sf:ipad fd:tablet fd:phone",
        "tv" => "sf:tv fd:video-television fd:video-display",
        "server" => "sf:server.rack fd:network-server fd:computer",
        _ => "sf:desktopcomputer fd:computer",
    }
}

fn icon_of(app: &App, place: &Place) -> &'static str {
    match &*place.kind {
        _ if place.state == "failed" => WARNING,
        "device" => device_icon(app, &place.device),
        "disk" => DISK,
        _ => FOLDER,
    }
}

fn number(number: usize) -> String {
    formats::number(number as f64, 0)
}

/// What to say about a place in a line of its own
fn state_of(place: &Place) -> String {
    match (&*place.state, place.last) {
        ("running", _) => match place.progress {
            Some(progress) => {
                let progress = formats::percent(f64::from(progress) / 100.0);
                // Translators: {progress} is such as 50%
                tr!("Backing up… {progress}", progress)
            }
            None => tr!("Backing up…").to_owned(),
        },
        ("failed", _) => tr!("Backup failed").to_owned(),
        (_, Some(last)) => time_alone(last),
        ("read-only", None) => tr!("Not connected").to_owned(),
        (_, None) => tr!("No backup yet").to_owned(),
    }
}

fn sides(app: &App) -> Vec<Part> {
    let one = |(i, shown): (usize, Shown)| {
        Part::new("source-item", format!("side-{i}"), |id, page| {
            let mut props = vec![val("index", i.to_string())];
            let (label, icon) = match &shown {
                Shown::Place(id) => {
                    let place = app.with_id(id).cloned().unwrap_or_default();
                    props.push(val("detail", state_of(&place)));
                    (place.name.clone(), icon_of(app, &place))
                }
                Shown::Add => (tr!("Add Location").to_owned(), ADD),
                Shown::Files => (tr!("Backed-Up Files").to_owned(), FILES),
                Shown::Offers => (tr!("Backups From Others").to_owned(), PEOPLE),
            };
            props.extend([val("label", label), val("icon", icon)]);
            page.put("source-item", id, &props);
        })
    };
    app.sides().into_iter().enumerate().map(one).collect()
}

// -- Pages ----------------------------------------------------------------------------------------

fn content(app: &App) -> Vec<Part> {
    let main = &app.model.main;
    if !main.is_there {
        let nothing = Empty::new(tr!("The backup service isn’t running")).icon(HISTORY);
        return vec![nothing.part("nothing")];
    }
    let shown = app.shown();
    if main.is_missing && shown != Shown::Offers {
        return vec![Part::new("view", "missing", |id, page| {
            let class = "w-full flex-1 flex-col items-center justify-center gap-3";
            page.view(id, class, |page| app.installer.shown().draw("", page));
        })];
    }
    let (mut all, about) = match shown {
        Shown::Place(_) => (
            app.place().map(|p| place(app, p)).unwrap_or_default(),
            "help:backup",
        ),
        Shown::Add => (adding(app), "help:backup#set-up-backups"),
        Shown::Files => (files(app), "help:backup#choose-what-is-backed-up"),
        Shown::Offers => (offers(app), "help:backup#store-backups-of-other-people"),
    };
    // It would be in the way of what fills the page.
    let fills = shown == Shown::Offers && app.model.offers.is_empty();
    if app.opener.is_some() && !all.is_empty() && !fills {
        all.push(help::part("page-help", about));
    }
    all
}

fn fact(id: &str, label: &str, value: &str, page: &mut Page) {
    form::row(id, label, "", page, |page| {
        page.text(&format!("{id}-value"), value, SMALL);
    });
}

fn place(app: &App, place: &Place) -> Vec<Part> {
    let mut all = Vec::new();
    let main = &app.model.main;
    all.push(Part::new("form-group", "head", |id, page| {
        form::card(id, "", page, |page| {
            let note = match place.message.is_empty() {
                true => state_of(place),
                false => place.message.clone(),
            };
            form::row_with_icon(
                "head-name",
                icon_of(app, place),
                &place.name,
                &note,
                page,
                |page| {
                    if place.is_running() {
                        button("page-stop", tr!("Stop"), "", "sm", page);
                    } else if place.is_read_only() {
                        button("do-restore-all", tr!("Restore All Files…"), "", "sm", page);
                    } else if place.is_metered {
                        button("do-start-metered", tr!("Back Up Anyway"), "", "sm", page);
                    } else {
                        button("page-start", tr!("Back Up Now"), "primary", "sm", page);
                    }
                },
            );
            if let Some(progress) = place.progress {
                form::plain_row("head-progress", page, |page| {
                    let props = [
                        val("value", progress.to_string()),
                        val("max", "100"),
                        val("aria-label", tr!("Backup")),
                        val("class", "w-full"),
                    ];
                    page.put("progress-bar", "head-bar", &props);
                });
            }
            if place.count > 0 {
                let note = tr!("See your files as they were, and restore them.");
                form::row(
                    "head-history",
                    tr!("Earlier versions"),
                    note,
                    page,
                    |page| {
                        button("page-show", tr!("Show Files"), "", "sm", page);
                    },
                );
            }
        });
    }));
    // Without any of these, there would be an empty card.
    let has_facts = !place.is_read_only()
        || place.is_running()
        || !place.message.is_empty()
        || place.next.is_some()
        || place.size > 0
        || place.space.is_some()
        || place.unread + place.lost > 0;
    if !has_facts {
        return all;
    }
    all.push(Part::new("form-group", "facts", |id, page| {
        form::card(id, "", page, |page| {
            // Otherwise, it is above.
            if place.is_running() || !place.message.is_empty() {
                // Translators: There has been no backup yet
                let last = place.last.map_or(tr!("None yet").to_owned(), time_alone);
                fact("fact-last", tr!("Last backup"), &last, page);
            }
            if let (Some(next), false) = (place.next, place.is_running()) {
                let next = match main.paused_until {
                    Some(until) => tr!("Paused until {time}", time = time(until)),
                    None if !main.is_automatic => tr!("Only when you start it").to_owned(),
                    None if next <= Timestamp::now().as_second() => {
                        tr!("As soon as possible").to_owned()
                    }
                    None => time_alone(next),
                };
                form::row("fact-next", tr!("Next backup"), "", page, |page| {
                    page.text("fact-next-value", &next, SMALL);
                    if main.paused_until.is_some() {
                        button("do-pause", tr!("Resume"), "", "sm", page);
                    }
                });
            }
            // The first one is made in two parts, which nobody needs to know.
            let has_history = |first: &i64| place.last.is_some_and(|last| last - first >= 3600);
            if let Some(first) = place.first.filter(has_history) {
                fact("fact-first", tr!("Oldest backup"), &time_alone(first), page);
                fact("fact-count", tr!("Backups"), &number(place.count), page);
            }
            if place.size > 0 {
                fact("fact-size", tr!("Your files"), &bytes(place.size), page);
            }
            if let Some((free, total)) = place.space {
                let text = tr!("{free} of {total}", free = bytes(free), total = bytes(total));
                fact("fact-space", tr!("Available"), &text, page);
            }
            if !place.is_read_only() {
                let who = match main.is_sealed {
                    true => tr!("Your devices can open the backups. The key opens them, too."),
                    false => {
                        tr!("Only this computer can open the backups. If you lose it, you need the key.")
                    }
                };
                form::row("fact-password", tr!("Backup key"), who, page, |page| {
                    button("do-kit", tr!("Save Backup Key…"), "", "sm", page);
                });
                if let Some(device) = app.model.device(&place.device).filter(|d| d.is_own) {
                    recovery(app, &device.id, &device.recovery, page);
                }
            }
            if place.unread > 0 {
                let note = tr!("Other users or programs don’t allow access to them.");
                form::row(
                    "fact-unread",
                    tr!("Files that weren’t backed up"),
                    note,
                    page,
                    |page| {
                        page.text("fact-unread-value", &number(place.unread), SMALL);
                    },
                );
            }
            if place.lost > 0 {
                let note = tr!("They were deleted there, not by this computer.");
                form::row(
                    "fact-lost",
                    tr!("Backups that disappeared"),
                    note,
                    page,
                    |page| {
                        page.text("fact-lost-value", &number(place.lost), SMALL);
                    },
                );
            }
        });
    }));
    all
}

/// After how many days a new device can read backups, as `?backup-recovery` wants them
const WAITS: [(&str, &str); 6] = [
    ("never", tr_later!("Someone Has to Confirm")),
    ("0", tr_later!("Allow Immediately")),
    ("1", tr_later!("Allow After 1 Day")),
    ("3", tr_later!("Allow After 3 Days")),
    ("7", tr_later!("Allow After 7 Days")),
    ("14", tr_later!("Allow After 14 Days")),
];

const RECOVERY: &str = tr_later!("After account recovery");

fn choose_recovery(id: &str, value: &str, page: &mut Page) {
    let note = tr!(
        "If you lose all your devices, the new one on which you recover your account can restore these backups."
    );
    form::wide_row(id, tr_now!(RECOVERY), note, page, |page| {
        let options = WAITS.map(|(days, label)| format!("{days}={}", tr_now!(label)));
        form::select_as_wide(id, &options.join("\n"), value, "w-60", page);
    });
}

/// `whose` is the device with the backups, or `here`.
fn recovery(app: &App, whose: &str, recovery: &Recovery, page: &mut Page) {
    if !recovery.reader.is_empty() {
        let label = tr!(
            "“{device}” wants to read these backups",
            device = recovery.reader
        );
        let note = tr!("Your account was recovered on it.");
        let row = format!("reading-{whose}");
        form::row_with_icon(&row, WARNING, &label, note, page, |page| {
            button(
                &format!("refuse-{whose}"),
                tr!("Don’t Allow"),
                "",
                "sm",
                page,
            );
        });
    }
    if recovery.after.is_empty() {
        return;
    }
    // Another ID after one that didn't work, so that it shows how it is again
    let id = format!("recovery-{}-{whose}", app.failures);
    match recovery.is_fixed {
        true => {
            let known = WAITS.iter().find(|(days, _)| *days == recovery.after);
            let known = known.map_or("", |(_, label)| tr_now!(label));
            fact(&id, tr_now!(RECOVERY), known, page);
        }
        false => choose_recovery(&id, &recovery.after, page),
    }
}

/// Where backups could go, or be restored from
fn adding(app: &App) -> Vec<Part> {
    let mut all = Vec::new();
    if !app.model.has_backups() {
        all.push(Part::new("view", "intro", |id, page| {
            page.view(id, "w-full flex-col items-center gap-1 py-4", |page| {
                page.text("intro-title", tr!("Back up this computer"), "text-xl font-semibold text-fg");
                let note = tr!("Choose where to keep encrypted copies of your files. After that, it’s automatic.");
                page.text("intro-note", note, "text-sm text-fg-muted text-center");
            });
        }));
    }
    let is_busy = app.is_adding;
    if is_busy {
        all.push(Part::new("view", "busy", |id, page| {
            page.view(
                id,
                "w-full flex-row items-center justify-center gap-2",
                |page| {
                    page.put(
                        "progress-bar",
                        "busy-bar",
                        &[val("label", tr!("Setting up…")), val("class", "w-60")],
                    );
                },
            );
        }));
    }
    let is_old = app.model.main.is_old;
    let choose = |id: &str, label: &str, is_possible: bool, page: &mut Page| {
        let mut props = vec![
            val("label", label),
            val("size", "sm"),
            val("class", "shrink-0"),
        ];
        flag_if(&mut props, "disabled", is_busy || !is_possible);
        page.put("button", id, &props);
    };
    all.push(Part::new("form-group", "disks", |id, page| {
        form::card(id, tr!("Disks"), page, |page| {
            for (i, disk) in app.disks.iter().enumerate() {
                let note = tr!(
                    "{free} of {total} available",
                    free = bytes(disk.free),
                    total = bytes(disk.size)
                );
                form::row_with_icon(
                    &format!("disk-{i}"),
                    DISK,
                    &disk.name,
                    &note,
                    page,
                    |page| {
                        // Translators: A button that chooses this disk or device for backups
                        choose(&format!("use-disk-{i}"), tr!("Use"), true, page);
                    },
                );
            }
            let note = tr!("A disk that isn’t in this computer is safer.");
            form::row_with_icon(
                "other-folder",
                FOLDER,
                tr!("Other folder"),
                note,
                page,
                |page| {
                    choose("do-choose-folder", tr!("Choose…"), true, page);
                },
            );
        });
    }));
    // Others have to offer something first.
    // One with backups already isn't offered again, unless they fail.
    let works = |p: &Place| !p.is_read_only() && p.state != "failed";
    let is_used = |d: &Device| {
        app.model
            .places
            .iter()
            .any(|p| p.device == d.id && works(p))
    };
    let is_shown = |d: &&Device| d.can_store() && (d.is_own || app.has_space(d)) && !is_used(d);
    let devices: Vec<&Device> = app.model.devices.iter().filter(is_shown).collect();
    if !devices.is_empty() {
        all.push(Part::new("form-group", "devices", |id, page| {
            form::card(id, tr!("Devices"), page, |page| {
                if is_old {
                    newer_restic(app, page);
                }
                for device in devices {
                    let space = match app.source(&device.id) {
                        _ if !device.is_online => tr!("Offline").to_owned(),
                        Some(Source::Found(space)) if space.free < crate::GB => {
                            tr!("Not enough free space").to_owned()
                        }
                        Some(Source::Found(space)) => {
                            tr!("{size} available", size = bytes(space.free))
                        }
                        Some(Source::Failed(why)) => why.clone(),
                        Some(Source::Asked) => tr!("Checking…").to_owned(),
                        None => String::new(),
                    };
                    let about = match app.model.person(&device.person) {
                        "" => space,
                        person => tr!("{person}, {state}", person, state = space),
                    };
                    let icon = device_icon(app, &device.id);
                    let row = format!("device-{}", device.id);
                    form::row_with_icon(&row, icon, &device.name, &about, page, |page| {
                        let id = format!("use-device-{}", device.id);
                        choose(&id, tr!("Use"), app.has_space(device), page);
                    });
                }
            });
        }));
    }
    all.push(sources(app, &choose));
    all
}

/// The restic of the system can be too old for devices. Ours isn't, but a package would be the same one again.
fn newer_restic(app: &App, page: &mut Page) {
    let shown = app.installer.shown();
    let can_get = matches!(app.installer.way, Way::Download(_));
    let note = match can_get {
        true => shown.status(),
        false => tr!("Install version 0.17 or later.").to_owned(),
    };
    let label = tr!("Backing up to devices needs a newer version of restic");
    form::row_with_icon("newer-restic", WARNING, label, &note, page, |page| {
        if can_get {
            shown.draw_button("", page);
        }
    });
}

/// Backups of other computers
fn sources(app: &App, choose: &dyn Fn(&str, &str, bool, &mut Page)) -> Part {
    Part::new("form-group", "sources", |id, page| {
        form::card(id, tr!("Restore from another computer"), page, |page| {
            form::row_with_icon(
                "source-disk",
                DISK,
                tr!("Disk or folder"),
                "",
                page,
                |page| {
                    choose("do-choose-source", tr!("Choose…"), true, page);
                },
            );
            for before in &app.model.before {
                from_before(before, choose, page);
            }
            for (device, source) in &app.sources {
                let Source::Found(space) = source else {
                    continue;
                };
                let on = app.name_of(device);
                for (j, stored) in space.stores.iter().enumerate() {
                    // That is what this computer stores there itself.
                    if stored.of == app.model.this {
                        continue;
                    }
                    let name = match &*stored.name {
                        "" => tr!("Unknown computer"),
                        name => name,
                    };
                    let size = bytes(stored.bytes);
                    let note = tr!(
                        "On “{device}”, {size}, {time}",
                        device = on,
                        size,
                        time = time(stored.seen)
                    );
                    let row = format!("stored-{j}-{device}");
                    form::row_with_icon(&row, HISTORY, name, &note, page, |page| {
                        let id = format!("open-stored-{j}-{device}");
                        choose(&id, tr!("Open"), !app.model.main.is_old, page);
                    });
                }
            }
        });
    })
}

/// A device that doesn't know this one yet, as our account was recovered here
fn from_before(before: &Before, choose: &dyn Fn(&str, &str, bool, &mut Page), page: &mut Page) {
    let note = match &*before.reading {
        "ready" => return,
        _ if !before.is_online => tr!("Offline").to_owned(),
        "possible" if before.days == 0 => {
            tr!("You can ask to restore the backups there.").to_owned()
        }
        "possible" => trn!(
            "You can ask to restore the backups there. That takes {count} day.",
            "You can ask to restore the backups there. That takes {count} days.",
            before.days
        ),
        "waiting" => tr!("Available from {time}", time = time(before.until)),
        "refused" => tr!("One of your devices has refused this.").to_owned(),
        _ => tr!("Someone has to confirm this computer there first.").to_owned(),
    };
    let row = format!("before-{}", before.id);
    form::row_with_icon(&row, HISTORY, &before.name, &note, page, |page| {
        if before.reading == "possible" {
            let id = format!("read-{}", before.id);
            choose(&id, trc!("button", "Ask"), before.is_online, page);
        }
    });
}

fn files(app: &App) -> Vec<Part> {
    let model = &app.model;
    let size = match model.main.size {
        Some((size, files)) => {
            let size = bytes(size);
            trn!(
                "{size} in {count} file",
                "{size} in {count} files",
                files,
                size
            )
        }
        None if model.main.is_measuring => tr!("Calculating…").to_owned(),
        None => String::new(),
    };
    let amount = |id: &str| {
        let rule = model.rules.iter().find(|r| r.id == id);
        let known = rule.filter(|_| model.main.size.is_some());
        known.map_or(String::new(), |r| bytes(r.bytes))
    };
    let named = |path: &str| path.rsplit('/').next().unwrap_or(path).to_owned();
    vec![
        Part::new("form-group", "inside", |id, page| {
            form::card(id, tr!("Backed up"), page, |page| {
                fact("home-row", tr!("Home folder"), &size, page);
                for (i, path) in model.folders.iter().enumerate() {
                    form::row(
                        &format!("folder-row-{i}"),
                        &named(path),
                        path,
                        page,
                        |page| {
                            form::remove(&format!("folder-{i}"), &named(path), false, page);
                        },
                    );
                }
                let note = tr!("Such as one on another disk");
                form::row("add-folder-row", tr!("Other folders"), note, page, |page| {
                    button("do-add-folder", tr!("Add…"), "", "sm", page);
                });
            });
        }),
        Part::new("form-group", "choices", |id, page| {
            form::card(id, tr!("Also back up"), page, |page| {
                // There is nothing to decide about what this computer doesn't have.
                let is_there = |r: &crate::model::Rule| {
                    r.is_included || r.bytes > 0 || model.main.size.is_none()
                };
                let choices = model.rules.iter().enumerate();
                for (i, rule) in choices.filter(|(_, r)| r.is_choice && is_there(r)) {
                    form::row(
                        &format!("rule-row-{i}"),
                        &rule.name,
                        &amount(&rule.id),
                        page,
                        |page| {
                            form::switch(&format!("rule-{i}"), rule.is_included, page);
                        },
                    );
                }
            });
        }),
        Part::new("form-group", "outside", |id, page| {
            let note = tr!(
                "Caches, the trash, and what can be downloaded or built again are never backed up."
            );
            form::card_with_note(id, tr!("Not backed up"), note, page, |page| {
                let always = model.rules.iter().enumerate();
                for (i, rule) in always.filter(|(_, r)| !r.is_choice && r.id != "own") {
                    fact(&format!("never-{i}"), &rule.name, &amount(&rule.id), page);
                }
                for (i, path) in model.paths.iter().enumerate() {
                    form::row(&format!("path-row-{i}"), &named(path), path, page, |page| {
                        form::remove(&format!("path-{i}"), &named(path), false, page);
                    });
                }
                form::row(
                    "leave-out-row",
                    tr!("Other folders"),
                    &amount("own"),
                    page,
                    |page| {
                        button("do-leave-out", tr!("Leave Out…"), "", "sm", page);
                    },
                );
            });
        }),
    ]
}

fn offers(app: &App) -> Vec<Part> {
    if app.model.offers.is_empty() {
        let note = tr!(
            "Your other devices, or people who you trust, can keep their backups on this computer. They’re encrypted, so \
                    you can’t read them."
        );
        let nothing = Empty::new(tr!("Storage for Others"))
            .icon(PEOPLE)
            .note(note);
        return vec![
            nothing
                .button("do-offer", tr!("Offer Storage…"), "primary")
                .part("nothing"),
        ];
    }
    let mut all: Vec<Part> = app
        .model
        .offers
        .iter()
        .enumerate()
        .map(|(i, o)| offer(app, i, o))
        .collect();
    all.push(Part::new("view", "more-offers", |id, page| {
        page.view(id, "w-full flex-row justify-end", |page| {
            button("do-offer", tr!("Offer Storage…"), "", "", page);
        });
    }));
    all
}

fn offer(app: &App, i: usize, offer: &Offer) -> Part {
    Part::new("form-group", format!("offer-{i}"), |id, page| {
        form::card(id, &offer.name, page, |page| {
            let note = match (offer.is_away, offer.message.is_empty()) {
                (true, _) => tr!("“{name}” isn’t connected.", name = offer.folder),
                (_, false) => offer.message.clone(),
                // Our own folder for that is nothing that anyone has chosen.
                _ if offer.folder.contains("/byo-os/backup-stores/") => String::new(),
                _ => offer.folder.clone(),
            };
            let used = formats::part(offer.used, offer.quota);
            form::row(
                &format!("offer-{i}-used"),
                &tr!("{size} used", size = used),
                &note,
                page,
                |page| {
                    button(&format!("quota-{i}"), tr!("Change Size…"), "", "sm", page);
                    button(
                        &format!("withdraw-{i}"),
                        tr!("Stop Offering…"),
                        "",
                        "sm",
                        page,
                    );
                },
            );
            if offer.kept.is_empty() {
                let none = format!("offer-{i}-none");
                form::plain_row(&format!("{none}-row"), page, |page| {
                    form::label(&none, tr!("No backups yet"), "", page);
                });
            }
            if offer.to == OWN {
                recovery(app, "here", &app.model.own_recovery, page);
            }
            for (j, kept) in offer.kept.iter().enumerate() {
                let name = if kept.name.is_empty() {
                    tr!("Unknown device")
                } else {
                    &kept.name
                };
                let note = tr!(
                    "{size}, last seen {time}",
                    size = bytes(kept.bytes),
                    time = time(kept.seen)
                );
                let row = format!("kept-{i}-{j}");
                form::row_with_icon(
                    &row,
                    device_icon(app, &kept.device),
                    name,
                    &note,
                    page,
                    |page| {
                        if !kept.deleted.is_empty() {
                            button(
                                &format!("undo-{i}-{j}"),
                                tr!("Restore Deleted…"),
                                "",
                                "sm",
                                page,
                            );
                        }
                        button(&format!("forget-{i}-{j}"), tr!("Delete…"), "", "sm", page);
                    },
                );
            }
        });
    })
}

// -- Files as they were ---------------------------------------------------------------------------

/// What is below the files: when that was, and a slider with all times at which something was different
fn time_line(look: &Look) -> Vec<Part> {
    let count = look.moments.len();
    let now = look.moments.get(look.dragged.unwrap_or(look.at));
    let label = match now {
        Some((when, _)) => time_alone(*when),
        None if look.is_asking => tr!("Looking for earlier versions…").to_owned(),
        None => tr!("No other versions of this folder").to_owned(),
    };
    let note = match count {
        0 | 1 => String::new(),
        count => tr!(
            "{number} of {total}",
            number = look.dragged.unwrap_or(look.at) + 1,
            total = count
        ),
    };
    let mut all = vec![Part::new("view", "time-row", |id, page| {
        page.view(id, "w-full flex-row items-center gap-2", |page| {
            let class = "text-sm font-semibold text-fg flex-1 min-w-0 truncate";
            match now.is_none() && look.is_asking {
                true => page.busy("time-label", &label, class),
                false => page.text("time-label", &label, class),
            }
            page.text("time-note", &note, SMALL);
        });
    })];
    if count > 1 {
        all.push(Part::new("slider", "time", |id, page| {
            let props = [
                val("min", "0"),
                val("max", (count - 1).to_string()),
                val("step", "1"),
                val("value", look.at.to_string()),
                val("events", "input,change"),
                val("aria-label", tr!("Time")),
                val("class", "w-full"),
                flag("plain"),
            ];
            page.put("slider", id, &props);
        }));
    }
    all
}

// -- Sheets ------------------------------------------------------------------------------------------

fn sheet(
    id: &str,
    title: &str,
    page: &mut Page,
    content: impl FnOnce(&mut Page),
    actions: Actions,
) {
    let sheet = Sheet {
        id,
        is_fixed: true,
        only_people: true,
        ..Sheet::new(APP, title, 440)
    };
    sheet.draw(page, content, actions);
}

/// Before the first backup to another device
pub fn set_up(name: &str, set_up: &SetUp, page: &mut Page) {
    sheet(
        "setup-sheet",
        &tr!("Back Up to “{name}”", name),
        page,
        |page| {
            page.put_with("form-group", "setup-form", &[], |page| {
                page.view("setup-password", "w-full flex-col", |page| {
                    password_row(false, page);
                });
                if let Some(after) = &set_up.recovery {
                    choose_recovery("setup-recovery", after, page);
                }
            });
        },
        Actions::new()
            .cancel("do-end-setup", tr!("Cancel"))
            .confirm("do-finish-setup", tr!("Back Up")),
    );
}

fn password_row(is_chosen: bool, page: &mut Page) {
    let note = match is_chosen {
        true => tr!("Your own"),
        false => tr!("A strong one is created for you."),
    };
    form::row("setup-password-line", tr!("Password"), note, page, |page| {
        button("do-password", tr!("Choose…"), "", "sm", page);
    });
}

pub fn password_is_chosen(page: &mut Page) {
    page.patch_with("view", "setup-password", |page| password_row(true, page));
}

/// The password, for people and for a camera. `picture` has the code, and how wide it is.
pub fn kit(password: &str, picture: Option<(Prop, usize)>, page: &mut Page) {
    let content = |page: &mut Page| {
        let note = tr!(
            "This password opens your backups if you lose this computer. Keep it somewhere else, and don’t show it to anyone."
        );
        page.text("kit-note", note, "text-sm text-fg w-full shrink-0");
        if let Some((picture, side)) = picture {
            page.view(
                "kit-code",
                "w-full shrink-0 flex-row items-center justify-center",
                |page| {
                    let props = [
                        val(
                            "class",
                            format!("w-[{side}px] h-[{side}px] shrink-0 bg-white"),
                        ),
                        val("label", tr!("QR code")),
                        picture,
                    ];
                    page.put("view", "kit-picture", &props);
                },
            );
        }
        let class = "text-sm font-mono text-fg text-center break-words w-full shrink-0";
        page.text("kit-password", password, class);
    };
    let actions = Actions::new()
        .also("do-print-kit", tr!("Print…"))
        .also("do-save-kit", tr!("Save…"))
        .confirm("do-end-kit", tr!("Done"));
    sheet("kit-sheet", tr!("Backup Key"), page, content, actions);
}

/// Offering storage: for whom, how much, and where
pub fn offering(app: &App, offering: &Offering, page: &mut Page) {
    let content = |page: &mut Page| {
        page.put_with("form-group", "offer-form", &[], |page| {
            let line = |(id, name): &(String, String)| format!("{id}={}", name.replace('\n', " "));
            let people: Vec<String> = app.can_get_offers().iter().map(line).collect();
            // Translators: Label: the person who may store backups here
            form::row("offer-to-row", tr!("For"), "", page, |page| {
                form::select_as_wide("offer-to", &people.join("\n"), &offering.to, "w-56", page);
            });
            let sizes = SIZES.map(|s| format!("{s}={}", bytes(s * 1_000_000_000)));
            form::row("offer-size-row", tr!("Up to"), "", page, |page| {
                let value = offering.size.to_string();
                form::select_as_wide("offer-size", &sizes.join("\n"), &value, "w-56", page);
            });
            let mut places = vec![format!("={}", tr!("This computer"))];
            places.extend(app.disks.iter().enumerate().map(|(i, d)| {
                let name = d.name.replace('\n', " ");
                format!(
                    "{i}={}",
                    tr!("{name} ({size} available)", name, size = bytes(d.free))
                )
            }));
            // Translators: Which disk backups of others are stored on, in front of the name of the disk
            form::row("offer-disk-row", trc!("disk", "On"), "", page, |page| {
                form::select_as_wide(
                    "offer-disk",
                    &places.join("\n"),
                    &offering.disk,
                    "w-56",
                    page,
                );
            });
        });
        // Nothing is in it until something went wrong, so it has no gap of its own.
        page.view("offer-notes", "w-full shrink-0 flex-col -mt-3", |_| ());
    };
    let actions = Actions::new()
        .cancel("do-end-offer", tr!("Cancel"))
        // Translators: The verb: the button that lets others store backups here
        .confirm("do-make-offer", tr!("Offer"));
    sheet("offer-sheet", tr!("Offer Storage"), page, content, actions);
}

/// Why it didn't work, below the form
pub fn offer_note(error: &str, page: &mut Page) {
    page.patch_with("view", "offer-notes", |page| {
        page.text("offer-note", error, "text-sm text-danger w-full pt-3");
    });
}

// -- Menus ---------------------------------------------------------------------------------------------

/// Whether something can be done now
pub fn can(app: &App, name: &str) -> bool {
    let main = &app.model.main;
    let is_ready = main.is_there && !main.is_missing;
    let is = |f: &dyn Fn(&Place) -> bool| is_ready && app.place().is_some_and(f);
    let look = app.look.as_ref();
    match name {
        "add" => main.is_there && look.is_none(),
        "offer" => main.is_there && !app.can_get_offers().is_empty(),
        "kit" => app.model.has_backups(),
        "password" => is_ready && !app.model.has_backups(),
        "start" => is(&|p| !p.is_read_only() && !p.is_running()),
        "start-metered" => is(&|p| p.is_metered),
        "stop" => is(&Place::is_running),
        "pause" => is_ready && app.model.has_backups(),
        "remove" => is(&|_| look.is_none()),
        "show" => is(&|p| p.count > 0) && look.is_none(),
        "restore-all" => is(&|p| p.count > 0 && p.is_read_only()) && !app.is_restoring,
        "restore" => {
            look.is_some_and(|l| !l.selected.is_empty())
                && is(&|p| !p.is_read_only())
                && !app.is_restoring
        }
        "restore-to" => look.is_some_and(|l| !l.selected.is_empty()) && !app.is_restoring,
        "earlier" => look.is_some_and(|l| l.at > 0),
        "later" => look.is_some_and(|l| l.at + 1 < l.moments.len()),
        _ => true,
    }
}
