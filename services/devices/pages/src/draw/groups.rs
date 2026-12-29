//! The family, other groups and lists, and what adults decide for children.

use super::*;

/// The devices of a team that this account may manage
fn managed(app: &Pages, group: &Group) -> Vec<Part> {
    let devices = app.model.managed_in(&group.id);
    if devices.is_empty() {
        return Vec::new();
    }
    let first = members_shown(app, group).len();
    let list = card("dp-managed-devices", "Devices that you manage", |page| {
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
                &format!("dp-managed-{i}"),
                icon,
                &device.name,
                &note,
                page,
                |page| {
                    let is_on = app.selected.contains(&device.id).to_string();
                    let props = [val("checked", is_on), val("aria-label", &*device.name)];
                    button(
                        &format!("dp-show-{}", first + i),
                        "Show",
                        "",
                        "sm",
                        true,
                        page,
                    );
                    page.put("checkbox", &format!("dp-managed-{i}"), &props);
                },
            );
        }
    });
    vec![list, super::devices::tasks(app, &devices)]
}

/// Which devices the others in a group can see
fn known(app: &Pages, group: &Group) -> Option<Part> {
    if !group.has_choice_of_devices() {
        return None;
    }
    Some(Part::new("form-group", "dp-known", |id, page| {
        let title = "Devices that this group knows";
        let note = "Of the others, members only see that there are more.";
        form::card_with_note(id, title, note, page, |page| {
            for (i, device) in app.model.own_devices().iter().enumerate() {
                let icon = words::icon(&device.kind);
                form::row_with_icon(
                    &format!("dp-known-{i}"),
                    icon,
                    &device.name,
                    "",
                    page,
                    |page| {
                        form::switch(
                            &format!("dp-known-{i}"),
                            group.known.contains(&device.id),
                            page,
                        );
                    },
                );
            }
        });
    }))
}

pub(super) fn group(app: &Pages, group: &Group) -> Vec<Part> {
    match group.is_shared {
        _ if group.is_invitation() => invitation(app, group),
        true => shared(app, group),
        false => list(app, group),
    }
}

fn members_shown(app: &Pages, group: &Group) -> Vec<Place> {
    let place = |id: &String| Place::Person(id.clone());
    match group.is_shared {
        true => {
            let members = app.model.members_of(&group.id).into_iter();
            members.map(|m| place(&m.person)).collect()
        }
        false => {
            let people = app.model.in_list(&group.id).into_iter();
            people.map(|p| place(&p.id)).collect()
        }
    }
}

/// Members first, and then the devices that one manages
pub(super) fn shown(app: &Pages, group: &Group) -> Vec<Place> {
    let devices = app.model.managed_in(&group.id).into_iter();
    let mut all = members_shown(app, group);
    all.extend(devices.map(|d| Place::Device(d.id.clone())));
    all
}

fn group_head(app: &Pages, group: &Group, note: &str) -> Part {
    card("dp-head", "", |page| {
        icon_row("dp-head", PEOPLE, &group.name, note, page, |page| {
            if app.can("rename") {
                small(app, "rename", "Rename…", page);
            }
        });
    })
}

fn may_do() -> Part {
    card("dp-may-do", "", |page| {
        link("dp-go-allowed", "", "What members can do", "", page);
    })
}

/// People that someone has put together, which nobody else hears about
fn list(app: &Pages, group: &Group) -> Vec<Part> {
    let members = app.model.in_list(&group.id);
    let mut all = vec![group_head(app, group, "Only you can see this list.")];
    if !members.is_empty() {
        all.push(card("dp-members", "People", |page| {
            for (i, person) in members.iter().enumerate() {
                show(i, PERSON, &person.name, "", page);
            }
        }));
    }
    all.push(may_do());
    all.extend(buttons(app, "dp-below", &[("remove", "Remove…")]));
    all
}

pub(super) fn family_page(app: &Pages) -> Vec<Part> {
    if let Some(family) = app.model.family() {
        return group(app, family);
    }
    let invitation = |g: &&Group| g.is_shared && g.kind == "family" && g.is_invitation();
    if let Some(invited) = app.model.groups.iter().find(invitation) {
        let note = format!("You’re invited to “{}”", invited.name);
        return vec![card("dp-invited", "", |page| {
            link("dp-go-invited", PEOPLE, &note, "", page);
        })];
    }
    let mut empty = Empty::new("Family")
        .icon(PEOPLE)
        .note("Share folders and calendars, and set limits for children.");
    if app.can("family-member") {
        empty = empty.button("dp-go-family-member", "Add Member…", "primary");
    }
    vec![empty.part("dp-nothing")]
}

