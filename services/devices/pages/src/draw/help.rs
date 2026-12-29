//! Help with this device, and who may manage it.

use super::*;

/// Who sees this screen right now, or was asked to
fn helping(app: &Pages) -> Option<Part> {
    if app.model.help.is_empty() {
        return None;
    }
    Some(card("dp-help", "Help", |page| {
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
            icon_row(&format!("dp-help-{i}"), PERSON, name, state, page, |page| {
                button(&format!("dp-stop-help-{i}"), "Stop", "", "sm", true, page);
            });
        }
    }))
}

/// Getting help and giving it, managers of this device, and teams
pub(super) fn management(app: &Pages) -> Vec<Part> {
    let mut all: Vec<_> = helping(app).into_iter().collect();
    all.push(card("dp-helping", "", |page| {
        let note = "Someone sees your screen, for as long as you want.";
        form::wide_row("dp-get-help", "Help with this device", note, page, |page| {
            small(app, "get-help", "Get Help…", page);
        });
        form::wide_row("dp-give-help", "Help someone else", "", page, |page| {
            small(app, "help-someone", "Help Someone…", page);
        });
    }));
    all.extend(managers(app));
    all.extend(buttons(app, "dp-below", &[("new-team", "New Team…")]));
    all
}

/// Who may manage this device, which is only decided here, and what they did
fn managers(app: &Pages) -> Vec<Part> {
    let managers = Part::new("form-group", "dp-managers", |id, page| {
        let note = "They can change settings, install apps, and restart this device, also when nobody is here.";
        form::card_with_note(id, "Who can manage this device", note, page, |page| {
            for (i, manager) in app.model.managers.iter().enumerate() {
                let what = match manager.to.split_once(':') {
                    Some(("device", _)) => "Your device",
                    Some(("group", _)) => "Administrators of this team",
                    _ => "",
                };
                form::wide_row(
                    &format!("dp-allowed-{i}"),
                    &manager.name,
                    what,
                    page,
                    |page| {
                        button(&format!("dp-forbid-{i}"), "Remove…", "", "sm", true, page);
                    },
                );
            }
            let title = if app.model.managers.is_empty() {
                "Nobody"
            } else {
                "Someone else"
            };
            form::wide_row("dp-allow-management", title, "", page, |page| {
                small(app, "setup-code", "Enter Setup Code…", page);
                small(app, "allow-management", "Allow Management By…", page);
            });
        });
        page.patch("form-group", id, &[sheets::here()]);
    });
    if matches!(&app.log, Some(Ok(log)) if log.is_empty()) {
        return vec![managers];
    }
    let log = card(
        "dp-log",
        "What administrators did here",
        |page| match &app.log {
            None => {}
            Some(Err(why)) => form::row("dp-log-failed", "Can’t show this", why, page, |_| ()),
            Some(Ok(log)) => {
                for (i, entry) in log.iter().enumerate() {
                    let did = match entry.did.is_empty() {
                        true => "Connected".to_owned(),
                        false => entry.did.join(", "),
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
