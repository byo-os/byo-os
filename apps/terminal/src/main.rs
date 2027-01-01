//! Terminals, in windows with tabs.
//!
//! What programs in them write can be anything, also commands of the protocol. None of it ever
//! gets to stdout as it is: it is the data of `?write` requests, which only the emulator reads.
//! See `system/compositor/TERMINAL.md`.

mod keys;
mod pty;
mod remote;
mod settings;
mod touch;

use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use byo::protocol::RequestKind;
use byo::{Command, Prop};
use byo_kit::alert::{Alert, Answer};
use byo_kit::keys::KeyStyle;
use byo_kit::linked::{self, Linked};
use byo_kit::out::{SharedOut, clean, flag, val};
use byo_kit::page::{Page, cut, flag_if};
use byo_kit::props::{get, has, number};
use byo_kit::settings::{Heard, Settings};
use byo_kit::{device, share, uri};
use byo_kit::{formats, tr, tr_later, tr_now, trc_later, trn};

use keys::{Modes, Mods, Mouse, Press};
use pty::{Console, Output, Program, Pty, Size};
use remote::{Stage, There};

/// Has the consoles of others.
const SESSION: &str = "orchestrator:session";

const APP: &str = "org.byo.Terminal";
const SIZE: (f64, f64) = (724.0, 440.0);
const FONT_SIZE: f64 = 14.0;

/// Between the edge of the window and the cells, as `p-2`
const PADDING: f64 = 8.0;

/// One step of a wheel
const STEP: f32 = 20.0;

/// More than this isn't pasted.
const MAX_PASTE: u64 = 16 * 1024 * 1024;

/// The files that were copied, or addresses of something else
const LIST: &str = "text/uri-list";

const TEXT: &str = "text/plain;charset=utf-8,text/plain";

/// How long to wait for the settings before the first window
const PATIENCE: Duration = Duration::from_millis(100);

/// A command that ends sooner than this didn't work.
const TOO_SOON: Duration = Duration::from_secs(1);

/// The menu bar: a name, a label, and keys on a Mac and elsewhere, where Ctrl is for programs.
/// "Ctrl" is ⌘ on a Mac.
type Item = (&'static str, &'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "", "");
/// What is selected, which only the compositor knows
const SHARE: Item = ("share", tr_later!("Share Selection…"), "", "");
const MENUS: [(&str, &[Item]); 4] = [
    (
        trc_later!("menu", "Shell"),
        &[
            ("window", tr_later!("New Window"), "Ctrl+N", "Ctrl+Shift+N"),
            ("tab", tr_later!("New Tab"), "Ctrl+T", "Ctrl+Shift+T"),
            LINE,
            SHARE,
            ("secure", tr_later!("Secure Keyboard Entry"), "", ""),
            LINE,
            ("settings", tr_later!("Settings…"), "Ctrl+,", "Ctrl+,"),
            ("close", tr_later!("Close"), "Ctrl+W", "Ctrl+Shift+W"),
        ],
    ),
    (
        trc_later!("menu", "Edit"),
        &[
            ("copy", tr_later!("Copy"), "Ctrl+C", "Ctrl+Shift+C"),
            ("paste", tr_later!("Paste"), "Ctrl+V", "Ctrl+Shift+V"),
            ("all", tr_later!("Select All"), "Ctrl+A", "Ctrl+Shift+A"),
            LINE,
            ("clear", tr_later!("Clear"), "Ctrl+K", "Ctrl+Shift+K"),
        ],
    ),
    (
        trc_later!("menu", "View"),
        &[
            ("larger", tr_later!("Bigger"), "Ctrl++", "Ctrl++"),
            ("smaller", tr_later!("Smaller"), "Ctrl+-", "Ctrl+-"),
            ("normal", tr_later!("Default Size"), "Ctrl+0", "Ctrl+0"),
        ],
    ),
    (
        trc_later!("menu", "Window"),
        &[
            (
                "previous",
                tr_later!("Show Previous Tab"),
                "Ctrl+Shift+[",
                "Ctrl+PageUp",
            ),
            (
                "next",
                tr_later!("Show Next Tab"),
                "Ctrl+Shift+]",
                "Ctrl+PageDown",
            ),
            // It would be a signal for the program otherwise.
            (
                "tabs",
                tr_later!("Show All Tabs"),
                "Ctrl+Shift+\\",
                "Ctrl+Shift+\\",
            ),
        ],
    ),
];

/// Which item of the menu bar these keys are for
fn shortcut(key: &str, mods: Mods, style: KeyStyle) -> Option<&'static str> {
    let is_mac = style == KeyStyle::Mac;
    let main = if is_mac { mods.meta } else { mods.ctrl };
    let other = if is_mac { mods.ctrl } else { mods.meta };
    if !main || other || mods.alt {
        return None;
    }
    // What is on a key together with Shift depends on the keyboard.
    let key = match key {
        "=" => "+",
        "{" => "[",
        "}" => "]",
        "|" => "\\",
        key => key,
    };
    let mut items = MENUS.iter().flat_map(|(_, items)| *items);
    let item = items.find(|(_, _, mac, pc)| {
        let keys = if is_mac { mac } else { pc };
        let shift = keys.contains("Shift+");
        let name = keys.strip_prefix("Ctrl+").unwrap_or_default();
        let name = name.strip_prefix("Shift+").unwrap_or(name);
        name.eq_ignore_ascii_case(key) && (shift == mods.shift || name == "+")
    });
    item.map(|(name, ..)| *name)
}

enum Input {
    Commands(Vec<Command>),
    Output(u64, Output),
    End,
}

/// What an answer is for
enum Asked {
    /// How much was written for which terminal
    Write(u64, usize),
    /// Copy what is selected, or only offer it for the middle button.
    Copy {
        seat: String,
        is_primary: bool,
    },
    /// Share what is selected, in this window.
    Share {
        window: u64,
        seat: String,
    },
    Paste(u64, Source),
    /// What was written to the console that a terminal shows
    Output(u64),
    /// How to get to the device that a terminal is for
    Reach(u64),
}

/// What to paste, or what was dropped
#[derive(Clone)]
struct Source {
    id: String,
    /// It has a list of files, or only text.
    has_list: bool,
    is_drag: bool,
}

struct Clip {
    id: String,
    has_list: bool,
    /// If it is ours
    text: Option<String>,
}

/// A tab, with what runs in it. All of it goes with it to other windows.
struct Session {
    window: u64,
    program: Program,
    /// If it is for a shell on another device
    stage: Stage,
    pty: Option<Pty>,
    started: Instant,
    /// How much of a console is here
    next: String,
    /// One can't type into that console.
    is_read_only: bool,
    /// It ended, but there is something to read about that.
    has_ended: bool,
    title: String,
    modes: Modes,
    size: Option<Size>,
    cell: (f64, f64),
    is_focused: bool,
    /// Nobody else should see what is typed.
    is_secret: bool,
    /// Someone looks at what was before.
    is_scrolled: bool,
    is_selecting: bool,
    /// There is a `task` for how far the program is.
    has_task: bool,
    /// The last press, to see whether the next is a double click, and which one it is
    click: Option<(Instant, (u16, u16), u8)>,
    /// What the program knows of the mouse
    held: Option<u8>,
    cell_of_mouse: (u16, u16),
    wheel: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Close {
    Tab(u64),
    Window,
    Everything,
}

struct Window {
    tabs: Vec<u64>,
    active: u64,
    size: (f64, f64),
    /// It has the toolbar and the keys that windows have on a phone.
    is_phone: bool,
    /// It shows the consoles of other apps, and isn't in lists of windows.
    is_for_consoles: bool,
    /// All tabs are shown at once, and a field to search them has the focus.
    has_overview: bool,
    /// Ctrl was pressed in the row of keys, and is for the next one.
    has_control: bool,
    /// What to close if someone says so
    asking: Option<Close>,
}

impl Window {
    /// All that the control for the tabs has to know
    fn props(&self, n: u64) -> [Prop; 9] {
        let order: Vec<String> = self.tabs.iter().map(|t| format!("tab{n}-{t}")).collect();
        // Consoles don't belong between what someone works with.
        let group = if self.is_for_consoles { "consoles" } else { "" };
        [
            val("class", "w-full flex-1 min-h-0"),
            val("active", format!("tab{n}-{}", self.active)),
            val("order", order.join(" ")),
            val("window", format!("w{n}")),
            val("group", group),
            val("variant", "bubble"),
            flag("new"),
            flag("overview"),
            flag("detachable"),
        ]
    }

    /// Without a tab, the one after it is the active one, or the last one.
    fn take(&mut self, id: u64) {
        let Some(at) = self.tabs.iter().position(|t| *t == id) else {
            return;
        };
        self.tabs.remove(at);
        if self.active == id
            && let Some(next) = self.tabs.get(at).or(self.tabs.last())
        {
            self.active = *next;
        }
    }
}

impl Session {
    /// One sees which are on another device.
    fn icon(&self) -> Prop {
        let there = self.program.there.as_ref();
        val(
            "icon",
            there.map_or("sf:terminal fd:utilities-terminal", |t| t.icon),
        )
    }

