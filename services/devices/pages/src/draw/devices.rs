//! This device, and the others.

use byo_kit::empty::MIDDLE;
use byo_kit::{tr, tr_later, tr_now};

use super::*;
use crate::begin::{CLOUD, LOCAL, way};

/// A guest pass can be used without an account, so there is no page for each device then.
pub(super) fn hosts(app: &Pages) -> Option<Part> {
    app.model.hosts().next()?;
    Some(card("dp-hosts", tr!("Guest passes"), |page| {
        for (i, host) in app.model.hosts().enumerate() {
            let what = sheets::names_of(&host.may);
            let icon = words::icon(&host.kind);
            icon_row(
                &format!("dp-host-{i}"),
                icon,
                &host.name,
                &what,
                page,
                |page| {
                    page.text(
                        &format!("dp-host-until-{i}"),
                        &words::state(host, app.now),
                        MUTED,
                    );
                },
            );
        }
    }))
}

/// Before there is an account
pub(super) fn begin(app: &Pages, account: &Account) -> Part {
    if account.digits.is_some() && !account.has_piece {
        return Empty::new(tr!("Waiting for a Trusted Person"))
            .icon(DEVICES)
            .note(tr!("They have to enter digits that you tell them."))
            .button("dp-go-digits", tr!("Show Digits…"), "primary")
            .button("dp-go-recover", tr!("Use Another Way…"), "")
            .part("dp-nothing");
    }
    if let Some(wait) = account.wait.filter(|w| *w > app.now) {
        let title = tr!(
            "You Can Use Your Account From {time}",
            time = words::at(wait)
        );
        return Empty::new(title)
            .icon(DEVICES)
            .note(tr_now!(sheets::WHY_WAIT))
            .button("dp-go-recover", tr!("Use Another Way…"), "")
            .part("dp-nothing");
    }
    let was_removed = account.state == "removed";
    let title = match was_removed {
        true => tr!("This Device Was Removed"),
        false => tr!("Use Your Devices Together"),
    };
    let note = match was_removed {
        true => tr!("You can sign in again."),
        false => "",
    };
    Part::new("view", "dp-nothing", move |id, page| {
        page.view(id, MIDDLE, |page| {
            Empty::new(title)
                .icon(DEVICES)
                .note(note)
                .draw_inside(id, page);
            page.view(
                "dp-begin",
                "w-full max-w-sm flex-col shrink-0 pointer-events-auto",
                |page| {
                    form::card("dp-begin-kinds", "", page, |page| {
                        let note = tr!("Works everywhere, and can be recovered");
                        way(
                            "dp-go-cloud-account",
                            CLOUD,
                            tr!("Cloud Account"),
                            note,
                            page,
                        );
                        let note = tr!("Only in the same network, without a server");
                        way(
                            "dp-go-local-account",
                            LOCAL,
                            tr!("Local Account"),
                            note,
                            page,
                        );
                    });
                    let class = "w-full flex-row flex-wrap justify-center gap-2";
                    page.view("dp-begin-more", class, |page| {
                        button("dp-go-sign-in", tr!("Sign In…"), "", "", true, page);
                        button(
                            "dp-go-for-child",
                            tr!("Set Up for a Child…"),
                            "",
                            "",
                            true,
                            page,
                        );
                    });
                },
            );
        });
    })
}

/// Own devices without this one, as they are in the list of the account
pub(super) fn others(app: &Pages) -> Vec<&Device> {
    let all = app.model.own_devices().into_iter();
    all.filter(|d| !d.is_this).collect()
}

/// How a device is, in a word or two
pub(super) fn state(device: &Device, now: i64) -> String {
    match () {
        // Translators: The state of a device that its owner can’t find
        () if !device.lost.is_empty() => tr!("Lost").to_owned(),
        () if device.is_unconfirmed => tr!("Not confirmed").to_owned(),
        () if device.has_not_rejoined => tr!("Not rejoined").to_owned(),
        () => words::state(device, now),
    }
}

/// Its own symbol, or a warning if it could be somebody else’s
pub(super) fn icon(device: &Device) -> &'static str {
    match device.is_unconfirmed {
        true => WARNING,
        false => words::icon(&device.kind),
    }
}

