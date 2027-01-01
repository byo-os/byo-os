//! What the window asks: about a new container, what to clean up, and whether to delete something.

use std::collections::{BTreeMap, BTreeSet};

use byo_kit::alert::Alert;
use byo_kit::dialog::{Actions, Dialog};
use byo_kit::form as rows;
use byo_kit::formats;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, cut};
use byo_kit::{tr, tr_later, tr_now, trc, trn};

use crate::backend::{Backend, Result};
use crate::compose::Up;
use crate::draw::text;
use crate::form::{Form, WRONG_NAME};
use crate::model::{Heap, Unused, shown, unused};
use crate::{APP, App, Page as Which, Sheet};

/// More names than that don't help anyone.
const MOST: usize = 100;

const NOTE: &str = "text-sm text-fg-muted w-full shrink-0";

#[derive(Default)]
pub struct Run {
    pub form: Form,
    pub problem: String,
    pub is_busy: bool,
}

impl Run {
    /// The ports of an image, unless someone has written others
    pub fn offer(&mut self, image: &str, ports: &[String]) {
        if self.form.image != image || !self.form.ports.is_empty() {
            return;
        }
        let ports = ports.iter().filter_map(|port| {
            let (number, protocol) = port.split_once('/').unwrap_or((port, "tcp"));
            let inside: u16 = number.parse().ok()?;
            // Those below need more rights.
            let outside = if inside < 1024 { inside + 8000 } else { inside };
            Some(match protocol {
                "tcp" => format!("{outside}:{inside}"),
                other => format!("{outside}:{inside}/{other}"),
            })
        });
        self.form.ports = ports.collect::<Vec<_>>().join(", ");
    }

    pub fn set(&mut self, name: &str, value: &str, is_on: bool) {
        let field = match name {
            "image" => &mut self.form.image,
            "name" => &mut self.form.name,
            "ports" => &mut self.form.ports,
            "volumes" => &mut self.form.volumes,
            "variables" => &mut self.form.variables,
            "command" => &mut self.form.command,
            "restart" => &mut self.form.restart,
            "public" => {
                self.form.is_public = is_on;
                return;
            }
            _ => return,
        };
        value.clone_into(field);
    }
}

pub type Found = BTreeMap<Heap, Vec<Unused>>;

/// Where cleaning up is
pub enum Clean {
    /// Which answer it waits for, as there can be late ones
    Looks(u64),
    /// What there is, and what of it to delete
    Found(Found, BTreeSet<Heap>),
    Works,
    /// What came of it
    Done(String),
}

const HEAPS: [(Heap, &str, &str); 5] = [
    (
        Heap::Containers,
        "containers",
        tr_later!("Stopped containers"),
    ),
    (Heap::Images, "images", tr_later!("Unused images")),
    (Heap::Volumes, "volumes", tr_later!("Unused volumes")),
    (Heap::Networks, "networks", tr_later!("Unused networks")),
    (Heap::Cache, "cache", tr_later!("Build cache")),
];

/// What was deleted, for a list
fn amount(heap: Heap, number: usize) -> String {
    match heap {
        Heap::Containers => trn!("{count} container", "{count} containers", number),
        Heap::Images => trn!("{count} image", "{count} images", number),
        Heap::Volumes => trn!("{count} volume", "{count} volumes", number),
        Heap::Networks => trn!("{count} network", "{count} networks", number),
        Heap::Cache => tr!("the build cache").to_owned(),
    }
}

impl Clean {
    pub fn found(&mut self, found: std::result::Result<Found, String>) {
        *self = match found {
            // What is in volumes and containers can't be made again.
            Ok(found) => {
                let is_harmless = |h: &&Heap| !matches!(h, Heap::Volumes | Heap::Containers);
                let wanted = found.keys().filter(is_harmless).copied().collect();
                Self::Found(found, wanted)
            }
            Err(why) => Self::Done(why),
        };
    }

