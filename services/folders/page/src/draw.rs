//! What the page looks like: cards with a row for each folder, or the settings of one of them.

use byo_kit::empty::Empty;
use byo_kit::form;
use byo_kit::formats;
use byo_kit::out::val;
use byo_kit::page::{Page, Part, flag_if};

use crate::model::{Folder, Kind, Link};
use crate::{List, Place, SharedFolders, name_of};

const FOLDER: &str = "sf:folder.badge.person.crop fd:folder-publicshare";
const LOCKED: &str = "sf:lock.doc fd:folder-encrypted";
const LINK: &str = "sf:link fd:insert-link";
const WARNING: &str = "sf:exclamationmark.triangle fd:dialog-warning";
const ASK: &str = "sf:tray.and.arrow.down fd:folder-download";
const MAY: &str = "view=Can view\nadd=Can add\nchange=Can change";

fn button(
    id: &str,
    label: &str,
    variant: &str,
    is_small: bool,
    is_possible: bool,
    page: &mut Page,
) {
    let mut props = vec![val("label", label), val("class", "shrink-0")];
    props.extend((!variant.is_empty()).then(|| val("variant", variant)));
    props.extend(is_small.then(|| val("size", "sm")));
    flag_if(&mut props, "disabled", !is_possible);
    page.put("button", id, &props);
}

fn small(id: &str, label: &str, page: &mut Page) {
    button(id, label, "", true, true, page);
}

fn card(id: &str, title: &str, rows: impl FnOnce(&mut Page)) -> Part {
    Part::new("form-group", id, |id, page| {
        form::card(id, title, page, rows)
    })
}

fn card_with_note(id: &str, title: &str, note: &str, rows: impl FnOnce(&mut Page)) -> Part {
    Part::new("form-group", id, |id, page| {
        form::card_with_note(id, title, note, page, rows);
    })
}

fn buttons(id: &str, all: &[(&str, &str)]) -> Part {
    Part::new("view", id, |id, page| {
        let class = "w-full shrink-0 flex-row flex-wrap justify-end gap-buttons";
        page.view(id, class, |page| {
            for (id, label) in all {
                button(id, label, "", false, true, page);
            }
        });
    })
}

fn options(all: &[(String, String)]) -> String {
    let all: Vec<String> = all
        .iter()
        .map(|(value, label)| format!("{value}={label}"))
        .collect();
    all.join("\n")
}

fn icon(folder: &Folder) -> &'static str {
    match folder.kind {
        _ if folder.state == "attention" => WARNING,
        Kind::Hosted => LOCKED,
        _ => FOLDER,
    }
}

fn may(word: &str) -> &'static str {
    match word {
        "add" => "You can open it and add files",
        "change" => "You can open and change it",
        _ => "You can open it",
    }
}

/// How a folder is, in the row for it
fn state(page: &SharedFolders, folder: &Folder) -> String {
    let mut all = Vec::new();
    match folder.kind {
        Kind::Mine => {
            let names: Vec<_> = folder
                .with
                .iter()
                .take(4)
                .map(|(to, _)| match &**to {
                    "own" => "your devices".to_owned(),
                    _ => page.model.member(to),
                })
                .collect();
            let more = folder.with.len().saturating_sub(names.len());
            let names = names.join(", ");
            all.push(match more {
                0 => format!("With {names}"),
                more => format!("With {names}, and {more} more"),
            });
        }
        Kind::Afar | Kind::Kept => {
            all.push(format!("On “{}”", page.model.device(&folder.device)));
        }
        Kind::Hosted => {}
    }
    if folder.kind == Kind::Afar {
        all.push(may(&folder.may).to_owned());
    } else if !folder.text.is_empty() {
        all.push(folder.text.clone());
    }
    if folder.conflicts > 0 {
        all.push(formats::count(folder.conflicts, "conflict"));
    }
    all.join(" · ")
}

fn rows(page: &SharedFolders, all: &[&Folder], to: &mut Page) {
    for folder in all {
        let id = &folder.id;
        let icon = icon(folder);
        form::row_with_icon(
            &format!("fp-{id}"),
            icon,
            &folder.name,
            &state(page, folder),
            to,
            |to| {
                if folder.kind != Kind::Hosted {
                    small(&format!("fp-open-{id}"), "Open", to);
                }
                small(&format!("fp-more-{id}"), "Options", to);
            },
        );
    }
}

