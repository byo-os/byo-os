//! Shows the screens of other computers, and controls them. See `REMOTE-DESKTOP.md`.

mod ask;
mod computers;
mod devices;
mod draw;
mod fit;
mod linked;
mod ours;
mod pointers;
mod settings;
mod ssh;
mod thumb;
mod viewer;
mod vnc;

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use byo::{Command, Prop};
use byo_kit::alert::Answer;
use byo_kit::context;
use byo_kit::out::{Image, SharedOut, val};
use byo_kit::page::{Page, Parts};
use byo_kit::props::{get, has, number};
use byo_kit::settings::{Heard, Settings};
use byo_kit::tr;
use byo_peers::Asker;
use byo_remote::peers;

use crate::computers::{Computer, Computers, Kind};
use crate::devices::{Device, Devices};
use crate::thumb::Thumb;
use crate::viewer::{Env, News, Viewer, Way};

pub const APP: &str = "org.byo.RemoteDesktop";

/// More windows at once can only be a mistake.
const MOST_WINDOWS: usize = 20;

/// What `byo-remote-host` starts us with if another device shows its screen here
const INCOMING: &str = "byo-remote-desktop:incoming";

/// How long to wait for that screen without a window
const COMING: Duration = Duration::from_secs(10);
/// The same for a device whose screen this was opened for, as it may only just have allowed that
const PATIENCE: Duration = Duration::from_secs(10);

pub enum Input {
    Commands(Vec<Command>),
    /// For the window with this number, from its connection with that one
    News(u32, u32, News),
    /// The orchestrator has gone.
    Gone,
}

/// A computer that someone is adding or changing
pub struct Draft {
    /// What can't be wrong
    pub computer: Computer,
    /// What someone types
    pub name: String,
    pub address: String,
    pub port: String,
    pub problem: String,
    /// Addresses that it could be, and what else these are called
    pub known: Vec<(String, String)>,
}

pub struct App {
    env: Env,
    settings: Settings,
    folder: PathBuf,
    computers: Computers,
    devices: Devices,
    /// Those that can be reached now
    online: Vec<String>,
    /// The devices that requests to show our screen are about, by number
    asked: BTreeMap<u64, String>,
    last_asked: u64,
    /// Until when to wait for a screen that another device shows here
    coming: Option<Instant>,
    /// The device whose screen this was opened for, and until when to wait for it
    wanted: Option<(String, Instant)>,
    images: HashMap<String, Image>,
    windows: BTreeMap<u32, Viewer>,
    /// The number of the last window
    last: u32,
    is_open: bool,
    chosen: Option<String>,
    /// Which cards can be seen
    range: (usize, usize),
    draft: Option<Draft>,
    problem: String,
    drawn: Drawn,
    is_over: bool,
}

/// What is in each place of the first window
#[derive(Default)]
struct Drawn {
    bar: Parts,
    problems: Parts,
    grid: Vec<Prop>,
    items: Parts,
    empty: Parts,
    menus: Parts,
    sheet: Parts,
}

