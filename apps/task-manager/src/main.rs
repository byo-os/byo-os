//! Shows what runs, how busy the computer is, and what takes long, and ends what someone wants to end.
//!
//! What processes do comes from a thread that measures it while there is a window that can be seen. Which
//! of them are apps comes from the objects of the orchestrator and `byo-apps`, see `groups.rs`.

mod draw;
mod energy;
mod gpu;
mod groups;
mod history;
mod machine;
mod perf;
mod plot;
mod power;
mod sampler;
mod settings;
mod table;
mod tasks;
mod words;

use std::collections::{HashMap, HashSet};
use std::io;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use byo::tree::ObjectTree;
use byo::{Command, Prop};
use byo_kit::alert::Answer;
use byo_kit::device;
use byo_kit::objects::text;
use byo_kit::out::{SharedOut, val};
use byo_kit::page::{Page, Parts};
use byo_kit::props::{get, has, number};
use byo_kit::settings::{Heard, Settings};

use gpu::Gpu;
use groups::{Group, Kind};
use perf::Performance;
use plot::{Pictures, Shared, Size, Texts};
use power::Power;
use sampler::{News, Order, Process, Sample, Victim, Watch};
use table::{Key, Row, Sort, View};
use tasks::Tasks;

const APP: &str = "org.byo.TaskManager";

const OBSERVED: [&str; 5] = ["process", "application", "app", "window-info", "task"];

/// The settings, in the domain `task-manager`
const OPTIONS: [&str; 7] = [
    "sort",
    "descending",
    "widths",
    "energy-sort",
    "energy-descending",
    "energy-widths",
    "tree",
];

/// How much of the last value stays, for sorting
const SMOOTH: f64 = 0.5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Apps,
    Processes,
    Performance,
    Energy,
    Tasks,
}

impl Tab {
    /// With what they are called in actions and arguments, and for people
    const ALL: [(Self, &'static str, &'static str); 5] = [
        (Self::Apps, "apps", "Apps"),
        (Self::Processes, "processes", "Processes"),
        (Self::Performance, "performance", "Performance"),
        (Self::Energy, "energy", "Energy"),
        (Self::Tasks, "tasks", "Tasks"),
    ];

    fn parse(name: &str) -> Option<Self> {
        let mut all = Self::ALL.iter();
        all.find(|(_, n, _)| *n == name).map(|(tab, ..)| *tab)
    }

    fn name(self) -> &'static str {
        let mut all = Self::ALL.iter();
        all.find(|(tab, ..)| *tab == self)
            .map_or("", |(_, n, _)| *n)
    }

    /// Whether it has the list
    fn is_table(self) -> bool {
        matches!(self, Self::Apps | Self::Processes | Self::Energy)
    }
}

/// How a list is sorted, and how wide its columns are
struct Layout {
    sort: Sort,
    is_down: bool,
    widths: String,
}

impl Layout {
    fn new(sort: Sort) -> Self {
        Self {
            sort,
            is_down: true,
            widths: String::new(),
        }
    }
}

/// What the threads were told to do
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Watched {
    sampler: Option<Watch>,
    gpus: bool,
    power: bool,
}

/// The threads that measure something
struct Threads {
    sampler: Sender<Order>,
    gpus: Sender<bool>,
    power: Sender<bool>,
}

/// What there is on the page with the list
struct Table {
    /// The ID, which is another one for each new list
    id: String,
    /// The items that it wants
    range: (usize, usize),
    items: Parts,
    /// What the list has as chosen, and what we have said last
    selected: String,
    told: String,
}

/// What ends something
#[derive(Debug, Clone, PartialEq)]
enum Way {
    /// `byo-apps` knows how.
    App(String),
    /// The orchestrator has started it.
    Program(String),
    /// The orchestrator starts it again if it crashes. If it was told to end it, it wouldn't.
    System,
    Signal,
}

/// Something that is chosen
#[derive(Debug, Clone, PartialEq)]
struct Target {
    name: String,
    way: Way,
    /// The processes, with when they have started
    pids: Vec<(u32, u64)>,
    is_own: bool,
}

/// The dialog that is open
#[derive(Debug, PartialEq)]
enum Sheet {
    Info,
    End { targets: Vec<Target>, force: bool },
}

