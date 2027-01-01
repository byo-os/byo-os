//! People, and everyone together with the groups.

use super::*;
use byo_kit::out::options_later;
use byo_kit::{here, tr, tr_later, tr_now, trc};

/// Someone who wants something, or was asked
struct Request {
    place: Place,
    icon: &'static str,
    name: String,
    what: &'static str,
}

fn requests(app: &Pages) -> Vec<Request> {
    let model = &app.model;
    let request = |place, icon, name: &str, what| Request {
        place,
        icon,
        name: name.to_owned(),
        what,
    };
    let people = model.people.iter().filter_map(|p| {
        let what = match &*p.state {
            "asks" => tr!("Wants to connect"),
            "accepted" if p.is_recovering && !p.is_confirmed => tr!("Needs help"),
            // Translators: This person has recovered their account
            "accepted" if p.was_recovered => tr!("Recovered"),
            _ => return None,
        };
        Some(request(Place::Person(p.id.clone()), PERSON, &p.name, what))
    });
    let invites = app.waiting(true).into_iter().map(|i| {
        let place = Place::Invite(i.id.clone());
        request(place, PERSON, sheets::name_of(i), tr!("Wants to connect"))
    });
    let groups = model.groups.iter().filter(|g| g.has_question());
    let groups = groups.map(|g| {
        let what = if g.is_invitation() {
            tr!("Invitation")
        } else {
            tr!("New role")
        };
        request(Place::Group(g.id.clone()), PEOPLE, &g.name, what)
    });
    people.chain(invites).chain(groups).collect()
}

/// Those that one is connected with, or has asked
fn known(app: &Pages) -> Vec<&Person> {
    let is_known = |p: &&Person| matches!(&*p.state, "accepted" | "asked");
    app.model.people.iter().filter(is_known).collect()
}

/// Shared ones first. The family has a page of its own.
fn groups_of(app: &Pages) -> Vec<&Group> {
    let family = app.model.family().map(|f| &*f.id);
    let is_one = |g: &&Group| g.is_shared && !g.is_invitation() && Some(&*g.id) != family;
    let shared = app.model.groups.iter().filter(is_one);
    shared.chain(app.model.lists()).collect()
}

fn blocked(app: &Pages) -> Vec<&Person> {
    let all = app.model.people.iter();
    all.filter(|p| p.state == "blocked").collect()
}

/// In the order of the cards on [`everyone`]
pub(super) fn shown(app: &Pages) -> Vec<Place> {
    let person = |p: &Person| Place::Person(p.id.clone());
    let mut all: Vec<_> = requests(app).into_iter().map(|r| r.place).collect();
    all.extend(known(app).into_iter().map(person));
    let groups = groups_of(app).into_iter();
    all.extend(groups.map(|g| Place::Group(g.id.clone())));
    all.extend(blocked(app).into_iter().map(person));
    all
}

/// Only what there is has a card.
pub(super) fn everyone(app: &Pages) -> Vec<Part> {
    let mut at = 0;
    let mut all = Vec::new();
    let mut add = |id: &str, title: &str, rows: Vec<(&str, String, &str)>| {
        if rows.is_empty() {
            return;
        }
        all.push(card(id, title, |page| {
            for (icon, name, value) in &rows {
                show(at, icon, name, value, page);
                at += 1;
            }
        }));
    };
    let rows = requests(app).into_iter();
    add(
        "dp-requests",
        // Translators: A heading above people who want to connect
        tr!("Requests"),
        rows.map(|r| (r.icon, r.name, r.what)).collect(),
    );
    let rows = known(app).into_iter().map(|p| {
        let state = match &*p.state {
            // Translators: This person was asked to connect, and hasn’t answered yet
            "asked" => tr!("Asked"),
            _ if p.is_verified => tr!("Verified"),
            _ => "",
        };
        (PERSON, p.name.clone(), state)
    });
    add("dp-people", tr!("People"), rows.collect());
    let rows = groups_of(app).into_iter().map(|g| {
        let kind = if g.is_shared {
            family::title(&g.kind)
        } else {
            tr!("List")
        };
        (PEOPLE, g.name.clone(), kind)
    });
    add("dp-groups", tr!("Groups"), rows.collect());
    let rows = blocked(app)
        .into_iter()
        .map(|p| (PERSON, p.name.clone(), ""));
    add("dp-blocked", trc!("people", "Blocked"), rows.collect());
    all.extend(passes(app));
    let below = [
        ("guest", tr!("New Guest Pass…")),
        ("new-list", tr!("New List…")),
        ("new-group", tr!("New Group…")),
        ("add-person", tr!("Add Person…")),
    ];
    all.extend(buttons(app, "dp-below", &below));
    all
}