/// A new device that is in the account. Nothing goes to it before someone has answered this.
pub(super) fn review(app: &Pages) -> Option<Part> {
    let device = app.model.unconfirmed().next()?;
    Some(card("dp-review", "", |page| {
        let title = words::joined(device);
        let note = tr!("It gets nothing from this device until you have confirmed it here.");
        icon_row("dp-review", WARNING, &title, note, page, |page| {
            small(app, "review", tr!("Review…"), page);
        });
    }))
}

const REJOIN: &str =
    tr_later!("Confirm it there. Until then, it doesn’t share anything with this one.");

/// Everything about a device that isn’t for using it
fn settings() -> (&'static str, &'static str) {
    ("device-settings", tr!("Settings…"))
}

pub(super) fn this_device(app: &Pages, account: &Account) -> Vec<Part> {
    let mut all = Vec::new();
    if let Some(this) = app.model.this() {
        all.push(device_head(this, tr!("This device")));
    }
    all.extend(super::account::someone_wants_in(account));
    all.extend(review(app));
    let below: &[_] = match app.home {
        Home::Devices => &[settings()],
        Home::Settings => &[
            ("rename", tr!("Rename…")),
            ("replace", tr!("Replace…")),
            ("remove", tr!("Remove This Device…")),
        ],
    };
    all.extend(buttons(app, "dp-own", below));
    all
}

fn device_head(device: &Device, state: &str) -> Part {
    head(&device.name, state, |page| {
        page.any_icon("dp-head-icon", words::icon(&device.kind), 64.0, "shrink-0");
    })
}

/// What an administrator can do, for the device that is shown or those that are selected
pub(super) fn tasks(app: &Pages, there: &[&Device]) -> Part {
    Part::new("view", "dp-tasks", |id, page| {
        let class = "w-full shrink-0 flex-row flex-wrap gap-buttons pb-3";
        page.view(id, class, |page| {
            for task in &TASKS {
                if there.iter().any(|d| d.tasks.iter().any(|t| t == task.name)) {
                    let name = format!("task-{}", task.name);
                    button(
                        &format!("dp-go-{name}"),
                        tr_now!(task.label),
                        "",
                        "",
                        app.can(&name),
                        page,
                    );
                }
            }
        });
    })
}

pub(super) fn other_device(app: &Pages, device: &Device) -> Vec<Part> {
    let mut state = vec![words::state(device, app.now)];
    if device.is_guest {
        // Translators: {list} is what a guest may do there, such as “Play and Print”.
        state.push(tr!(
            "You’re a guest here: {list}",
            list = sheets::names_of(&device.may)
        ));
    }
    if let Some(owner) = app.model.person(&device.person).filter(|_| !device.is_own) {
        state.push(tr!("Belongs to {name}", name = &*owner.name));
    }
    let others = app.model.others_on(device);
    if !others.is_empty() {
        state.push(tr!("Also used by {names}", names = formats::list(&others)));
    }
    let mut all = vec![device_head(device, &state.join("\n"))];
    if device.is_own && device.is_unconfirmed {
        all.push(card("dp-unconfirmed", "", |page| {
            let title = words::joined(device);
            let note = tr!("It gets nothing from this device until you confirm it here, at this device. If this wasn’t you, someone else is in your account. Remove it.");
            form::row_with_icon("dp-unconfirmed", WARNING, &title, note, page, |_| ());
        }));
        all.push(Part::new("view", "dp-below", |id, page| {
            let class = "w-full shrink-0 flex-row flex-wrap justify-end gap-buttons";
            page.view(id, class, |page| {
                button("dp-go-confirm-device", tr!("Confirm…"), "", "", true, page);
                page.patch("button", "dp-go-confirm-device", &[sheets::here()]);
                button("dp-go-remove", tr!("Remove…"), "danger", "", true, page);
            });
        }));
        return all;
    }
    if !device.lost.is_empty() {
        all.push(card("dp-lost", "", |page| {
            let title = match &*device.lost {
                "locked" => tr!("Locked, because it’s lost"),
                _ => tr!("It’s locked as soon as it is online"),
            };
            icon_row("dp-lost", LOCK, title, "", page, |page| {
                small(app, "found", tr!("I Found It"), page);
            });
        }));
    }
    if device.has_not_rejoined {
        all.push(card("dp-rejoin", "", |page| {
            let title = tr!("“{device}” hasn’t rejoined", device = &*device.name);
            form::row_with_icon("dp-rejoin", WARNING, &title, tr_now!(REJOIN), page, |_| ());
        }));
    }
    if app.home == Home::Devices {
        all.extend(used(app, device));
        return all;
    }
    if device.is_guest {
        // It gets nothing from this one.
        return all;
    }
    if device.is_own && !device.is_shared {
        all.push(without_asking(app, device));
    } else {
        all.push(card("dp-more", "", |page| {
            link("dp-go-allowed", "", tr!("Permissions"), "", page);
        }));
    }
    let below = [
        ("rename", tr!("Rename…")),
        ("lost", tr!("Lost Device…")),
        ("remove", tr!("Remove…")),
    ];
    all.extend(buttons(app, "dp-below", &below));
    all
}

