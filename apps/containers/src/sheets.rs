//! What the window asks: about a new container, what to clean up, and whether to delete something.

use std::collections::{BTreeMap, BTreeSet};

use byo_kit::alert::Alert;
use byo_kit::form as rows;
use byo_kit::formats;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, cut, flag_if};

use crate::backend::{Backend, Result};
use crate::compose::Up;
use crate::draw::text;
use crate::form::{Form, WRONG_NAME, list};
use crate::model::{Heap, Unused, count, shown, unused};
use crate::{APP, App, Page as Which, Sheet};

/// More names than that don't help anyone.
const MOST: usize = 100;

const TITLE: &str = byo_kit::page::SHEET_TITLE;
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

const HEAPS: [(Heap, &str, &str, &str); 5] = [
    (
        Heap::Containers,
        "containers",
        "Stopped containers",
        "container",
    ),
    (Heap::Images, "images", "Unused images", "image"),
    (Heap::Volumes, "volumes", "Unused volumes", "volume"),
    (Heap::Networks, "networks", "Unused networks", "network"),
    (Heap::Cache, "cache", "Build cache", "build cache"),
];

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
    for (heap, _, _, word) in HEAPS {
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
        done.push((number, word));
    }
    let mut words = match list(&done) {
        done if done.is_empty() => "Nothing was deleted.".to_owned(),
        done if freed == 0 => format!("Deleted {done}."),
        done => format!("Deleted {done}, {} in total.", formats::bytes(freed)),
    };
    if let Some(first) = problems.first() {
        words += &format!(
            "\n{} couldn’t be deleted. {first}",
            count(problems.len(), "item")
        );
    }
    words
}

// -- Opening them ----------------------------------------------------------------

pub fn open(app: &App, sheet: &Sheet, page: &mut Page) {
    match sheet {
        Sheet::Run(_) => window("Run Image", 660, page),
        Sheet::Clean(_) => window("Clean Up", 460, page),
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
        Sheet::Pull => pull("This isn’t a valid image name.").put("ask", page),
        Sheet::NewVolume => volume(WRONG_NAME).put("ask", page),
        Sheet::NewNetwork => network(WRONG_NAME).put("ask", page),
        _ => {}
    }
}

fn pull(problem: &str) -> Alert {
    Alert::new("Pull an image")
        .text(problem)
        .field("", "nginx:latest")
        .button("yes", "Pull")
        .cancel()
        .parent("w")
}

fn volume(problem: &str) -> Alert {
    Alert::new("New volume")
        .text(problem)
        .field("", "Name")
        .button("yes", "Create")
        .cancel()
        .parent("w")
}

fn network(problem: &str) -> Alert {
    Alert::new("New network")
        .text(problem)
        .field("", "Name")
        .button("yes", "Create")
        .cancel()
        .parent("w")
}

fn quoted<'a>(names: impl Iterator<Item = &'a str>) -> String {
    let names: Vec<_> = names.map(|n| format!("“{}”", cut(&shown(n), 80))).collect();
    match &names[..] {
        [] => String::new(),
        [one] => one.clone(),
        [start @ .., last] => format!("{} and {last}", start.join(", ")),
    }
}

const FOREVER: &str = "You can’t undo this action.";

