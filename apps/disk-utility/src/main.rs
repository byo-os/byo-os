//! Shows disks and what is on them, and checks, erases, partitions and copies them. See `DISK-UTILITY.md`.

mod around;
mod draw;
mod guard;
mod image;
mod linux;
mod mac;
mod model;
mod plan;
mod plist;
mod words;
mod work;

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Sender};

use byo::{Command, Prop};
use byo_kit::alert::Answer;
use byo_kit::component::{self, Installer};
use byo_kit::formats;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::{Page, Parts};
use byo_kit::props::{get, number};
use byo_kit::{context, help, routes, uri};
use byo_kit::{tr, tr_now};

use crate::guard::What;
use crate::model::{Abilities, Disk, Format, Lock, Part, Place, Scheme, Volume};
use crate::plan::Plan;
use crate::work::{Act, Op, Outcome, Said, Secret, System, Trouble, Wish};

const APP: &str = "org.byo.DiskUtility";

enum Input {
    Commands(Vec<Command>),
    Said(Said),
    /// About installing UDisks
    Component(component::News),
    /// The orchestrator has gone.
    Gone,
}

/// Something that goes on
struct Running {
    title: String,
    /// Opening an image has none.
    op: Option<Op>,
    step: String,
    done: u64,
    total: u64,
    can_stop: bool,
    is_stopping: bool,
    is_task: bool,
}

impl Running {
    fn status(&self) -> String {
        if self.is_stopping {
            return tr!("Canceling…").to_owned();
        }
        match self.total {
            0 => self.step.clone(),
            total => format!("{}, {}", self.step, formats::part(self.done, total)),
        }
    }

    fn task(&self) -> Vec<Prop> {
        let mut props = vec![
            val("title", &*self.title),
            val("status", &*self.step),
            val("state", "running"),
            val("app-id", APP),
            flag("default"),
        ];
        if self.total > 0 {
            props.push(val("done", self.done.to_string()));
            props.push(val("total", self.total.to_string()));
            props.push(val("unit", "bytes"));
        }
        if self.can_stop {
            props.push(val("can", "cancel"));
        }
        props
    }
}

/// What the sheet with fields is for
#[derive(Debug, Clone, PartialEq)]
enum Kind {
    Erase {
        disk: Box<Disk>,
        volume: Option<String>,
    },
    /// A new partition in free space
    Add { offset: u64, most: u64 },
}

struct Sheet {
    kind: Kind,
    /// What the fields were drawn with. If only these are drawn, nobody's typing is disturbed.
    drawn_name: String,
    drawn_size: String,
    name: String,
    format: &'static Format,
    scheme: Scheme,
    size: String,
    problem: String,
}

/// What an alert is about
#[derive(Debug, Clone, PartialEq)]
enum Ask {
    Confirm(Box<Op>),
    Unlock(Box<Volume>),
    Rename(Box<Volume>),
    Resize {
        id: String,
        title: String,
        size: u64,
        least: u64,
        most: u64,
    },
}

#[derive(Debug, Clone, PartialEq)]
struct Chosen {
    disk: String,
    volume: Option<String>,
}

/// A line of the sidebar
enum Row<'a> {
    Heading(Place),
    Disk(&'a Disk),
    Volume(&'a Disk, &'a Volume),
}

struct App {
    out: SharedOut,
    wishes: Sender<Wish>,
    installer: Installer,
    is_open: bool,
    is_ending: bool,
    width: f64,
    disks: Vec<Disk>,
    can: Abilities,
    /// It is known which there are, or why not.
    is_known: bool,
    trouble: Option<Trouble>,
    chosen: Option<Chosen>,
    /// In a narrow window: at a disk, and not at the list
    is_looking: bool,
    /// While someone changes partitions
    plan: Option<Plan>,
    part: Option<usize>,
    sheet: Option<Sheet>,
    asking: Option<Ask>,
    /// What a file is being chosen for
    choosing: Option<(Disk, Option<String>)>,
    /// An image that should be shown once it is there
    awaited: Option<String>,
    /// The volume that gets mounted to find out how small it can be, before someone is asked for its new size
    measured: Option<String>,
    running: BTreeMap<u64, Running>,
    problem: String,
    note: String,
    has_notification: bool,
    next: u64,
    /// Who opens pages of help
    opener: Option<String>,
    drawn: Drawn,
}

/// What is in each place of the window
#[derive(Default)]
struct Drawn {
    fixed: HashMap<&'static str, Vec<Prop>>,
    bar: Parts,
    items: Parts,
    stage: Parts,
    sheet: Parts,
    menus: Parts,
}