fn link(link: &Link, page: &mut Page) {
    let id = &link.id;
    let mut state = match &*link.state {
        _ if !link.text.is_empty() => link.text.clone(),
        "preparing" => "Preparing…".to_owned(),
        "waiting" => "Waiting for a connection".to_owned(),
        "failed" => "Failed".to_owned(),
        _ if link.is_ask => "Anyone with the link can send files".to_owned(),
        _ => "Anyone with the link can download it".to_owned(),
    };
    if link.is_ask && link.got > 0 {
        state = format!("{} received · {state}", formats::count(link.got, "file"));
    }
    let icon = if link.is_ask { ASK } else { LINK };
    form::row_with_icon(
        &format!("fp-{id}"),
        icon,
        &link.name,
        &state,
        page,
        |page| {
            if link.state == "ready" {
                small(&format!("fp-copy-{id}"), "Copy Link", page);
                small(&format!("fp-look-{id}"), "Show", page);
            }
            small(&format!("fp-stop-{id}"), "Stop…", page);
        },
    );
}

pub fn parts(page: &SharedFolders) -> Vec<Part> {
    if !page.model.is_there {
        let nothing = Empty::new("The service for shared folders isn’t running").icon(FOLDER);
        return vec![nothing.part("fp-nothing")];
    }
    match &page.place {
        Place::New(path) => new(page, path),
        Place::Folder(id) => match page.model.folder(id) {
            Some(folder) => one(page, folder),
            None => all(page),
        },
        Place::All => all(page),
    }
}

fn all(page: &SharedFolders) -> Vec<Part> {
    let of = |kinds: &[Kind]| -> Vec<&Folder> {
        page.model
            .folders
            .iter()
            .filter(|f| kinds.contains(&f.kind))
            .collect()
    };
    let mut all = Vec::new();
    let mine = of(&[Kind::Mine]);
    all.push(card("fp-mine", "On this device", |to| {
        rows(page, &mine, to);
        let note = "People, groups, and your other devices can open it, or keep a copy that is always up to date.";
        let note = if mine.is_empty() { note } else { "" };
        form::row("fp-new", "Share a folder", note, to, |to| small("fp-new", "Choose…", to));
    }));
    let theirs = of(&[Kind::Afar, Kind::Kept]);
    if !theirs.is_empty() {
        all.push(card("fp-theirs", "On other devices", |to| {
            rows(page, &theirs, to)
        }));
    }
    let hosted = of(&[Kind::Hosted]);
    if !hosted.is_empty() {
        let note = "You can’t read what is in them.";
        all.push(card_with_note(
            "fp-hosted",
            "Stored for others",
            note,
            |to| {
                rows(page, &hosted, to);
            },
        ));
    }
    let note = "For people without a connected device. A link opens in any browser.";
    all.push(card_with_note("fp-links", "Links", note, |to| {
        page.model.links.iter().for_each(|l| link(l, to));
        form::row("fp-ask", "Get files from someone", "", to, |to| {
            small("fp-ask-files", "Ask for Files…", to);
        });
    }));
    if let Some(is_on) = page.is_open_to_local {
        all.push(card("fp-nearby", "Nearby", |to| {
            let note = "Phones and computers in this network with the app LocalSend can send files. You’re always asked.";
            form::row("fp-local", "Receive from LocalSend", note, to, |to| {
                form::switch("fp-local", is_on, to);
            });
        }));
    }
    all
}

fn head(page: &SharedFolders, folder: &Folder) -> Part {
    card("fp-head", "", |to| {
        let icon = icon(folder);
        form::row_with_icon(
            "fp-head",
            icon,
            &folder.name,
            &state(page, folder),
            to,
            |to| {
                if folder.kind != Kind::Hosted {
                    small(&format!("fp-open-{}", folder.id), "Open", to);
                }
            },
        );
    })
}

/// Choosing one more member
fn add(page: &SharedFolders, label: &str, to: &mut Page) {
    let others = page.others();
    let note = match others.is_empty() {
        true => "Everyone you’re connected with has this folder already.",
        false => "",
    };
    form::wide_row("fp-add", label, note, to, |to| {
        if !others.is_empty() {
            form::select_as_wide("fp-to", &options(&others), &page.to, "w-44", to);
            form::select_as_wide("fp-may", MAY, &page.may, "w-32", to);
            button("fp-add", "Share", "primary", true, true, to);
        }
    });
}

fn new(page: &SharedFolders, path: &str) -> Vec<Part> {
    let head = card("fp-head", "", |to| {
        form::row_with_icon(
            "fp-head",
            FOLDER,
            &name_of(path),
            "Not shared yet",
            to,
            |_| (),
        );
    });
    let with = card("fp-with", "Share", |to| add(page, "With", to));
    vec![head, with, buttons("fp-end-bar", &[("fp-back", "Cancel")])]
}