struct Manager {
    out: SharedOut,
    pictures: Pictures,
    threads: Threads,
    tree: ObjectTree,
    is_open: bool,
    is_minimized: bool,
    /// Of the window, once that is known
    width: f64,
    tab: Tab,
    is_tree: bool,
    /// Of the lists of what runs, and of that on Energy
    layouts: [Layout; 2],
    query: String,
    /// Whether the energy of processes is measured, and no guess
    is_measured: bool,
    processes: Vec<Process>,
    groups: Vec<Group>,
    owners: HashMap<u32, usize>,
    /// What was opened or closed on Apps, Processes and Energy, unlike it was at first
    turned: [HashSet<Key>; 3],
    rows: Vec<Row>,
    /// Where each was
    places: HashMap<Key, usize>,
    chosen: Vec<Key>,
    performance: Performance,
    tasks: Tasks,
    /// The page that is drawn
    shown: Option<Tab>,
    table: Option<Table>,
    lists: u64,
    bar: Parts,
    menus: Parts,
    /// What is above the list on Energy
    energy: Parts,
    texts: Texts,
    sheet: Option<Sheet>,
    settings: Settings,
    /// Someone wanted a certain tab, so it isn't the one from the settings.
    has_tab: bool,
    watched: Watched,
    next: HashMap<&'static str, u64>,
    /// What was asked to end what, and by force
    asked: HashMap<(&'static str, u64), (Target, bool)>,
}

impl Manager {
    fn new(out: SharedOut, pictures: Pictures, threads: Threads) -> Self {
        out.batch(|em| {
            em.observe_many(&OBSERVED)?;
            em.observe(byo_kit::formats::OBSERVED)?;
            for name in OPTIONS {
                let props = [val("domain", "task-manager"), val("key", name)];
                em.upsert("setting", &format!("opt-{name}"), &props)?;
            }
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        let settings = Settings::new(settings::DOMAIN, APP, "Task Manager", &settings::CARDS);
        settings.start(&out);
        Self {
            out,
            pictures,
            threads,
            tree: ObjectTree::new(),
            is_open: false,
            is_minimized: false,
            width: 0.0,
            tab: Tab::Apps,
            is_tree: true,
            layouts: [Layout::new(Sort::Cpu), Layout::new(Sort::Energy)],
            query: String::new(),
            is_measured: cfg!(target_os = "macos"),
            processes: Vec::new(),
            groups: Vec::new(),
            owners: HashMap::new(),
            turned: Default::default(),
            rows: Vec::new(),
            places: HashMap::new(),
            chosen: Vec::new(),
            performance: Performance::default(),
            tasks: Tasks::default(),
            shown: None,
            table: None,
            lists: 0,
            bar: Parts::default(),
            menus: Parts::default(),
            energy: Parts::default(),
            texts: Texts::default(),
            sheet: None,
            settings,
            has_tab: false,
            watched: Watched::default(),
            next: HashMap::new(),
            asked: HashMap::new(),
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        let mut page = Page::new(());
        f(&mut page);
        page.send(&self.out);
    }

    fn is_narrow(&self) -> bool {
        self.width > 0.0 && self.width < draw::NARROW
    }

    fn layout(&self) -> &Layout {
        &self.layouts[usize::from(self.tab == Tab::Energy)]
    }

    fn layout_mut(&mut self) -> &mut Layout {
        &mut self.layouts[usize::from(self.tab == Tab::Energy)]
    }

    fn turned(&self) -> usize {
        match self.tab {
            Tab::Processes => 1,
            Tab::Energy => 2,
            _ => 0,
        }
    }

    fn open(&mut self, tab: Tab) {
        if !self.is_open {
            self.is_open = true;
            self.page(draw::window);
        }
        self.go(tab);
    }

    fn go(&mut self, tab: Tab) {
        if tab != self.tab {
            self.tab = tab;
            self.chosen.clear();
            self.places.clear();
        }
        self.arrange();
        self.watch();
        self.draw();
    }

    /// Tell the threads whether anyone wants to know something.
    fn watch(&mut self) {
        let is_seen = self.is_open && !self.is_minimized;
        let what = match self.tab {
            Tab::Apps | Tab::Processes => Watch::Processes,
            Tab::Energy => Watch::Energy,
            Tab::Performance | Tab::Tasks => Watch::Computer,
        };
        let is_performance = self.tab == Tab::Performance;
        let new = Watched {
            sampler: is_seen.then_some(what),
            gpus: is_seen && is_performance,
            power: is_seen && (is_performance || self.tab == Tab::Energy),
        };
        // If a thread is gone, there is nothing new from it.
        if new.sampler != self.watched.sampler {
            let _ = self.threads.sampler.send(Order::Watch(new.sampler));
        }
        if new.gpus != self.watched.gpus {
            let _ = self.threads.gpus.send(new.gpus);
        }
        if new.power != self.watched.power {
            let _ = self.threads.power.send(new.power);
        }
        self.watched = new;
    }

    // -- What there is ------------------------------------------------------------

    fn news(&mut self, news: News) {
        match news {
            News::Sample(sample) => self.learn(*sample),
            News::Details(details) => {
                if self.sheet.is_some() || !self.is_open {
                    return;
                }
                let parent = self
                    .processes
                    .iter()
                    .find(|p| Some(p.pid) == details.parent);
                let now = SystemTime::now().duration_since(UNIX_EPOCH);
                let now = now.map_or(0, |d| d.as_secs());
                let parent = parent.map(|p| p.name.as_str());
                self.page(|page| draw::info(&details, parent, now, page));
                self.sheet = Some(Sheet::Info);
            }
            News::Failed(victim) => {
                let title = format!("Couldn’t quit “{}”", victim.name);
                self.notify(&title, "You don’t have permission to quit this process.");
            }
        }
    }

    fn learn(&mut self, mut sample: Sample) {
        let has_processes = sample.processes.is_some();
        if let Some(mut processes) = sample.processes.take() {
            let old = self.processes.iter();
            let old: HashMap<_, _> = old.map(|p| ((p.pid, p.started), p.weight)).collect();
            for process in &mut processes {
                if let Some(old) = old.get(&(process.pid, process.started)) {
                    process.weight = old * SMOOTH + process.cpu * (1.0 - SMOOTH);
                }
            }
            self.processes = processes;
            // The columns are called something else then.
            if let Some(new) = sample.is_measured.filter(|new| *new != self.is_measured) {
                self.is_measured = new;
                self.remake_table();
            }
        }
        self.performance.learn(sample);
        if has_processes {
            self.arrange();
        }
        // Lists stay as they are until there is something new about them.
        if has_processes || self.tab == Tab::Performance {
            self.draw();
        }
    }

    fn learn_gpus(&mut self, gpus: Vec<Gpu>) {
        self.performance.learn_gpus(gpus, Instant::now());
    }

    /// Have the rows of the list as they should be now.
    fn arrange(&mut self) {
        if !self.tab.is_table() {
            return;
        }
        self.groups = groups::collect(&self.tree);
        self.owners = groups::owners(&self.processes, &self.groups);
        let me = std::process::id();
        let parts = groups::parts(&self.processes, &self.groups, &self.owners, me);
        if !parts.is_empty() {
            self.groups.extend(parts);
            self.owners = groups::owners(&self.processes, &self.groups);
        }
        let (processes, groups, owners) = (&self.processes, &self.groups, &self.owners);
        let nodes = match (self.tab, self.is_tree) {
            (Tab::Processes, false) => table::list(processes, groups, owners),
            (Tab::Processes, true) => {
                table::tree(table::list(processes, groups, owners), processes)
            }
            // Even before the first sample, one knows what they are called.
            _ => table::apps(processes, groups, owners),
        };
        let layout = self.layout();
        let view = View {
            sort: layout.sort,
            is_down: layout.is_down,
            query: self.query.trim(),
            is_open: self.tab == Tab::Processes,
            turned: &self.turned[self.turned()],
            places: &self.places,
        };
        self.rows = view.rows(nodes);
        let keys = self.rows.iter().enumerate();
        self.places = keys.map(|(i, r)| (r.node.key.clone(), i)).collect();
        self.chosen.retain(|key| self.places.contains_key(key));
    }

    fn chosen_rows(&self) -> impl Iterator<Item = &Row> {
        let places = self.chosen.iter().filter_map(|key| self.places.get(key));
        places.filter_map(|at| self.rows.get(*at))
    }

    /// The process to show more about
    fn chosen_pid(&self) -> Option<u32> {
        match self.chosen.len() {
            1 => self.chosen_rows().next()?.node.pid,
            _ => None,
        }
    }

    /// What ending the chosen ones is about. `None` if something can't be ended.
    fn targets(&self) -> Option<Vec<Target>> {
        let targets = self.chosen_rows().map(|row| self.target(row));
        let targets: Vec<Target> = targets.collect::<Option<_>>()?;
        (!targets.is_empty()).then_some(targets)
    }

    fn target(&self, row: &Row) -> Option<Target> {
        let started = |pid: u32| {
            let process = self.processes.iter().find(|p| p.pid == pid)?;
            Some((pid, process.started))
        };
        let (way, pids) = match &row.node.key {
            Key::Section(_) => return None,
            Key::Group(id) => {
                let group = self.groups.iter().find(|g| g.id == *id)?;
                let way = match group.kind {
                    Kind::App => Way::App(id.clone()),
                    Kind::Program => Way::Program(id.clone()),
                    Kind::System => Way::System,
                };
                (way, group.roots.clone())
            }
            Key::Process(pid) => {
                let processes = self.tree.objects_of_type("process");
                let mut processes = processes.into_iter();
                let number = pid.to_string();
                let is_part = |g: &Group| g.kind == Kind::System && g.roots.contains(pid);
                let object = processes.find(|p| text(p, "pid") == number);
                let way = match object {
                    Some(object) if !groups::is_system(object) => Way::Program(object.id.clone()),
                    None if !self.groups.iter().any(is_part) => Way::Signal,
                    _ => Way::System,
                };
                (way, vec![*pid])
            }
        };
        Some(Target {
            name: row.node.name.clone(),
            way,
            pids: pids.into_iter().filter_map(started).collect(),
            is_own: row.node.is_own,
        })
    }

    /// Whether all that is chosen belongs to whoever uses this, and can be ended like that.
    fn can_end(&self, force: bool) -> bool {
        let is_possible = |t: &Target| {
            let has_process = !t.pids.is_empty() || !matches!(t.way, Way::System | Way::Signal);
            t.is_own && has_process && (force || t.way != Way::System)
        };
        self.targets()
            .is_some_and(|all| all.iter().all(is_possible))
    }

    // -- Ending -------------------------------------------------------------------

    fn ask_to_end(&mut self, force: bool, seat: &str) {
        if self.sheet.is_some() || !self.can_end(force) {
            return;
        }
        let Some(targets) = self.targets() else {
            return;
        };
        let has_system = targets.iter().any(|t| t.way == Way::System);
        // What can lose something, or is needed by others, is always asked about.
        if !force && !has_system && !self.settings.is("confirm") {
            return targets.into_iter().for_each(|t| self.end(t, force, seat));
        }
        let names: Vec<_> = targets.iter().map(|t| t.name.clone()).collect();
        self.page(|page| draw::ask(&names, force, has_system, page));
        self.sheet = Some(Sheet::End { targets, force });
    }

    fn end(&mut self, target: Target, force: bool, seat: &str) {
        let mut props = Vec::new();
        byo_kit::page::flag_if(&mut props, "force", force);
        let (kind, object) = match &target.way {
            Way::App(id) => {
                props.extend((!seat.is_empty()).then(|| val("seat", seat)));
                ("quit", id.clone())
            }
            Way::Program(process) => {
                props.push(val("process", &**process));
                ("end", "orchestrator:session".to_owned())
            }
            Way::System | Way::Signal => return self.signal(&target, force),
        };
        let next = self.next.entry(kind).or_default();
        let seq = *next;
        *next += 1;
        self.asked.insert((kind, seq), (target, force));
        self.out.batch(|em| em.request(kind, seq, &object, &props));
    }

    fn signal(&self, target: &Target, force: bool) {
        for (pid, started) in &target.pids {
            let victim = Victim {
                pid: *pid,
                started: *started,
                name: target.name.clone(),
                force,
            };
            let _ = self.threads.sampler.send(Order::End(victim));
        }
    }

    /// Whoever was asked to end something says what came of it.
    fn answer(&mut self, kind: &str, seq: u64, props: &[Prop]) {
        let kind = match kind {
            "quit" => "quit",
            "end" => "end",
            _ => return,
        };
        let Some((target, force)) = self.asked.remove(&(kind, seq)) else {
            return;
        };
        let Some(error) = get(props, "error") else {
            return;
        };
        tracing::warn!("can't end '{}' with ?{kind}: {error}", target.name);
        match target.pids.is_empty() {
            true => {
                let title = format!("Couldn’t quit “{}”", target.name);
                self.notify(&title, "Its process couldn’t be found.");
            }
            // It may still be ours.
            false => self.signal(&target, force),
        }
    }

    fn notify(&self, title: &str, body: &str) {
        let props = [
            val("app", "Task Manager"),
            val("app-id", APP),
            val("summary", title),
            val("body", body),
        ];
        self.page(|page| page.put("notification", "note", &props));
    }

    fn close_sheet(&mut self) {
        let (kind, id) = match self.sheet.take() {
            Some(Sheet::Info) => ("app-window", "sheet"),
            Some(Sheet::End { .. }) => ("alert", "ask"),
            None => return,
        };
        self.page(|page| page.remove(kind, id));
        self.focus("");
    }

    /// Someone has said yes.
    fn confirm(&mut self, seat: &str) {
        let sheet = self.sheet.take();
        self.page(|page| page.remove("alert", "ask"));
        if let Some(Sheet::End { targets, force }) = sheet {
            for target in targets {
                self.end(target, force, seat);
            }
        }
        self.focus(seat);
    }

    // -- Drawing ------------------------------------------------------------------

    fn draw(&mut self) {
        if !self.is_open {
            return;
        }
        let mut page = Page::new(());
        let bar = draw::bar(self);
        self.bar.update_in("toolbar", "bar-top", bar, &mut page);
        let menus = draw::menus(self);
        self.menus.update_in("menu", "bar", menus, &mut page);
        if self.shown != Some(self.tab) {
            self.draw_frame(&mut page);
        }
        match self.tab {
            Tab::Apps | Tab::Processes => self.draw_table(&mut page),
            Tab::Energy => {
                self.draw_energy(&mut page);
                self.draw_table(&mut page);
            }
            Tab::Performance => {
                self.performance
                    .draw("page-performance", &mut self.pictures, &mut page);
            }
            Tab::Tasks => {
                self.tasks
                    .draw("tasks", &self.tree, &mut self.pictures, &mut page);
            }
        }
        page.send(&self.out);
        self.pictures.sweep();
    }

    fn draw_energy(&mut self, page: &mut Page) {
        let note = perf::energy_note(self.is_measured);
        let apps = self.tree.objects_of_type("application");
        self.performance
            .draw_energy(note, &apps, &mut self.pictures, page, &mut self.energy);
    }

    /// What a page without a table is. The one for performance only scrolls parts of it.
    fn frame(tab: Tab) -> &'static str {
        match tab {
            Tab::Performance => "view",
            _ => "scroll-view",
        }
    }

    /// Another page, still without what is in it
    fn draw_frame(&mut self, page: &mut Page) {
        if let Some(table) = self.table.take() {
            page.remove("view", &format!("{}-around", table.id));
            page.remove("view", &format!("{}-foot", table.id));
        } else if let Some(old) = self.shown {
            page.remove(Self::frame(old), &format!("page-{}", old.name()));
        }
        self.performance.redraw();
        self.pictures.clear();
        self.energy.clear();
        self.tasks.redraw();
        self.shown = Some(self.tab);
        if self.tab.is_table() {
            self.lists += 1;
            let id = format!("list{}", self.lists);
            page.patch_with("view", "stage", |page| draw::table(self, &id, page));
            self.table = Some(Table {
                id,
                range: (0, 0),
                items: Parts::default(),
                selected: String::new(),
                told: String::new(),
            });
            return;
        }
        page.patch_with("view", "stage", |page| {
            let kind = Self::frame(self.tab);
            let mut props = vec![val("class", "w-full flex-1 min-h-0 flex-col")];
            props.extend((kind == "scroll-view").then(|| val("events", "none")));
            let id = format!("page-{}", self.tab.name());
            page.put_with(kind, &id, &props, |page| {
                if self.tab == Tab::Tasks {
                    let class = "w-full self-start flex-col gap-3 p-4 pb-safe-or-4 shrink-0 \
                                 @container";
                    page.view("tasks", class, |_| ());
                }
            });
        });
    }

    fn draw_table(&mut self, page: &mut Page) {
        let status = draw::status(self);
        let mut places: Vec<usize> = self
            .chosen
            .iter()
            .filter_map(|key| self.places.get(key).copied())
            .collect();
        places.sort_unstable();
        let selected = table::ranges(&places);
        let sort = draw::sort_props(self.layout().sort, self.layout().is_down);
        // It is changed while the rows look at the rest.
        let Some(mut table) = self.table.take() else {
            return;
        };
        self.texts
            .set(&format!("{}-status", table.id), &status, page);
        let mut props = vec![val("count", self.rows.len().to_string())];
        props.extend(sort);
        if selected != table.selected {
            // The list only looks at it if it is something else than what we have said last.
            let is_same = selected == table.told;
            table.told = if is_same {
                format!("{selected} ")
            } else {
                selected.clone()
            };
            table.selected = selected;
        }
        props.push(val("selected", &*table.told));
        page.patch("list-view", &table.id, &props);
        let count = self.rows.len();
        let range = table.range.0.min(count)..table.range.1.min(count);
        let can_open = self.rows.iter().any(|r| r.is_open.is_some());
        let items = range.filter_map(|i| draw::row(self, &table.id, i, can_open));
        let items = items.collect();
        table.items.update_in("list-view", &table.id, items, page);
        self.table = Some(table);
    }

    // -- What people do -----------------------------------------------------------

    fn focus(&self, seat: &str) {
        let place = self.table.as_ref().map_or("body", |t| &t.id);
        self.page(|page| page.focus(place, seat));
    }

    /// Something from the menu, the toolbar or a key. Returns whether there is such a thing.
    fn act(&mut self, name: &str, seat: &str) -> bool {
        if let Some(tab) = Tab::parse(name) {
            self.go(tab);
            self.focus(seat);
            return true;
        }
        match name {
            "info" => self.ask_details(),
            "end" => self.ask_to_end(false, seat),
            "force" => self.ask_to_end(true, seat),
            "find" if self.tab.is_table() => self.page(|page| page.focus("find", seat)),
            "find" => {}
            "list" | "tree" if self.tab == Tab::Processes => {
                self.is_tree = name == "tree";
                self.places.clear();
                self.set("tree", &self.is_tree.to_string());
                self.arrange();
                self.draw();
            }
            "list" | "tree" => {}
            "cores" if self.tab == Tab::Performance && self.performance.shows_cpu() => {
                self.performance.each_core = !self.performance.each_core;
                self.draw();
            }
            "cores" => {}
            "clear" => {
                self.tasks.clear_past();
                self.draw();
            }
            "toolbar" => {
                let seat = (!seat.is_empty()).then(|| val("seat", seat));
                self.page(|page| page.message("customize", "bar-top", seat.as_slice()));
            }
            "settings" => self.settings.show(seat, &self.out),
            "close" => self.is_open = false,
            _ => return false,
        }
        true
    }

    fn ask_details(&self) {
        if let Some(pid) = self.chosen_pid().filter(|_| self.sheet.is_none()) {
            let _ = self.threads.sampler.send(Order::Details(pid));
        }
    }

    /// Keep a setting.
    fn set(&self, name: &str, value: &str) {
        let value = [val("value", value)];
        self.page(|page| page.message("set", &format!("opt-{name}"), &value));
    }

    /// Keep a setting of the list that is shown.
    fn set_layout(&self, name: &str, value: &str) {
        let start = match self.tab {
            Tab::Energy => "energy-",
            _ => "",
        };
        self.set(&format!("{start}{name}"), value);
    }

    /// A setting is something else now.
    fn changed(&mut self, name: &str, value: &str) {
        let (name, is_energy) = match name.strip_prefix("energy-") {
            Some(name) => (name, true),
            None => (name, false),
        };
        let layout = &mut self.layouts[usize::from(is_energy)];
        match name {
            "sort" => layout.sort = Sort::parse(value).unwrap_or(layout.sort),
            "descending" if !value.is_empty() => layout.is_down = value == "true",
            "tree" => self.is_tree = value != "false",
            "widths" if layout.widths != value => {
                let is_first = layout.widths.is_empty();
                value.clone_into(&mut layout.widths);
                // Only a new list looks at them, and one that someone uses should stay.
                if is_first && is_energy == (self.tab == Tab::Energy) {
                    self.remake_table();
                }
            }
            _ => return,
        }
        self.arrange();
        self.draw();
    }

    /// Have a new list the next time that everything is drawn.
    fn remake_table(&mut self) {
        if let Some(table) = self.table.take() {
            self.shown = None;
            self.page(|page| {
                page.remove("view", &format!("{}-around", table.id));
                page.remove("view", &format!("{}-foot", table.id));
            });
        }
    }

    /// The window has another width, or is on another device.
    fn resized(&mut self, width: f64, props: &[Prop]) {
        let is_other = device::configured("w", props);
        let was_narrow = self.is_narrow();
        let has_changed = std::mem::replace(&mut self.width, width) != width;
        if is_other || was_narrow != self.is_narrow() || (has_changed && was_narrow) {
            self.remake_table();
            self.draw();
        }
    }

    /// Open or close what is below a row. Returns whether there is something.
    fn turn(&mut self, at: usize, is_open: Option<bool>) -> bool {
        let Some(row) = self.rows.get(at) else {
            return false;
        };
        if row.is_open.is_none() || row.is_open == is_open {
            return false;
        }
        let key = row.node.key.clone();
        let at = self.turned();
        // Those that aren't as they were at first are remembered.
        if !self.turned[at].remove(&key) {
            self.turned[at].insert(key);
        }
        self.arrange();
        self.draw();
        true
    }

    /// Left and right close and open, or go to what it is below.
    fn turn_by_key(&mut self, key: &str) -> bool {
        let [chosen] = &self.chosen[..] else {
            return false;
        };
        let Some(at) = self.places.get(chosen).copied() else {
            return false;
        };
        if self.turn(at, Some(key == "ArrowRight")) {
            return true;
        }
        let to = match key {
            "ArrowRight" if self.rows[at].is_open.is_some() => at + 1,
            "ArrowLeft" => {
                let depth = self.rows[at].depth;
                match self.rows[..at].iter().rposition(|r| r.depth < depth) {
                    Some(parent) => parent,
                    None => return false,
                }
            }
            _ => return false,
        };
        self.chosen = vec![self.rows[to].node.key.clone()];
        self.draw();
        if let Some(table) = &self.table {
            let index = [val("index", to.to_string())];
            self.page(|page| page.message("reveal", &table.id, &index));
        }
        true
    }

    /// Returns whether it was handled.
    fn key(&mut self, props: &[Prop], seat: &str) -> bool {
        let mut items = draw::MENUS.iter().flat_map(|(_, items)| items.iter());
        let found =
            items.find(|(_, _, keys)| !keys.is_empty() && byo_kit::keys::is_shortcut(keys, props));
        if let Some((name, ..)) = found {
            return self.act(name, seat);
        }
        if ["mod-ctrl", "mod-alt", "mod-meta"]
            .iter()
            .any(|m| has(props, m))
        {
            return false;
        }
        let is_in_field = get(props, "target").is_some_and(|t| groups::local(t) == "find");
        match get(props, "key").unwrap_or_default() {
            key @ ("ArrowLeft" | "ArrowRight") if !is_in_field && self.tab.is_table() => {
                self.turn_by_key(key)
            }
            "Delete" if !is_in_field => self.act("end", seat),
            // From the search to what it has found
            "ArrowDown" | "Enter" | "Escape" if is_in_field => {
                self.focus(seat);
                true
            }
            _ => false,
        }
    }

    fn table_event(&mut self, kind: &str, props: &[Prop]) -> bool {
        let Some(table) = &mut self.table else {
            return false;
        };
        match kind {
            "range" => {
                let at = |name| number(props, name).unwrap_or(0.0) as usize;
                table.range = (at("first"), at("last") + 1);
                self.draw();
            }
            "select" => {
                let selected = get(props, "selected").unwrap_or_default();
                selected.clone_into(&mut table.selected);
                let places = table::parse_ranges(selected, self.rows.len());
                let keys = places.iter().map(|i| self.rows[*i].node.key.clone());
                self.chosen = keys.collect();
                self.draw();
            }
            "open" => {
                let at = number(props, "index").unwrap_or(0.0) as usize;
                // Those with something below them show that, others more about themselves.
                if self.tab == Tab::Processes || !self.turn(at, None) {
                    self.ask_details();
                }
            }
            "sort" => {
                let column = get(props, "column").and_then(Sort::parse);
                let layout = self.layout_mut();
                layout.sort = column.unwrap_or(layout.sort);
                layout.is_down = has(props, "descending");
                self.places.clear();
                self.set_layout("sort", self.layout().sort.name());
                self.set_layout("descending", &self.layout().is_down.to_string());
                self.arrange();
                self.draw();
            }
            // They only fit into this window.
            "columns" if self.is_narrow() => {}
            "columns" => {
                let widths = get(props, "widths").unwrap_or_default();
                widths.clone_into(&mut self.layout_mut().widths);
                self.set_layout("widths", widths);
            }
            _ => return false,
        }
        true
    }

    /// Someone wants something of the app.
    fn app_event(&mut self, kind: &str, props: &[Prop], seat: &str) -> bool {
        match kind {
            // Whoever asks shows the window, which there is as long as this runs.
            "activate" => return false,
            "quit" => {}
            "action" => {
                let name = get(props, "name").unwrap_or_default();
                match Tab::parse(name) {
                    Some(tab) => self.open(tab),
                    None if name == "settings" => return self.act(name, seat),
                    None => return false,
                }
                let seat = (!seat.is_empty()).then(|| val("seat", seat));
                self.page(|page| page.message("activate", "w", seat.as_slice()));
            }
            _ => return false,
        }
        true
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        if self.table.as_ref().is_some_and(|t| t.id == id) {
            return self.table_event(kind, props);
        }
        match self.settings.event(kind, id, props, &self.out) {
            Heard::Nothing => {}
            Heard::Window => return true,
            Heard::Changed { key, is_first } => {
                self.follow_setting(key, is_first);
                return true;
            }
        }
        match (id, kind) {
            ("main", _) => return self.app_event(kind, props, seat),
            ("w", "close") => self.is_open = false,
            ("w", "activate") => match self.sheet {
                Some(Sheet::Info) => self.page(|page| page.focus("sheet-body", seat)),
                Some(_) => {}
                None => self.focus(seat),
            },
            ("w" | "sheet", "configure") => {
                if let (Some(width), Some(height)) = (get(props, "width"), get(props, "height")) {
                    let size = [val("width", width), val("height", height)];
                    self.page(|page| page.patch("app-window", id, &size));
                }
                if id == "w" {
                    self.is_minimized = has(props, "minimized");
                    self.watch();
                    self.resized(number(props, "width").unwrap_or(self.width), props);
                }
            }
            ("sheet", "activate") => self.page(|page| page.focus("sheet-body", seat)),
            ("sheet", "close") | ("sheet-done", "press") => self.close_sheet(),
            ("ask", "press") => match Answer::of(props).button {
                "yes" => self.confirm(seat),
                _ => self.close_sheet(),
            },
            ("sheet-body", "keydown") => match get(props, "key").unwrap_or_default() {
                "Escape" | "Enter" => self.close_sheet(),
                _ => return false,
            },
            ("body", "keydown") => return self.key(props, seat),
            ("side", "select") => {
                let selected = get(props, "selected").unwrap_or_default();
                self.performance.choose_at(selected.trim().parse().ok());
                self.draw();
            }
            ("side-menu", "change") => {
                self.performance
                    .choose(get(props, "value").unwrap_or_default());
                self.draw();
            }
            ("page-menu", "change") => {
                return self.act(get(props, "value").unwrap_or_default(), seat);
            }
            ("cpu-mode", "change") => {
                self.performance.each_core = get(props, "value") == Some("each");
                self.draw();
            }
            (id, "resize") => {
                let get = |name| number(props, name).unwrap_or(0.0);
                let size = Size {
                    width: get("width"),
                    height: get("height"),
                    scale: number(props, "scale").unwrap_or(2.0),
                };
                if !self.performance.resize(id, size) && !self.tasks.resize(id, size) {
                    return false;
                }
                self.draw();
            }
            ("find", "input") => {
                let value = get(props, "value").unwrap_or_default();
                value.clone_into(&mut self.query);
                self.arrange();
                self.draw();
            }
            ("popup", "close") => self.page(|page| page.remove("popup", "popup")),
            ("note", "close") => self.page(|page| page.remove("notification", "note")),
            _ => return self.part_event(kind, id, props, seat),
        }
        true
    }

    /// The same for those with more in their IDs
    /// Something in the sheet is set to another value.
    fn follow_setting(&mut self, key: &str, is_first: bool) {
        match key {
            "start" if is_first && !self.has_tab => {
                if let Some(tab) = Tab::parse(self.settings.get(key)) {
                    self.go(tab);
                }
            }
            "every" => {
                let seconds = self.settings.number(key).clamp(1.0, 60.0);
                let every = Duration::from_secs_f64(seconds);
                // If the thread is gone, there is nothing new from it.
                let _ = self.threads.sampler.send(Order::Every(every));
            }
            _ => {}
        }
    }

    fn part_event(&mut self, kind: &str, id: &str, props: &[Prop], seat: &str) -> bool {
        let Some((start, rest)) = id.split_once('-') else {
            return false;
        };
        match (start, kind) {
            ("do" | "menu" | "pop", "press" | "activate") => return self.act(rest, seat),
            ("opt", "change") => {
                let value = get(props, "value").unwrap_or_default();
                self.changed(rest, value);
            }
            ("hold" | "cancel" | "show", "press") => {
                let Some((task, event)) = self.tasks.press(id) else {
                    return false;
                };
                let next = self.next.entry(event).or_default();
                let seq = *next;
                *next += 1;
                let seat = (!seat.is_empty()).then(|| val("seat", seat));
                self.out
                    .batch(|em| em.event(event, seq, &task, seat.as_slice()));
                self.draw();
            }
            (_, "pointerdown") if rest == "around" => {
                if get(props, "button") != Some("2") || self.chosen.is_empty() {
                    return false;
                }
                let mut at = vec![
                    val("x", get(props, "client-x").unwrap_or("0")),
                    val("y", get(props, "client-y").unwrap_or("0")),
                ];
                at.extend((!seat.is_empty()).then(|| val("seat", seat)));
                self.page(|page| draw::popup(self, &at, page));
            }
            (_, "pointerdown") => {
                let at = rest.strip_prefix('t').and_then(|at| at.parse().ok());
                let is_first = matches!(get(props, "button"), None | Some("0"));
                return is_first && at.is_some_and(|at| self.turn(at, None));
            }
            _ => return false,
        }
        true
    }

    /// Returns whether to go on.
    fn command(&mut self, command: Command) -> bool {
        match command {
            Command::Response {
                kind, seq, props, ..
            } => self.answer(kind.as_str(), seq, &props),
            Command::Request { kind, seq, .. } => {
                let error = [val("error", "unhandled")];
                self.out.batch(|em| em.response(kind.as_str(), seq, &error));
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let handled = self.event(kind.as_str(), &id, &props);
                let handled = [val("handled", handled.to_string())];
                self.out.batch(|em| em.ack(kind.as_str(), seq, &handled));
                return self.is_open && !(kind.as_str() == "quit" && id == "main");
            }
            _ => {}
        }
        true
    }

    /// Returns whether to go on.
    fn commands(&mut self, commands: Vec<Command>, now: Instant) -> bool {
        if byo_kit::formats::is_new(&commands) {
            self.draw();
        }
        let is_object = |c: &&Command| {
            matches!(
                c,
                Command::Upsert { .. }
                    | Command::Patch { .. }
                    | Command::Destroy { .. }
                    | Command::Push { .. }
                    | Command::Pop
            )
        };
        let objects: Vec<_> = commands.iter().filter(is_object).cloned().collect();
        if !objects.is_empty() {
            self.tree.apply(&objects, str::to_owned, |_, _| ());
            self.learn_tasks(&objects, now);
            // What has windows changes often, so the list only follows with the next sample. It
            // can't wait for that at the start.
            if self.rows.is_empty() {
                self.arrange();
            }
            if self.rows.is_empty() || self.tab == Tab::Tasks || self.processes.is_empty() {
                self.draw();
            }
        }
        commands.into_iter().all(|c| self.command(c))
    }

    fn learn_tasks(&mut self, objects: &[Command], now: Instant) {
        for command in objects {
            if let Command::Upsert { kind, id, .. } | Command::Patch { kind, id, .. } = command
                && *kind == "task"
                && let Some(task) = self.tree.get(&id.to_string())
            {
                self.tasks.learn(task, now);
            }
        }
        let time = jiff::Zoned::now()
            .strftime(&byo_kit::formats::shown("%H:%M"))
            .to_string();
        self.tasks.forget(&self.tree, &time);
    }

    /// A second went by.
    fn tick(&mut self) {
        self.tasks.tick();
        if self.tab == Tab::Tasks && !self.is_minimized {
            self.draw();
        }
    }
}

enum Input {
    Commands(Vec<Command>),
    News(News),
    Gpus(Vec<Gpu>),
    Power(Power),
    /// Nobody says anything any more.
    End,
}

/// The page that someone wants to begin with
fn first_tab(mut arguments: impl Iterator<Item = String>) -> Option<Tab> {
    arguments.find_map(|a| Tab::parse(a.strip_prefix("--")?))
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = mpsc::channel();
    let (orders, taken) = mpsc::channel();
    let (gpu_orders, gpu_taken) = mpsc::channel();
    let (power_orders, power_taken) = mpsc::channel();
    let news = sender.clone();
    std::thread::spawn(move || sampler::run(&taken, |n| drop(news.send(Input::News(n)))));
    let news = sender.clone();
    std::thread::spawn(move || gpu::watch(&gpu_taken, |g| drop(news.send(Input::Gpus(g)))));
    let news = sender.clone();
    std::thread::spawn(move || power::watch(&power_taken, |p| drop(news.send(Input::Power(p)))));
    let threads = Threads {
        sampler: orders,
        gpus: gpu_orders,
        power: power_orders,
    };
    let stdout = Shared::new(io::stdout());
    let pictures = Pictures::new(stdout.clone());
    let mut manager = Manager::new(SharedOut::new(stdout), pictures, threads);
    let tab = first_tab(std::env::args().skip(1));
    manager.has_tab = tab.is_some();
    manager.open(tab.unwrap_or(Tab::Apps));
    if std::env::args().any(|a| a == "--settings") {
        manager.act("settings", "");
    }
    std::thread::spawn(move || {
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
        drop(sender.send(Input::End));
    });
    const SECOND: Duration = Duration::from_secs(1);
    let mut due = Instant::now() + SECOND;
    loop {
        let now = Instant::now();
        if manager.tasks.is_empty() {
            due = now + SECOND;
        } else if due <= now {
            manager.tick();
            // It doesn't catch up on what it has missed while the computer slept.
            due = now + SECOND;
        }
        let wait = match manager.tasks.is_empty() {
            true => Duration::from_secs(3600),
            false => due.saturating_duration_since(now),
        };
        match inputs.recv_timeout(wait) {
            Ok(Input::Commands(commands)) => {
                if !manager.commands(commands, Instant::now()) {
                    break;
                }
            }
            Ok(Input::News(news)) => manager.news(news),
            Ok(Input::Gpus(gpus)) => manager.learn_gpus(gpus),
            Ok(Input::Power(power)) => manager.performance.learn_power(power, Instant::now()),
            Err(RecvTimeoutError::Timeout) => {}
            Ok(Input::End) | Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

#[cfg(test)]
mod tests;