impl App {
    fn new(out: SharedOut, wishes: Sender<Wish>) -> Self {
        byo_kit::formats::observe(&out);
        out.batch(|em| {
            em.observe(help::OPENER)?;
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        Self {
            out,
            wishes,
            installer: Installer::new(&linux::COMPONENT, APP),
            is_open: false,
            is_ending: false,
            width: 0.0,
            disks: Vec::new(),
            can: Abilities::default(),
            is_known: false,
            trouble: None,
            chosen: None,
            is_looking: false,
            plan: None,
            part: None,
            sheet: None,
            asking: None,
            choosing: None,
            awaited: None,
            measured: None,
            running: BTreeMap::new(),
            problem: String::new(),
            note: String::new(),
            has_notification: false,
            next: 0,
            opener: None,
            drawn: Drawn::default(),
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    fn wish(&self, wish: Wish) {
        if self.wishes.send(wish).is_err() {
            tracing::error!("the thread for disks has ended");
        }
    }

    /// Show a page of help. Returns whether that was wanted.
    fn open_help(&mut self, props: &[Prop]) -> bool {
        let Some((opener, wish)) = self.opener.clone().zip(help::wanted(props)) else {
            return false;
        };
        self.next += 1;
        self.out
            .batch(|em| em.request("open", self.next, &opener, &wish));
        true
    }

    // -- The window -----------------------------------------------------------

    fn open(&mut self) {
        if self.is_open {
            return self.page(|page| page.message("activate", "w", &[]));
        }
        self.is_open = true;
        self.drawn = Drawn::default();
        self.page(draw::window);
        self.wish(Wish::Look);
        self.draw();
    }

    fn draw(&mut self) {
        if self.is_open {
            let mut page = Page::new(());
            draw::all(self, &mut page);
            page.send(&self.out);
        }
    }

    /// What goes on is finished without the window.
    fn close(&mut self) {
        if !self.is_open {
            return;
        }
        self.close_sheet();
        self.stop_asking();
        self.choosing = None;
        self.plan = None;
        self.is_open = false;
        self.page(|page| {
            page.remove("menu", "bar");
            page.remove("app-window", "w");
        });
        self.end_if_idle();
    }

    fn end_if_idle(&mut self) {
        let is_busy =
            !self.running.is_empty() || self.installer.is_running() || self.has_notification;
        if !self.is_open && !is_busy {
            self.is_ending = true;
        }
    }

    fn is_narrow(&self) -> bool {
        self.width > 0.0 && self.width < draw::NARROW
    }

    fn disk(&self) -> Option<&Disk> {
        let chosen = self.chosen.as_ref()?;
        self.disks.iter().find(|d| d.id == chosen.disk)
    }

    fn volume(&self) -> Option<&Volume> {
        self.disk()?
            .volume(self.chosen.as_ref()?.volume.as_deref()?)
    }

    fn is_mounted(&self) -> bool {
        self.volume().is_some_and(Volume::is_mounted)
    }

    /// Whether there is nothing to choose
    fn is_empty(&self) -> bool {
        self.trouble.is_some() || self.disks.is_empty()
    }

    fn rows(&self) -> Vec<Row<'_>> {
        let mut rows = Vec::new();
        let mut place = None;
        for disk in &self.disks {
            if place != Some(disk.place) {
                place = Some(disk.place);
                rows.push(Row::Heading(disk.place));
            }
            rows.push(Row::Disk(disk));
            // What is in a container comes right after it.
            for outer in disk.partitions().into_iter().filter(|v| !v.is_minor) {
                rows.push(Row::Volume(disk, outer));
                let inner = disk.volumes.iter();
                let inner = inner.filter(|v| v.container.as_ref() == Some(&outer.id));
                rows.extend(inner.filter(|v| !v.is_minor).map(|v| Row::Volume(disk, v)));
            }
        }
        rows
    }

    fn is_chosen(&self, row: &Row) -> bool {
        let Some(chosen) = &self.chosen else {
            return false;
        };
        match row {
            Row::Heading(_) => false,
            Row::Disk(disk) => disk.id == chosen.disk && chosen.volume.is_none(),
            Row::Volume(disk, volume) => {
                disk.id == chosen.disk && chosen.volume.as_ref() == Some(&volume.id)
            }
        }
    }

    fn choose_row(&mut self, at: usize) {
        let chosen = match self.rows().get(at) {
            Some(Row::Disk(disk)) => Chosen {
                disk: disk.id.clone(),
                volume: None,
            },
            Some(Row::Volume(disk, volume)) => Chosen {
                disk: disk.id.clone(),
                volume: Some(volume.id.clone()),
            },
            _ => return,
        };
        self.choose(chosen);
    }

    /// Until someone has chosen a disk, it is where the app begins.
    fn route(&self) -> String {
        let chosen = self.chosen.iter().filter(|_| self.is_looking);
        routes::of(chosen.flat_map(|c| {
            let disk = ["disks", c.disk.as_str()];
            disk.into_iter().chain(c.volume.as_deref())
        }))
    }

    /// Go to a route that anyone can have written. Returns whether there is such a place.
    fn go_to(&mut self, route: &str) -> bool {
        let Some(parts) = routes::parts(route) else {
            return false;
        };
        let parts: Vec<_> = parts.iter().map(String::as_str).collect();
        let (id, volume) = match parts.as_slice() {
            [] => {
                self.is_looking = false;
                self.draw();
                return true;
            }
            ["disks", id] => (*id, None),
            ["disks", id, volume] => (*id, Some(*volume)),
            _ => return false,
        };
        let Some(disk) = self.disks.iter().find(|d| d.id == id) else {
            return false;
        };
        if volume.is_some_and(|volume| disk.volumes.iter().all(|v| v.id != volume)) {
            return false;
        }
        self.choose(Chosen {
            disk: id.to_owned(),
            volume: volume.map(str::to_owned),
        });
        // Planned changes can keep it where it is.
        self.chosen.as_ref().is_some_and(|c| c.disk == id)
    }

    fn choose(&mut self, chosen: Chosen) {
        // Going elsewhere doesn't throw away what was planned.
        let is_planned = self.plan.as_ref().is_some_and(|p| !p.changes.is_empty());
        if is_planned && self.chosen.as_ref().is_some_and(|c| c.disk != chosen.disk) {
            self.problem = tr!("Apply or cancel the planned changes first.").to_owned();
            // The list has selected the other one by itself.
            let at = self.rows().iter().position(|r| self.is_chosen(r));
            if let Some(at) = at {
                let selected = [val("selected", at.to_string())];
                self.page(|page| page.message("select", "list", &selected));
            }
            return self.draw();
        }
        if !is_planned && self.chosen.as_ref() != Some(&chosen) {
            self.plan = None;
        }
        self.chosen = Some(chosen);
        self.is_looking = true;
        self.draw();
    }

    fn complain(&mut self, problem: impl Into<String>) {
        self.problem = problem.into();
        self.draw();
    }

    // -- What the thread says -------------------------------------------------

    fn heard(&mut self, news: component::News) {
        match self.installer.hear(news, &self.out) {
            component::Heard::Nothing => return,
            component::Heard::Changed => {}
            component::Heard::Installed => {
                self.trouble = None;
                self.is_known = false;
                self.wish(Wish::Look);
            }
        }
        self.draw();
        self.end_if_idle();
    }

    fn said(&mut self, said: Said) {
        match said {
            Said::Disks(Ok((disks, can))) => {
                self.trouble = None;
                self.can = can;
                self.take_disks(disks);
            }
            Said::Disks(Err(trouble)) => {
                self.is_known = true;
                self.trouble = Some(trouble);
                self.disks.clear();
                self.plan = None;
            }
            Said::Step(id, step) => {
                if let Some(running) = self.running.get_mut(&id) {
                    (running.step, running.done, running.total) = (step, 0, 0);
                }
                self.update_task(id);
            }
            Said::Copied(id, done, total) => {
                if let Some(running) = self.running.get_mut(&id) {
                    (running.done, running.total) = (done, total);
                }
                self.update_task(id);
            }
            Said::Ended(id, result) => self.ended(id, result),
        }
        self.draw();
        self.end_if_idle();
    }

    fn take_disks(&mut self, disks: Vec<Disk>) {
        self.is_known = true;
        self.disks = disks;
        if let Some(path) = &self.awaited
            && let Some(disk) = self.disks.iter().find(|d| d.image == *path)
        {
            self.chosen = Some(Chosen {
                disk: disk.id.clone(),
                volume: None,
            });
            self.is_looking = true;
            self.awaited = None;
        }
        // Its volume, or all of it, may be gone.
        if self.disk().is_none() {
            self.is_looking = false;
            self.chosen = self.disks.first().map(|d| Chosen {
                disk: d.id.clone(),
                volume: None,
            });
        } else if self.volume().is_none()
            && let Some(chosen) = &mut self.chosen
        {
            chosen.volume = None;
        }
        let Some(plan) = self.plan.take() else {
            return;
        };
        let now = self.disks.iter().find(|d| d.is_unchanged(&plan.disk));
        let new = now.and_then(|d| Plan::again(d.clone(), &plan.changes).ok());
        if new.is_none() && !plan.changes.is_empty() {
            tr!("The planned changes were discarded because the disk has changed.")
                .clone_into(&mut self.problem);
        }
        self.plan = new;
        // Ended comes before what the disks are like after it.
        let is_known = |id: &String| {
            let volume = self.plan.as_ref().and_then(|p| p.disk.volume(id));
            volume.is_none_or(|v| v.used.is_some()) || self.working_on(&plan.disk.id).is_none()
        };
        if self.measured.as_ref().is_some_and(is_known)
            && let Some(id) = self.measured.take()
        {
            self.ask_size(&id);
        }
    }

    fn update_task(&self, id: u64) {
        if let Some(running) = self.running.get(&id).filter(|r| r.is_task) {
            self.page(|page| page.put("task", &format!("task-{id}"), &running.task()));
        }
    }

    fn ended(&mut self, id: u64, result: Result<Outcome, String>) {
        let Some(running) = self.running.remove(&id) else {
            return;
        };
        if running.is_task {
            self.page(|page| page.remove("task", &format!("task-{id}")));
        }
        let mut news = String::new();
        match (result, running.op) {
            (Ok(Outcome::Damaged), Some(op)) if op.act == Act::Check => {
                let volume = op.target();
                let repair = guard::may(What::Repair, &op.disk, volume, &self.can);
                if repair.is_ok() && self.is_open && self.asking.is_none() && self.sheet.is_none() {
                    let act = Act::Repair;
                    return self.ask(Ask::Confirm(Box::new(Op { act, ..op })));
                }
                news = tr!("First Aid found errors on “{name}”.", name = op.title());
                news.clone_into(&mut self.problem);
            }
            (Ok(outcome), Some(op)) => {
                if let Some(text) = words::ended(&op, outcome) {
                    news.clone_from(&text);
                    self.note = text;
                }
            }
            (Err(why), op) => {
                news = match op {
                    Some(op) => words::failed(&op, &why),
                    None => tr!("The disk image couldn’t be opened. {error}", error = why),
                };
                news.clone_into(&mut self.problem);
                self.awaited = None;
                // It can still be made larger.
                if let Some(id) = self.measured.take() {
                    self.ask_size(&id);
                }
            }
            (Ok(_), None) => {}
        }
        if !self.is_open && !news.is_empty() {
            self.has_notification = true;
            let note = [
                val("app", tr!("Disk Utility")),
                val("app-id", APP),
                val("summary", running.title),
                val("body", news),
                flag("default"),
            ];
            self.page(|page| page.put("notification", "note", &note));
        }
    }

    // -- Doing something ------------------------------------------------------

    /// What goes on with a disk
    fn working_on(&self, disk: &str) -> Option<(u64, &Running)> {
        let mut all = self.running.iter();
        let is_it = |r: &Running| r.op.as_ref().is_some_and(|op| op.disk.id == disk);
        all.find(|(_, r)| is_it(r)).map(|(id, r)| (*id, r))
    }

    fn start(&mut self, op: Op) {
        if self.working_on(&op.disk.id).is_some() {
            return self.complain(tr!(
                "Wait until the current operation on this disk is finished."
            ));
        }
        self.next += 1;
        let running = Running {
            title: words::working(&op),
            can_stop: op.act.can_stop(),
            is_task: op.act.is_long(),
            op: Some(op.clone()),
            step: String::new(),
            done: 0,
            total: 0,
            is_stopping: false,
        };
        self.problem.clear();
        self.note.clear();
        self.running.insert(self.next, running);
        self.update_task(self.next);
        self.wish(Wish::Do(self.next, Box::new(op)));
        self.draw();
    }

    /// Open an image. It is only read.
    fn attach(&mut self, path: &Path) {
        let path = path.canonicalize().unwrap_or_else(|_| path.to_owned());
        let shown = path.to_string_lossy().into_owned();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        self.next += 1;
        let running = Running {
            title: tr!("Opening “{name}”", name),
            op: None,
            step: String::new(),
            done: 0,
            total: 0,
            can_stop: false,
            is_stopping: false,
            is_task: false,
        };
        self.running.insert(self.next, running);
        self.awaited = Some(shown);
        self.wish(Wish::Attach(self.next, path));
        self.draw();
    }

    fn stop(&mut self, id: u64) {
        let Some(running) = self.running.get_mut(&id).filter(|r| r.can_stop) else {
            return;
        };
        running.is_stopping = true;
        self.wish(Wish::Stop(id));
        self.draw();
    }

    /// Whether something from the menu or toolbar can be done now
    fn can_act(&self, name: &str) -> bool {
        let what = match name {
            "mount" if self.is_mounted() => What::Unmount,
            "mount" => What::Mount,
            "unlock" => What::Unlock,
            "eject" => What::Eject,
            "check" => What::Check,
            "rename" => What::Rename,
            "partition" => What::Partition,
            "erase" => What::Erase,
            "restore" => What::Restore,
            "save-image" => What::SaveImage,
            "open-image" => return self.trouble.is_none(),
            _ => return true,
        };
        let is_planning = self.plan.is_some() && what != What::Partition;
        self.disk().is_some_and(|disk| {
            let may = guard::may(what, disk, self.volume(), &self.can);
            !is_planning && may.is_ok() && self.working_on(&disk.id).is_none()
        })
    }

    fn op(&self, act: Act) -> Option<Op> {
        Some(Op {
            disk: self.disk()?.clone(),
            volume: self.volume().map(|v| v.id.clone()),
            act,
        })
    }

    fn start_now(&mut self, act: Act) {
        if let Some(op) = self.op(act) {
            self.start(op);
        }
    }

    /// All of a disk, even if one of its volumes is chosen
    fn eject(&mut self, disk: Disk) {
        if let Err(why) = guard::may(What::Eject, &disk, None, &self.can) {
            return self.complain(why);
        }
        self.start(Op {
            disk,
            volume: None,
            act: Act::Eject,
        });
    }

    /// Something from the menu or a button. Returns whether there was something to do.
    fn act(&mut self, name: &str, seat: &str) -> bool {
        if !self.can_act(name) {
            return false;
        }
        match name {
            "mount" if self.is_mounted() => self.start_now(Act::Unmount),
            "mount" => self.start_now(Act::Mount),
            "eject" => {
                if let Some(disk) = self.disk().cloned() {
                    self.eject(disk);
                }
            }
            "unlock" => {
                if let Some(volume) = self.volume().cloned() {
                    self.ask(Ask::Unlock(Box::new(volume)));
                }
            }
            "rename" => {
                if let Some(volume) = self.volume().cloned() {
                    self.ask(Ask::Rename(Box::new(volume)));
                }
            }
            "check" => {
                if let Some(op) = self.op(Act::Check) {
                    self.ask(Ask::Confirm(Box::new(op)));
                }
            }
            "partition" => {
                self.part = None;
                self.plan = match self.plan.take() {
                    // The button is on. It doesn't throw anything away.
                    Some(plan) if !plan.changes.is_empty() => Some(plan),
                    Some(_) => None,
                    None => self.disk().cloned().map(Plan::new),
                };
            }
            "erase" => self.show_erase(),
            "restore" => self.choose_file("restore"),
            "save-image" => self.choose_file("save"),
            "open-image" => self.choose_file("open"),
            "part-add" | "part-delete" | "part-resize" => self.change_part(name),
            "plan-undo" => {
                if let Some(plan) = &mut self.plan {
                    plan.undo();
                }
                self.part = None;
            }
            "plan-cancel" => self.plan = None,
            "plan-apply" => {
                let plan = self.plan.as_ref().filter(|p| !p.changes.is_empty());
                let op = plan.map(|plan| Op {
                    disk: plan.disk.clone(),
                    volume: None,
                    act: Act::Partition(plan.changes.clone()),
                });
                if let Some(op) = op {
                    self.ask(Ask::Confirm(Box::new(op)));
                }
            }
            "refresh" => self.wish(Wish::Look),
            "again" => {
                self.installer.look_again();
                self.is_known = false;
                self.trouble = None;
                self.wish(Wish::Look);
            }
            "get-component" | "stop-component" | "component-info" | "show-components" => {
                self.installer.act(name, &self.out);
            }
            "hide-banner" => {
                self.problem.clear();
                self.note.clear();
            }
            "toolbar" => {
                let props = (!seat.is_empty()).then(|| val("seat", seat));
                self.page(|page| page.message("customize", "bar-top", props.as_slice()));
            }
            "back" => self.is_looking = false,
            "close" => self.close(),
            _ => return false,
        }
        self.draw();
        true
    }

    fn change_part(&mut self, name: &str) {
        let Some((plan, at)) = self.plan.as_mut().zip(self.part) else {
            return;
        };
        let parts = plan.preview().parts();
        let (id, offset, size) = match parts.get(at) {
            Some(Part::Volume(volume)) => (volume.id.clone(), volume.offset, volume.size),
            Some(Part::Free { offset, size }) => (String::new(), *offset, *size),
            None => return,
        };
        match (name, id.is_empty()) {
            ("part-add", true) => self.show_sheet(
                Kind::Add { offset, most: size },
                String::new(),
                self.plan.as_ref().and_then(|p| p.disk.scheme),
            ),
            ("part-delete", false) => {
                match plan.delete(&id) {
                    Ok(()) => self.part = None,
                    Err(why) => self.problem = why,
                };
            }
            ("part-resize", false) => {
                // Only what is mounted says how much is in it.
                let volume = plan.disk.volume(&id).cloned();
                let volume = volume.filter(|v| v.can_shrink && v.used.is_none());
                match volume {
                    Some(volume)
                        if guard::may(What::Mount, &plan.disk, Some(&volume), &self.can)
                            .is_ok() =>
                    {
                        self.measured = Some(id);
                        self.start_with(&volume, Act::Mount);
                    }
                    _ => self.ask_size(&id),
                }
            }
            _ => {}
        }
    }

    /// Ask for the new size of a partition of the plan.
    fn ask_size(&mut self, id: &str) {
        let Some(plan) = self.plan.as_ref().filter(|_| self.asking.is_none()) else {
            return;
        };
        let Some(volume) = plan.preview().volume(id) else {
            return;
        };
        let (title, size) = (volume.title().to_owned(), volume.size);
        match plan.sizes(id) {
            Ok((least, most)) => self.ask(Ask::Resize {
                id: id.to_owned(),
                title,
                size,
                least,
                most,
            }),
            Err(why) => self.problem = why,
        }
    }

    // -- Sheets, alerts and files ---------------------------------------------

    fn show_erase(&mut self) {
        let Some(disk) = self.disk().cloned() else {
            return;
        };
        let volume = self.volume();
        let name = volume.map_or("", |v| &*v.name).to_owned();
        let id = volume.map(|v| v.id.clone());
        let scheme = match id {
            // It stays as it is.
            Some(_) => disk.scheme,
            None => None,
        };
        let kind = Kind::Erase {
            disk: Box::new(disk),
            volume: id,
        };
        self.show_sheet(kind, name, scheme);
    }

    fn show_sheet(&mut self, kind: Kind, name: String, scheme: Option<Scheme>) {
        let scheme = scheme.unwrap_or(Scheme::Gpt);
        let formats = draw::formats(self, &kind, scheme);
        // What others can read is best for something that is carried around.
        let is_carried = self.disk().is_some_and(|d| d.place == Place::External);
        let usual = formats.iter().find(|f| is_carried && f.name == "exfat");
        let Some(format) = usual.or(formats.first()).copied() else {
            return self.complain(tr!(
                "The programs for creating file systems aren’t installed."
            ));
        };
        let size = match kind {
            Kind::Add { most, .. } => formats::bytes(most),
            Kind::Erase { .. } => String::new(),
        };
        self.close_sheet();
        self.page(|page| draw::sheet(&kind, page));
        self.sheet = Some(Sheet {
            kind,
            drawn_name: name.clone(),
            drawn_size: size.clone(),
            name,
            format,
            scheme,
            size,
            problem: String::new(),
        });
        self.draw();
        self.page(|page| page.focus("sheet-name", ""));
    }

    fn close_sheet(&mut self) {
        if self.sheet.take().is_some() {
            self.drawn.sheet.clear();
            self.page(|page| page.remove("app-window", "sheet"));
        }
    }

    /// Someone is done with the fields.
    fn submit(&mut self) {
        let Some(sheet) = &self.sheet else {
            return;
        };
        match self.read_sheet(sheet) {
            Err(why) => {
                if let Some(sheet) = &mut self.sheet {
                    sheet.problem = why;
                }
            }
            Ok(None) => {
                let Some(sheet) = &self.sheet else { return };
                let (name, format) = (sheet.name.clone(), sheet.format);
                let Kind::Add { offset, most } = sheet.kind else {
                    return;
                };
                let size = words::parse_size(&sheet.size).unwrap_or(0);
                let size = plan::fit(size, format.least, most);
                let Some(plan) = &mut self.plan else { return };
                match plan.add(offset, size, format, &name) {
                    Ok(()) => {
                        self.part = None;
                        self.close_sheet();
                    }
                    Err(why) => {
                        if let Some(sheet) = &mut self.sheet {
                            sheet.problem = why;
                        }
                    }
                }
            }
            Ok(Some(op)) => {
                self.close_sheet();
                self.ask(Ask::Confirm(Box::new(op)));
            }
        }
        self.draw();
    }

    /// What to do, or nothing yet for a plan
    fn read_sheet(&self, sheet: &Sheet) -> Result<Option<Op>, String> {
        let name = sheet.format.check_name(&sheet.name)?;
        match &sheet.kind {
            Kind::Add { .. } => match words::parse_size(&sheet.size) {
                Some(_) => Ok(None),
                None => Err(tr!("Enter a size, such as 20 GB.").to_owned()),
            },
            Kind::Erase { disk, volume } => {
                let target = volume.as_ref().and_then(|v| disk.volume(v));
                let is_all = target.is_none();
                if sheet.scheme == Scheme::Mbr && !sheet.format.is_for_mbr {
                    return Err(plan::needs_gpt(sheet.format));
                }
                plan::check_size(target.map_or(disk.size, |v| v.size), sheet.format)?;
                Ok(Some(Op {
                    disk: (**disk).clone(),
                    volume: volume.clone(),
                    act: Act::Erase {
                        scheme: is_all.then_some(sheet.scheme),
                        format: sheet.format,
                        name,
                    },
                }))
            }
        }
    }

    fn change_sheet(&mut self, id: &str, value: &str) {
        let new = match id {
            "sheet-scheme" => Scheme::from_name(value),
            _ => None,
        };
        // Not all work with the other one.
        let formats = match (&self.sheet, new) {
            (Some(sheet), Some(scheme)) => draw::formats(self, &sheet.kind, scheme),
            _ => Vec::new(),
        };
        let Some(sheet) = &mut self.sheet else {
            return;
        };
        sheet.problem.clear();
        if matches!(id, "sheet-format" | "sheet-scheme") {
            // All of them are drawn again.
            sheet.drawn_name.clone_from(&sheet.name);
            sheet.drawn_size.clone_from(&sheet.size);
        }
        match id {
            "sheet-name" => value.clone_into(&mut sheet.name),
            "sheet-size" => value.clone_into(&mut sheet.size),
            "sheet-format" => sheet.format = model::format_of(value).unwrap_or(sheet.format),
            _ => {}
        }
        if let Some(scheme) = new {
            sheet.scheme = scheme;
            if !formats.contains(&sheet.format)
                && let Some(first) = formats.first()
            {
                sheet.format = *first;
            }
        }
        self.draw();
    }

    fn ask(&mut self, ask: Ask) {
        self.stop_asking();
        self.page(|page| draw::ask(&ask, "", page));
        self.asking = Some(ask);
    }

    fn ask_again(&self, problem: &str) {
        if let Some(ask) = &self.asking {
            self.page(|page| draw::ask(ask, problem, page));
        }
    }

    fn stop_asking(&mut self) {
        if self.asking.take().is_some() {
            self.page(|page| page.remove("alert", "ask"));
        }
    }

    fn answered(&mut self, answer: Answer) {
        let Some(ask) = self.asking.clone() else {
            return;
        };
        if answer.button != "yes" {
            return self.stop_asking();
        }
        match ask {
            Ask::Confirm(op) => {
                self.stop_asking();
                if matches!(op.act, Act::Partition(_)) {
                    self.plan = None;
                }
                self.start(*op);
            }
            Ask::Unlock(volume) => {
                self.stop_asking();
                let act = Act::Unlock(Secret(answer.text.to_owned()));
                self.start_with(&volume, act);
            }
            Ask::Rename(volume) => {
                let format = model::format_of(&volume.format);
                match format.map_or(Ok(answer.text.to_owned()), |f| f.check_name(answer.text)) {
                    Ok(name) => {
                        self.stop_asking();
                        self.start_with(&volume, Act::Rename(name));
                    }
                    Err(why) => self.ask_again(&why),
                }
            }
            Ask::Resize {
                id, least, most, ..
            } => {
                let Some(size) = words::parse_size(answer.text) else {
                    return self.ask_again(tr!("This isn’t a size."));
                };
                let Some(plan) = &mut self.plan else {
                    return self.stop_asking();
                };
                match plan.resize(&id, plan::fit(size, least, most)) {
                    Ok(()) => self.stop_asking(),
                    Err(_) => self.ask_again(tr!("This size isn’t possible.")),
                }
            }
        }
        self.draw();
    }

    /// With the volume that was asked about, whatever has been chosen since
    fn start_with(&mut self, volume: &Volume, act: Act) {
        let disk = self
            .disks
            .iter()
            .find(|d| d.volume(&volume.id).is_some_and(|v| v.uuid == volume.uuid));
        match disk.cloned() {
            Some(disk) => self.start(Op {
                disk,
                volume: Some(volume.id.clone()),
                act,
            }),
            None => self.complain(tr_now!(guard::CHANGED)),
        }
    }

    fn choose_file(&mut self, what: &str) {
        let filters = |more: &str| {
            let (images, all) = (tr!("Disk images"), tr!("All files"));
            format!("{images}:*.img *.iso *.raw{more};{all}:*")
        };
        let mut props = vec![val("parent", "w")];
        match what {
            "open" => {
                props.push(val("mode", "open"));
                props.push(val("title", tr!("Open Disk Image")));
                props.push(val("filters", filters(" *.dmg")));
            }
            "restore" => {
                props.push(val("mode", "open"));
                props.push(val("title", tr!("Restore From Image")));
                props.push(val("filters", filters("")));
                props.push(val("accept", tr!("Continue")));
            }
            _ => {
                let volume = self.volume().map(Volume::title);
                let name = volume
                    .or(self.disk().map(Disk::title))
                    .unwrap_or(tr!("Disk"));
                let is_odd = |c: char| c == '/' || c.is_control();
                props.push(val("mode", "save"));
                props.push(val("title", tr!("Create Disk Image")));
                props.push(val("name", format!("{}.img", name.replace(is_odd, "-"))));
            }
        }
        self.choosing = self
            .disk()
            .cloned()
            .map(|disk| (disk, self.volume().map(|v| v.id.clone())));
        self.page(|page| page.put("file-dialog", &format!("file-{what}"), &props));
    }

    fn file_chosen(&mut self, what: &str, path: Option<PathBuf>) {
        let choosing = self.choosing.take();
        let Some(path) = path else {
            return;
        };
        match (what, choosing) {
            ("open", _) => self.attach(&path),
            ("restore", Some((disk, volume))) => {
                let act = Act::Restore(path);
                self.ask(Ask::Confirm(Box::new(Op { disk, volume, act })));
            }
            ("save", Some((disk, volume))) => {
                let act = Act::SaveImage(path);
                self.start(Op { disk, volume, act });
            }
            _ => {}
        }
    }

    // -- Commands -------------------------------------------------------------

    fn key(&mut self, props: &[Prop], seat: &str) -> bool {
        if let Some(name) = byo_kit::menus::pressed(&draw::MENUS, props) {
            return self.act(name, seat);
        }
        if get(props, "key") == Some("Escape") && self.is_narrow() && self.is_looking {
            return self.act("back", seat);
        }
        false
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        let value = get(props, "value").unwrap_or_default();
        if self.installer.event(kind, id, &self.out) {
            self.draw();
            return true;
        }
        if kind == "press" && self.open_help(props) {
            return true;
        }
        match (id, kind) {
            (_, "ping") => {}
            ("main", "activate") => self.open(),
            ("main", "open") => {
                self.open();
                let paths = get(props, "paths").unwrap_or_default().lines();
                paths.for_each(|path| self.attach(Path::new(path)));
            }
            ("main", "quit") | ("w", "close") => self.close(),
            ("w" | "sheet", "configure") => {
                self.page(|page| page.resize(id, props));
            }
            ("w", "activate") => self.page(|page| page.focus("list", seat)),
            ("body", "keydown") => return self.key(props, seat),
            ("body", "resize") => {
                self.width = number(props, "width").unwrap_or(0.0);
                self.draw();
            }
            ("split", "navigate") => {
                return self.go_to(get(props, "route").unwrap_or_default());
            }
            ("split", "back") => return self.act("back", seat),
            ("list", "select") => {
                if let Some(at) = get(props, "selected").and_then(|s| s.parse().ok()) {
                    self.choose_row(at);
                }
            }
            ("list-box", "pointerdown") if context::is_wanted(props, "side-") => {
                self.open_context(props);
            }
            ("popup", "close") => self.page(|page| page.remove("popup", "popup")),
            ("parts", "change") => {
                self.part = value.strip_prefix('p').and_then(|i| i.parse().ok());
                self.draw();
            }
            ("sheet", "close") => self.close_sheet(),
            ("sheet-body", "keydown") => match get(props, "key") {
                Some("Escape") => self.close_sheet(),
                Some("Enter") => self.submit(),
                _ => return false,
            },
            ("sheet-cancel", "press") => self.close_sheet(),
            ("sheet-yes", "press") => self.submit(),
            ("sheet-name" | "sheet-size", "input")
            | ("sheet-format" | "sheet-scheme", "change") => self.change_sheet(id, value),
            ("ask", "press") => self.answered(Answer::of(props)),
            ("note", "activate") => {
                self.open();
                self.end_note();
            }
            ("note", "close") => self.end_note(),
            _ => return self.part_event(kind, id, props),
        }
        true
    }

    fn end_note(&mut self) {
        self.has_notification = false;
        self.page(|page| page.remove("notification", "note"));
        self.end_if_idle();
    }

    fn open_context(&self, props: &[Prop]) {
        let can = |name: &'static str| self.can_act(name);
        let is_locked = self.volume().is_some_and(|v| v.lock == Lock::Locked);
        let mount = if self.is_mounted() {
            tr!("Unmount")
        } else {
            // Translators: The verb: makes what is on a disk available
            tr!("Mount")
        };
        let first = match is_locked {
            true => ("unlock", tr!("Unlock…"), can("unlock")),
            false => ("mount", mount, can("mount")),
        };
        let items = [
            first,
            ("eject", tr!("Eject"), can("eject")),
            ("-", "", true),
            // Translators: Checks and repairs a disk, as in Disk Utility of macOS
            ("check", tr!("First Aid"), can("check")),
            ("rename", tr!("Rename…"), can("rename")),
            ("-", "", true),
            ("save-image", tr!("New Image…"), can("save-image")),
            ("restore", tr!("Restore From Image…"), can("restore")),
            ("erase", tr!("Erase…"), can("erase")),
        ];
        self.page(|page| context::open("popup", props, &items, page));
    }

    /// Events of what has a name in two parts
    fn part_event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        let Some((start, name)) = id.split_once('-') else {
            return false;
        };
        match (start, kind) {
            ("do" | "menu" | "pop", "press" | "activate") => return self.act(name, seat),
            // The button in a line of the sidebar
            ("side", "press") => {
                let rows = self.rows();
                let row = name.parse().ok().and_then(|at: usize| rows.get(at));
                let Some(Row::Disk(disk)) = row else {
                    return false;
                };
                let disk = Disk::clone(disk);
                self.eject(disk);
            }
            ("stop", "press") | ("task", "cancel") => match name.parse() {
                Ok(id) => self.stop(id),
                Err(_) => return false,
            },
            ("task", "activate") => {
                self.open();
                let running = name.parse().ok().and_then(|id: u64| self.running.get(&id));
                let disk = running
                    .and_then(|r| r.op.as_ref())
                    .map(|op| op.disk.id.clone());
                if let Some(disk) = disk {
                    self.choose(Chosen { disk, volume: None });
                }
            }
            ("file", "select" | "close") => {
                self.page(|page| page.remove("file-dialog", id));
                let paths = get(props, "paths").unwrap_or_default();
                let path = paths.lines().next().filter(|_| kind == "select");
                self.file_chosen(name, path.map(PathBuf::from));
            }
            _ => return false,
        }
        true
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Request { kind, seq, .. } => {
                let answer = [val("error", "unhandled")];
                self.out
                    .batch(|em| em.response(kind.as_str(), seq, &answer));
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let is_handled = self.event(kind.as_str(), &id, &props);
                let answer = [val("handled", is_handled.to_string())];
                self.out.batch(|em| em.ack(kind.as_str(), seq, &answer));
            }
            other => {
                if help::hear(&mut self.opener, &other) {
                    self.draw();
                }
            }
        }
    }
}

/// What does the work here
fn system() -> io::Result<Arc<dyn System>> {
    let system: Arc<dyn System> = match cfg!(target_os = "macos") {
        true => Arc::new(mac::Mac::default()),
        false => Arc::new(linux::Linux::new()?),
    };
    Ok(system)
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = mpsc::channel();
    let (wishes, wished) = mpsc::channel();
    let says = sender.clone();
    let system = match system() {
        Ok(system) => system,
        Err(e) => {
            tracing::error!("can't start threads: {e}");
            std::process::exit(1);
        }
    };
    let of_thread = Arc::clone(&system);
    std::thread::spawn(move || {
        work::run(of_thread, &wished, move |said| {
            drop(says.send(Input::Said(said)))
        });
    });
    let mut app = App::new(SharedOut::new(io::stdout()), wishes);
    let news = sender.clone();
    app.installer
        .tell(move |said| drop(news.send(Input::Component(said))));
    std::thread::spawn(move || {
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
        let _ = sender.send(Input::Gone);
    });
    app.open();
    for argument in std::env::args().skip(1) {
        match uri::to_paths(&argument).first() {
            Some(path) => app.attach(path),
            None => app.attach(Path::new(&argument)),
        }
    }
    while !app.is_ending {
        match inputs.recv() {
            Ok(Input::Commands(commands)) => {
                if byo_kit::formats::is_new(&commands) {
                    app.draw();
                }
                commands.into_iter().for_each(|c| app.command(c));
            }
            Ok(Input::Said(said)) => app.said(said),
            Ok(Input::Component(news)) => app.heard(news),
            Ok(Input::Gone) | Err(_) => break,
        }
    }
    system.end();
}

#[cfg(test)]
mod tests;