impl App {
    fn new(env: Env, folder: PathBuf) -> Self {
        env.out.batch(|em| {
            em.observe("clipboard")?;
            em.observe_many(&devices::TYPES)?;
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        let settings = Settings::new(
            byo_kit::here!(),
            settings::DOMAIN,
            APP,
            byo_kit::tr_later!("Remote Desktop"),
            &settings::CARDS,
        );
        byo_kit::formats::observe(&env.out);
        settings.start(&env.out);
        let computers = Computers::load(folder.join("computers.toml"));
        let problem = match computers.is_broken() {
            true => tr!(
                "The list of computers can’t be read because of a mistake in “{path}”.",
                path = folder.join("computers.toml").display()
            ),
            false => String::new(),
        };
        let mut app = Self {
            env,
            settings,
            folder,
            computers,
            devices: Devices::default(),
            online: Vec::new(),
            asked: BTreeMap::new(),
            last_asked: 0,
            coming: None,
            wanted: None,
            images: HashMap::new(),
            windows: BTreeMap::new(),
            last: 0,
            is_open: false,
            chosen: None,
            range: (0, 0),
            draft: None,
            problem,
            drawn: Drawn::default(),
            is_over: false,
        };
        let ids: Vec<_> = app.computers.all.iter().map(|c| c.id.clone()).collect();
        for id in ids {
            if let Some(thumb) = Thumb::load(&thumb::path(&app.folder, &id)) {
                app.set_image(&id, &thumb);
            }
        }
        app
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        let mut page = Page::new(());
        f(&mut page);
        page.send(&self.env.out);
    }

    /// What is in the list: the computers that people have added, and then their devices
    fn listed(&self) -> Vec<Computer> {
        let devices = self.devices.all();
        let devices = devices.iter().map(Device::computer);
        self.computers.all.iter().cloned().chain(devices).collect()
    }

    /// The one that is selected
    fn computer(&self) -> Option<Computer> {
        let id = self.chosen.as_deref()?;
        let device = || Some(self.devices.of_card(id)?.computer());
        self.computers.get(id).cloned().or_else(device)
    }

    /// The same if it is a linked device
    fn device(&self) -> Option<Device> {
        self.devices.of_card(self.chosen.as_deref()?)
    }

    /// Whether something from the menu makes sense with what is selected
    fn can_with(&self, device: Option<&Device>, name: &str) -> bool {
        match (name, device) {
            ("session", device) => device.is_some_and(|d| d.shell.is_some()),
            ("mirror", Some(d)) => d.is_mirror || self.can_show_on(d),
            ("extend", Some(d)) => d.is_extra || self.can_show_on(d),
            ("mirror" | "extend", None) => false,
            _ => true,
        }
    }

    fn can_show_on(&self, device: &Device) -> bool {
        device.has_display && device.is_online() && self.devices.host().is_some()
    }

    /// Whether there is a window with its screen
    fn is_open_now(&self, id: &str) -> bool {
        let mut windows = self.windows.values();
        windows.any(|w| w.computer.id == id && w.is_shown())
    }

    // -- The list -------------------------------------------------------------

    fn open(&mut self) {
        if self.is_open {
            return self.page(|page| page.message("activate", "w", &[]));
        }
        self.is_open = true;
        self.drawn = Drawn::default();
        self.page(draw::window);
        self.draw();
    }

    fn draw(&mut self) {
        if !self.is_open {
            return;
        }
        let mut page = Page::new(());
        draw::all(self, &mut page);
        if let Some(draft) = &self.draft {
            let parts = draw::draft(draft);
            self.drawn.sheet.update("sheet-body", parts, &mut page);
        }
        page.send(&self.env.out);
    }

    fn close(&mut self) {
        if !std::mem::take(&mut self.is_open) {
            return;
        }
        self.end_draft();
        self.settings.close(&self.env.out);
        self.page(|page| {
            page.remove("menu", "menu-bar");
            page.remove("app-window", "w");
        });
        self.end_if_idle();
    }

    fn end_if_idle(&mut self) {
        self.is_over |= !self.is_open && self.windows.is_empty() && self.wanted.is_none();
    }

    fn save(&mut self) {
        if let Err(e) = self.computers.save() {
            tracing::error!("can't save the list: {e}");
            self.problem = tr!("The list of computers couldn’t be saved.").to_owned();
        }
        self.draw();
    }

    fn set_image(&mut self, id: &str, thumb: &Thumb) {
        let mut out = self.env.out.lock();
        let image = out.upload(&thumb.picture());
        if let Some(old) = self.images.insert(id.to_owned(), image) {
            out.forget(old);
        }
    }

    /// Someone doesn't want to have a picture of it any more.
    fn forget_image(&mut self, id: &str) {
        if let Some(old) = self.images.remove(id) {
            self.env.out.lock().forget(old);
        }
        let path = thumb::path(&self.folder, id);
        match std::fs::remove_file(&path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => {
                tracing::warn!("can't remove {}: {e}", path.display());
            }
            _ => {}
        }
    }

    // -- Adding and changing --------------------------------------------------

    fn show_draft(&mut self, computer: Computer) {
        self.end_draft();
        let draft = Draft {
            name: computer.name.clone(),
            address: computer.address.clone(),
            port: computer.port.map_or(String::new(), |p| p.to_string()),
            problem: String::new(),
            known: self.known_addresses(),
            computer,
        };
        self.page(|page| draw::sheet(&draft, page));
        self.draft = Some(draft);
        self.draw();
        self.page(|page| page.focus("in-address", ""));
    }

    /// Those of computers in our list and in that of Remote Apps, which also has those of `~/.ssh/config`
    fn known_addresses(&self) -> Vec<(String, String)> {
        let own = self.computers.all.iter();
        let own = own.map(|c| (c.address.clone(), c.name.clone()));
        let mut known: Vec<(String, String)> = Vec::new();
        for (address, name) in own.chain(self.devices.addresses()) {
            if computers::is_address(&address) && !known.iter().any(|k| k.0 == address) {
                known.push((address, name));
            }
        }
        known
    }

    fn end_draft(&mut self) {
        if self.draft.take().is_some() {
            self.drawn.sheet.clear();
            self.page(|page| page.remove("app-window", "sheet"));
        }
    }

    fn save_draft(&mut self) {
        let Some(draft) = &mut self.draft else {
            return;
        };
        let checked = check(draft);
        match checked {
            Ok(computer) => {
                self.end_draft();
                let id = self.computers.put(computer);
                self.chosen = Some(id);
                self.save();
            }
            Err(problem) => {
                draft.problem = problem.to_owned();
                self.draw();
            }
        }
    }

    fn remove(&mut self) {
        let Some(id) = self.chosen.take() else {
            return;
        };
        self.computers.all.retain(|c| c.id != id);
        // Its card has to go before the picture in it.
        self.save();
        self.forget_image(&id);
    }

    // -- Screens --------------------------------------------------------------

    /// The selected one
    fn connect_chosen(&mut self) {
        let Some(computer) = self.computer() else {
            return;
        };
        let way = match self.device() {
            None => Way::Address,
            Some(device) if device.has_screen => Way::Linked {
                device: device.id,
                is_own: device.is_own,
            },
            Some(_) => return,
        };
        self.connect(computer, way);
    }

    /// Show the screen of a device, for another program. It may only just have allowed that.
    fn open_address(&mut self, url: &str) {
        match byo_kit::linked::of_address(url) {
            Some(device) => {
                self.wanted = Some((device.to_owned(), Instant::now() + PATIENCE));
                self.show_wanted();
            }
            None => self.open(),
        }
    }

    fn show_wanted(&mut self) {
        let device = |(id, _): &(String, Instant)| self.devices.get(id).filter(|d| d.has_screen);
        let Some(device) = self.wanted.as_ref().and_then(device) else {
            return;
        };
        self.wanted = None;
        let computer = device.computer();
        self.chosen = Some(computer.id.clone());
        let way = Way::Linked {
            device: device.id,
            is_own: device.is_own,
        };
        self.connect(computer, way);
    }

    /// It didn't come.
    fn give_up(&mut self, id: &str) {
        let device = self.devices.get(id);
        self.problem = match &device {
            Some(device) => {
                let name = byo_kit::page::cut(&device.name, 60);
                tr!("“{name}” doesn’t let you see its screen.", name)
            }
            None => tr!("The device can’t be reached.").to_owned(),
        };
        self.chosen = device.map(|d| d.computer().id);
        self.open();
        self.draw();
    }

    /// A desktop of one's own on the selected device
    fn open_session(&mut self) {
        let Some((device, shell)) = self.device().and_then(|d| Some((d.computer(), d.shell?)))
        else {
            return;
        };
        let session = Computer {
            // It has a window of its own, next to that with the screen.
            id: format!("session-{}", device.id),
            kind: Kind::Session,
            ..device
        };
        self.connect(session, Way::Shell(shell));
    }

    /// Show a screen of this computer on the selected device, or stop that.
    fn show_there(&mut self, is_extra: bool) {
        let Some((device, host)) = self.device().zip(self.devices.host()) else {
            return;
        };
        let is_on = if is_extra {
            device.is_extra
        } else {
            device.is_mirror
        };
        if !is_on && !self.can_show_on(&device) {
            return;
        }
        let mode = if is_extra { "extend" } else { "mirror" };
        let mut props = vec![val("to", device.id)];
        props.extend((!is_on).then(|| val("mode", mode)));
        let kind = if is_on { "hide" } else { "show" };
        self.last_asked += 1;
        let seq = self.last_asked;
        self.env.out.batch(|em| em.request(kind, seq, host, &props));
        self.asked.insert(seq, device.name);
    }

    /// Another device wants to have its screen here.
    fn come(&mut self, id: &str) {
        let Some(new) = self.devices.incoming(id) else {
            return;
        };
        self.coming = None;
        let way = Way::Here {
            device: new.device.clone(),
            path: new.path,
            is_extra: new.is_extra,
        };
        let is_it =
            |w: &&mut Viewer| matches!(&w.way, Way::Here { device, .. } if *device == new.device);
        if let Some(window) = self.windows.values_mut().find(is_it) {
            return window.come_back(way, &self.env);
        }
        let computer = Computer {
            id: format!("from-{}", new.device),
            name: match new.name.trim() {
                "" => tr!("Another device").to_owned(),
                name => name.to_owned(),
            },
            kind: Kind::Share,
            ..Computer::default()
        };
        self.connect(computer, way);
        let window = format!("w{}", self.last);
        self.page(|page| page.toggle_full(&window, false));
    }

    fn connect(&mut self, computer: Computer, way: Way) {
        let known = self
            .windows
            .iter()
            .find(|(_, w)| w.computer.id == computer.id);
        if let Some((n, _)) = known {
            let window = format!("w{n}");
            return self.page(|page| page.message("activate", &window, &[]));
        }
        if self.windows.len() >= MOST_WINDOWS {
            self.problem =
                tr!("Too many screens are open. Close one to connect to another computer.")
                    .to_owned();
            return self.draw();
        }
        self.last += 1;
        let mut viewer = Viewer::new(self.last, computer, way, &self.env);
        self.page(|page| draw::screen(&viewer, page));
        viewer.draw(&self.env);
        // It connects once it knows how large it is.
        self.windows.insert(self.last, viewer);
    }

    fn close_screen(&mut self, n: u32) {
        let Some(mut viewer) = self.windows.remove(&n) else {
            return;
        };
        let last = viewer.finish(&self.env);
        self.page(|page| {
            page.remove("menu", &format!("menus{n}"));
            page.remove("app-window", &format!("w{n}"));
        });
        let id = viewer.computer.id.as_str();
        // It may have been removed from the list in the meantime.
        let is_wanted = self.settings.is("screens")
            && (self.computers.get(id).is_some() || self.devices.of_card(id).is_some());
        if let Some(thumb) = last.filter(|_| is_wanted) {
            if let Err(e) = thumb.save(&thumb::path(&self.folder, id)) {
                tracing::warn!("can't save what the screen looked like: {e}");
            }
            self.set_image(id, &thumb);
        }
        self.draw();
        self.end_if_idle();
    }

    fn quit(&mut self) {
        let all: Vec<u32> = self.windows.keys().copied().collect();
        all.into_iter().for_each(|n| self.close_screen(n));
        self.close();
        self.is_over = true;
    }

    fn news(&mut self, n: u32, epoch: u32, news: News) {
        let Some(viewer) = self.windows.get_mut(&n) else {
            return;
        };
        let was_shown = viewer.is_shown();
        viewer.news(epoch, news, &self.env);
        if viewer.is_over {
            self.close_screen(n);
        } else if viewer.is_shown() != was_shown {
            self.draw();
        }
    }

    // -- What people do -------------------------------------------------------

    /// Something from the menu or a button of the first window. Returns whether there was something to do.
    fn act(&mut self, name: &str, seat: &str) -> bool {
        let device = self.device();
        if !self.can_with(device.as_ref(), name) {
            return false;
        }
        // Devices are there by themselves.
        let saved = self.computer().filter(|_| device.is_none());
        match (name, saved) {
            ("add", _) => self.show_draft(Computer::default()),
            ("settings", _) => self.settings.show(seat, &self.env.out),
            ("close", _) => self.close(),
            ("hide-problem", _) => {
                self.problem.clear();
                self.draw();
            }
            ("open", _) if self.chosen.is_some() => self.connect_chosen(),
            ("session", _) => self.open_session(),
            ("mirror", _) => self.show_there(false),
            ("extend", _) => self.show_there(true),
            ("edit", Some(one)) => self.show_draft(one),
            ("duplicate", Some(one)) => {
                let copy = Computer {
                    id: String::new(),
                    ..one
                };
                self.show_draft(copy);
            }
            ("remove", Some(one)) => self.page(|page| draw::remove(one.title(), page)),
            _ => return false,
        }
        true
    }

    fn key(&mut self, props: &[Prop], seat: &str) -> bool {
        if let Some(name) = byo_kit::menus::pressed(&draw::MENUS, props) {
            return self.act(name, seat);
        }
        match get(props, "key") {
            Some("Delete" | "Backspace") => self.act("remove", seat),
            Some("Enter") => self.act("open", seat),
            _ => false,
        }
    }

    fn changed(&mut self, key: &str) {
        match key {
            "clipboard" => self.env.has_clipboard = self.settings.is("clipboard"),
            "screens" if !self.settings.is("screens") => {
                // Also of devices that aren't there now
                let all: Vec<_> = self.images.keys().cloned().collect();
                all.iter().for_each(|id| self.forget_image(id));
                self.draw();
            }
            _ => {}
        }
    }

    /// Something in the sheet. Returns whether it was handled.
    fn sheet_event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let value = get(props, "value").unwrap_or_default();
        let is_on = match get(props, "checked") {
            Some(checked) => checked == "true",
            None => has(props, "checked"),
        };
        match (id, kind) {
            ("sheet", "configure") => return self.configure(id, props),
            ("sheet", "close") | ("sheet-cancel", "press") => {
                self.end_draft();
                return true;
            }
            ("sheet-save", "press") => {
                self.save_draft();
                return true;
            }
            ("sheet-body", "keydown") => {
                match get(props, "key") {
                    Some("Escape") => self.end_draft(),
                    Some("Enter") => self.save_draft(),
                    _ => return false,
                }
                return true;
            }
            _ => {}
        }
        let Some(draft) = &mut self.draft else {
            return false;
        };
        match (id, kind) {
            ("in-name", "input") => value.clone_into(&mut draft.name),
            ("in-address", "input" | "change") => value.clone_into(&mut draft.address),
            ("in-port", "input") => value.clone_into(&mut draft.port),
            ("in-kind", "change") => {
                draft.computer.kind = Kind::from_name(value);
                // It is another one now.
                draft.port.clear();
                self.draw();
            }
            ("in-ssh", "change") => draft.computer.ssh = is_on,
            ("in-view-only", "change") => draft.computer.view_only = is_on,
            _ => return false,
        }
        true
    }

    fn configure(&self, id: &str, props: &[Prop]) -> bool {
        self.page(|page| page.resize(id, props));
        true
    }

    // -- Commands -------------------------------------------------------------

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        match self.settings.event(kind, id, props, &self.env.out) {
            Heard::Nothing => {}
            Heard::Window => return true,
            Heard::Changed { key, .. } => {
                self.changed(key);
                return true;
            }
        }
        match (id, kind) {
            (_, "ping") => {}
            ("main", "activate") => self.open(),
            // Screens that others want to show here are objects that we hear about anyway.
            ("main", "open") => {
                if let Some(url) = get(props, "url") {
                    self.open_address(url);
                }
            }
            ("main", "action") => {
                self.open();
                return self.act("settings", seat);
            }
            ("main", "quit") => self.quit(),
            ("w", "close") => self.close(),
            ("w", "configure") => return self.configure(id, props),
            ("w", "activate") => self.page(|page| page.focus("grid", seat)),
            ("body", "keydown") => return self.key(props, seat),
            ("grid", "range") => {
                let at = |name| number(props, name).unwrap_or(0.0) as usize;
                self.range = (at("first"), at("last") + 1);
                self.draw();
            }
            ("grid", "select") => {
                let at = get(props, "selected").and_then(|s| s.trim().parse::<usize>().ok());
                self.chosen = at.and_then(|i| Some(self.listed().get(i)?.id.clone()));
                self.draw();
            }
            ("grid", "open") => return self.act("open", seat),
            ("around", "pointerdown") => {
                if self.computer().is_none() || !context::is_wanted(props, "item-") {
                    return false;
                }
                if let Some(device) = self.device() {
                    let can = |name| self.can_with(Some(&device), name);
                    let label = |is_on, stop, start| if is_on { stop } else { start };
                    let items = [
                        ("open", tr!("Connect"), device.has_screen),
                        ("session", tr!("Open Separate Session"), can("session")),
                        ("-", "", true),
                        (
                            "mirror",
                            label(
                                device.is_mirror,
                                tr!("Stop Showing My Screen There"),
                                tr!("Show My Screen There"),
                            ),
                            can("mirror"),
                        ),
                        (
                            "extend",
                            label(
                                device.is_extra,
                                tr!("Stop Using as Second Display"),
                                tr!("Use as Second Display"),
                            ),
                            can("extend"),
                        ),
                    ];
                    self.page(|page| context::open("popup", props, &items, page));
                    return true;
                }
                let items = [
                    ("open", tr!("Connect"), true),
                    ("-", "", true),
                    ("edit", tr!("Edit…"), true),
                    ("duplicate", tr!("Duplicate"), true),
                    ("-", "", true),
                    ("remove", tr!("Remove…"), true),
                ];
                self.page(|page| context::open("popup", props, &items, page));
            }
            ("popup", "close") => self.page(|page| page.remove("popup", "popup")),
            ("empty-add", "press") => return self.act("add", seat),
            ("remove", "press") => {
                self.page(|page| page.remove("alert", "remove"));
                if Answer::of(props).button == "remove" {
                    self.remove();
                }
            }
            _ => return self.other_event(kind, id, props),
        }
        true
    }

