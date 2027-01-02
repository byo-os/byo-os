//! The account for connected devices, and the family. `byo-devices-pages` asks for them as in Settings, and `byo-devices` makes the account
//! in the live system. Before the installation starts, that one lets go of it, and it goes on in the new system.

use std::path::PathBuf;

use byo_devices_pages::Pages;
use byo_kit::out::val;
use byo_kit::page::{Page, Part, flag_if};
use byo_kit::{folders, form, formats, tr, trc};

use crate::plan::{DEVICES, GRANTS, Taken};

const PHONE: &str = "sf:laptopcomputer.and.iphone fd:computer";
const FAMILY: &str = "sf:figure.2.and.child.holdinghands fd:system-users";
const PERSON: &str = "sf:person.crop.circle fd:avatar-default";

/// The files that the account consists of
pub fn files() -> Vec<Taken> {
    let taken = |from: PathBuf, to: &str| Taken {
        from,
        to: to.to_owned(),
    };
    let account = folders::state().join("byo-os/devices");
    // Without any answers about devices, there is no such file.
    let grants = Some(folders::config().join("byo-os/devices.toml")).filter(|f| f.is_file());
    let grants = grants.map(|grants| taken(grants, GRANTS));
    std::iter::once(taken(account, DEVICES))
        .chain(grants)
        .collect()
}

/// What the account is called, once there is one
pub fn account(pages: &Pages) -> Option<String> {
    let model = pages.model();
    let account = model.account.as_ref().filter(|_| model.is_ready())?;
    Some(match account.name.as_str() {
        "" => trc!("state", "Set up").to_owned(),
        name => name.to_owned(),
    })
}

fn names<'a>(all: impl Iterator<Item = &'a str>) -> String {
    let all: Vec<&str> = all.collect();
    match all.is_empty() {
        true => trc!("people", "None").to_owned(),
        false => formats::names(&all, 3),
    }
}

/// What is on the page: the ways to get an account, or what is in it
pub fn parts(pages: &Pages) -> Vec<Part> {
    let Some(account) = account(pages) else {
        return pages.parts();
    };
    let model = pages.model();
    let others = model.own_devices().into_iter().filter(|d| !d.is_this);
    let others = names(others.map(|d| d.name.as_str()));
    let family = model.family();
    let members = family.map(|f| model.members_of(&f.id)).unwrap_or_default();
    let members = names(members.into_iter().map(|m| model.name_of(m)));
    let server = model.account.as_ref().map(|a| a.server.clone());
    let server = match server.filter(|s| !s.is_empty()) {
        Some(server) => server,
        None => tr!("Local account").to_owned(),
    };
    let rows = [
        ("account", PERSON, account, server, None),
        (
            "devices",
            PHONE,
            tr!("Other devices").to_owned(),
            others,
            Some(("dp-go-add-device", tr!("Add Device…"), true)),
        ),
        (
            "family",
            FAMILY,
            tr!("Family").to_owned(),
            members,
            Some((
                "dp-go-family-member",
                tr!("Add Family Member…"),
                pages.can("family-member"),
            )),
        ),
    ];
    let note = tr!(
        "This account is taken along to the installed system. You can change it in Settings at any time."
    );
    vec![
        Part::new("form-group", "has-account", move |id, page| {
            form::card(id, "", page, |page| {
                for (name, icon, label, note, button) in rows {
                    let id = format!("has-{name}");
                    form::row_with_icon(&id, icon, &label, &note, page, |page| {
                        if let Some((id, label, can)) = button {
                            let mut props = vec![val("label", label), val("size", "sm")];
                            flag_if(&mut props, "disabled", !can);
                            page.put("button", id, &props);
                        }
                    });
                }
            });
        }),
        Part::new("text", "has-note", move |id, page: &mut Page| {
            page.text(id, note, "text-sm text-fg-muted px-1 w-full");
        }),
    ]
}