/// What one can do with another device. The rest is in Settings.
fn used(app: &Pages, device: &Device) -> Vec<Part> {
    let mut all: Vec<_> = actions(app, device).into_iter().collect();
    if !device.tasks.is_empty() {
        all.push(card("dp-manage", "", |page| {
            let title = tr!("You can manage this device");
            let note = tr!("What you do is in a log that its users can read.");
            form::row_with_icon("dp-manage", MANAGE, title, note, page, |_| ());
        }));
        all.push(tasks(app, &[device]));
    }
    all.extend(buttons(
        app,
        "dp-below",
        // Translators: Makes the other device play a sound so that it can be found
        &[("ring", tr!("Ring")), settings()],
    ));
    all
}

/// Round buttons for what one does with it most of the time, with a word below each
fn actions(app: &Pages, device: &Device) -> Option<Part> {
    let all: Vec<_> = ACTIONS
        .iter()
        .filter(|a| !a.word.is_empty() && a.is_there(device))
        // A computer has a trackpad already.
        .filter(|a| a.name != "input" || byo_kit::device::is_phone(&app.window))
        .collect();
    if all.is_empty() {
        return None;
    }
    Some(Part::new("view", "dp-actions", |id, page| {
        let class = "w-full shrink-0 flex-row flex-wrap justify-center gap-4 pb-3";
        page.view(id, class, |page| {
            for action in all {
                let id = format!("dp-go-{}", action.name);
                let class = "flex-col items-center gap-1 w-16 shrink-0";
                page.view(&format!("{id}-round"), class, |page| {
                    let mut props = vec![
                        val("label", tr_now!(action.word)),
                        val("icon", action.icon),
                        val("variant", "bubble"),
                        val("size", "xl"),
                    ];
                    flag_if(&mut props, "disabled", !app.can(action.name));
                    page.put("button", &id, &props);
                    page.text(
                        &format!("{id}-word"),
                        tr_now!(action.word),
                        "text-xs text-fg-muted",
                    );
                });
            }
        });
    }))
}

/// The same three things as the checkboxes while adding a device
fn without_asking(app: &Pages, device: &Device) -> Part {
    Part::new("form-group", "dp-can", |id, page| {
        // Translators: The title of a list of what it can do. The device asks before everything else.
        let title = tr!("Without asking, “{device}” can", device = &*device.name);
        let note = tr!("Otherwise, this device asks first.");
        form::card_with_note(id, &title, note, page, |page| {
            for (name, label) in sheets::MAY {
                let grant = features::find(name).zip(app.grants.as_ref());
                let answer = grant.map(|(feature, grants)| grants.of(feature, &app.model).answer);
                // Before there is an answer, a switch would say something that nobody knows.
                let Some(answer) = answer else { continue };
                let id = format!("dp-can-{name}");
                form::row(&id, tr_now!(label), "", page, |page| {
                    form::switch(&id, answer == Allow::Always, page);
                });
            }
            link("dp-go-allowed", "", tr!("More…"), "", page);
        });
    })
}