    fn other_event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        if id.starts_with("sheet") || id.starts_with("in-") {
            return self.sheet_event(kind, id, props);
        }
        let Some((start, n, name)) = split(id) else {
            let name = ["do-", "menu-", "pop-"]
                .iter()
                .find_map(|s| id.strip_prefix(s));
            return match name {
                Some(name) if matches!(kind, "press" | "activate") => self.act(name, seat),
                _ => false,
            };
        };
        let does_something = matches!(kind, "press" | "activate");
        if matches!((start, kind), ("w", "close")) || (does_something && name == "close") {
            self.close_screen(n);
            return true;
        }
        let Some(viewer) = self.windows.get_mut(&n) else {
            return false;
        };
        let was_shown = viewer.is_shown();
        let is_handled = match name {
            "" => viewer.event(kind, start, props, &self.env),
            name if does_something => viewer.act(name, seat, &self.env),
            _ => false,
        };
        if viewer.is_shown() != was_shown {
            self.draw();
        }
        is_handled
    }

    /// Something about linked devices is new.
    fn devices_changed(&mut self, command: &Command) {
        if let Command::Upsert { kind, id, .. } = command
            && kind == "incoming-screen"
        {
            self.come(id);
        }
        let all = self.devices.all();
        let online = all.into_iter().filter(Device::is_online).map(|d| d.id);
        let online: Vec<String> = online.collect();
        for viewer in self.windows.values_mut() {
            for device in online.iter().filter(|d| !self.online.contains(d)) {
                viewer.is_back(device);
            }
            if let Way::Shell(shell) = &viewer.way {
                let note = self.devices.note(shell);
                viewer.noted(&note, &self.env);
            }
        }
        self.online = online;
        self.show_wanted();
        self.draw();
    }

    /// An answer. Those about clipboards are for the windows.
    fn answered(&mut self, kind: &str, seq: u64, props: &[Prop]) {
        match kind {
            "reach" => {
                let mut windows = self.windows.values_mut();
                windows.any(|w| w.reached(seq, props, &self.env));
            }
            "show" | "hide" => {
                let Some(name) = self.asked.remove(&seq) else {
                    return;
                };
                if get(props, "error").is_some() {
                    let name = byo_kit::page::cut(&name, 60);
                    self.problem = tr!("This screen can’t be shown on “{name}”.", name);
                    self.draw();
                }
            }
            _ => {}
        }
    }

    fn command(&mut self, command: &Command) {
        if self.devices.hear(command) {
            return self.devices_changed(command);
        }
        let mut is_ours = false;
        for viewer in self.windows.values_mut() {
            is_ours |= viewer.command(command, &self.env);
        }
        match command {
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let is_handled = self.event(kind.as_str(), id, props);
                let answer = [val("handled", is_handled.to_string())];
                self.env
                    .out
                    .batch(|em| em.ack(kind.as_str(), *seq, &answer));
            }
            Command::Response {
                kind, seq, props, ..
            } => self.answered(kind.as_str(), *seq, props),
            Command::Request { kind, seq, .. } if !is_ours => {
                let answer = [val("error", "unhandled")];
                self.env
                    .out
                    .batch(|em| em.response(kind.as_str(), *seq, &answer));
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } if kind.as_str() == "release" => {
                let id = target.rsplit(':').next().unwrap_or_default();
                if let Some(("pixels", n, number)) = split(id)
                    && let (Some(viewer), Ok(number)) = (self.windows.get_mut(&n), number.parse())
                {
                    viewer.released(number, props, &self.env);
                }
            }
            _ => {}
        }
    }

    /// When there is something to do next
    fn wait(&self, now: Instant) -> Duration {
        let next = self.windows.values().filter_map(Viewer::wait);
        let wanted = self.wanted.as_ref().map(|(_, until)| *until);
        let next = next.chain(self.coming).chain(wanted).min();
        next.map_or(Duration::from_secs(3600), |t| {
            t.saturating_duration_since(now)
        })
    }

    fn tick(&mut self) {
        let now = Instant::now();
        for viewer in self.windows.values_mut() {
            viewer.tick(now, &self.env);
        }
        let over = self.windows.values().filter(|w| w.is_over).map(|w| w.n);
        let over: Vec<u32> = over.collect();
        over.into_iter().for_each(|n| self.close_screen(n));
        if let Some((id, _)) = self.wanted.take_if(|(_, until)| *until <= now) {
            self.give_up(&id);
        }
        if self.coming.take_if(|t| *t <= now).is_some() {
            self.end_if_idle();
        }
    }

    fn input(&mut self, input: Input) {
        match input {
            Input::Commands(commands) => {
                if byo_kit::formats::is_new(&commands) {
                    self.draw();
                    for viewer in self.windows.values_mut() {
                        viewer.draw(&self.env);
                    }
                }
                commands.iter().for_each(|c| self.command(c));
            }
            Input::News(n, epoch, news) => self.news(n, epoch, news),
            Input::Gone => self.quit(),
        }
    }
}