fn passes(app: &Pages) -> Option<Part> {
    let passes = app.model.passes();
    if passes.is_empty() {
        return None;
    }
    Some(card("dp-passes", tr!("Guest passes"), |page| {
        for (i, pass) in passes.iter().enumerate() {
            let until = pass.until.map(|u| tr!("Until {time}", time = words::at(u)));
            let until = until.unwrap_or_default();
            let what = sheets::for_what(pass);
            form::wide_row(&format!("dp-pass-{i}"), &what, &until, page, |page| {
                button(&format!("dp-pass-{i}"), tr!("Show"), "", "sm", true, page);
                button(
                    &format!("dp-end-pass-{i}"),
                    // Translators: The verb, on a button: a guest pass ends now
                    tr!("End"),
                    "",
                    "sm",
                    true,
                    page,
                );
            });
        }
    }))
}

/// Someone who has begun to pair with this device
pub(super) fn invite(app: &Pages, invite: &model::Invite) -> Part {
    let what = match invite.is_for_person {
        _ if invite.is_confirmed => tr!("Waiting for the other device…"),
        _ if invite.is_for_child => tr!("This is the new device of a child."),
        true => tr!("This person wants to connect with you."),
        false => tr!("This device wants to be added to your devices."),
    };
    card("dp-invite", "", |page| {
        form::wide_row(
            "dp-invite-name",
            sheets::name_of(invite),
            what,
            page,
            |page| {
                let no = if invite.is_confirmed {
                    tr!("Cancel")
                } else {
                    tr!("Decline")
                };
                small(app, "refuse-invite", no, page);
                if !invite.is_confirmed {
                    small(app, "open-invite", tr!("Continue…"), page);
                }
            },
        );
    })
}

pub(super) fn person(app: &Pages, person: &Person) -> Vec<Part> {
    let mut all = vec![person_head(app, person)];
    match &*person.state {
        "asks" => {
            let note = tr!(
                "Accept only if you know who this is. They can then see when you’re online, write to you, and ask to send you files."
            );
            all.push(card("dp-request", "", |page| {
                form::wide_row(
                    "dp-request",
                    tr!("Wants to connect with you"),
                    note,
                    page,
                    |page| {
                        small(app, "decline", tr!("Decline"), page);
                        small(app, "accept", tr!("Accept"), page);
                    },
                );
            }));
            all.extend(buttons(app, "dp-below", &[("block", tr!("Block…"))]));
        }
        "accepted" => {
            if person.is_recovering {
                all.push(card("dp-needs-help", "", |page| {
                    let title = tr!("Wants to recover their account");
                    let (icon, note) = match person.is_confirmed {
                        true => (PEOPLE, tr!("You’ve confirmed that it’s them. Their other devices can still refuse it.")),
                        false => (WARNING, tr!("They have chosen you to confirm that it’s them.")),
                    };
                    icon_row("dp-needs-help", icon, title, note, page, |page| {
                        if !person.is_confirmed {
                            // Translators: The verb: helps a person to recover their account
                            small(app, "help", tr!("Help…"), page);
                        }
                    });
                }));
            }
            if person.was_recovered {
                all.push(card("dp-was-recovered", "", |page| {
                    let name = &*person.name;
                    let title = tr!("The account of “{name}” was recovered", name);
                    let note = tr!(
                        "Compare the numbers with “{name}” again, in person or in a call. Until then, you’re asked about everything.",
                        name
                    );
                    icon_row("dp-was-recovered", WARNING, &title, &note, page, |page| {
                        button("dp-go-compare", tr!("Compare Numbers…"), "", "sm", true, page);
                    });
                }));
            }
            if app.model.is_child_of_mine(&person.id) {
                all.extend(super::groups::limits(app, person));
            }
            all.extend(level(app));
            all.push(about(app, person));
            all.extend(helping(app, person));
            all.extend(in_groups(app, person));
            all.extend(lists(app, person));
            all.extend(devices_of(app, person));
            let more = [("block", tr!("Block…")), ("remove", tr!("Remove…"))];
            all.extend(buttons(app, "dp-below", &more));
        }
        "blocked" => {
            let more = [("remove", tr!("Remove…")), ("unblock", tr!("Unblock"))];
            all.extend(buttons(app, "dp-below", &more));
        }
        _ => all.extend(buttons(app, "dp-below", &[("remove", tr!("Remove…"))])),
    }
    all
}

fn person_head(app: &Pages, person: &Person) -> Part {
    let photo = app.photos.get(&person.contact).and_then(Option::as_ref);
    let photo = photo.map(|p| p.prop("background-image"));
    let state = match &*person.state {
        "asked" => tr!("Waiting for an answer"),
        "blocked" => tr!("Blocked"),
        _ if person.is_verified => tr!("Verified"),
        _ => "",
    };
    let about: Vec<_> = [state, &*person.address]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect();
    head(&person.name, &about.join("\n"), |page| {
        portrait(&person.name, photo, page);
    })
}