fn ask_delete(app: &App, which: Which, id: &str) -> Alert {
    let mut name = id.to_owned();
    let mut text = String::new();
    let mut check = None;
    match which {
        Which::Containers => {
            if let Some(container) = app.container(id) {
                name.clone_from(&container.name);
                if container.state.is_up() {
                    text += "The container is running and will be stopped. ";
                }
                text += "Changes made inside the container will be lost. ";
                let (anonymous, named) = container.volumes();
                if !named.is_empty() {
                    let word = if named.len() == 1 {
                        "volume"
                    } else {
                        "volumes"
                    };
                    let names = quoted(named.iter().copied());
                    text += &format!("The {word} {names} will be kept. ");
                }
                check = match anonymous.len() {
                    0 => None,
                    _ if !app.can.anonymous => None,
                    1 => Some("Also delete its unnamed volume and the data in it".to_owned()),
                    many => Some(format!(
                        "Also delete its {many} unnamed volumes and the data in them"
                    )),
                };
            }
        }
        Which::Images => {
            if let Some(image) = app.images.iter().find(|i| i.id == id) {
                name = image.name();
                if image.names.len() > 1 {
                    let others = quoted(image.names.iter().skip(1).map(String::as_str));
                    text += &format!("The image will also be deleted as {others}. ");
                }
            }
        }
        Which::Volumes => text += "All data in the volume will be deleted. ",
        Which::Networks => {
            if let Some(network) = app.networks.iter().find(|n| n.id == id) {
                name.clone_from(&network.name);
            }
        }
        Which::Engine => {}
    }
    let alert = Alert::new(&format!("Delete “{}”?", cut(&shown(&name), 100)))
        .text(&(text + FOREVER))
        .danger("yes", "Delete")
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
    let mut text = format!("This stops and deletes the containers {containers}");
    if !networks.is_empty() {
        let word = if networks.len() == 1 {
            "network"
        } else {
            "networks"
        };
        text += &format!(", and the {word} {}", quoted(networks.into_iter()));
    }
    text += ". Changes made inside the containers will be lost. Volumes will be kept. ";
    Alert::new(&format!(
        "Delete the containers of “{}”?",
        cut(&shown(project), 100)
    ))
    .text(&(text + FOREVER))
    .danger("yes", "Delete")
    .cancel()
    .parent("w")
}

/// What containers say about their files isn't always true, so people see it first.
fn ask_up(up: &Up) -> Alert {
    let files: Vec<_> = up.files.iter().map(|f| cut(&shown(f), 300)).collect();
    let text = format!(
        "Compose creates and starts everything in these files, which can give containers access to your computer:\n{}",
        files.join("\n")
    );
    Alert::new(&format!("Start “{}”?", cut(&shown(&up.name()), 100)))
        .text(&text)
        .button("yes", "Start")
        .cancel()
        .parent("w")
}

// -- The larger ones ---------------------------------------------------------------

fn window(title: &str, height: u32, page: &mut Page) {
    let window = [
        val("title", title),
        val("app-id", APP),
        val("parent", "w"),
        flag("sheet"),
        flag("modal"),
        val("width", "540"),
        val("height", height.to_string()),
    ];
    let body = byo_kit::page::sheet("keydown");
    page.put_with("app-window", "sheet", &window, |page| {
        page.put("view", "sheet-body", &body);
    });
}

