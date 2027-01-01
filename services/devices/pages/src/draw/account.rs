//! The account: who one is, and how to have it again if all devices are lost.

use super::*;
use byo_kit::out::options_later;
use byo_kit::{here, tr, trc, trn};

/// All devices say this, as it could be somebody else.
pub(super) fn someone_wants_in(account: &Account) -> Option<Part> {
    account.is_recovering.then(|| {
        card("dp-wants-in", "", |page| {
            let title = tr!("A new device wants to use your account");
            let note = match account.recovering_until {
                Some(until) => tr!(
                    "Refuse it, unless you are doing this yourself right now. It can use your account from {time}.",
                    time = words::at(until)
                ),
                None => tr!("Refuse it, unless you are doing this yourself right now.").to_owned(),
            };
            icon_row("dp-wants-in", WARNING, title, &note, page, |page| {
                button("dp-go-refuse", tr!("Refuse…"), "", "sm", true, page);
            });
        })
    })
}

/// Ways to recover the account that someone has changed. Whoever has picked up an unlocked phone can't do that unnoticed.
fn changes(app: &Pages) -> Option<Part> {
    if app.model.changes.is_empty() {
        return None;
    }
    Some(card("dp-changes", tr!("Changes to recovery"), |page| {
        for (i, change) in app.model.changes.iter().enumerate() {
            let what = match &*change.what {
                "password" => tr!("Email and password"),
                "people" => tr!("Trusted people"),
                "kit" => tr!("Recovery Kit"),
                _ => tr!("Something else"),
            };
            // Translators: The word is in “It counts from tomorrow”.
            let time = change.until.map_or(tr!("tomorrow").to_owned(), words::at);
            let note = match app.model.device(&change.device) {
                Some(device) if device.is_this => tr!(
                    "Changed on this device. It counts from {time}. Refuse it if this wasn’t you.",
                    time
                ),
                Some(device) => tr!(
                    "Changed on “{device}”. It counts from {time}. Refuse it if this wasn’t you.",
                    device = &*device.name,
                    time
                ),
                None => tr!(
                    "Changed on another device. It counts from {time}. Refuse it if this wasn’t you.",
                    time
                ),
            };
            icon_row(
                &format!("dp-change-{i}"),
                WARNING,
                what,
                &note,
                page,
                |page| {
                    button(
                        &format!("dp-refuse-change-{i}"),
                        tr!("Refuse…"),
                        "",
                        "sm",
                        true,
                        page,
                    );
                },
            );
        }
    }))
}

/// What one sees first. The rows whose IDs start with `link-` are pages of Settings itself.
pub(super) fn account(app: &Pages, account: &Account) -> Vec<Part> {
    let mut all = vec![head(&account.name, "", |page| match &app.picture {
        Some(path) => {
            let class = "w-16 h-16 shrink-0 rounded-full overflow-clip";
            page.view("dp-head-round", class, |page| {
                let props = [val("path", &**path), val("size", "64")];
                page.put("thumbnail", "dp-head-picture", &props);
            });
        }
        None => portrait(&account.name, None, page),
    })];
    all.push(Part::new("view", "dp-head-rename", |id, page| {
        page.view(id, "w-full shrink-0 flex-row justify-center pb-2", |page| {
            button(
                "dp-go-rename-account",
                tr!("Rename…"),
                "ghost",
                "sm",
                true,
                page,
            );
        });
    }));
    all.extend(someone_wants_in(account));
    all.extend(devices::review(app));
    all.push(card("dp-links", "", |page| {
        link(
            "link-recovery",
            RECOVERY,
            tr!("Sign-In and Recovery"),
            "",
            page,
        );
        link(
            "link-together",
            SHARED,
            tr!("Shared Between My Devices"),
            "",
            page,
        );
        link(
            "link-shared-folders",
            FOLDERS,
            tr!("Shared Folders"),
            "",
            page,
        );
        if app.model.is_child() {
            link("dp-go-rules", PEOPLE, tr!("What Adults Decide"), "", page);
        }
    }));
    all.push(card("dp-own", tr!("My devices"), |page| {
        if let Some(this) = app.model.this() {
            let icon = words::icon(&this.kind);
            link("dp-go-this", icon, &this.name, tr!("This device"), page);
        }
        for (i, device) in devices::others(app).into_iter().enumerate() {
            show(
                i,
                devices::icon(device),
                &device.name,
                &devices::state(device, app.now),
                page,
            );
        }
    }));
    all.extend(buttons(
        app,
        "dp-below",
        &[
            ("sign-out", tr!("Sign Out…")),
            ("add-device", tr!("Add Device…")),
        ],
    ));
    all
}