/// Everything that this person may do, in one choice. The page Permissions has each thing on its own.
fn level(app: &Pages) -> Option<Part> {
    let level = app.level()?;
    Some(card("dp-may", "", |page| {
        let options = options_later(here!(), &LEVELS);
        form::wide_row("dp-level", tr!("Permissions"), "", page, |page| {
            form::select_as_wide("dp-level", &options, level, "w-64", page);
        });
        if level == "custom" {
            link("dp-go-allowed", "", tr!("Custom Permissions"), "", page);
        }
    }))
}

pub const LEVELS: [(&str, &str); 3] = [
    ("basic", tr_later!("Messages and files only")),
    ("shared", tr_later!("Also shared folders and printers")),
    ("custom", tr_later!("Custom…")),
];

fn devices_of(app: &Pages, person: &Person) -> Option<Part> {
    let all = app.model.devices_of(&person.id);
    if all.is_empty() {
        return None;
    }
    Some(card("dp-devices", tr!("Devices"), |page| {
        for (i, device) in all.iter().enumerate() {
            let state = words::state(device, app.now);
            show(i, words::icon(&device.kind), &device.name, &state, page);
        }
    }))
}

fn about(app: &Pages, person: &Person) -> Part {
    card("dp-about", "", |page| {
        // That is above, with the reason.
        if can_compare(person) && !person.was_recovered {
            let note = tr!(
                "Make sure that these are really their devices. You both have to be there, or in a call."
            );
            // Translators: The keys of a person haven’t been compared yet
            form::wide_row("dp-compare", tr!("Not verified"), note, page, |page| {
                small(app, "compare", tr!("Compare Numbers…"), page);
            });
        }
        let label = match &*person.contact {
            "" => tr!("No contact chosen"),
            _ => tr!("Name and photo are from a contact"),
        };
        form::wide_row("dp-contact", label, "", page, |page| {
            small(app, "contact", tr!("Choose Contact…"), page);
        });
    })
}

/// What they need from us if they lose all of their devices
fn helping(app: &Pages, person: &Person) -> Option<Part> {
    let own = app.model.account.as_ref().map(|a| &*a.address)?;
    if !person.trusts_me || own.is_empty() || person.address.is_empty() {
        return None;
    }
    Some(card("dp-helping", "", |page| {
        let title = tr!("You can help to recover this account");
        let note = tr!(
            "If {name} loses all devices, tell them the address of their account ({theirs}) and yours ({yours}).",
            name = &*person.name,
            theirs = &*person.address,
            yours = own
        );
        form::wide_row("dp-helping", title, &note, page, |_| ());
    }))
}

/// The shared groups that someone is in. Organizers choose here what they are in it.
fn in_groups(app: &Pages, person: &Person) -> Option<Part> {
    let all: Vec<_> = app.model.memberships(&person.id);
    if all.is_empty() {
        return None;
    }
    Some(card("dp-in-groups", tr!("Groups"), |page| {
        for (i, (group, member)) in all.iter().enumerate() {
            let role = family::label_of(&member.role);
            let is_invited = member.state == "invited";
            // Translators: The state of a person who hasn’t joined a group yet
            let role = if is_invited { tr!("Invited") } else { role };
            form::wide_row(&format!("dp-shared-{i}"), &group.name, "", page, |page| {
                if !group.is_organizer() {
                    return page.text(&format!("dp-shared-role-{i}"), role, MUTED);
                }
                let options = family::roles(&group.kind).iter();
                let options = options.map(|r| format!("{}={}", r.name, tr_now!(r.label)));
                let options = options.collect::<Vec<_>>().join("\n");
                let id = format!("dp-role-{i}");
                form::select_as_wide(&id, &options, &member.role, "w-32", page);
                button(
                    &format!("dp-expel-{i}"),
                    tr!("Remove…"),
                    "",
                    "sm",
                    true,
                    page,
                );
            });
        }
    }))
}

/// Without a list that someone has made, there is nothing to choose.
fn lists(app: &Pages, person: &Person) -> Option<Part> {
    let all = app.model.lists();
    if !all.iter().any(|l| l.is_own_list()) {
        return None;
    }
    Some(Part::new("form-group", "dp-lists", |id, page| {
        let note = tr!("Only you can see these lists.");
        form::card_with_note(id, tr!("Lists"), note, page, |page| {
            for (i, group) in all.iter().enumerate() {
                form::row(&format!("dp-group-{i}"), &group.name, "", page, |page| {
                    let is_in = person.groups.contains(&group.id);
                    form::switch(&format!("dp-in-group-{i}"), is_in, page);
                });
            }
        });
    }))
}