    pub fn want(&mut self, name: &str, is_on: bool) {
        let heap = HEAPS.iter().find(|(_, n, ..)| *n == name);
        if let (Self::Found(_, wanted), Some((heap, ..))) = (self, heap) {
            match is_on {
                true => wanted.insert(*heap),
                false => wanted.remove(heap),
            };
        }
    }

    /// Exactly what is deleted
    pub fn wanted(&self) -> Found {
        match self {
            Self::Found(found, wanted) => {
                let found = found.iter().filter(|(heap, _)| wanted.contains(heap));
                found.map(|(heap, all)| (*heap, all.clone())).collect()
            }
            _ => Found::new(),
        }
    }
}

/// What nobody uses now. This can take a minute.
pub fn look(backend: &dyn Backend) -> Result<Found> {
    let containers = backend.containers()?;
    let images = backend.images()?;
    let volumes = backend.volumes()?;
    let networks = backend.networks()?;
    // Without them, there still are names.
    let sizes = backend.sizes().unwrap_or_default();
    Ok(unused(&containers, &images, &volumes, &networks, &sizes))
}

/// Delete what was shown, as far as nobody uses it still. Returns what came of it.
pub fn delete(backend: &dyn Backend, wanted: &Found) -> String {
    let now = match look(backend) {
        Ok(now) => now,
        Err(e) => return e.to_string(),
    };
    let images = backend.images().unwrap_or_default();
    let (mut done, mut freed, mut problems) = (Vec::new(), 0, Vec::new());
    for (heap, ..) in HEAPS {
        let mut number = 0;
        for one in wanted.get(&heap).into_iter().flatten() {
            let mut still = now.get(&heap).into_iter().flatten();
            if !still.any(|u| u.id == one.id) {
                continue;
            }
            let result = match heap {
                Heap::Containers => backend.change(
                    &one.id,
                    crate::backend::Change::Delete {
                        with_volumes: false,
                    },
                ),
                Heap::Images => match images.iter().find(|i| i.id == one.id) {
                    Some(image) => backend.delete_image(image),
                    None => Ok(()),
                },
                Heap::Volumes => backend.delete_volume(&one.id),
                Heap::Networks => backend.delete_network(&one.id),
                Heap::Cache => backend.delete_cache(),
            };
            match result {
                Ok(()) => {
                    number += 1;
                    freed += one.size.unwrap_or(0);
                }
                Err(e) => problems.push(format!("“{}”: {e}", one.name)),
            }
        }
        if number > 0 {
            done.push(amount(heap, number));
        }
    }
    let mut words = match formats::list(&done) {
        done if done.is_empty() => tr!("Nothing was deleted.").to_owned(),
        // Translators: {items} is a list such as “2 containers and 1 volume”
        items if freed == 0 => tr!("Deleted {items}.", items),
        items => tr!(
            "Deleted {items}, {size} in total.",
            items,
            size = formats::bytes(freed)
        ),
    };
    if let Some(first) = problems.first() {
        words.push('\n');
        words += &trn!(
            "{count} item couldn’t be deleted. {error}",
            "{count} items couldn’t be deleted. {error}",
            problems.len(),
            error = first
        );
    }
    words
}

// -- Opening them ----------------------------------------------------------------

pub fn open(app: &App, sheet: &Sheet, page: &mut Page) {
    match sheet {
        Sheet::Run(_) => window(tr!("Run Image"), page),
        Sheet::Clean(_) => window(tr!("Clean Up"), page),
        Sheet::Pull => pull("").put("ask", page),
        Sheet::NewVolume => volume("").put("ask", page),
        Sheet::NewNetwork => network("").put("ask", page),
        Sheet::Delete(which, id) => ask_delete(app, *which, id).put("ask", page),
        Sheet::Down(project) => ask_down(app, project).put("ask", page),
        Sheet::Up(up) => ask_up(up).put("ask", page),
    }
}