/// How one is called in a group, for a sentence
fn as_what(role: &str) -> &'static str {
    family::role(role).map_or("a member", |r| r.article)
}

/// What is known about a member, if it isn't only their role
fn state_of(app: &Pages, member: &Member) -> String {
    let label = family::role(&member.role).map_or("Member", |r| r.label);
    match &*member.state {
        "invited" => "Invited".to_owned(),
        _ if app
            .model
            .person(&member.person)
            .is_some_and(|p| p.is_verified) =>
        {
            format!("{label}, verified")
        }
        _ => label.to_owned(),
    }
}

/// Who is in a shared group. Everyone in it sees the same.
fn members(app: &Pages, group: &Group) -> Part {
    card("dp-members", "Everyone sees the same members", |page| {
        // With an invitation, one isn't in it yet.
        if !group.is_invitation() {
            let label = family::role(&group.role).map_or("Member", |r| r.label);
            form::row_with_icon("dp-member-own", PERSON, "You", "", page, |page| {
                page.text("dp-role-own", label, MUTED);
            });
        }
        for (i, member) in app.model.members_of(&group.id).into_iter().enumerate() {
            let name = app.model.name_of(member);
            let state = state_of(app, member);
            // The role is on their page.
            if app.model.person(&member.person).is_some() {
                show(i, PERSON, name, &state, page);
                continue;
            }
            // Someone whom only others know has none.
            icon_row(&format!("dp-member-{i}"), PERSON, name, "", page, |page| {
                page.text(&format!("dp-role-text-{i}"), &state, MUTED);
                if group.is_organizer() {
                    button(&format!("dp-expel-{i}"), "Remove…", "", "sm", true, page);
                }
            });
        }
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
            "You always see in Settings what they have decided. Nobody can secretly see your screen, files, or messages.",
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
    app: &Pages,
    group: &Group,
    title: &str,
    role: &str,
    buttons: [(&str, &str); 2],
) -> Vec<Part> {
    let mut all = vec![card("dp-invitation", "", |page| {
        form::row_with_icon("dp-invitation", PEOPLE, title, "", page, |_| ());
    })];
    let notes = before(group, role).into_iter().enumerate();
    all.extend(notes.map(|(i, note)| {
        Part::new("text", format!("dp-before-{i}"), |id, page| {
            page.text(id, note, "text-sm text-fg w-full");
        })
    }));
    all.push(Part::new("view", "dp-answer", |id, page| {
        page.view(
            id,
            "w-full shrink-0 flex-row justify-end gap-buttons",
            |page| {
                let [(no, no_label), (yes, yes_label)] = buttons;
                button(&format!("dp-go-{no}"), no_label, "", "", app.can(no), page);
                button(
                    &format!("dp-go-{yes}"),
                    yes_label,
                    "primary",
                    "",
                    app.can(yes),
                    page,
                );
            },
        );
    }));
    all
}

fn invitation(app: &Pages, group: &Group) -> Vec<Part> {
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

fn shared(app: &Pages, group: &Group) -> Vec<Part> {
    let kind = family::title(&group.kind);
    // The page of the family says already what it is.
    let mut all = match app.place {
        Place::Family => Vec::new(),
        _ => vec![group_head(app, group, kind)],
    };
    if group.has_question() {
        let title = format!(
            "An organizer wants you to be {}",
            as_what(&group.asked_role)
        );
        let answers = [("refuse-role", "Decline"), ("join-group", "Accept")];
        all.extend(asked(app, group, &title, &group.asked_role, answers));
    }
    all.extend(requests(app, group));
    all.push(members(app, group));
    let invite = [
        ("team-code", "Create Setup Code…"),
        ("add-member", "Add Member…"),
    ];
    all.extend(buttons(app, "dp-invite", &invite));
    all.extend(managed(app, group));
    all.extend(known(app, group));
    all.push(may_do());
    let leave = format!("Leave {kind}…");
    let is_possible = app.can("leave-group");
    all.push(Part::new("view", "dp-below", |id, page| {
        let class = "w-full shrink-0 flex-row flex-wrap items-center justify-end gap-buttons";
        page.view(id, class, |page| {
            if !is_possible {
                let note = "To leave, make someone else an organizer first.";
                page.text("dp-leave-note", note, "text-sm text-fg-muted");
            }
            button("dp-go-leave-group", &leave, "", "", is_possible, page);
        });
    }));
    all
}

/// What children of this group want to do
fn requests(app: &Pages, group: &Group) -> Option<Part> {
    let members = app.model.members_of(&group.id);
    let is_here = |child: &str| members.iter().any(|m| m.person == child);
    let questions = app.model.questions.iter().enumerate();
    let questions: Vec<_> = questions.filter(|(_, q)| is_here(&q.child)).collect();
    if questions.is_empty() {
        return None;
    }
    Some(card("dp-requests", "Requests", |page| {
        for (i, question) in questions {
            let id = format!("dp-asks-{i}");
            icon_row(&id, PERSON, &sentence(app, question), "", page, |page| {
                let is_known = family::is_known(&question.what);
                button(&format!("dp-no-{i}"), "Don’t Allow", "", "sm", true, page);
                button(&format!("dp-yes-{i}"), "Allow", "", "sm", is_known, page);
            });
        }
    }))
}

fn sentence(app: &Pages, question: &model::Question) -> String {
    let child = app.model.person(&question.child);
    let child = child.map_or("A child", |p| &*p.name);
    family::question(child, &question.what, &question.about)
}

/// What a child wants to do
pub(super) fn question(app: &Pages, question: &model::Question) -> Part {
    let title = sentence(app, question);
    let note = match family::is_known(&question.what) {
        true => "The child sees what you decide.",
        false => "Update BYO/OS to allow this.",
    };
    card("dp-question", "", |page| {
        icon_row("dp-question", PERSON, &title, note, page, |page| {
            small(app, "deny", "Don’t Allow", page);
            small(app, "allow", "Allow", page);
        });
    })
}

/// What was decided for a child, by whom
fn decisions(app: &Pages, child: &str) -> Option<Part> {
    let all = app.model.decisions.iter().filter(|d| d.child == child);
    let all: Vec<_> = all.take(20).collect();
    if all.is_empty() {
        return None;
    }
    Some(card("dp-decisions", "Decided", |page| {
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
                &format!("dp-decision-{i}"),
                &decision.about,
                &note,
                page,
                |_| (),
            );
        }
    }))
}

/// For adults, on the page of a child
pub(super) fn limits(app: &Pages, child: &Person) -> Vec<Part> {
    let options = family::ANSWERS
        .map(|(name, label)| format!("{name}={label}"))
        .join("\n");
    let mut all = vec![Part::new("form-group", "dp-limits", |id, page| {
        let title = format!("What “{}” can do", child.name);
        let note = "The child sees all of this. If the child is in two families, the stricter answer counts. Someone who can reinstall the device can get around it.";
        form::card_with_note(id, &title, note, page, |page| {
            for limit in &family::LIMITS {
                form::row(
                    &format!("dp-limit-{}", limit.name),
                    limit.label,
                    "",
                    page,
                    |page| {
                        let value = app.model.limit(&child.id, limit.name);
                        let id = format!("dp-limit-{}", limit.name);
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
pub(super) fn rules(app: &Pages) -> Vec<Part> {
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
        card("dp-adults", "Adults who decide", |page| {
            for (i, adult) in adults.iter().enumerate() {
                let name = model.name_of(adult);
                form::row_with_icon(&format!("dp-adult-{i}"), PERSON, name, "", page, |_| ());
            }
        }),
        card("dp-limits", "What you can do", |page| {
            for limit in &family::LIMITS {
                form::row(
                    &format!("dp-limit-{}", limit.name),
                    limit.label,
                    "",
                    page,
                    |page| {
                        let id = format!("dp-limit-text-{}", limit.name);
                        page.text(&id, answer(limit.name), MUTED);
                    },
                );
            }
        }),
    ];
    all.extend(decisions(app, ""));
    let note = "Adults can also help you recover your account. They can’t see your screen, files, or messages without this device showing it while it happens.";
    all.push(Part::new("text", "dp-rules-note", |id, page| {
        page.text(id, note, "text-sm text-fg-muted w-full");
    }));
    all
}
