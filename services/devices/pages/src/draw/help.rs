//! Help with this device, and who may manage it.

use super::*;
use byo_kit::tr;

/// Who sees this screen right now, or was asked to
fn helping(app: &Pages) -> Option<Part> {
    if app.model.help.is_empty() {
        return None;
    }
    Some(card("dp-help", tr!("Help"), |page| {
        for (i, help) in app.model.help.iter().enumerate() {
            let name = if help.name.is_empty() {
                tr!("Whoever has your code")
            } else {
                &*help.name
            };
            let state = match (help.is_active, help.is_elevated, help.can_control) {
                (false, ..) => tr!("Waiting for an answer"),
                (true, true, _) => tr!("Can make administrator changes"),
                (true, false, true) => tr!("Sees and controls this device"),
                (true, false, false) => tr!("Sees your screen"),
            };
            icon_row(&format!("dp-help-{i}"), PERSON, name, state, page, |page| {
                button(
                    &format!("dp-stop-help-{i}"),
                    tr!("Stop"),
                    "",
                    "sm",
                    true,
                    page,
                );
            });
        }
    }))
}

/// Getting help and giving it, managers of this device, and teams
pub(super) fn management(app: &Pages) -> Vec<Part> {
    let mut all: Vec<_> = helping(app).into_iter().collect();
    all.push(card("dp-helping", "", |page| {
        let note = tr!("Someone sees your screen, for as long as you want.");
        form::wide_row(
            "dp-get-help",
            tr!("Help with this device"),
            note,
            page,
            |page| {
                small(app, "get-help", tr!("Get Help…"), page);
            },
        );
        form::wide_row("dp-give-help", tr!("Help someone else"), "", page, |page| {
            small(app, "help-someone", tr!("Help Someone…"), page);
        });
    }));
    all.extend(managers(app));
    all.extend(buttons(app, "dp-below", &[("new-team", tr!("New Team…"))]));
    all
}

/// Who may manage this device, which is only decided here, and what they did
fn managers(app: &Pages) -> Vec<Part> {
    let managers = Part::new("form-group", "dp-managers", |id, page| {
        let note = tr!(
            "They can change settings, install apps, and restart this device, also when nobody is here."
        );
        form::card_with_note(id, tr!("Who can manage this device"), note, page, |page| {
            for (i, manager) in app.model.managers.iter().enumerate() {
                let what = match manager.to.split_once(':') {
                    Some(("device", _)) => tr!("Your device"),
                    Some(("group", _)) => tr!("Administrators of this team"),
                    _ => "",
                };
                form::wide_row(
                    &format!("dp-allowed-{i}"),
                    &manager.name,
                    what,
                    page,
                    |page| {
                        button(
                            &format!("dp-forbid-{i}"),
                            tr!("Remove…"),
                            "",
                            "sm",
                            true,
                            page,
                        );
                    },
                );
            }
            let title = if app.model.managers.is_empty() {
                tr!("Nobody")
            } else {
                tr!("Someone else")
            };
            form::wide_row("dp-allow-management", title, "", page, |page| {
                small(app, "setup-code", tr!("Enter Setup Code…"), page);
                small(app, "allow-management", tr!("Allow Management By…"), page);
            });
        });
        page.patch("form-group", id, &[sheets::here()]);
    });
    if matches!(&app.log, Some(Ok(log)) if log.is_empty()) {
        return vec![managers];
    }
    let log = card(
        "dp-log",
        tr!("What administrators did here"),
        |page| match &app.log {
            None => {}
            Some(Err(why)) => form::row("dp-log-failed", tr!("Can’t show this"), why, page, |_| ()),
            Some(Ok(log)) => {
                for (i, entry) in log.iter().enumerate() {
                    let did = match entry.did.is_empty() {
                        true => tr!("Connected").to_owned(),
                        false => formats::list(&entry.did),
                    };
                    form::row(&format!("dp-log-{i}"), &entry.who, &did, page, |page| {
                        let when = words::ago(app.now, entry.time);
                        page.text(&format!("dp-log-when-{i}"), &when, MUTED);
                    });
                }
            }
        },
    );
    vec![managers, log]
}