/// The same with what is wrong with the text in it
pub fn complain(sheet: &Sheet, page: &mut Page) {
    match sheet {
        Sheet::Pull => pull(tr!("This isn’t a valid image name.")).put("ask", page),
        Sheet::NewVolume => volume(tr_now!(WRONG_NAME)).put("ask", page),
        Sheet::NewNetwork => network(tr_now!(WRONG_NAME)).put("ask", page),
        _ => {}
    }
}

fn pull(problem: &str) -> Alert {
    Alert::new(tr!("Pull an image"))
        .text(problem)
        .field("", "nginx:latest")
        // Translators: The verb: downloads an image for containers
        .button("yes", tr!("Pull"))
        .cancel()
        .parent("w")
}

fn volume(problem: &str) -> Alert {
    Alert::new(tr!("New volume"))
        .text(problem)
        .field("", tr!("Name"))
        .button("yes", tr!("Create"))
        .cancel()
        .parent("w")
}

fn network(problem: &str) -> Alert {
    Alert::new(tr!("New network"))
        .text(problem)
        .field("", tr!("Name"))
        .button("yes", tr!("Create"))
        .cancel()
        .parent("w")
}

fn quoted<'a>(names: impl Iterator<Item = &'a str>) -> String {
    let names: Vec<_> = names.map(|n| format!("“{}”", cut(&shown(n), 80))).collect();
    formats::list(&names)
}

const FOREVER: &str = tr_later!("You can’t undo this action.");

fn ask_delete(app: &App, which: Which, id: &str) -> Alert {
    let mut name = id.to_owned();
    let mut text = Vec::new();
    let mut check = None;
    match which {
        Which::Containers => {
            if let Some(container) = app.container(id) {
                name.clone_from(&container.name);
                if container.state.is_up() {
                    text.push(tr!("The container is running and will be stopped.").to_owned());
                }
                text.push(tr!("Changes made inside the container will be lost.").to_owned());
                let (anonymous, named) = container.volumes();
                if !named.is_empty() {
                    text.push(trn!(
                        "The volume {names} will be kept.",
                        "The volumes {names} will be kept.",
                        named.len(),
                        names = quoted(named.iter().copied())
                    ));
                }
                check = match anonymous.len() {
                    0 => None,
                    _ if !app.can.anonymous => None,
                    number => Some(trn!(
                        "Also delete its unnamed volume and the data in it",
                        "Also delete its {count} unnamed volumes and the data in them",
                        number
                    )),
                };
            }
        }
        Which::Images => {
            if let Some(image) = app.images.iter().find(|i| i.id == id) {
                name = image.name();
                if image.names.len() > 1 {
                    let others = quoted(image.names.iter().skip(1).map(String::as_str));
                    // Translators: {names} are other names of the same image
                    text.push(tr!(
                        "The image will also be deleted as {names}.",
                        names = others
                    ));
                }
            }
        }
        Which::Volumes => {
            text.push(tr!("All data in the volume will be deleted.").to_owned());
        }
        Which::Networks => {
            if let Some(network) = app.networks.iter().find(|n| n.id == id) {
                name.clone_from(&network.name);
            }
        }
        Which::Engine => {}
    }
    text.push(tr_now!(FOREVER).to_owned());
    let alert = Alert::new(&tr!("Delete “{name}”?", name = cut(&shown(&name), 100)))
        .text(&text.join(" "))
        .danger("yes", tr!("Delete"))
        .cancel()
        .parent("w");
    match check {
        Some(check) => alert.check(&check),
        None => alert,
    }
}

fn ask_down(app: &App, project: &str) -> Alert {
    let containers = app.project(project);
    let networks = app.networks.iter().filter(|n| n.project == project);
    let networks: Vec<_> = networks.map(|n| &*n.name).collect();
    let containers = quoted(containers.iter().map(|c| &*c.name));
    let what = match networks.len() {
        0 => tr!(
            "This stops and deletes the containers {containers}.",
            containers
        ),
        number => trn!(
            "This stops and deletes the containers {containers}, and the network {networks}.",
            "This stops and deletes the containers {containers}, and the networks {networks}.",
            number,
            containers,
            networks = quoted(networks.into_iter())
        ),
    };
    let lost = tr!("Changes made inside the containers will be lost. Volumes will be kept.");
    Alert::new(&tr!(
        "Delete the containers of “{project}”?",
        project = cut(&shown(project), 100)
    ))
    .text(&[&*what, lost, tr_now!(FOREVER)].join(" "))
    .danger("yes", tr!("Delete"))
    .cancel()
    .parent("w")
}