    /// Put it into its window, also if it was in another one. What is in it stays as it is.
    fn draw(&self, id: u64, page: &mut Page) {
        let n = self.window;
        let label = [val("label", self.title.as_str()), self.icon()];
        let props = [
            // Always dark, whatever the tabs look like
            val(
                "class",
                "relative flex-1 min-h-0 w-full p-2 bg-zinc-950 rounded-b-concentric",
            ),
            val(
                "events",
                "keydown, textinput, composition, pointerdown, pointermove, pointerup, pointercancel, \
                 scroll, focus, blur, dragover",
            ),
            val("touch-action", "scroll"),
            val("cursor", "text"),
            flag("focusable"),
            flag("autofocus"),
        ];
        page.patch_with("tab-view", &format!("tabs{n}"), |page| {
            page.put_with("tab", &format!("tab{n}-{id}"), &label, |page| {
                page.put("view", &format!("term{id}"), &props);
            });
        });
    }
}

struct Terminal {
    out: SharedOut,
    settings: Settings,
    sender: Sender<Input>,
    client: String,
    sessions: HashMap<u64, Session>,
    /// The last one was in front last.
    windows: Vec<(u64, Window)>,
    next: u64,
    requests: u64,
    asked: HashMap<u64, Asked>,
    clips: HashMap<(String, bool), Clip>,
    linked: Linked,
    /// The IDs and names of devices that are in the menus
    devices: Vec<(String, String)>,
    style: KeyStyle,
    /// Someone wants everything that is typed to be secret.
    is_secure: bool,
    /// When to look whether a program asks for a password, and whether to do it once more. They
    /// say that just before or after they write something.
    check: Option<(Instant, bool)>,
    has_ended: bool,
    /// It was only started to show a console, or the settings.
    is_for_consoles: bool,
}

/// `own` is the shell that someone has set, or empty.
fn shell_name(program: &Program, own: &str) -> String {
    if let Some(console) = &program.console {
        let name = match console.name.as_str() {
            "" => console.process.rsplit(':').next().unwrap_or_default(),
            name => name,
        };
        return format!("{name} – Console");
    }
    if let Some(there) = &program.there {
        return there.name.clone();
    }
    let shell = match shell_words(own) {
        Some(words) => words[0].clone(),
        None => std::env::var("SHELL").unwrap_or_default(),
    };
    let name = program.command.first().unwrap_or(&shell);
    name.rsplit('/').next().unwrap_or_default().to_owned()
}

/// The shell that someone has set, if there is one. It can have arguments.
fn shell_words(own: &str) -> Option<Vec<String>> {
    shlex::split(own).filter(|words| !words.is_empty())
}

/// The numbers in the ID of a tab: that of the window, as it is another object in another window, and its own
fn split(id: &str) -> Option<(u64, u64)> {
    let id = id.rsplit(':').next()?.strip_prefix("tab")?;
    let (window, tab) = id.split_once('-')?;
    window.parse().ok().zip(tab.parse().ok())
}

/// What is over a terminal while nobody else gets what is typed
fn locked() -> String {
    format!("🔒 {}", tr!("Secure entry"))
}

impl Terminal {
    fn new(out: SharedOut, sender: Sender<Input>, client: String) -> Self {
        out.batch(|em| {
            em.observe_many(&["clipboard", "key-bindings", "appearance"])?;
            em.observe_many(&linked::OBSERVED)?;
            // There is only one of us, which is told when someone wants something of it.
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        let settings = Settings::new(
            byo_kit::here!(),
            settings::DOMAIN,
            APP,
            byo_kit::tr_later!("Terminal"),
            &settings::CARDS,
        );
        formats::observe(&out);
        settings.start(&out);
        Self {
            out,
            settings,
            sender,
            client,
            sessions: HashMap::new(),
            windows: Vec::new(),
            next: 0,
            requests: 0,
            asked: HashMap::new(),
            clips: HashMap::new(),
            linked: Linked::default(),
            devices: Vec::new(),
            style: KeyStyle::default(),
            is_secure: false,
            check: None,
            has_ended: false,
            is_for_consoles: false,
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    fn window(&mut self, id: u64) -> Option<&mut Window> {
        let found = self.windows.iter_mut().find(|(n, _)| *n == id);
        found.map(|(_, w)| w)
    }

    fn message(&self, kind: &str, id: u64, props: &[Prop]) {
        self.page(|page| page.message(kind, &format!("tty{id}"), props));
    }

    fn ask(&mut self, kind: &str, target: &str, props: &[Prop], what: Asked) {
        let seq = self.requests;
        self.requests += 1;
        self.asked.insert(seq, what);
        self.out.batch(|em| em.request(kind, seq, target, props));
    }

    /// Show something in a terminal. This is the only way for that.
    fn show(&mut self, id: u64, data: &[u8]) {
        let what = Asked::Write(id, data.len());
        let data = [val("data", BASE64.encode(data))];
        self.ask("write", &format!("tty{id}"), &data, what);
    }

    // Settings

    fn font_size(&self) -> f64 {
        self.settings.number("font-size").clamp(6.0, 48.0)
    }

    /// What all terminals look like
    fn style(&self) -> Vec<Prop> {
        let lines = self.settings.number("scrollback").max(0.0) as u32;
        let mut props = vec![
            val("font-size", self.font_size().to_string()),
            val("scrollback", lines.to_string()),
        ];
        // It is in quotes, as it can have a comma in it.
        let family = self.settings.get("font-family").replace('"', "");
        if !family.trim().is_empty() {
            props.push(val("font-family", format!("\"{family}\"")));
        }
        props
    }

    /// Change what all of them look like, also those that nobody sees now.
    fn show_look(&self) {
        let mut props = self.style();
        if !props.iter().any(|p| p.key() == "font-family") {
            props.push(Prop::remove("font-family"));
        }
        self.page(|page| {
            for id in self.sessions.keys() {
                page.patch("tty", &format!("tty{id}"), &props);
            }
        });
    }

    /// What people want new windows to have
    fn usual(&self) -> Program {
        Program {
            folder: self.settings.folder("folder"),
            ..Program::default()
        }
    }

    // Windows and tabs

    fn open_window(&mut self, program: Program) {
        self.is_for_consoles &= program.console.is_some();
        let size = self.windows.last().map_or(SIZE, |(_, w)| w.size);
        let n = self.add_window(program.console.is_some(), size, None);
        self.open_tab(n, program, "");
    }

    /// A window with a shell on another device
    fn open_there(&mut self, device: &str) {
        self.open_window(Program {
            there: Some(There::new(device, &self.linked)),
            ..Program::default()
        });
    }

    /// A window without tabs, for someone to put one into it
    fn add_window(
        &mut self,
        is_for_consoles: bool,
        size: (f64, f64),
        at: Option<(f64, f64)>,
    ) -> u64 {
        self.next += 1;
        let n = self.next;
        let mut props = vec![
            val("title", tr!("Terminal")),
            val("app-id", APP),
            val("zoom", "fill"),
            val("width", size.0.to_string()),
            val("height", size.1.to_string()),
            flag("keep-size"),
            val("min-width", "240"),
            val("min-height", "120"),
        ];
        if let Some((x, y)) = at {
            props.extend([val("x", x.to_string()), val("y", y.to_string())]);
        }
        // It belongs to another app.
        flag_if(&mut props, "unlisted", is_for_consoles);
        let window = Window {
            tabs: Vec::new(),
            active: 0,
            size,
            is_phone: device::is_phone(&format!("w{n}")),
            is_for_consoles,
            has_overview: false,
            has_control: false,
            asking: None,
        };
        self.page(|page| {
            page.put_with("app-window", &format!("w{n}"), &props, |page| {
                let class = "relative w-full h-full flex flex-col skin-window-content dir-auto rounded-b-concentric \
                             overflow-clip";
                page.view(&format!("body{n}"), class, |page| {
                    let class = "w-full flex-1 min-h-0 flex flex-col";
                    page.view(&format!("rest{n}"), class, |page| {
                        page.put_with("tab-view", &format!("tabs{n}"), &window.props(n), |_| ());
                    });
                });
            });
            if window.is_phone {
                touch::draw(n, true, page);
            }
        });
        self.windows.push((n, window));
        self.draw_menus(n);
        n
    }

    fn open_tab(&mut self, n: u64, program: Program, seat: &str) {
        self.next += 1;
        let id = self.next;
        let title = shell_name(&program, self.settings.get("shell"));
        let session = Session {
            window: n,
            program,
            stage: Stage::Off,
            pty: None,
            started: Instant::now(),
            next: "0".to_owned(),
            is_read_only: false,
            has_ended: false,
            title,
            modes: Modes::default(),
            size: None,
            cell: (1.0, 1.0),
            is_focused: false,
            is_secret: false,
            is_scrolled: false,
            is_selecting: false,
            has_task: false,
            click: None,
            held: None,
            cell_of_mouse: (0, 0),
            wheel: 0.0,
        };
        let mut tty = vec![
            flag("interactive"),
            val("class", "w-full h-full"),
            val("caret", "outline"),
        ];
        tty.extend(self.style());
        self.page(|page| {
            session.draw(id, page);
            page.patch_with("view", &format!("term{id}"), |page| {
                page.put("tty", &format!("tty{id}"), &tty);
                page.view(&format!("pre{id}"), "hidden", |page| {
                    page.text(&format!("pretext{id}"), "", "text-sm text-white");
                });
                page.view(&format!("lock{id}"), "hidden", |page| {
                    let class = "text-xs text-zinc-300";
                    page.text(&format!("locktext{id}"), &locked(), class);
                });
            });
            if let Some(console) = &session.program.console {
                // So that others know that it is shown
                let props = [val("process", &*console.process), val("app", &*console.app)];
                page.put("console", &format!("console{id}"), &props);
            }
        });
        self.sessions.insert(id, session);
        if let Some(window) = self.window(n) {
            let after = window.tabs.iter().position(|t| *t == window.active);
            window.tabs.insert(after.map_or(0, |i| i + 1), id);
        }
        self.show_lock(id);
        self.choose_tab(n, id, seat);
        // One can't work with it there. It gets the focus once that is closed.
        if self.window(n).is_some_and(|w| w.has_overview) {
            let closed = [val("open", "false")];
            self.page(|page| page.message("overview", &format!("tabs{n}"), &closed));
        }
    }

    fn choose_tab(&mut self, n: u64, id: u64, seat: &str) {
        let Some(window) = self.window(n) else {
            return;
        };
        window.active = id;
        let has_overview = window.has_overview;
        self.page(|page| {
            self.renew(n, page);
            if !has_overview {
                page.focus(&format!("term{id}"), seat);
            }
        });
    }

    /// Other tabs are in a window, or another one is shown.
    fn renew(&self, n: u64, page: &mut Page) {
        let Some((_, window)) = self.windows.iter().find(|(w, _)| *w == n) else {
            return;
        };
        page.patch("tab-view", &format!("tabs{n}"), &window.props(n));
        let title = self.sessions.get(&window.active).map(|s| s.title.as_str());
        let title = title.filter(|t| !t.is_empty()).unwrap_or(tr!("Terminal"));
        page.patch("app-window", &format!("w{n}"), &[val("title", title)]);
        if window.is_phone {
            page.patch("text", &format!("title{n}"), &[val("content", title)]);
        }
    }

    /// A tab goes to another window. What runs in it doesn't notice.
    fn move_tab(&mut self, id: u64, to: u64, index: usize, seat: &str) {
        let Some(from) = self.sessions.get(&id).map(|s| s.window) else {
            return;
        };
        if from == to || self.window(to).is_none() {
            return;
        }
        // It would close a tab that isn't there any more.
        if self.window(from).and_then(|w| w.asking) == Some(Close::Tab(id)) {
            self.answered(from, false, seat);
        }
        let is_empty = self.window(from).is_none_or(|w| {
            w.take(id);
            w.tabs.is_empty()
        });
        if let Some(window) = self.window(to) {
            window.tabs.insert(index.min(window.tabs.len()), id);
        }
        if let Some(session) = self.sessions.get_mut(&id) {
            session.window = to;
        }
        // It has to be somewhere else before the place where it was goes.
        self.page(|page| {
            self.sessions[&id].draw(id, page);
            if !is_empty {
                page.remove("tab", &format!("tab{from}-{id}"));
                self.renew(from, page);
            }
        });
        self.show_lock(id);
        if is_empty {
            self.close_now(from, Close::Window, seat);
        }
        self.choose_tab(to, id, seat);
    }

    /// A window of its own for a tab
    fn detach(&mut self, id: u64, at: Option<(f64, f64)>, seat: &str) {
        let Some(session) = self.sessions.get(&id) else {
            return;
        };
        let (from, is_console) = (session.window, session.program.console.is_some());
        // The only one has a window of its own already.
        let window = self.window(from).filter(|w| w.tabs.len() > 1);
        if let Some(size) = window.map(|w| w.size) {
            let n = self.add_window(is_console, size, at);
            self.move_tab(id, n, 0, seat);
        }
    }

    /// Returns whether it was handled.
    fn tab_event(&mut self, id: u64, kind: &str, props: &[Prop], seat: &str) -> bool {
        let Some(n) = self.sessions.get(&id).map(|s| s.window) else {
            return false;
        };
        match kind {
            "select" => self.choose_tab(n, id, seat),
            "close" => self.close(n, Close::Tab(id), seat),
            "move" => {
                let Some(index) = get(props, "index").and_then(|i| i.parse::<usize>().ok()) else {
                    return false;
                };
                if let Some(window) = self.window(n) {
                    window.tabs.retain(|t| *t != id);
                    window.tabs.insert(index.min(window.tabs.len()), id);
                }
                self.page(|page| self.renew(n, page));
            }
            "detach" => {
                let at = number(props, "x").zip(number(props, "y"));
                // The pointer is on the bar of the new window then.
                self.detach(id, at.map(|(x, y)| (x - 100.0, y - 20.0)), seat);
            }
            _ => return false,
        }
        true
    }

    fn draw_menus(&self, n: u64) {
        let bar = [val("window", format!("w{n}"))];
        self.page(|page| {
            page.put_with("menu", &format!("bar{n}"), &bar, |page| {
                for (title, items) in MENUS {
                    let id = format!("title{n}-{title}");
                    page.put_with(
                        "menu-item",
                        &id,
                        &byo_kit::bar::title(byo_kit::here!(), title),
                        |page| {
                            for (i, item) in items.iter().enumerate() {
                                self.draw_item(
                                    item,
                                    &format!("{n}-{title}-{i}"),
                                    &format!("do{n}"),
                                    page,
                                );
                                if item.0 == "window" {
                                    self.draw_devices(n, page);
                                }
                            }
                        },
                    );
                }
            });
        });
    }

    /// Windows on other devices, if there are any
    fn draw_devices(&self, n: u64, page: &mut Page) {
        if self.devices.is_empty() {
            return;
        }
        let props = [val("label", tr!("New Window On"))];
        page.put_with("menu-item", &format!("on{n}"), &props, |page| {
            for (id, name) in &self.devices {
                let props = [val("label", name.as_str())];
                page.put("menu-item", &format!("do{n}-on-{id}"), &props);
            }
        });
    }

    fn draw_item(&self, item: &Item, line: &str, prefix: &str, page: &mut Page) {
        let (name, label, mac, pc) = *item;
        if name == "-" {
            let props = [val("type", "separator")];
            return page.put("menu-item", &format!("line{line}"), &props);
        }
        let keys = if self.style == KeyStyle::Mac { mac } else { pc };
        let mut props = vec![val("label", tr_now!(label))];
        props.extend((!keys.is_empty()).then(|| val("shortcut", keys)));
        // What is standard in one menu isn't in another.
        props.extend(match name {
            "previous" => byo_kit::bar::standard("Window", "previous-tab"),
            "next" => byo_kit::bar::standard("Window", "next-tab"),
            "tabs" => byo_kit::bar::standard("Window", "all-tabs"),
            "all" => byo_kit::bar::standard("Edit", "select-all"),
            name => byo_kit::bar::standard("Edit", name),
        });
        if name == "secure" {
            props.push(val("type", "checkbox"));
            flag_if(&mut props, "checked", self.is_secure);
        }
        page.put("menu-item", &format!("{prefix}-{name}"), &props);
    }

    /// What runs in these tabs, besides their shells
    fn busy(&self, tabs: &[u64]) -> Vec<String> {
        let busy = tabs.iter().filter_map(|id| {
            let session = self.sessions.get(id).filter(|s| !s.has_ended)?;
            let pty = session.pty.as_ref()?;
            // Something that isn't a shell is always busy.
            let own =
                (!session.program.command.is_empty()).then(|| shell_name(&session.program, ""));
            pty.busy_with().or(own)
        });
        busy.collect()
    }

    /// Close something, or ask first.
    fn close(&mut self, n: u64, what: Close, seat: &str) {
        let tabs = match what {
            Close::Tab(id) => vec![id],
            Close::Window => self.window(n).map(|w| w.tabs.clone()).unwrap_or_default(),
            Close::Everything => self.sessions.keys().copied().collect(),
        };
        let mut busy = self.busy(&tabs);
        busy.sort();
        busy.dedup();
        if busy.is_empty() || !self.settings.is("confirm") {
            return self.close_now(n, what, seat);
        }
        let Some(window) = self.window(n) else {
            return;
        };
        let was_asking = window.asking.replace(what).is_some();
        let (title, text) = match &busy[..] {
            [one] => (
                tr!("Close while “{one}” is running?", one),
                tr!("Closing will quit this program.").into(),
            ),
            all => (
                trn!(
                    "Close while {count} program is running?",
                    "Close while {count} programs are running?",
                    all.len()
                ),
                tr!(
                    "Closing will quit these programs: {programs}",
                    programs = cut(&formats::list(all), 120)
                ),
            ),
        };
        self.page(|page| {
            let id = format!("ask{n}");
            if was_asking {
                page.remove("alert", &id);
            }
            Alert::new(&title)
                .text(&text)
                .danger("yes", tr!("Close"))
                .cancel()
                .with("app-id", APP)
                .with("seat", seat)
                .parent(&format!("w{n}"))
                .put(&id, page);
        });
    }

    fn answered(&mut self, n: u64, is_yes: bool, seat: &str) {
        let what = self.window(n).and_then(|w| w.asking.take());
        let Some(what) = what else {
            return;
        };
        self.page(|page| page.remove("alert", &format!("ask{n}")));
        if is_yes {
            return self.close_now(n, what, seat);
        }
        if let Some(active) = self.window(n).map(|w| w.active) {
            self.page(|page| page.focus(&format!("term{active}"), seat));
        }
    }

    fn close_now(&mut self, n: u64, what: Close, seat: &str) {
        match what {
            Close::Everything => self.has_ended = true,
            Close::Window => {
                // Its programs can end by themselves, too.
                if self.window(n).is_some_and(|w| w.asking.is_some()) {
                    self.page(|page| page.remove("alert", &format!("ask{n}")));
                }
                let gone = self.sessions.extract_if(|_, s| s.window == n);
                let gone: Vec<_> = gone.collect();
                for (id, session) in &gone {
                    self.hide_console(*id, session);
                }
                self.windows.retain(|(w, _)| *w != n);
                device::forget(&format!("w{n}"));
                self.page(|page| {
                    page.remove("menu", &format!("bar{n}"));
                    page.remove("app-window", &format!("w{n}"));
                });
                if self.windows.is_empty() {
                    self.settings.close(&self.out);
                    self.has_ended |= self.is_for_consoles;
                }
            }
            Close::Tab(id) => {
                let Some(window) = self.window(n) else {
                    return;
                };
                if !window.tabs.contains(&id) {
                    return;
                }
                if window.tabs.len() == 1 {
                    return self.close_now(n, Close::Window, seat);
                }
                window.take(id);
                let next = window.active;
                if let Some(session) = self.sessions.remove(&id) {
                    self.hide_console(id, &session);
                }
                self.page(|page| page.remove("tab", &format!("tab{n}-{id}")));
                self.choose_tab(n, next, seat);
            }
        }
    }

    // Consoles of other programs

    /// Whoever it belongs to goes on.
    fn hide_console(&self, id: u64, session: &Session) {
        if session.has_task {
            self.page(|page| page.remove("task", &format!("task{id}")));
        }
        if session.program.console.is_some() {
            self.page(|page| page.remove("console", &format!("console{id}")));
        }
    }

    /// Show a console, or hide it if it is there.
    fn toggle_console(&mut self, console: Console) {
        let mut sessions = self.sessions.iter();
        let is_it = |s: &Session| {
            (s.program.console.as_ref()).is_some_and(|c| c.process == console.process)
        };
        let found = sessions.find(|(_, s)| is_it(s) && !s.has_ended);
        match found.map(|(id, s)| (*id, s.window)) {
            Some((id, n)) => self.close_now(n, Close::Tab(id), ""),
            None => self.open_window(Program {
                console: Some(console),
                ..Program::default()
            }),
        }
    }

    fn ask_for_output(&mut self, id: u64) {
        // Two answers would both be drawn.
        if self
            .asked
            .values()
            .any(|a| matches!(a, Asked::Output(o) if *o == id))
        {
            return;
        }
        let Some(session) = self.sessions.get(&id) else {
            return;
        };
        if let Some(console) = &session.program.console {
            let props = [
                val("process", &*console.process),
                val("from", &*session.next),
            ];
            self.ask("output", SESSION, &props, Asked::Output(id));
        }
    }

    /// There is something new in a console.
    fn got_output(&mut self, id: u64, props: &[Prop]) {
        let Some(session) = self.sessions.get_mut(&id) else {
            return;
        };
        let is_new = !session.is_read_only && has(props, "read-only");
        session.is_read_only |= is_new;
        let mut data = get(props, "data").and_then(|d| BASE64.decode(d).ok());
        if let Some(data) = data.as_mut().filter(|_| is_new) {
            // One can't type there, so there is no caret.
            data.splice(..0, *b"\x1b[?25l");
        }
        if let (Some(data), Some(next)) = (data, get(props, "next")) {
            next.clone_into(&mut session.next);
            // It asks for more once this is on the screen.
            return self.show(id, &data);
        }
        session.has_ended = true;
        let n = session.window;
        let text = match (get(props, "ended"), get(props, "error")) {
            (Some("done"), _) => return self.close_now(n, Close::Tab(id), ""),
            (Some(how), _) => tr!(
                "Crashed: {reason}. Press any key to close.",
                reason = clean(how, 200)
            ),
            (None, error) => tr!(
                "No console available: {error}. Press any key to close.",
                error = error.unwrap_or("failed")
            ),
        };
        self.show(id, format!("\r\n[{text}]").as_bytes());
    }

    // Shells on other devices

    /// Something is new about devices, or the way to them.
    fn devices_changed(&mut self) {
        let all = remote::all(&self.linked).into_iter();
        let all: Vec<_> = all.map(|d| (d.id, d.name)).collect();
        if all != self.devices {
            let had_some = !std::mem::replace(&mut self.devices, all).is_empty();
            if had_some {
                self.page(|page| {
                    for (n, _) in &self.windows {
                        page.remove("menu-item", &format!("on{n}"));
                    }
                });
            }
            self.redraw_menus();
        }
        let ids: Vec<u64> = self.sessions.keys().copied().collect();
        for id in ids {
            self.renew_there(id);
            self.go_on(id);
        }
    }

    fn renew_there(&mut self, id: u64) {
        let Some(session) = self.sessions.get_mut(&id) else {
            return;
        };
        let Some(there) = &mut session.program.there else {
            return;
        };
        let old = there.name.clone();
        if !there.learn(&self.linked) {
            return;
        }
        if let Some(rest) = session.title.strip_prefix(&old) {
            session.title = format!("{}{rest}", there.name);
        }
        let props = [val("label", session.title.as_str()), session.icon()];
        let n = session.window;
        self.page(|page| {
            page.patch("tab", &format!("tab{n}-{id}"), &props);
            self.renew(n, page);
        });
    }

    /// Do what comes next, if it was only waited for something that is known now.
    fn go_on(&mut self, id: u64) {
        let Some(session) = self.sessions.get(&id) else {
            return;
        };
        let Some(there) = &session.program.there else {
            return;
        };
        let computer = self.linked.computer_of(&there.id);
        match session.stage {
            Stage::Added if computer.is_some() => self.reach(id),
            Stage::Reaching {
                seq,
                has_said: false,
            } if computer.as_ref().is_some_and(|c| c.is_asking) => {
                let device = self.linked.get(&there.id);
                let name = clean(&there.name, 200);
                // If nobody there is asked, it is `byo-devices` here that wants the passphrase.
                let text = match device.is_some_and(|d| d.has_granted(linked::SHELL)) {
                    true => tr!("Waiting for the passphrase…").to_owned(),
                    false => tr!(
                        "Waiting for “{name}”. Allow access on “{name}” to open a terminal.",
                        name
                    ),
                };
                let has_said = true;
                self.set_stage(id, Stage::Reaching { seq, has_said });
                self.show(id, format!("{text}\r\n").as_bytes());
            }
            _ => {}
        }
    }

    fn set_stage(&mut self, id: u64, stage: Stage) {
        if let Some(session) = self.sessions.get_mut(&id) {
            session.stage = stage;
        }
    }

    /// Someone wants a shell on the device of a terminal.
    fn connect(&mut self, id: u64) {
        let Some(session) = self.sessions.get_mut(&id) else {
            return;
        };
        let Some(there) = &session.program.there else {
            return;
        };
        let text = tr!("Connecting to “{name}”…", name = clean(&there.name, 200));
        session.pty = None;
        session.has_ended = false;
        self.show(id, format!("{text}\r\n").as_bytes());
        self.reach(id);
    }

    fn reach(&mut self, id: u64) {
        let there = self
            .sessions
            .get(&id)
            .and_then(|s| s.program.there.as_ref());
        let Some((kind, target, props)) = there.map(|t| t.wish(&self.linked)) else {
            return;
        };
        let seq = self.requests;
        self.ask(kind, &target, &props, Asked::Reach(id));
        let stage = match kind {
            "add" => Stage::Adding(seq),
            _ => Stage::Reaching {
                seq,
                has_said: false,
            },
        };
        self.set_stage(id, stage);
    }

    /// `byo-remote` has answered.
    fn reached(&mut self, id: u64, seq: u64, props: &[Prop], now: Instant) {
        let Some(session) = self.sessions.get(&id) else {
            return;
        };
        let (Some(there), Some(size)) = (&session.program.there, session.size) else {
            return;
        };
        match session.stage {
            Stage::Adding(s) if s == seq => match linked::not_added(props, &there.name) {
                Some(why) => self.fail(id, &why),
                None => {
                    self.set_stage(id, Stage::Added);
                    self.go_on(id);
                }
            },
            Stage::Reaching { seq: s, .. } if s == seq => match there.command(props) {
                Ok(command) => {
                    let program = Program {
                        command,
                        ..Program::default()
                    };
                    self.set_stage(id, Stage::Open);
                    self.start(id, &program, size, now);
                }
                Err(why) => self.fail(id, &why),
            },
            _ => {}
        }
    }

    /// Say why there is no connection, and offer to make one.
    fn fail(&mut self, id: u64, why: &str) {
        let Some(session) = self.sessions.get_mut(&id) else {
            return;
        };
        session.stage = Stage::Off;
        session.has_ended = true;
        // What the program there wanted of the terminal, such as the mouse, is over. So one sees what is said now.
        let text = format!(
            "\x1b[?1049l\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?2004l\x1b[?25h\x1b[0m\r\n[{} {}]\r\n",
            clean(why, 500).replace('\n', " "),
            tr!("Press Return to reconnect.")
        );
        self.show(id, text.as_bytes());
    }

    /// Something was typed after the end. Returns whether that was for us.
    fn typed_after_end(&mut self, id: u64, is_return: bool) -> bool {
        let session = self.sessions.get(&id);
        let is_it = session.is_some_and(|s| s.has_ended && s.program.there.is_some());
        // Someone may have been typing when the connection ended, so other keys don't close it.
        if is_it && is_return {
            self.connect(id);
        }
        is_it
    }

    // What runs in them

    /// The terminal has a size now.
    fn resized(&mut self, id: u64, props: &[Prop]) {
        let of = |name| number(props, name).unwrap_or(1.0);
        let Some(session) = self.sessions.get_mut(&id) else {
            return;
        };
        session.cell = (of("cell-width").max(1.0), of("cell-height").max(1.0));
        let size = Size {
            cols: of("cols") as u16,
            rows: of("rows") as u16,
            width: (of("cols") * session.cell.0) as u16,
            height: (of("rows") * session.cell.1) as u16,
        };
        let is_first = session.size.replace(size).is_none();
        if let Some(console) = &session.program.console {
            let props = [
                val("process", &*console.process),
                val("cols", size.cols.to_string()),
                val("rows", size.rows.to_string()),
            ];
            self.out.batch(|em| em.message("size", SESSION, &props));
            if is_first {
                self.ask_for_output(id);
            }
            return;
        }
        if let Some(pty) = &session.pty {
            return pty.resize(size);
        }
        if session.has_ended {
            return;
        }
        if session.program.there.is_some() {
            // If it isn't the first size, a connection is being made already.
            if is_first {
                self.connect(id);
            }
            return;
        }
        let mut program = session.program.clone();
        if program.command.is_empty() {
            program.command = shell_words(self.settings.get("shell")).unwrap_or_default();
        }
        self.start(id, &program, size, Instant::now());
    }

    fn start(&mut self, id: u64, program: &Program, size: Size, now: Instant) {
        let Some(session) = self.sessions.get_mut(&id) else {
            return;
        };
        let sender = self.sender.clone();
        let tell = move |output| sender.send(Input::Output(id, output)).is_ok();
        session.started = now;
        let shell = self.settings.get("shell");
        match Pty::start(program, size, tell) {
            Ok(pty) => session.pty = Some(pty),
            Err(e) if session.program.there.is_some() => {
                self.fail(id, &tr!("Can’t start ssh: {error}.", error = e));
            }
            Err(e) => {
                session.has_ended = true;
                let name = clean(&shell_name(&session.program, shell), 200);
                let text = format!(
                    "{}\r\n\r\n[{}]",
                    tr!("Can’t start {name}: {error}", name, error = e),
                    tr!("Press any key to close")
                );
                self.show(id, text.as_bytes());
            }
        }
    }

    fn output(&mut self, id: u64, output: Output, now: Instant) {
        let Some(session) = self.sessions.get_mut(&id) else {
            return;
        };
        match output {
            Output::Data(data) => {
                self.show(id, &data);
                self.look_again(now);
            }
            Output::Ended(status) => {
                session.has_ended = true;
                let code = status.and_then(|s| s.code());
                // That is what `ssh` says if it has lost the connection, or never had one.
                if let Some(there) = &session.program.there
                    && code == Some(255)
                {
                    let text = tr!("Connection to “{name}” lost.", name = there.name);
                    return self.fail(id, &text);
                }
                if now < session.started + TOO_SOON && code != Some(0) {
                    let text = match code {
                        Some(code) => tr!(
                            "Process ended with code {code}. Press any key to close.",
                            code = code.to_string()
                        ),
                        None => tr!("Process ended. Press any key to close.").to_owned(),
                    };
                    self.show(id, format!("\r\n[{text}]").as_bytes());
                } else {
                    let n = session.window;
                    self.close_now(n, Close::Tab(id), "");
                }
            }
        }
    }

    /// Something happened after which programs may ask for a password, or have it.
    fn look_again(&mut self, now: Instant) {
        self.check = match self.check {
            Some((at, _)) => Some((at, true)),
            None => Some((now + Duration::from_millis(30), true)),
        };
    }

    fn look(&mut self, now: Instant) {
        let Some((at, once_more)) = self.check else {
            return;
        };
        if at > now {
            return;
        }
        self.check = once_more.then(|| (now + Duration::from_millis(250), false));
        let ids: Vec<u64> = self.sessions.keys().copied().collect();
        for id in ids {
            self.update_secret(id);
        }
    }

    fn update_secret(&mut self, id: u64) {
        if let Some(session) = self.sessions.get_mut(&id) {
            let is_secret = session.pty.as_ref().is_some_and(Pty::is_secret);
            if session.is_secret != is_secret {
                session.is_secret = is_secret;
                self.show_lock(id);
            }
        }
    }

    /// While it is there, neither input methods nor anyone else get what is typed.
    fn show_lock(&self, id: u64) {
        let is_secret = self.is_secure || self.sessions.get(&id).is_some_and(|s| s.is_secret);
        let purpose = match is_secret {
            true => val("input-purpose", "password"),
            false => Prop::remove("input-purpose"),
        };
        let class = match is_secret {
            true => {
                "absolute end-2 top-2 px-2 py-0.5 rounded-full bg-zinc-800/90 border \
                 border-zinc-600 pointer-events-none"
            }
            false => "hidden",
        };
        self.page(|page| {
            page.patch("view", &format!("term{id}"), &[purpose]);
            page.patch("view", &format!("lock{id}"), &[val("class", class)]);
        });
    }

    /// Someone typed or pasted something.
    fn type_in(&mut self, id: u64, data: Vec<u8>, now: Instant) {
        let Some(session) = self.sessions.get_mut(&id) else {
            return;
        };
        write_to(&self.out, session, data);
        let was_scrolled = std::mem::take(&mut session.is_scrolled);
        self.page(|page| {
            let tty = format!("tty{id}");
            page.message("select", &tty, &[val("by", "none")]);
            if was_scrolled {
                page.message("scroll", &tty, &[val("to", "bottom")]);
            }
        });
        self.look_again(now);
    }

    fn scroll(&mut self, id: u64, lines: i32) {
        if let Some(session) = self.sessions.get_mut(&id)
            && lines != 0
        {
            session.is_scrolled = true;
            self.message("scroll", id, &[val("lines", lines.to_string())]);
        }
    }

    // The clipboard

    fn copy(&mut self, id: u64, seat: &str, is_primary: bool) {
        let seat = seat.to_owned();
        let what = Asked::Copy { seat, is_primary };
        self.ask("selection", &format!("tty{id}"), &[], what);
    }

    fn paste(&mut self, id: u64, seat: &str, is_primary: bool, now: Instant) {
        let Some(clip) = self.clips.get(&(seat.to_owned(), is_primary)) else {
            return;
        };
        match clip.text.clone() {
            Some(text) => self.insert(id, &text, now),
            None => {
                let source = Source {
                    id: clip.id.clone(),
                    has_list: clip.has_list,
                    is_drag: false,
                };
                self.fetch(id, source);
            }
        }
    }

    /// What it is comes with the answer. A list goes first, as files offer what is in them as text,
    /// too, which nobody wants to have in a shell.
    fn fetch(&mut self, id: u64, source: Source) {
        let kind = if source.has_list { LIST } else { TEXT };
        let from = source.id.clone();
        self.ask(
            "paste",
            &from,
            &[val("type", kind)],
            Asked::Paste(id, source),
        );
    }

    fn take_pasted(&mut self, id: u64, source: Source, props: &[Prop], now: Instant) {
        let data = match (get(props, "text"), get(props, "data"), get(props, "path")) {
            (Some(text), ..) => Ok(text.as_bytes().to_vec()),
            (_, Some(data), _) => BASE64.decode(data).map_err(io::Error::other),
            (_, _, Some(path)) => byo::memory::read(path, MAX_PASTE),
            _ => Err(io::Error::other(get(props, "error").unwrap_or("empty"))),
        };
        let mut text = data.map(|d| String::from_utf8_lossy(&d).into_owned());
        if source.has_list {
            let list = text.as_deref().unwrap_or_default();
            match keys::as_words(&uri::to_paths(list)) {
                // Links to something else have a text, too.
                words if words.is_empty() => {
                    let has_list = false;
                    return self.fetch(id, Source { has_list, ..source });
                }
                words => text = Ok(words),
            }
        }
        if let Err(e) = &text {
            tracing::warn!("can't paste that: {e}");
        }
        if source.is_drag {
            let action = text.is_ok().then(|| val("action", "copy"));
            self.say_dropped(&source.id, action.as_slice());
        }
        if let Ok(mut text) = text {
            // One goes on after it, such as with the next file.
            text.extend((source.is_drag && source.has_list).then_some(' '));
            self.insert(id, &text, now);
        }
    }

    /// Tell whoever has a drag whether we have got it.
    fn say_dropped(&self, drag: &str, action: &[Prop]) {
        self.out.batch(|em| em.message("dropped", drag, action));
    }

    /// We only ever take a copy.
    fn takes(&self, id: u64, props: &[Prop]) -> bool {
        let lists = |name: &str, one: &str| {
            let all = get(props, name).unwrap_or_default();
            all.split(',').any(|t| byo::mime::is_same(t.trim(), one))
        };
        let session = self.sessions.get(&id);
        session.is_some_and(|s| !s.has_ended && !s.is_read_only)
            && (lists("types", LIST) || lists("types", "text/plain"))
            && get(props, "actions").is_none_or(|a| a.split(',').any(|a| a.trim() == "copy"))
    }

    fn insert(&mut self, id: u64, text: &str, now: Instant) {
        if let Some(session) = self.sessions.get(&id) {
            let data = keys::paste(text, session.modes);
            self.type_in(id, data, now);
        }
    }

    /// Offer something to others.
    fn offer(&mut self, text: String, seat: &str, is_primary: bool) {
        self.requests += 1;
        let id = format!("copy{}", self.requests);
        let mut props = vec![val("seat", seat), val("types", TEXT)];
        flag_if(&mut props, "primary", is_primary);
        let clip = Clip {
            id: id.clone(),
            has_list: false,
            text: Some(text),
        };
        self.set_clip((seat.to_owned(), is_primary), clip);
        self.page(|page| page.put("clipboard", &id, &props));
    }

    fn set_clip(&mut self, key: (String, bool), clip: Clip) {
        let old = self.clips.insert(key, clip);
        if let Some(old) = old.filter(|c| c.text.is_some()) {
            self.page(|page| page.remove("clipboard", &old.id));
        }
    }

    fn answer(&mut self, seq: u64, props: &[Prop], now: Instant) {
        match self.asked.remove(&seq) {
            Some(Asked::Write(id, count)) => {
                if let Some(error) = get(props, "error") {
                    tracing::warn!("some output is lost: {error}");
                }
                let session = self.sessions.get(&id);
                if let Some(pty) = session.and_then(|s| s.pty.as_ref()) {
                    pty.arrived(count);
                } else if session.is_some_and(|s| !s.has_ended) {
                    self.ask_for_output(id);
                }
            }
            Some(Asked::Copy { seat, is_primary }) => {
                if let Some(text) = get(props, "text") {
                    self.offer(text.to_owned(), &seat, is_primary);
                }
            }
            Some(Asked::Share { window, seat }) => {
                if let Some(text) = get(props, "text").filter(|t| !t.is_empty()) {
                    let what = vec![val("text", text)];
                    let (id, parent) = (format!("share{window}"), format!("w{window}"));
                    self.page(|page| share::ask(&id, &parent, what, &seat, page));
                }
            }
            Some(Asked::Paste(id, source)) => self.take_pasted(id, source, props, now),
            Some(Asked::Output(id)) => self.got_output(id, props),
            Some(Asked::Reach(id)) => self.reached(id, seq, props, now),
            None => {}
        }
    }

    // Input

    /// Do what is in the menus.
    fn perform(&mut self, n: u64, name: &str, seat: &str, now: Instant) {
        let Some(id) = self.window(n).map(|w| w.active) else {
            return;
        };
        match name {
            "window" | "tab" => {
                let session = self.sessions.get(&id);
                // Folders of other devices aren't here.
                let session = session.filter(|s| s.program.there.is_none());
                let pty = session.and_then(|s| s.pty.as_ref());
                let mut program = self.usual();
                program.folder = pty.and_then(Pty::folder).or(program.folder);
                match name {
                    "tab" => self.open_tab(n, program, seat),
                    _ => self.open_window(program),
                }
            }
            "close" => self.close(n, Close::Tab(id), seat),
            "secure" => {
                self.is_secure = !self.is_secure;
                for id in self.sessions.keys() {
                    self.show_lock(*id);
                }
                self.redraw_menus();
            }
            "copy" => self.copy(id, seat, false),
            "share" => {
                let seat = seat.to_owned();
                let what = Asked::Share { window: n, seat };
                self.ask("selection", &format!("tty{id}"), &[], what);
            }
            "paste" => self.paste(id, seat, false, now),
            "all" => self.message("select", id, &[val("by", "all")]),
            "clear" => {
                self.show(id, b"\x1b[H\x1b[2J\x1b[3J");
                // Shells write the line again then.
                self.type_in(id, b"\x0c".to_vec(), now);
            }
            "larger" | "smaller" | "normal" => {
                let size = match name {
                    "larger" => (self.font_size() + 1.0).min(48.0),
                    "smaller" => (self.font_size() - 1.0).max(6.0),
                    _ => FONT_SIZE,
                };
                self.settings.set("font-size", &size.to_string(), &self.out);
                self.show_look();
            }
            "settings" => self.settings.show(seat, &self.out),
            "previous" | "next" => {
                let Some(window) = self.window(n) else {
                    return;
                };
                let count = window.tabs.len();
                let at = window.tabs.iter().position(|t| *t == id).unwrap_or(0);
                let step = if name == "next" { 1 } else { count - 1 };
                let id = window.tabs[(at + step) % count];
                self.choose_tab(n, id, seat);
            }
            "tabs" => self.page(|page| page.message("overview", &format!("tabs{n}"), &[])),
            name => {
                if let Some(device) = name.strip_prefix("on-") {
                    self.open_there(device);
                }
            }
        }
    }

    fn redraw_menus(&self) {
        for (n, _) in &self.windows {
            self.draw_menus(*n);
        }
    }

    /// The language is another one. What is written in a terminal stays.
    fn language_changed(&self) {
        self.redraw_menus();
        self.page(|page| {
            for id in self.sessions.keys() {
                page.patch(
                    "text",
                    &format!("locktext{id}"),
                    &[val("content", locked())],
                );
            }
            for (n, window) in &self.windows {
                if window.is_phone {
                    touch::draw(*n, true, page);
                }
                self.renew(*n, page);
            }
        });
    }

    /// Returns whether it was for us.
    fn key(&mut self, id: u64, props: &[Prop], seat: &str, now: Instant) -> bool {
        let Some(session) = self.sessions.get(&id) else {
            return false;
        };
        let n = session.window;
        let (modes, has_ended, size) = (session.modes, session.has_ended, session.size);
        let key = get(props, "key").unwrap_or_default();
        let mods = Mods::from_props(props);
        if let Some(name) = shortcut(key, mods, self.style) {
            self.perform(n, name, seat, now);
            return true;
        }
        if key == "Tab" && mods.ctrl {
            let name = if mods.shift { "previous" } else { "next" };
            self.perform(n, name, seat, now);
            return true;
        }
        if has_ended {
            if self.typed_after_end(id, key == "Enter") {
                return true;
            }
            if !matches!(key, "Shift" | "Control" | "Alt" | "Meta") {
                self.close_now(n, Close::Tab(id), seat);
            }
            return true;
        }
        if mods.shift && !modes.wheel_is_arrows && matches!(key, "PageUp" | "PageDown") {
            let rows = size.map_or(1, |s| i32::from(s.rows.max(2)) - 1);
            self.scroll(id, if key == "PageUp" { rows } else { -rows });
            return true;
        }
        let is_held = !matches!(key, "Shift" | "Control" | "Alt" | "Meta")
            && self.window(n).is_some_and(|w| w.has_control);
        if is_held {
            self.set_control(n, false);
        }
        let mods = Mods {
            ctrl: mods.ctrl || is_held,
            ..mods
        };
        match keys::encode(key, mods, modes) {
            Some(data) => {
                self.type_in(id, data, now);
                true
            }
            // The rest is text, or not for programs.
            None => false,
        }
    }

    /// One of the row above the keyboard of a phone
    fn row_key(&mut self, n: u64, name: &str, seat: &str, now: Instant) -> bool {
        let Some((id, is_on)) = self.window(n).map(|w| (w.active, w.has_control)) else {
            return false;
        };
        let Some((.., key)) = touch::KEYS.iter().find(|(k, ..)| *k == name) else {
            return false;
        };
        if key.is_empty() {
            self.set_control(n, !is_on);
        } else if !self.key(id, &[val("key", *key)], seat, now) {
            self.type_in(id, key.as_bytes().to_vec(), now);
        }
        true
    }

    /// The keyboard of a phone has only sent a text, but ctrl was pressed before that.
    fn with_control(&mut self, id: u64, text: &str) -> Option<Vec<u8>> {
        let session = self.sessions.get(&id)?;
        let (n, modes) = (session.window, session.modes);
        if text.is_empty() || !self.window(n)?.has_control {
            return None;
        }
        self.set_control(n, false);
        let mods = Mods {
            ctrl: true,
            ..Mods::default()
        };
        keys::encode(text, mods, modes).filter(|_| text.chars().count() == 1)
    }

    fn wheel(&mut self, id: u64, props: &[Prop], cell: (u16, u16)) {
        let Some(session) = self.sessions.get_mut(&id) else {
            return;
        };
        let is_phone = device::is_phone(&format!("w{}", session.window));
        // What is below a finger stays there.
        let is_exact = is_phone && session.modes.mouse == Mouse::None;
        let (step, lines) = match is_phone {
            true if is_exact => (session.cell.1 as f32, 1),
            true => (session.cell.1 as f32 * 3.0, 3),
            false => (STEP, 3),
        };
        session.wheel += number(props, "delta-y").unwrap_or(0.0) as f32 / step;
        let steps = session.wheel.trunc();
        session.wheel -= steps;
        let (steps, modes) = (steps as i32, session.modes);
        if steps == 0 {
            return;
        }
        let mods = Mods::from_props(props);
        let button = if steps > 0 { 64 } else { 65 };
        let count = steps.unsigned_abs().min(50) as usize;
        let data = match keys::mouse(Press::Down, button, cell, mods, modes) {
            Some(data) if !mods.shift => Some(data),
            _ if modes.wheel_is_arrows => {
                let key = if steps > 0 { "ArrowUp" } else { "ArrowDown" };
                keys::encode(key, Mods::default(), modes).map(|k| k.repeat(lines as usize))
            }
            _ => None,
        };
        match data {
            Some(data) => write_to(&self.out, session, data.repeat(count)),
            None => self.scroll(id, steps * lines),
        }
    }

    /// Returns whether to follow the pointer until it is released.
    fn pointer(&mut self, kind: &str, id: u64, props: &[Prop], now: Instant) -> bool {
        let seat = get(props, "seat").unwrap_or_default().to_owned();
        let Some(session) = self.sessions.get_mut(&id) else {
            return false;
        };
        let rows = session.size.map_or(1, |s| s.rows);
        let cols = session.size.map_or(1, |s| s.cols);
        let place = |name, size: f64| (number(props, name).unwrap_or(0.0) - PADDING) / size;
        let (column, row) = (place("x", session.cell.0), place("y", session.cell.1));
        let cell = (
            (column.max(0.0) as u16).min(cols.max(1) - 1),
            (row.max(0.0) as u16).min(rows.max(1) - 1),
        );
        if kind == "scroll" {
            self.wheel(id, props, cell);
            return false;
        }
        let mods = Mods::from_props(props);
        let button = get(props, "button").and_then(|b| b.parse::<u8>().ok());
        let at = [
            val("column", format!("{column:.2}")),
            val("row", format!("{:.2}", row.max(0.0))),
        ];
        match kind {
            "pointerdown" => {
                let button = button.unwrap_or(0);
                // With Shift, it is for us, even if the program wants it.
                if !mods.shift
                    && button < 3
                    && let Some(data) = keys::mouse(Press::Down, button, cell, mods, session.modes)
                {
                    session.held = Some(button);
                    session.cell_of_mouse = cell;
                    write_to(&self.out, session, data);
                    return true;
                }
                match button {
                    0 => {
                        let last = session.click.filter(|(when, place, _)| {
                            now < *when + Duration::from_millis(400) && *place == cell
                        });
                        let count = last.map_or(1, |(.., count)| count % 3 + 1);
                        session.click = Some((now, cell, count));
                        session.is_selecting = true;
                        if mods.shift {
                            self.message("extend", id, &at);
                            return true;
                        }
                        let by = match count {
                            1 if mods.alt => "block",
                            1 => "character",
                            2 => "word",
                            _ => "line",
                        };
                        let props = [&at[..], &[val("by", by)]].concat();
                        self.message("select", id, &props);
                    }
                    1 => self.paste(id, &seat, true, now),
                    2 => self.open_menu(id, props, &seat),
                    _ => {}
                }
            }
            "pointermove" => {
                if session.is_selecting {
                    // Go on beyond what can be seen.
                    let lines = match row {
                        row if row < 0.0 => 1,
                        row if row >= f64::from(rows) => -1,
                        _ => 0,
                    };
                    self.scroll(id, lines);
                    self.message("extend", id, &at);
                } else if session.cell_of_mouse != cell {
                    session.cell_of_mouse = cell;
                    let button = session.held.unwrap_or(3);
                    let data = keys::mouse(Press::Move, button, cell, mods, session.modes);
                    if let Some(data) = data {
                        write_to(&self.out, session, data);
                    }
                }
            }
            // The finger scrolls, and selects nothing.
            "pointercancel" => {
                session.is_selecting = false;
                session.click = None;
                if let Some(button) = session.held.take() {
                    let data = keys::mouse(Press::Up, button, cell, mods, session.modes);
                    if let Some(data) = data {
                        write_to(&self.out, session, data);
                    }
                }
            }
            "pointerup" => {
                if std::mem::take(&mut session.is_selecting) {
                    self.copy(id, &seat, true);
                } else if let Some(button) = session.held.take() {
                    let data = keys::mouse(Press::Up, button, cell, mods, session.modes);
                    if let Some(data) = data {
                        write_to(&self.out, session, data);
                    }
                }
            }
            _ => {}
        }
        true
    }

    fn open_menu(&self, id: u64, props: &[Prop], seat: &str) {
        let of = |name| get(props, name).unwrap_or("0");
        let mut at = vec![val("x", of("client-x")), val("y", of("client-y"))];
        at.extend((!seat.is_empty()).then(|| val("seat", seat)));
        let n = self.sessions[&id].window;
        self.page(|page| {
            page.put_with("popup", "context", &at, |page| {
                for (i, item) in MENUS[1].1.iter().enumerate() {
                    self.draw_item(item, &format!("-context-{i}"), &format!("ctx{n}"), page);
                }
                self.draw_item(&LINE, "-context-share", "", page);
                self.draw_item(&SHARE, "", &format!("ctx{n}"), page);
            });
        });
    }

    /// An event for the whole app
    fn app_event(&mut self, kind: &str, props: &[Prop], seat: &str) -> bool {
        match kind {
            // Whoever asked shows the window in front, if there is one.
            "activate" if self.sessions.values().any(|s| s.program.console.is_none()) => {
                return false;
            }
            "activate" => self.open_window(self.usual()),
            "action" if get(props, "name") == Some("new") => self.open_window(self.usual()),
            "action" if get(props, "name") == Some("settings") => {
                self.settings.show(seat, &self.out)
            }
            "open" => {
                if let Some(url) = get(props, "url") {
                    let Some(device) = linked::of_address(url) else {
                        return false;
                    };
                    self.open_there(device);
                }
                for path in get(props, "paths").unwrap_or_default().lines() {
                    self.open_window(at(path.into()));
                }
            }
            // From `byo-apps`, for programs that need a terminal. Others may not send it.
            "run" => {
                let command = get(props, "command").and_then(shlex::split);
                let Some(command) = command.filter(|c| !c.is_empty()) else {
                    return false;
                };
                let folder = get(props, "folder").map(PathBuf::from);
                self.open_window(Program {
                    command,
                    folder,
                    ..Program::default()
                });
            }
            "console" => {
                let of = |name| get(props, name).unwrap_or_default().to_owned();
                self.toggle_console(Console {
                    process: of("process"),
                    app: of("app"),
                    name: of("name"),
                });
            }
            "quit" => match self.windows.last() {
                Some((n, _)) => self.close(*n, Close::Everything, seat),
                None => self.has_ended = true,
            },
            _ => return false,
        }
        true
    }

    /// Returns the answer to it.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop], now: Instant) -> Vec<Prop> {
        let seat = get(props, "seat").unwrap_or_default().to_owned();
        let handled = |handled: bool| vec![val("handled", handled.to_string())];
        if id == "main" {
            return handled(self.app_event(kind, props, &seat));
        }
        match self.settings.event(kind, id, props, &self.out) {
            Heard::Nothing => {}
            Heard::Window => {
                let is_over = self.windows.is_empty() && !self.settings.is_open();
                self.has_ended |= self.is_for_consoles && is_over;
                return handled(true);
            }
            Heard::Changed { key, .. } => {
                if matches!(key, "font-family" | "font-size" | "scrollback") {
                    self.show_look();
                }
                return handled(true);
            }
        }
        if kind == "activate"
            && let Some((n, name)) = id
                .strip_prefix("do")
                .or(id.strip_prefix("ctx"))
                .and_then(|i| i.split_once('-'))
        {
            self.perform(n.parse().unwrap_or(0), name, &seat, now);
            return handled(true);
        }
        if let Some((n, name)) = id.strip_prefix("key").and_then(|i| i.split_once('-')) {
            let n = n.parse().unwrap_or(0);
            return handled(kind == "pointerdown" && self.row_key(n, name, &seat, now));
        }
        if let (Some((n, name)), "press") =
            (id.strip_prefix("top").and_then(|i| i.split_once('-')), kind)
        {
            self.perform(n.parse().unwrap_or(0), name, &seat, now);
            return handled(true);
        }
        if let Some((_, tab)) = split(id) {
            return handled(self.tab_event(tab, kind, props, &seat));
        }
        let start = id.find(|c: char| c.is_ascii_digit()).unwrap_or(id.len());
        let (part, n) = (&id[..start], id[start..].parse::<u64>().unwrap_or(0));
        let window_of = |t: &Self| t.sessions.get(&n).map_or(0, |s| s.window);
        match (part, kind) {
            // As one would do it with the keyboard
            ("task", "cancel") => {
                if let Some(session) = self.sessions.get_mut(&n) {
                    write_to(&self.out, session, vec![3]);
                    // If it goes on, there is another one soon. If it was killed, there isn't.
                    session.has_task = false;
                    self.page(|page| page.remove("task", id));
                }
            }
            ("task", "close") => {
                if let Some(session) = self.sessions.get_mut(&n) {
                    session.has_task = false;
                    self.page(|page| page.remove("task", id));
                }
            }
            ("task", "activate") => {
                let window = window_of(self);
                self.choose_tab(window, n, &seat);
                let seat = [val("seat", &*seat)];
                self.page(|page| page.message("activate", &format!("w{window}"), &seat));
            }
            ("share", "done" | "close") => self.page(|page| page.remove("share", id)),
            ("w", "close") => self.close(n, Close::Window, &seat),
            ("w", "configure") => {
                if device::configured(id, props) {
                    self.set_phones();
                }
                if let (Some(width), Some(height)) =
                    (number(props, "width"), number(props, "height"))
                    && let Some(window) = self.window(n)
                {
                    window.size = (width, height);
                    let size = [
                        val("width", width.to_string()),
                        val("height", height.to_string()),
                    ];
                    self.page(|page| page.patch("app-window", id, &size));
                }
            }
            ("w", "activate") => {
                if let Some(at) = self.windows.iter().position(|(w, _)| *w == n) {
                    let window = self.windows.remove(at);
                    let active = window.1.active;
                    self.windows.push(window);
                    self.page(|page| page.focus(&format!("term{active}"), &seat));
                }
            }
            ("tabs", "new") => self.perform(n, "tab", &seat, now),
            ("tabs", "attach") => {
                let index = get(props, "index").and_then(|i| i.parse().ok());
                if let Some((_, tab)) = get(props, "tab").and_then(split) {
                    self.move_tab(tab, n, index.unwrap_or(usize::MAX), &seat);
                }
            }
            // The field to search in had it.
            ("tabs", "overview") => {
                let Some(window) = self.window(n) else {
                    return handled(false);
                };
                window.has_overview = has(props, "open");
                let active = Some(window.active).filter(|_| !window.has_overview);
                if let Some(active) = active {
                    self.page(|page| page.focus(&format!("term{active}"), &seat));
                }
            }
            ("ask", "press") => {
                self.answered(n, Answer::of(props).button == "yes", &seat);
            }
            ("context", "close") => self.page(|page| page.remove("popup", "context")),
            ("tty", "grid") => self.resized(n, props),
            ("tty", _) => self.told(n, kind, props, &seat),
            ("term", "keydown") => return handled(self.key(n, props, &seat, now)),
            ("term", "textinput") => {
                let before = number(props, "delete-before")
                    .unwrap_or(0.0)
                    .clamp(0.0, 1000.0);
                let mut data = vec![0x7f; before as usize];
                let text = get(props, "text").unwrap_or_default();
                if self.typed_after_end(n, text.contains(['\n', '\r'])) {
                    self.show_composition(n, "");
                    return handled(true);
                }
                if let Some(held) = self.with_control(n, text) {
                    self.show_composition(n, "");
                    self.type_in(n, held, now);
                    return handled(true);
                }
                // Enter is a key here, even if it comes from an input method.
                data.extend(text.replace('\n', "\r").bytes());
                self.show_composition(n, "");
                self.type_in(n, data, now);
            }
            ("term", "composition") => {
                self.show_composition(n, get(props, "text").unwrap_or_default());
            }
            ("term", "dragover") => {
                if !self.takes(n, props) {
                    return vec![val("handled", "false")];
                }
                return vec![val("handled", "true"), val("action", "copy")];
            }
            ("term", "dragleave") => {}
            ("term", "drop") => {
                let source = Source {
                    id: get(props, "drag").unwrap_or_default().to_owned(),
                    has_list: has_list(props),
                    is_drag: true,
                };
                match self.takes(n, props) {
                    true => self.fetch(n, source),
                    false => self.say_dropped(&source.id, &[]),
                }
                self.page(|page| page.focus(&format!("term{n}"), &seat));
            }
            ("term", "focus" | "blur") => {
                let is_focused = kind == "focus";
                if let Some(session) = self.sessions.get_mut(&n) {
                    session.is_focused = is_focused;
                    if session.modes.focus_events {
                        let data = if is_focused { b"\x1b[I" } else { b"\x1b[O" };
                        write_to(&self.out, session, data.to_vec());
                    }
                    let caret = if is_focused { "block" } else { "outline" };
                    let caret = [val("caret", caret)];
                    self.page(|page| page.patch("tty", &format!("tty{n}"), &caret));
                }
            }
            ("term", kind) => {
                let follows = self.pointer(kind, n, props, now) && kind == "pointerdown";
                let mut answer = handled(true);
                flag_if(&mut answer, "capture", follows);
                return answer;
            }
            _ => return handled(false),
        }
        handled(true)
    }

    /// Text that an input method hasn't finished, over the last line
    fn show_composition(&self, id: u64, text: &str) {
        let class = match text {
            "" => "hidden",
            _ => "absolute left-2 bottom-2 px-1 bg-zinc-800 border-b border-white",
        };
        self.page(|page| {
            page.patch("view", &format!("pre{id}"), &[val("class", class)]);
            let text = [val("content", clean(text, 500))];
            page.patch("text", &format!("pretext{id}"), &text);
        });
    }

    /// What the emulator found out about the program
    fn told(&mut self, id: u64, kind: &str, props: &[Prop], seat: &str) {
        let Some(session) = self.sessions.get_mut(&id) else {
            return;
        };
        match kind {
            "title" => {
                let title = clean(get(props, "title").unwrap_or_default(), 200).replace('\n', " ");
                session.title = match (&session.program.there, title.trim()) {
                    (Some(there), title) => there.title(title),
                    (None, "") => shell_name(&session.program, self.settings.get("shell")),
                    (None, title) => title.to_owned(),
                };
                let (n, label) = (session.window, [val("label", session.title.as_str())]);
                self.page(|page| {
                    page.patch("tab", &format!("tab{n}-{id}"), &label);
                    self.renew(n, page);
                });
            }
            "mode" => session.modes = Modes::from_props(props),
            "progress" => {
                let task = format!("task{id}");
                let state = get(props, "state").unwrap_or("none");
                let had_task = std::mem::replace(&mut session.has_task, state != "none");
                if state != "none" {
                    let mut new = vec![
                        val("title", session.title.as_str()),
                        val("status", tr!("In Terminal")),
                        val("app-id", "byo-terminal"),
                        val("state", state),
                        val("can", "cancel"),
                        flag("default"),
                    ];
                    new.extend(get(props, "value").map(|v| val("progress", v)));
                    self.page(|page| page.put("task", &task, &new));
                } else if had_task {
                    self.page(|page| page.remove("task", &task));
                }
            }
            "reply" => {
                let data = get(props, "data").and_then(|d| BASE64.decode(d).ok());
                // What was written to a console before is shown again, but isn't asked again.
                let is_past = session.program.console.is_some()
                    && session.started.elapsed() < Duration::from_secs(1);
                if let Some(data) = data.filter(|_| !is_past) {
                    write_to(&self.out, session, data);
                }
            }
            // Only from what someone works with, not from anything that runs somewhere.
            "copy" if session.is_focused => {
                let seat = match seat {
                    "" => "compositor:seat",
                    seat => seat,
                };
                if let Some(text) = get(props, "text").map(str::to_owned) {
                    self.offer(text, seat, has(props, "primary"));
                }
            }
            _ => {}
        }
    }

    fn update(&mut self, command: Command, now: Instant) {
        if self.linked.observe(&command) {
            return self.devices_changed();
        }
        match command {
            Command::Upsert { kind, props, .. } | Command::Patch { kind, props, .. }
                if kind == "key-bindings" =>
            {
                let style = KeyStyle::from_props(&props);
                if get(&props, "style").is_some() && style != self.style {
                    self.style = style;
                    self.redraw_menus();
                }
            }
            Command::Upsert { kind, props, .. } if kind == "appearance" => {
                device::expect(device::says_phone(&props));
                self.set_phones();
            }
            Command::Patch { kind, props, .. } if kind == "appearance" => {
                if props.iter().any(|p| p.key() == "device") {
                    device::expect(device::says_phone(&props));
                    self.set_phones();
                }
            }
            Command::Upsert { kind, id, props } if kind == "clipboard" => {
                let is_own = id.split_once(':').is_none_or(|(c, _)| c == self.client);
                if !is_own {
                    let seat = get(&props, "seat").unwrap_or_default().to_owned();
                    let id = id.to_string();
                    let clip = Clip {
                        id,
                        has_list: has_list(&props),
                        text: None,
                    };
                    self.set_clip((seat, has(&props, "primary")), clip);
                }
            }
            Command::Destroy { kind, id } if kind == "clipboard" => {
                self.clips.retain(|_, c| *c.id != *id);
            }
            Command::Request {
                kind, seq, targets, ..
            } => {
                let target = targets.first().map_or("", |t| t.as_ref());
                let target = target.rsplit(':').next().unwrap_or_default();
                let mut clips = self.clips.values();
                let text = clips
                    .find(|c| c.id == target)
                    .and_then(|c| c.text.as_deref());
                let is_paste = kind == RequestKind::Other("paste".into());
                let answer = match (is_paste, text) {
                    (true, Some(text)) => {
                        vec![val("type", "text/plain;charset=utf-8"), val("text", text)]
                    }
                    (true, None) => vec![val("error", "not-found")],
                    // Such as `?write`, if there is no compositor
                    _ => vec![val("error", "unhandled")],
                };
                self.out
                    .batch(|em| em.response(kind.as_str(), seq, &answer));
            }
            Command::Response { seq, props, .. } => self.answer(seq, &props, now),
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let answer = self.event(kind.as_str(), &id, &props, now);
                self.out.batch(|em| em.ack(kind.as_str(), seq, &answer));
            }
            _ => {}
        }
    }
}

fn has_list(props: &[Prop]) -> bool {
    let types = get(props, "types").unwrap_or_default();
    types.split(',').any(|t| byo::mime::is_same(t.trim(), LIST))
}

/// What was typed, or what the terminal says to a program by itself
fn write_to(out: &SharedOut, session: &Session, data: Vec<u8>) {
    if let Some(pty) = &session.pty {
        pty.write(data);
    } else if let Some(console) = &session.program.console
        && !session.is_read_only
    {
        let props = [
            val("process", &*console.process),
            val("data", BASE64.encode(data)),
        ];
        out.batch(|em| em.message("type", SESSION, &props));
    }
}

/// A shell in a folder, or where a file is
fn at(path: PathBuf) -> Program {
    let folder = match path.is_dir() {
        true => Some(path),
        false => path.parent().map(PathBuf::from),
    };
    Program {
        folder,
        ..Program::default()
    }
}

/// `byo-terminal [folders…]`, `byo-terminal byo-device:<id>` for a linked device, `byo-terminal [--folder folder] -e command…` or, from `byo-apps`,
/// `byo-terminal --console process app name`
fn programs(words: Vec<String>) -> Vec<Program> {
    let mut folder = None;
    let mut programs = Vec::new();
    let mut words = words.into_iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "-e" | "--" => {
                let command = words.by_ref().collect();
                programs.push(Program {
                    command,
                    folder: folder.take(),
                    ..Program::default()
                });
            }
            "--console" => {
                let mut of = || words.next().unwrap_or_default();
                let console = Console {
                    process: of(),
                    app: of(),
                    name: of(),
                };
                programs.push(Program {
                    console: Some(console),
                    ..Program::default()
                });
            }
            "--folder" => folder = words.next().map(PathBuf::from),
            // It isn't a folder, even if something is wrong with it.
            word if word.starts_with("byo-device:") => {
                let device = linked::of_address(word).unwrap_or_default();
                programs.push(Program {
                    there: Some(There::new(device, &Linked::default())),
                    ..Program::default()
                });
            }
            _ => programs.push(at(std::path::absolute(&word).unwrap_or(word.into()))),
        }
    }
    if programs.is_empty() {
        programs.push(Program {
            folder,
            ..Program::default()
        });
    }
    programs
}

/// The first window should begin with the right shell and folder. Returns what else has come until
/// then, or `None` if there is nobody any more.
fn wait_for_settings(
    inputs: &mpsc::Receiver<Input>,
    terminal: &mut Terminal,
) -> Option<Vec<Command>> {
    let until = Instant::now() + PATIENCE;
    let is_setting =
        |c: &Command| matches!(c, Command::Event { id, .. } if id.starts_with("preference-"));
    let mut others = Vec::new();
    let mut unknown: usize = settings::CARDS.iter().map(|c| c.settings.len()).sum();
    while unknown > 0 {
        let left = until.saturating_duration_since(Instant::now());
        match inputs.recv_timeout(left) {
            Ok(Input::Commands(commands)) => {
                for command in commands {
                    if is_setting(&command) {
                        unknown = unknown.saturating_sub(1);
                        terminal.update(command, Instant::now());
                    } else {
                        others.push(command);
                    }
                }
            }
            Ok(Input::Output(..)) => {}
            Err(RecvTimeoutError::Timeout) => break,
            Ok(Input::End) | Err(RecvTimeoutError::Disconnected) => return None,
        }
    }
    Some(others)
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = mpsc::channel();
    let client = std::env::var("BYO_CLIENT").unwrap_or_else(|_| "terminal".into());
    let mut terminal = Terminal::new(SharedOut::new(io::stdout()), sender.clone(), client);
    std::thread::spawn(move || {
        byo_kit::input::read(|commands| {
            let _ = sender.send(Input::Commands(commands));
        });
        let _ = sender.send(Input::End);
    });
    let words: Vec<String> = std::env::args().skip(1).collect();
    let Some(early) = wait_for_settings(&inputs, &mut terminal) else {
        return;
    };
    if words == ["--settings"] {
        terminal.is_for_consoles = true;
        terminal.settings.show("", &terminal.out);
    } else {
        let mut programs = programs(words);
        terminal.is_for_consoles = programs.iter().all(|p| p.console.is_some());
        for program in &mut programs {
            if *program == Program::default() {
                *program = terminal.usual();
            }
        }
        for program in programs {
            terminal.open_window(program);
        }
    }
    for command in early {
        terminal.update(command, Instant::now());
    }
    while !terminal.has_ended {
        let input = match terminal.check {
            Some((at, _)) => inputs.recv_timeout(at.saturating_duration_since(Instant::now())),
            None => inputs.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        let now = Instant::now();
        match input {
            Ok(Input::Commands(commands)) => {
                if formats::is_new(&commands) {
                    terminal.language_changed();
                }
                for command in commands {
                    terminal.update(command, now);
                }
            }
            Ok(Input::Output(id, output)) => terminal.output(id, output, now),
            Err(RecvTimeoutError::Timeout) => {}
            Ok(Input::End) | Err(RecvTimeoutError::Disconnected) => break,
        }
        terminal.look(now);
    }
}

#[cfg(test)]
mod tests;