/// Ways to have the account again, and what guards it
pub(super) fn recovery(app: &Pages, account: &Account) -> Vec<Part> {
    let mut all: Vec<_> = someone_wants_in(account)
        .into_iter()
        .chain(changes(app))
        .collect();
    // Only a line, as nobody has to do anything about it now.
    if app.model.is_at_risk() {
        let note = tr!(
            "This is your only device. If you lose it, you can’t recover your account without a trusted person, a password, or a Recovery Kit."
        );
        all.push(plain("dp-risk", note));
    }
    all.push(ways(app, account));
    all.extend(trusted(app));
    all.extend(waiting(app, account));
    all.push(passphrase(account));
    all.push(server(app, account));
    all.extend(buttons(
        app,
        "dp-below",
        &[("delete-account", tr!("Delete Account…"))],
    ));
    all
}

/// One row for each way, which says how it is
fn ways(app: &Pages, account: &Account) -> Part {
    // Someone without any devices has to ask one for the account.
    if account.server.is_empty() {
        return card("dp-ways", tr!("Ways to recover your account"), |page| {
            let title = tr!("Not available without a server");
            let note = tr!("If you lose all of your devices, you can’t recover your account.");
            form::row("dp-back-none", title, note, page, |_| ());
        });
    }
    let has = |way: &str| account.recovery.iter().any(|w| w == way);
    let people = app.model.trusted();
    let names: Vec<&str> = people.iter().map(|p| &*p.name).collect();
    let people = match names[..] {
        [] => tr!("Off").to_owned(),
        _ => formats::list(&names),
    };
    card("dp-ways", tr!("Ways to recover your account"), |page| {
        form::wide_row(
            "dp-back-people",
            tr!("Trusted people"),
            &people,
            page,
            |page| {
                small(app, "trust", tr!("Choose…"), page);
            },
        );
        if app.can("password") {
            let (state, label) = match app.model.has_password() {
                true if !account.email.is_empty() => (&*account.email, tr!("Change…")),
                true => (tr!("On"), tr!("Change…")),
                // Translators: A button to choose a passphrase
                false => (tr!("Off"), tr!("Set…")),
            };
            form::wide_row(
                "dp-back-password",
                tr!("Email and password"),
                state,
                page,
                |page| {
                    if app.can("forget-password") {
                        small(app, "forget-password", tr!("Remove…"), page);
                    }
                    small(app, "password", label, page);
                },
            );
        }
        let kit = match has("kit") {
            true => tr!("On. Anyone who has this page can use your account."),
            false => tr!("Off"),
        };
        form::wide_row("dp-back-kit", tr!("Recovery Kit"), kit, page, |page| {
            small(app, "print-kit", tr!("Print…"), page);
            small(app, "save-kit", tr!("Save…"), page);
        });
    })
}

fn trusted(app: &Pages) -> Option<Part> {
    let people = app.model.trusted();
    if people.is_empty() {
        return None;
    }
    Some(Part::new("form-group", "dp-trusted", |id, page| {
        let note =
            tr!("They can confirm that it’s you. They can’t see your files, or use your account.");
        form::card_with_note(id, tr!("Trusted people"), note, page, |page| {
            for (i, person) in people.iter().enumerate() {
                let id = format!("dp-trusted-{i}");
                form::row_with_icon(&id, PERSON, &person.name, "", page, |page| {
                    button(
                        &format!("dp-distrust-{i}"),
                        tr!("Remove"),
                        "",
                        "sm",
                        true,
                        page,
                    );
                });
            }
        });
    }))
}