/// What containers say about their files isn't always true, so people see it first.
fn ask_up(up: &Up) -> Alert {
    let files: Vec<_> = up.files.iter().map(|f| cut(&shown(f), 300)).collect();
    let text = format!(
        "{}\n{}",
        tr!(
            "Compose creates and starts everything in these files, which can give containers access to your computer:"
        ),
        files.join("\n")
    );
    Alert::new(&tr!("Start “{name}”?", name = cut(&shown(&up.name()), 100)))
        .text(&text)
        .button("yes", tr!("Start"))
        .cancel()
        .parent("w")
}

// -- The larger ones ---------------------------------------------------------------

fn window(title: &str, page: &mut Page) {
    byo_kit::page::Sheet::new(APP, title, 540).window(page, |_| ());
}

/// Not every engine can restart containers by itself.
pub fn run(run: &Run, can_restart: bool) -> Vec<Part> {
    let form = &run.form;
    let one = |name: &str, value: &str, hint: &str, page: &mut Page| {
        let props = [
            val("value", value),
            val("placeholder", hint),
            val("spelling", "off"),
            val("events", "input"),
            val("class", "w-72"),
        ];
        page.put("text-field", &format!("run-{name}"), &props);
    };
    let several = |name: &str, value: &str, hint: &str, page: &mut Page| {
        let props = [
            val("value", value),
            val("placeholder", hint),
            val("spelling", "off"),
            val("events", "input"),
            val("class", "w-72"),
            flag("multiline"),
            val("rows", "2"),
        ];
        page.put("text-field", &format!("run-{name}"), &props);
    };
    let mut all = vec![Part::new("scroll-view", "run-form-scroll", |_, page| {
        let outside = "w-full flex-1 min-h-0";
        page.scroll_fit("run-form", outside, "flex-col", |page| {
            rows::card("run-what", "", page, |page| {
                rows::row("run-image", trc!("container", "Image"), "", page, |page| {
                    one("image", &form.image, "nginx:latest", page);
                });
                rows::row("run-name", tr!("Name"), "", page, |page| {
                    one("name", &form.name, tr!("Chosen by the engine"), page);
                });
                rows::row("run-command", tr!("Command"), "", page, |page| {
                    one("command", &form.command, tr!("The one of the image"), page);
                });
            });
            rows::card("run-more", "", page, |page| {
                // Translators: Network ports
                rows::row("run-ports", tr!("Ports"), "", page, |page| {
                    one("ports", &form.ports, "8080:80", page);
                });
                let label = tr!("Allow connections from other devices");
                rows::plain_row("run-public-line", page, |page| {
                    let props = [
                        val("label", label),
                        val("checked", form.is_public.to_string()),
                    ];
                    page.put("checkbox", "run-public", &props);
                });
                rows::row(
                    "run-volumes",
                    // Translators: Storage of containers, not loudness
                    tr!("Volumes"),
                    tr!("One per line"),
                    page,
                    |page| {
                        several("volumes", &form.volumes, "data:/data", page);
                    },
                );
                // Translators: The environment variables of a container
                let label = tr!("Environment");
                rows::row("run-variables", label, tr!("One per line"), page, |page| {
                    several("variables", &form.variables, "NAME=value", page);
                });
                if !can_restart {
                    return;
                }
                rows::row(
                    "run-restart",
                    tr!("Restart automatically"),
                    "",
                    page,
                    |page| {
                        let options = [
                            ("no", tr!("Never")),
                            // Translators: When a container starts again
                            ("on-failure", tr!("On failure")),
                            ("unless-stopped", tr!("Unless stopped")),
                            ("always", tr!("Always")),
                        ];
                        let options = options.map(|(name, label)| format!("{name}={label}"));
                        rows::select_as_wide(
                            "run-restart",
                            &options.join("\n"),
                            &form.restart,
                            "w-72",
                            page,
                        );
                    },
                );
            });
        });
    })];
    if !run.problem.is_empty() {
        let class = "text-sm text-danger w-full shrink-0";
        all.push(text(
            "sheet-problem",
            &cut(&shown(&run.problem), 400),
            class,
        ));
    }
    let can = !run.is_busy && !form.image.trim().is_empty();
    let actions = Actions::new()
        .cancel("sheet-cancel", tr!("Cancel"))
        .confirm("sheet-run", tr!("Run"))
        .disabled_if(!can);
    let dialog = Dialog::new("sheet-dialog", tr!("Run Image"), actions).fills();
    vec![dialog.part(all)]
}