/// The parts of names such as `screen3` and `do3-fit`, with the number of the window
fn split(id: &str) -> Option<(&str, u32, &str)> {
    let start = id.find(|c: char| c.is_ascii_digit())?;
    let (name, rest) = id.split_at(start);
    let (n, rest) = rest.split_once('-').unwrap_or((rest, ""));
    Some((name, n.parse().ok()?, rest))
}

/// What someone has entered, if it makes sense
fn check(draft: &Draft) -> Result<Computer, &'static str> {
    let address = draft.address.trim();
    if address.is_empty() {
        return Err(tr!("Enter the address of the computer"));
    }
    if !computers::is_address(address) {
        return Err(tr!(
            "The address can’t contain spaces or special characters"
        ));
    }
    Ok(Computer {
        name: byo_kit::out::clean(draft.name.trim(), 100),
        address: address.to_owned(),
        port: computers::port(&draft.port)?,
        ..draft.computer.clone()
    })
}

/// What this computer is called
fn own_name() -> String {
    let mut command = std::process::Command::new("hostname");
    let name = byo_kit::programs::ask(&mut command, Duration::from_secs(5)).unwrap_or_default();
    let name = name.trim().trim_end_matches(".local");
    let person = std::env::var("USER").unwrap_or_default();
    match (person.as_str(), name) {
        ("", "") => String::new(),
        ("", name) => name.to_owned(),
        (person, "") => person.to_owned(),
        (person, name) => tr!("{person} on {computer}", person, computer = name),
    }
}