/// How long the other devices can refuse someone who wants to recover the account. The server does the waiting.
fn waiting(app: &Pages, account: &Account) -> Option<Part> {
    if account.server.is_empty() {
        return None;
    }
    let label = |days: u32| match days {
        0 => tr!("No waiting").to_owned(),
        7 | 14 => trn!("{count} week", "{count} weeks", days / 7),
        days => trn!("{count} day", "{count} days", days),
    };
    let next = account
        .recovery_wait_next
        .filter(|(_, from)| *from > app.now);
    Some(card("dp-waiting", "", |page| {
        let note = tr!("How long your devices can refuse a recovery.");
        if account.is_wait_fixed {
            let note = tr!(
                "How long your devices can refuse a recovery. Your server always uses this time."
            );
            form::row(
                "dp-recovery-wait",
                tr!("Waiting time"),
                note,
                page,
                |page| {
                    page.text(
                        "dp-recovery-wait-fixed",
                        &label(account.recovery_wait),
                        MUTED,
                    );
                },
            );
            return;
        }
        form::row(
            "dp-recovery-wait",
            tr!("Waiting time"),
            note,
            page,
            |page| {
                let options = model::WAITS.map(|days| format!("{days}={}", label(days)));
                let value = account.recovery_wait.to_string();
                let options = options.join("\n");
                form::select_as_wide("dp-recovery-wait", &options, &value, "w-40", page);
            },
        );
        // So nobody can make it shorter on a stolen device, and use that at once.
        if let Some((days, from)) = next {
            // Translators: {duration} is such as “1 week”, and {time} is when that is the new waiting time.
            let title = tr!(
                "“{duration}” from {time}",
                duration = label(days),
                time = words::at(from)
            );
            let note = tr!("A shorter time only counts once the current one has passed.");
            form::wide_row("dp-recovery-next", &title, note, page, |page| {
                small(app, "keep-wait", tr!("Cancel Change"), page);
            });
        }
    }))
}

/// What a server gets to know is in the sheet where one is chosen.
fn server(app: &Pages, account: &Account) -> Part {
    let has_one = !account.server.is_empty();
    let title = if has_one {
        &*account.server
    } else {
        tr!("No server")
    };
    card("dp-server", tr!("Server"), |page| {
        icon_row(
            "dp-server",
            SERVER,
            title,
            words::server(account),
            page,
            |page| {
                if has_one {
                    small(app, "remove-server", tr!("Remove…"), page);
                }
                let label = if has_one {
                    tr!("Change…")
                } else {
                    tr!("Use a Server…")
                };
                small(app, "change-server", label, page);
            },
        );
    })
}

/// The passphrase that new devices need before they can control others
fn passphrase(account: &Account) -> Part {
    Part::new("form-group", "dp-passphrase", |id, page| {
        let note = tr!(
            "Even someone who gets a device into your account can’t control the others without it. It is never sent to a server."
        );
        form::card_with_note(id, tr!("Remote access"), note, page, |page| {
            let state = if account.has_passphrase {
                // Translators: There is a passphrase; the other state is “Not set”
                trc!("state", "Set")
            } else {
                tr!("Not set")
            };
            form::wide_row("dp-passphrase", tr!("Passphrase"), state, page, |page| {
                if account.has_passphrase {
                    button(
                        "dp-go-forget-passphrase",
                        tr!("Remove…"),
                        "",
                        "sm",
                        true,
                        page,
                    );
                }
                let label = if account.has_passphrase {
                    tr!("Change…")
                } else {
                    tr!("Set…")
                };
                button("dp-go-passphrase", label, "", "sm", true, page);
            });
            if !account.has_passphrase {
                return;
            }
            form::wide_row("dp-passphrase-when", tr!("Ask for it"), "", page, |page| {
                let options = options_later(here!(), &WHEN);
                let value = match &*account.passphrase_when {
                    "" => "once",
                    value => value,
                };
                form::select_as_wide("dp-passphrase-when", &options, value, "w-64", page);
            });
        });
        page.patch("form-group", id, &[sheets::here()]);
    })
}