fn one(page: &SharedFolders, folder: &Folder) -> Vec<Part> {
    let mut all = vec![
        buttons("fp-top", &[("fp-back", "All Shared Folders")]),
        head(page, folder),
    ];
    if folder.kind == Kind::Mine {
        all.push(card("fp-with", "Shared with", |to| {
            for (i, (who, can)) in folder.with.iter().enumerate() {
                let name = page.model.member(who);
                form::row(&format!("fp-with-{i}"), &name, "", to, |to| {
                    form::select_as_wide(&format!("fp-may-{i}"), MAY, can, "w-32", to);
                    form::remove(&format!("fp-off-{i}"), &name, false, to);
                });
            }
            add(page, "Add", to);
        }));
    }
    if folder.kind == Kind::Afar && folder.is_keepable {
        all.push(card("fp-keeping", "", |to| {
            let note =
                "The files are also there without a connection, and take up space on this device.";
            form::row("fp-keep", "Keep on this device", note, to, |to| {
                small("fp-keep", "Keep on This Device", to);
            });
        }));
    }
    if matches!(folder.kind, Kind::Mine | Kind::Kept) {
        all.push(options_of(folder));
        all.extend(files(page));
    }
    if folder.kind == Kind::Mine {
        all.extend(stored(page, folder));
    }
    let end = match folder.kind {
        Kind::Mine => "Stop Sharing…",
        Kind::Kept => "Stop Updating…",
        Kind::Hosted => "Delete…",
        Kind::Afar => return all,
    };
    all.push(buttons("fp-end-bar", &[("fp-end", end)]));
    all
}

fn options_of(folder: &Folder) -> Part {
    card("fp-options", "Options", |to| {
        form::row("fp-pause", "Pause updating", "", to, |to| {
            form::switch("fp-pause", folder.is_paused, to);
        });
        if folder.kind == Kind::Mine {
            let note = "Two devices that use a repository at the same time can damage it.";
            form::row(
                "fp-repositories",
                "Include Git repositories",
                note,
                to,
                |to| {
                    form::switch("fp-repositories", folder.has_repositories, to);
                },
            );
        }
        if folder.conflicts > 0 {
            let note = "They were changed on two devices at once. Keep the version that you want, and delete the other one.";
            let label = format!(
                "{} with two versions",
                formats::count(folder.conflicts, "file")
            );
            form::row("fp-conflicts", &label, note, to, |to| {
                small("fp-conflicts", "Show", to)
            });
        }
        if folder.left_out > 0 {
            let note = "Copying repositories, databases, and virtual machines while they’re in use would damage them.";
            let label = format!("{} not updated", formats::count(folder.left_out, "item"));
            form::row("fp-left-out", &label, note, to, |to| {
                small("fp-left-out", "Show", to)
            });
        }
        if folder.is_large {
            let note = "Updating folders with very many files is slow.";
            form::row("fp-large", "Many files", note, to, |_| ());
        }
    })
}

/// What was asked for in the options
fn files(page: &SharedFolders) -> Option<Part> {
    let (list, files) = page.list.as_ref()?;
    let title = match list {
        List::Conflicts => "Files with two versions",
        List::LeftOut => "Not updated",
    };
    Some(card("fp-files", title, |to| {
        for (i, file) in files.iter().enumerate() {
            let inside = file.rsplit_once('/').map_or("", |(folder, _)| folder);
            form::row(
                &format!("fp-file-{i}"),
                &name_of(file),
                &name_of(inside),
                to,
                |to| {
                    small(&format!("fp-file-{i}"), "Show in Files", to);
                },
            );
        }
        if files.is_empty() {
            form::row("fp-no-file", "No files", "", to, |_| ());
        }
    }))
}

fn stored(page: &SharedFolders, folder: &Folder) -> Option<Part> {
    let hosts = page.hosts();
    if hosts.is_empty() && folder.stored.is_empty() {
        return None;
    }
    let note = "Someone you know can store a copy that only you can read. Save the recovery sheet, as nobody can open the copy \
                without it if you lose your devices.";
    Some(card_with_note(
        "fp-stored",
        "Encrypted copies (Beta)",
        note,
        |to| {
            for (i, device) in folder.stored.iter().enumerate() {
                let name = page.model.device(device).to_owned();
                form::row(&format!("fp-stored-{i}"), &name, "", to, |to| {
                    small(&format!("fp-sheet-{i}"), "Recovery Sheet…", to);
                    small(&format!("fp-unstore-{i}"), "Remove…", to);
                });
            }
            if !hosts.is_empty() {
                form::wide_row("fp-store", "Add", "", to, |to| {
                    form::select_as_wide("fp-host", &options(&hosts), &page.host, "w-44", to);
                    small("fp-store", "Ask to Store", to);
                });
            }
        },
    ))
}