fn run() -> io::Result<()> {
    let (sender, inputs) = mpsc::channel();
    let out = SharedOut::new(io::stdout());
    let asker = peers::asker(out.clone());
    let env = Env {
        out,
        asker: asker.clone(),
        sender: sender.clone(),
        folder: ask::folder()?,
        client: std::env::var("BYO_CLIENT").unwrap_or_else(|_| "remote-desktop".to_owned()),
        name: own_name(),
        has_clipboard: true,
    };
    let folder = env.folder.clone();
    read(sender, asker);
    let mut app = App::new(env, computers::folder());
    match std::env::args().nth(1).as_deref() {
        // Nobody here has asked for the list.
        Some(INCOMING) => app.coming = Some(Instant::now() + COMING),
        Some("--settings") => {
            app.open();
            app.act("settings", "");
        }
        Some(url) => app.open_address(url),
        None => app.open(),
    }
    while !app.is_over {
        match inputs.recv_timeout(app.wait(Instant::now())) {
            Ok(input) => app.input(input),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        app.tick();
    }
    std::fs::remove_dir_all(folder)
}

fn read(sender: Sender<Input>, asker: Asker) {
    std::thread::spawn(move || {
        byo_kit::input::read(|mut commands| {
            // Threads wait for these.
            commands.retain(|c| !asker.hear(c));
            let _ = sender.send(Input::Commands(commands));
        });
        let _ = sender.send(Input::Gone);
    });
}

fn main() -> ExitCode {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    // `ssh` has started us, as it has a question.
    if let Some(door) = std::env::var_os(ask::DOOR) {
        let text = std::env::args().nth(1).unwrap_or_default();
        return ask::run(Path::new(&door), &text);
    }
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!("{e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests;