/// Names, labels, looks, and whether they can be pressed. A dangerous one is at the other end.
fn buttons(all: &[(&'static str, &'static str, &'static str, bool)]) -> Part {
    Part::new("view", "sheet-buttons", |id, page| {
        page.view(
            id,
            "w-full shrink-0 flex-row justify-end gap-buttons",
            |page| {
                for (name, label, look, can) in all {
                    let mut props = vec![val("label", *label), val("variant", *look)];
                    flag_if(&mut props, "disabled", !can);
                    page.put("button", &format!("sheet-{name}"), &props);
                    if *look == "danger" {
                        page.view("sheet-space", "flex-1", |_| ());
                    }
                }
            },
        );
    })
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
    let mut all = vec![text("sheet-title", "Run Image", TITLE)];
    all.push(Part::new("scroll-view", "run-form-scroll", |_, page| {
        let outside = "w-full flex-1 min-h-0";
        page.scroll("run-form", outside, "flex-col", |page| {
            rows::card("run-what", "", page, |page| {
                rows::row("run-image", "Image", "", page, |page| {
                    one("image", &form.image, "nginx:latest", page);
                });
                rows::row("run-name", "Name", "", page, |page| {
                    one("name", &form.name, "Chosen by the engine", page);
                });
                rows::row("run-command", "Command", "", page, |page| {
                    one("command", &form.command, "The one of the image", page);
                });
            });
            rows::card("run-more", "", page, |page| {
                rows::row("run-ports", "Ports", "", page, |page| {
                    one("ports", &form.ports, "8080:80", page);
                });
                let label = "Allow connections from other devices";
                rows::plain_row("run-public-line", page, |page| {
                    let props = [
                        val("label", label),
                        val("checked", form.is_public.to_string()),
                    ];
                    page.put("checkbox", "run-public", &props);
                });
                rows::row("run-volumes", "Volumes", "One per line", page, |page| {
                    several("volumes", &form.volumes, "data:/data", page);
                });
                let label = "Environment";
                rows::row("run-variables", label, "One per line", page, |page| {
                    several("variables", &form.variables, "NAME=value", page);
                });
                if !can_restart {
                    return;
                }
                rows::row("run-restart", "Restart automatically", "", page, |page| {
                    let options =
                        "no=Never\non-failure=On failure\nunless-stopped=Unless stopped\nalways=Always";
                    rows::select_as_wide("run-restart", options, &form.restart, "w-72", page);
                });
            });
        });
    }));
    if !run.problem.is_empty() {
        let class = "text-sm text-danger w-full shrink-0";
        all.push(text(
            "sheet-problem",
            &cut(&shown(&run.problem), 400),
            class,
        ));
    }
    let can = !run.is_busy && !form.image.trim().is_empty();
    all.push(buttons(&[
        ("cancel", "Cancel", "default", true),
        ("run", "Run", "primary", can),
    ]));
    all
}

pub fn clean(clean: &Clean) -> Vec<Part> {
    let mut all = vec![text("sheet-title", "Clean Up", TITLE)];
    let space = |note: &str| text("sheet-note", note, "text-sm text-fg-muted w-full flex-1");
    match clean {
        Clean::Looks(_) => {
            all.push(space("Looking for unused items…"));
            all.push(buttons(&[("cancel", "Cancel", "default", true)]));
        }
        Clean::Works => {
            all.push(space("Deleting…"));
            all.push(buttons(&[("cancel", "Close", "default", true)]));
        }
        Clean::Done(words) => {
            let lines = words.lines().enumerate();
            all.extend(lines.map(|(i, line)| {
                let line = cut(&shown(line), 600);
                text(&format!("sheet-line-{i}"), &line, NOTE)
            }));
            all.push(space(""));
            all.push(buttons(&[("cancel", "Done", "primary", true)]));
        }
        Clean::Found(found, _) if found.is_empty() => {
            all.push(space("There are no unused items."));
            all.push(buttons(&[("cancel", "Done", "primary", true)]));
        }
        Clean::Found(found, wanted) => {
            all.push(text("sheet-note", FOREVER, NOTE));
            all.push(Part::new("scroll-view", "heaps-scroll", |_, page| {
                let outside = "w-full flex-1 min-h-0";
                page.scroll("heaps", outside, "flex-col", |page| {
                    rows::card("heaps-card", "", page, |page| {
                        for (heap, name, label, _) in HEAPS {
                            if let Some(all) = found.get(&heap) {
                                heap_row(name, label, all, wanted.contains(&heap), page);
                            }
                        }
                    });
                });
            }));
            let is_any = !clean.wanted().is_empty();
            all.push(buttons(&[
                ("clean", "Delete", "danger", is_any),
                ("cancel", "Cancel", "default", true),
            ]));
        }
    }
    all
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
                let class = "pl-6 text-xs text-fg-muted break-words w-full";
                page.text(&format!("{id}-{i}"), &line, class);
            }
            if all.len() > MOST {
                let more = format!("and {} more", all.len() - MOST);
                page.text(&format!("{id}-more"), &more, "pl-6 text-xs text-fg-muted");
            }
        });
    });
}