pub fn clean(clean: &Clean) -> Vec<Part> {
    let mut all = Vec::new();
    let note = |note: &str| text("sheet-note", note, NOTE);
    let done = || Actions::new().confirm("sheet-cancel", tr!("Done"));
    let actions = match clean {
        Clean::Looks(_) => {
            all.push(note(tr!("Looking for unused items…")));
            Actions::new().cancel("sheet-cancel", tr!("Cancel"))
        }
        Clean::Works => {
            all.push(note(tr!("Deleting…")));
            Actions::new().cancel("sheet-cancel", tr!("Close"))
        }
        Clean::Done(words) => {
            let lines = words.lines().enumerate();
            all.extend(lines.map(|(i, line)| {
                let line = cut(&shown(line), 600);
                text(&format!("sheet-line-{i}"), &line, NOTE)
            }));
            done()
        }
        Clean::Found(found, _) if found.is_empty() => {
            all.push(note(tr!("There are no unused items.")));
            done()
        }
        Clean::Found(found, wanted) => {
            all.push(note(tr_now!(FOREVER)));
            all.push(Part::new("form-group", "heaps-card", |id, page| {
                rows::card(id, "", page, |page| {
                    for (heap, name, label) in HEAPS {
                        if let Some(all) = found.get(&heap) {
                            heap_row(name, tr_now!(label), all, wanted.contains(&heap), page);
                        }
                    }
                });
            }));
            let is_any = !clean.wanted().is_empty();
            Actions::new()
                .danger("sheet-clean", tr!("Delete"))
                .disabled_if(!is_any)
                .cancel("sheet-cancel", tr!("Cancel"))
        }
    };
    vec![Dialog::new("sheet-dialog", tr!("Clean Up"), actions).part(all)]
}

fn heap_row(name: &str, label: &str, all: &[Unused], is_wanted: bool, page: &mut Page) {
    let id = format!("heap-{name}");
    let bytes: u64 = all.iter().filter_map(|u| u.size).sum();
    let mut label = match name {
        "cache" => label.to_owned(),
        _ => format!("{label} ({})", all.len()),
    };
    if bytes > 0 {
        label += &format!(", {}", formats::bytes(bytes));
    }
    rows::plain_row(&format!("{id}-row"), page, |page| {
        page.view(&format!("{id}-in"), "w-full flex-col gap-1", |page| {
            let props = [val("label", label), val("checked", is_wanted.to_string())];
            page.put("checkbox", &id, &props);
            if name == "cache" {
                return;
            }
            for (i, one) in all.iter().take(MOST).enumerate() {
                let end = one
                    .size
                    .map_or(String::new(), |s| format!(", {}", formats::bytes(s)));
                let line = cut(&shown(&one.name), 200) + &end;
                let class = "ps-6 text-xs text-fg-muted break-words w-full";
                page.text(&format!("{id}-{i}"), &line, class);
            }
            if all.len() > MOST {
                let more = trn!("and {count} more", "and {count} more", all.len() - MOST);
                page.text(&format!("{id}-more"), &more, "ps-6 text-xs text-fg-muted");
            }
        });
    });
}
