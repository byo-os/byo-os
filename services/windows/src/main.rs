//! BYO/OS Window Daemon
//!
//! Claims `app-window`: a window that people can move, resize and close. The app draws what
//! is in it, and this daemon everything else, and decides where it is. See `WINDOWS.md`.

mod appmenu;
mod cards;
mod controls;
mod density;
mod devices;
mod drag_sheet;
mod edges;
mod flights;
mod fullbar;
mod growth;
mod identify;
mod manager;
mod menubar;
mod morph;
mod origin;
mod overview;
mod panels;
mod phone;
mod proxy;
mod pushed;
mod remote;
mod screens;
mod signs;
mod spaces;
mod swipe;
mod switcher;
mod tab;
mod tiles;
mod titlebar;
mod views;
mod window;
mod zoom;

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use byo::emitter::Emitter;
use byo::parser::parse;
use byo::protocol::{Command, EventKind, Prop, RequestKind};
use byo::scanner::{Handler, Scanner};
use byo::{ByteStr, byo_write};
use byo_kit::keys::KeyStyle;

use byo::tree::{ObjectState, ObjectTree};
use byo_kit::objects::{is, text};
use byo_kit::page::Parts;

use cards::Stage;
use controls::{Buttons, Look, Side, Use};
use density::Density;
use edges::{Course, Held, Pull};
use flights::Way;
use manager::{Manager, Peek};
use overview::Overview;
use signs::Signs;
use spaces::Spaces;
use swipe::{Swipe, Thrown};
use switcher::Switcher;
use tiles::{Snap, Tile, by_key, towards};
use window::{Area, BAR, Decorations, Edges, Mode, Point, Shape, Size, Window};

/// What other clients can ask for.
const MESSAGES: [&str; 15] = [
    "show-menu",
    "to-space",
    "to-screen",
    "tile",
    "move",
    "resize",
    "maximize",
    "unmaximize",
    "fullscreen",
    "unfullscreen",
    "minimize",
    "activate",
    "close",
    "toggle-maximize",
    "zoom",
];

/// The objects of others that we have to know as they are
const OTHERS: [&str; 7] = [
    "application",
    "reserve",
    "dock-place",
    "appearance",
    "display",
    "theme",
    remote::KIND,
];

/// New windows are this far from each other.
const CASCADE: f64 = 32.0;

/// How far a pointer moves before it isn't a click any more
const CLICK: f64 = 4.0;

fn prop<'a>(props: &'a [Prop], name: &str) -> Option<&'a str> {
    props.iter().find_map(|p| match p {
        Prop::Value { key, value } if key == name => Some(value.as_ref()),
        _ => None,
    })
}

fn flag(props: &[Prop], name: &str) -> bool {
    props.iter().any(|p| match p {
        Prop::Boolean { key } => key == name,
        Prop::Value { key, value } => key == name && value != "false",
        Prop::Remove { .. } => false,
    })
}

fn number(props: &[Prop], name: &str) -> Option<f64> {
    prop(props, name)?.parse().ok()
}

/// A window that someone moves or resizes.
struct Drag {
    window: String,
    /// `None` to move it.
    edges: Option<Edges>,
    /// Where the pointer was, and where the window was and how large.
    from: Option<Point>,
    at: Point,
    size: Size,
    pointer: Point,
    /// It may still be a click on something.
    is_pending: bool,
    /// Where it stops from left to right, and from top to bottom
    courses: [Course; 2],
    /// It has got to another screen.
    has_crossed: bool,
}

/// What is added to the order of windows that hide panels, which have up to 500000.
const ABOVE_PANELS: i64 = 600_000;

/// Where on the screen the pointer is
fn point(props: &[Prop]) -> Point {
    Point {
        x: number(props, "client-x").unwrap_or(0.0),
        y: number(props, "client-y").unwrap_or(0.0),
    }
}

/// What a panel wants for itself at the edges
#[derive(Clone, PartialEq)]
struct Reserve {
    /// The object of the screen that it is on, or nothing for the main one
    screen: String,
    /// How much space, at the left, top, right and bottom
    sides: [f64; 4],
    /// Minimized windows go there.
    is_dock: bool,
    /// Where it is, if that isn't where it takes space
    side: Option<Side>,
    /// It keeps its space in the full screen, too.
    always: bool,
    /// It is at the top, and this high, over a window in the full screen, for as long as someone wants that.
    over: f64,
    /// On a phone, windows go on below it, and hear that something is there.
    is_safe: bool,
    /// It is a keyboard on the screen, which comes and goes.
    is_keyboard: bool,
}

struct Daemon {
    out: Box<dyn Write>,
    windows: HashMap<String, Window>,
    /// Windows by the start of the IDs of their frame.
    prefixes: HashMap<String, String>,
    /// Windows from before a crash that nobody has asked for yet.
    saved: HashMap<String, Vec<Prop>>,
    /// All windows, those on top last.
    stack: Vec<String>,
    /// The size of the main screen, once it is known
    size: Size,
    /// What the compositor says about all of them
    known: byo::screens::Screens,
    /// The main one first. There is always one.
    displays: Vec<screens::Display>,
    /// How large everything on it is. If that changes, windows are made to fit once its new size is known.
    scale: String,
    has_other_scale: bool,
    reserved: Vec<Reserve>,
    drags: HashMap<String, Drag>,
    /// Next sequence number of each kind of event.
    sequences: HashMap<&'static str, u64>,
    placed: u32,
    /// What others know about windows.
    told: HashMap<String, Vec<Prop>>,
    keys: KeyStyle,
    look: Look,
    /// What each phone shows, if there are any
    stages: Vec<Stage>,
    /// The phones that showed the home screen before the daemon was started again, by their screens. One without a name was
    /// the only one.
    were_home: Vec<String>,
    /// Someone has said about a screen which device it is.
    has_devices: bool,
    /// A window that is about to be on another device
    handing: Option<devices::Handing>,
    /// Where someone has asked for something that no window shows yet
    asked: Vec<origin::Asked>,
    /// How large windows are in the theme
    density: Density,
    /// The buttons of windows are on the right, as people have set it.
    is_right: bool,
    /// When there is a bar at the bottom of windows: `auto`, `always` or `never`
    handle: String,
    /// Someone has used a finger.
    has_touch: bool,
    /// Of `byo-apps`, and how often it was asked to end one
    opener: Option<String>,
    quits: u64,
    zooms: zoom::Zooms,
    flights: flights::Flights,
    /// What brings the title bar of a window in the full screen
    full_edges: fullbar::FullEdges,
    /// How many screens show their number, and until when
    identified: Option<(usize, Instant)>,
    proxies: proxy::Proxies,
    panels: panels::Panels,
    /// Files that no window shows yet
    opened: Vec<origin::Opened>,
    snap: Snap,
    spaces: Spaces,
    overview: Option<Overview>,
    /// What is in front of the windows then
    front: Parts,
    /// When what is behind them appears, or is gone
    back_fades: Option<Instant>,
    switcher: Option<Switcher>,
    /// All windows are out of the way.
    peek: Option<Peek>,
    swipe: Option<Swipe>,
    /// A finger has let go of all spaces.
    thrown: Option<Thrown>,
    /// When the bars at the bottom of windows fade
    handles_rest: Option<Instant>,
    manager: Manager,
    /// Objects of the types in [`OTHERS`]
    others: ObjectTree,
    /// Menus that are shown in windows
    bars: menubar::MenuBars,
    tabs: tab::Tabs,
}

impl Handler for Daemon {
    fn on_byo(&mut self, payload: &[u8]) {
        let commands = std::str::from_utf8(payload)
            .map_err(|e| e.to_string())
            .and_then(|p| parse(p).map_err(|e| e.to_string()));
        match commands {
            Ok(commands) => {
                let kind = |c: &Command| match c {
                    Command::Upsert { kind, .. }
                    | Command::Patch { kind, .. }
                    | Command::Destroy { kind, .. } => {
                        OTHERS.into_iter().find(|other| &**kind == *other)
                    }
                    _ => None,
                };
                let is_other = |c: &&Command| kind(c).is_some();
                let others: Vec<_> = commands.iter().filter(is_other).cloned().collect();
                self.others.apply(&others, str::to_owned, |_, _| ());
                self.bars.learn(&commands);
                let has_screens = commands.iter().filter(|c| self.known.apply(c)).count() > 0;
                if has_screens
                    && self.knows_screen()
                    && let Err(e) = self.change_screens()
                {
                    tracing::warn!("can't write: {e}");
                }
                let has = |name: &str| others.iter().any(|c| kind(c) == Some(name));
                if has("display") {
                    self.read_scale();
                }
                if has("reserve")
                    && let Err(e) = self.read_reserves()
                {
                    tracing::warn!("can't write: {e}");
                }
                if has("appearance")
                    && let Err(e) = self.update_look()
                {
                    tracing::warn!("can't write: {e}");
                }
                if has("theme")
                    && let Err(e) = self.read_density()
                {
                    tracing::warn!("can't write: {e}");
                }
                if has("application") {
                    self.follow_asked();
                }
                if has("application")
                    && let Err(e) = self.read_icons()
                {
                    tracing::warn!("can't write: {e}");
                }
                if has(remote::KIND)
                    && let Err(e) = self.read_remotes()
                {
                    tracing::warn!("can't write: {e}");
                }
                for command in commands.into_iter().filter(|c| kind(c).is_none()) {
                    if let Err(e) = self.command(command) {
                        tracing::warn!("can't write: {e}");
                    }
                }
            }
            Err(e) => tracing::warn!("can't parse: {e}"),
        }
        if let Err(e) = self.finish(Instant::now()) {
            tracing::warn!("can't write: {e}");
        }
    }
}

impl Daemon {
    /// What follows from everything that has changed
    fn finish(&mut self, now: Instant) -> io::Result<()> {
        self.update_overview()?;
        self.move_views(now)?;
        self.update_full_bars(now)?;
        self.update_menus()?;
        self.update_titles()?;
        self.draw_panels()?;
        self.tell()
    }

    fn new(out: impl Write + 'static) -> Self {
        Self {
            // Stdout alone would write each line by itself. Every frame ends with a flush.
            out: Box::new(io::BufWriter::new(out)),
            windows: HashMap::new(),
            prefixes: HashMap::new(),
            saved: HashMap::new(),
            stack: Vec::new(),
            size: Size::default(),
            known: Default::default(),
            displays: vec![screens::Display::default()],
            scale: String::new(),
            has_other_scale: false,
            reserved: Vec::new(),
            drags: HashMap::new(),
            sequences: HashMap::new(),
            placed: 0,
            told: HashMap::new(),
            keys: KeyStyle::default(),
            look: Look::default(),
            stages: Vec::new(),
            were_home: Vec::new(),
            has_devices: false,
            handing: None,
            asked: Vec::new(),
            density: Density::default(),
            is_right: false,
            handle: "auto".into(),
            has_touch: false,
            opener: None,
            quits: 0,
            zooms: Default::default(),
            flights: Default::default(),
            full_edges: Default::default(),
            identified: None,
            proxies: proxy::Proxies::default(),
            panels: panels::Panels::default(),
            opened: Vec::new(),
            snap: Snap::default(),
            spaces: Spaces::default(),
            overview: None,
            front: Parts::default(),
            back_fades: None,
            switcher: None,
            peek: None,
            swipe: None,
            thrown: None,
            handles_rest: None,
            manager: Manager::default(),
            others: ObjectTree::new(),
            bars: menubar::MenuBars::default(),
            tabs: tab::Tabs::default(),
        }
    }

    fn command(&mut self, command: Command) -> io::Result<()> {
        match command {
            Command::Upsert { kind, id, props } if kind == "state" && id == "spaces" => {
                self.spaces.restore(&props);
                Ok(())
            }
            Command::Upsert { kind, id, props } if kind == "state" && Self::is_view_state(&id) => {
                if flag(&props, "home") {
                    let on = prop(&props, "on").unwrap_or_default();
                    self.were_home.push(on.to_owned());
                }
                Ok(())
            }
            Command::Upsert { kind, props, .. } if kind == "state" => {
                if let Some(id) = prop(&props, "for") {
                    self.saved.insert(id.to_owned(), props);
                }
                Ok(())
            }
            Command::Upsert { kind, id, .. } if kind == "opener" => {
                self.opener = Some(id.to_string());
                Ok(())
            }
            Command::Destroy { kind, .. } if kind == "opener" => {
                self.opener = None;
                Ok(())
            }
            Command::Upsert { kind, props, .. } | Command::Patch { kind, props, .. }
                if kind == "key-bindings" =>
            {
                if let Some(style) = prop(&props, "style") {
                    self.keys = KeyStyle::from_name(Some(style));
                }
                self.write_shortcuts()
            }
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let target = targets.first().map(ByteStr::as_ref).unwrap_or_default();
                if kind == RequestKind::Expand {
                    return match prop(&props, "kind") {
                        Some("document-title") => self.expand_title(seq, target, &props),
                        Some(panels::KIND) => self.expand_panel(seq, target, &props),
                        _ => self.expand(seq, target, &props),
                    };
                }
                let kind = kind.as_str();
                if let Some(answer) = self.give_file(target, &props).filter(|_| kind == "paste") {
                    return Emitter::new(&mut self.out).frame(|em| em.response(kind, seq, &answer));
                }
                Emitter::new(&mut self.out)
                    .frame(|em| byo_write!(em, .{kind} {seq} error=unhandled))
            }
            Command::Response {
                kind, seq, props, ..
            } if kind.as_str() == "measure" => match self.measured_for_panel(seq, &props) {
                true => Ok(()),
                false => self.measured(seq, &props),
            },
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                if flag(&props, "tap") {
                    self.tapped(&props);
                    return Ok(());
                }
                let setting = id.rsplit(':').next().unwrap_or_default();
                let handled = match (kind.as_str(), prop(&props, "value")) {
                    ("change", Some(value)) => {
                        self.set(setting, value)?;
                        true
                    }
                    _ if self.shortcut(kind.as_str(), &id, &props)? => true,
                    _ if self.manager_event(kind.as_str(), &id, &props)? => true,
                    _ if self.app_menu_event(kind.as_str(), &id, &props)? => true,
                    _ => match self.panel_event(kind.as_str(), &id, &props)? {
                        Some(handled) => handled,
                        None => self.event(&kind, &id, &props)?,
                    },
                };
                let handled = if handled { "true" } else { "false" };
                let kind = kind.as_str();
                Emitter::new(&mut self.out)
                    .frame(|em| byo_write!(em, !ack {kind} {seq} handled={handled}))
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } => {
                let id = target.to_string();
                if kind.as_str() == "dropped" {
                    return self.end_file(&id, true);
                }
                match self.windows.contains_key(&id) {
                    true => self.message(kind.as_str(), &id, &props),
                    false if Self::is_manager(&id) && kind.as_str() == "opens" => {
                        self.expect_window(&props, Instant::now());
                        Ok(())
                    }
                    false if Self::is_manager(&id) => {
                        let seat = prop(&props, "seat").unwrap_or_default();
                        let screen = prop(&props, "screen").unwrap_or_default();
                        self.act_on(kind.as_str(), screen, seat).map(|_| ())
                    }
                    false if kind.as_str() == "activate" => self.activate_space(&id, &props),
                    false => Ok(()),
                }
            }
            Command::Destroy { kind, id } if kind == "document-title" => {
                self.forget_title(&id);
                Ok(())
            }
            Command::Destroy { kind, id } if kind == panels::KIND => self.close_panel(&id),
            Command::Destroy { id, .. } => self.destroy(&id),
            _ => Ok(()),
        }
    }

    /// Have an object for each window say what it is like now. Those of the apps can't be
    /// observed, as they are ours.
    fn tell(&mut self) -> io::Result<()> {
        let mut commands = Vec::new();
        let mut em = Emitter::new(&mut commands);
        let place = self.where_it_is();
        let (windows, told) = (&self.windows, &mut self.told);
        let name = |id: &str| format!("{}-info", window::id_prefix(id));
        for id in told.keys().filter(|id| !windows.contains_key(*id)) {
            em.destroy("window-info", &name(id))?;
        }
        told.retain(|id, _| windows.contains_key(id));
        for id in &self.stack {
            let mut info = windows[id].info(id);
            info.extend(place(id, &windows[id]));
            if told.get(id) != Some(&info) {
                em.upsert("window-info", &name(id), &info)?;
                told.insert(id.clone(), info);
            }
        }
        self.tell_spaces(&mut em)?;
        self.tell_manager(&mut em)?;
        match commands.is_empty() {
            true => Ok(()),
            false => Emitter::new(&mut self.out).frame(|em| em.raw(&commands)),
        }
    }

    fn message(&mut self, kind: &str, id: &str, props: &[Prop]) -> io::Result<()> {
        let seat = prop(props, "seat").unwrap_or_default();
        if matches!(kind, "activate" | "to-screen") {
            let token = prop(props, "token").unwrap_or_default();
            if flag(props, "needs-token") && !self.knows_token(token) {
                return Ok(());
            }
            self.has_shown(id, token);
        }
        if self.windows[id].phone.is_some() && kind != "to-screen" {
            return self.message_on_phone(kind, id, seat);
        }
        let mode = self.windows[id].mode;
        match kind {
            "move" => self.grab(id, seat, None, None),
            "resize" => {
                let edges = Edges::parse(prop(props, "edges").unwrap_or("bottom-right"));
                self.grab(id, seat, Some(edges), None)
            }
            "maximize" => self.set_mode(id, Mode::Maximized),
            "unmaximize" if mode != Mode::Fullscreen => self.set_mode(id, Mode::Floating),
            "toggle-maximize" => self.toggle_maximized(id),
            "zoom" => self.zoom(id),
            "fullscreen" => self.set_mode(id, Mode::Fullscreen),
            "unfullscreen" if mode == Mode::Fullscreen => self.leave_full_screen(id),
            "tile" => match prop(props, "to").and_then(Tile::parse) {
                Some(tile) => self.set_mode(id, Mode::Tile(tile)),
                None => Ok(()),
            },
            "to-space" => {
                let to = prop(props, "to").unwrap_or_default();
                if let Some(space) = self.space_named(id, to) {
                    self.move_to_space(id, space)?;
                    // Whoever has moved it goes on with it.
                    if self.windows[id].active {
                        self.activate(id, seat)?;
                    }
                }
                Ok(())
            }
            "to-screen" => {
                let to = prop(props, "to").unwrap_or_default();
                self.move_to_screen(id, to, seat)
            }
            "minimize" => self.minimize(id, seat),
            "show-menu" => self.open_first_menu(id, seat).map(|_| ()),
            "activate" => self.activate(id, seat),
            "close" => self.emit("close", id, &[]),
            _ => Ok(()),
        }
    }

    /// Send an event to the app.
    fn emit(&mut self, kind: &'static str, id: &str, props: &[Prop]) -> io::Result<()> {
        let next = self.sequences.entry(kind).or_default();
        let seq = *next;
        *next += 1;
        Emitter::new(&mut self.out).frame(|em| em.event(kind, seq, id, props))
    }

    /// Tell the app what its window is like now, and how large its content should be.
    fn configure(&mut self, id: &str, size: Option<Size>) -> io::Result<()> {
        if self.windows.get(id).is_some_and(|w| w.phone.is_some()) {
            return self.configure_on_phone(id);
        }
        if let Some(window) = self.windows.get_mut(id).filter(|_| size.is_some()) {
            window.wanted = size;
        }
        let window = &self.windows[id];
        let mut props = Vec::new();
        let mut value = |name, v: f64| props.push(Prop::val(name, format!("{v}")));
        let most = self.most(window);
        if most.w > 0.0 && most.h > 0.0 {
            value("max-width", most.w);
            value("max-height", most.h);
        }
        if let Some(size) = size {
            value("width", size.w.max(1.0));
            value("height", size.h.max(1.0));
        }
        value("x", window.content().x);
        value("y", window.content().y + window.pushed());
        value("radius", window.radius());
        props.push(Prop::val("mode", window.mode.name()));
        if window.decorations == Decorations::Overlay {
            props.extend(window.covered_then().props());
        }
        let flags = [
            ("active", window.active),
            ("minimized", window.minimized),
            ("resizing", window.resizing),
            // It has all of its frame from us then.
            ("sheet", window.is_sheet() || window.is_box()),
        ];
        props.extend(flags.iter().filter(|f| f.1).map(|f| Prop::flag(f.0)));
        self.emit("configure", id, &props)
    }

    fn save(&mut self, id: &str) -> io::Result<()> {
        let Some(window) = self.windows.get(id) else {
            return Ok(());
        };
        let state = format!("{}-state", window.prefix);
        let props = window.to_save(id);
        Emitter::new(&mut self.out).frame(|em| em.upsert("state", &state, &props))
    }

    fn write_position(&mut self, id: &str) -> io::Result<()> {
        let window = self.windows.get_mut(id).expect("it is there");
        window.shown_at = window.drawn_at();
        Emitter::new(&mut self.out).frame(|em| window.write_position(em))?;
        match window.phone.is_some() {
            true => Ok(()),
            false => self.hang_sheets(id),
        }
    }

    fn expand(&mut self, seq: u64, id: &str, props: &[Prop]) -> io::Result<()> {
        let is_new = !self.windows.contains_key(id);
        let seen = (!is_new).then(|| self.seen(id, Instant::now()));
        if is_new {
            let mut window = match self.saved.remove(id) {
                Some(saved) => Window::restored(id, &saved),
                None => Window::new(id),
            };
            self.prefixes.insert(window.prefix.clone(), id.to_owned());
            window.look = self.look;
            window.remote = self.remote_of(id);
            self.windows.insert(id.to_owned(), window);
            self.stack.push(id.to_owned());
        }
        let window = self.windows.get_mut(id).expect("just added");
        let was_restored = is_new && window.is_placed;
        let (bar, was_placed) = (window.bar(), window.is_placed);
        let (old_size, was_asked) = (window.size, window.wanted.is_some());
        let (old_drawn, was_sheet) = (window.drawn(), window.is_sheet());
        // Where it is on the desktop has nothing to do with what the app hears on a phone.
        let was_on_phone = window.phone.is_some();
        let kept = was_on_phone.then_some((window.at, window.is_placed));
        let is_moved = window.set_props(id, props);
        if let Some(kept) = kept {
            (window.at, window.is_placed) = kept;
        }
        window.chosen_menu_bar = self.bars.choice(&window.app);
        window.use_bar();
        (window.limit, window.is_sheet_of) = (None, false);
        let parent = window.parent.clone().filter(|_| window.wants_sheet);
        // Apps could make a circle.
        if parent.is_some_and(|p| self.windows.contains_key(&p) && !self.is_in(&p, id)) {
            let window = self.windows.get_mut(id).expect("just added");
            window.is_sheet_of = true;
        }
        let window = self.windows.get_mut(id).expect("just added");
        window.use_sheet_look();
        // Where the app wants it to be doesn't count, as with a sheet.
        window.is_placed &= !(is_new && window.is_dialog) || was_restored;
        let keeps_space = was_restored && {
            let space = window.space;
            self.spaces.list.iter().any(|s| s.id == space)
        };
        if is_new && !keeps_space {
            let space = self.space_for(id);
            let window = self.windows.get_mut(id).expect("just added");
            (window.space, window.home) = (space, self.spaces.desktop_near(space));
        }
        let on_phone = match is_new {
            true => self.display(self.windows[id].space).is_phone(),
            false => was_on_phone,
        };
        let is_mixed = self.is_mixed();
        let window = self.windows.get_mut(id).expect("just added");
        if on_phone {
            // Where the app wants it is on the desktop next to it, if at all.
            window.is_placed &= !(is_new && is_mixed) || was_restored;
            return self.expand_on_phone(seq, id, old_size, (is_new, was_restored));
        }
        let answers_theme = window.answers_theme();
        // Nobody else wanted that, such as someone who drags an edge.
        let is_own_size = !is_new
            && was_placed
            && !was_asked
            && window.dragged.is_none()
            && window.mode == Mode::Floating
            && window.size != old_size
            && !answers_theme;
        if is_own_size {
            window.stop_following();
        } else if is_new && !was_restored {
            window.begin_to_follow();
        }
        let bar_changed = bar != window.bar() && window.mode != Mode::Floating;
        let mut size = None;
        if is_moved && (!is_new || keeps_space) {
            self.follow_place(id);
        }
        let window = self.windows.get_mut(id).expect("just added");
        if window.is_sheet() {
            window.is_placed = true;
            size = self.hang(id);
            // What doesn't fit is cut off until the app has drawn that.
            self.windows.get_mut(id).expect("just added").limit = size;
        } else if window.is_box() {
            size = self.center(id);
        } else if self.size.w > 0.0 && window.size.w > 0.0 {
            if !window.is_placed && window.mode == Mode::Floating {
                size = self.place(id);
            } else if is_moved {
                size = match is_new && !was_restored {
                    true => self.fit_theme(id),
                    false => self.fit(id),
                };
                self.see_whether_inside(id, size);
            } else if is_own_size {
                size = self.fit(id);
                self.keep_visible(id, old_size, size);
                self.see_whether_inside(id, size);
            }
        }
        if was_restored {
            // Those that come back get into their old order.
            let windows = &self.windows;
            self.stack.sort_by_key(|w| windows[w].order);
        }
        let space = self.windows[id].space;
        let (whole, free) = (self.whole(space), self.free(space));
        let window = self.windows.get_mut(id).expect("just added");
        window.keep_in_tile(whole, free);
        let (has_changed, is_full) = (window.size != old_size, window.mode == Mode::Fullscreen);
        if let Some(seen) = seen.filter(|_| has_changed) {
            self.morph_is_drawn(id, seen);
        }
        // Whoever drags an edge, and apps that draw their own frame, get what they want at once.
        let can_grow = match self.windows[id].is_sheet() {
            true => !is_new && was_sheet,
            false => is_own_size && self.can_grow(id),
        };
        let window = self.windows.get_mut(id).expect("just added");
        match can_grow {
            true => window.grow(old_drawn, Instant::now()),
            false if window.drawn() != old_drawn => window.growth = None,
            false => {}
        }
        if is_new && is_full {
            self.enter_full(id);
        }
        if !was_placed {
            self.arrive(id, Instant::now());
        }
        self.read_icon(id);
        self.bars.is_old = true;
        let window = self.windows.get_mut(id).expect("just added");
        window.shown_at = window.drawn_at();
        let is_placed = window.is_placed;
        Emitter::new(&mut self.out).frame(|em| em.expanded_with(seq, |em| window.expand(em)))?;
        self.hang_sheets(id)?;
        if bar_changed {
            let space = self.windows[id].space;
            let (whole, free) = (self.whole(space), self.free(space));
            let window = self.windows.get_mut(id).expect("it is there");
            let size = window.arrange(whole, free);
            self.configure(id, size)?;
        } else if size.is_some() {
            self.configure(id, size)?;
        }
        if !is_new {
            return match is_moved || is_own_size || is_placed != was_placed {
                true => self.save(id),
                false => Ok(()),
            };
        }
        if was_restored {
            return self.restack();
        }
        // Its dialogs may have been there first.
        let is_dialog = |w: &&String| *w != id && self.is_in(w, id) && !self.windows[*w].minimized;
        match self.stack.iter().rev().find(is_dialog).cloned() {
            Some(dialog) => {
                self.raise(id)?;
                self.activate(&dialog, "")
            }
            None => self.activate(id, ""),
        }
    }

    /// A panel wants more or less space, or is gone.
    fn read_reserves(&mut self) -> io::Result<()> {
        let reserves = self.others.objects_of_type("reserve").into_iter();
        let reserves = reserves.map(|panel| Reserve {
            screen: text(panel, "screen").to_owned(),
            sides: ["left", "top", "right", "bottom"]
                .map(|side| text(panel, side).parse().unwrap_or(0.0_f64).max(0.0)),
            is_dock: is(panel, "dock"),
            side: Side::parse(text(panel, "side")),
            always: is(panel, "always"),
            over: text(panel, "over").parse().unwrap_or(0.0_f64).max(0.0),
            is_safe: is(panel, "safe"),
            is_keyboard: is(panel, "keyboard"),
        });
        let reserves: Vec<Reserve> = reserves.collect();
        let start = |daemon: &Self, w: &Window| daemon.free(w.space).at.x;
        let windows = self.windows.iter();
        let starts: Vec<(String, f64)> = windows
            .filter(|(_, w)| w.mode == Mode::Floating && w.is_placed && !w.is_sheet())
            .filter(|(_, w)| w.phone.is_none())
            .map(|(id, w)| (id.clone(), start(self, w)))
            .collect();
        let old = std::mem::replace(&mut self.reserved, reserves);
        let is_same = |(a, b): (&Reserve, &Reserve)| {
            Reserve {
                over: a.over,
                ..b.clone()
            } == *a
        };
        if old.len() == self.reserved.len() && old.iter().zip(&self.reserved).all(is_same) {
            return Ok(());
        }
        self.update_look()?;
        if !self.has_desk() {
            return self.lay_out_all();
        }
        self.resize_screen(self.size)?;
        // What wasn't below a panel at the left, such as the one with menus, isn't below a new one either.
        for (id, before) in starts {
            let Some(now) = self.windows.get(&id).map(|w| start(self, w)) else {
                continue;
            };
            let window = self.windows.get_mut(&id).expect("it is there");
            if (before..now).contains(&window.at.x) {
                window.at.x = now;
                self.write_position(&id)?;
            }
        }
        self.stay_inside()
    }

    /// Where minimized windows go
    fn dock_side(&self) -> Side {
        let dock = self.reserved.iter().find(|r| r.is_dock);
        dock.map(|d| d.side.unwrap_or(Side::of(d.sides)))
            .unwrap_or_default()
    }

    /// What is left for windows of the screen that a space is on
    fn free(&self, space: u64) -> Area {
        // What only phones have may still be there for a moment.
        self.left_by(space, |r| !r.is_safe)
    }

    /// What is left for a window that has its frame around it, which is outside of where the window is
    fn free_for(&self, window: &Window) -> Area {
        let Area { at, size } = self.free(window.space);
        if !window.has_frame() {
            return Area { at, size };
        }
        let (side, top) = window.look.frame();
        let bottom = window.look.frame_bottom();
        Area {
            at: Point {
                x: at.x + side,
                y: at.y + top,
            },
            size: Size {
                w: (size.w - 2.0 * side).max(0.0),
                h: (size.h - top - bottom).max(0.0),
            },
        }
    }

    /// What is left of it in the full screen
    fn whole(&self, space: u64) -> Area {
        self.left_by(space, |r| r.always)
    }

    /// Whether a panel is on the screen that a space is on
    fn is_beside(&self, panel: &Reserve, space: u64) -> bool {
        let id = &self.display(space).id;
        let is_main = *id == self.displays[0].id;
        panel.screen == *id || (is_main && panel.screen.is_empty())
    }

    fn left_by(&self, space: u64, counts: impl Fn(&Reserve) -> bool) -> Area {
        let screen = self.screen(space);
        let most = |i: usize| {
            let panels = self.reserved.iter();
            let panels = panels.filter(|r| counts(r) && self.is_beside(r, space));
            panels.map(|r| r.sides[i]).fold(0.0, f64::max)
        };
        let (left, top) = (most(0), most(1));
        Area {
            at: Point {
                x: screen.at.x + left,
                y: screen.at.y + top,
            },
            size: Size {
                w: (screen.size.w - left - most(2)).max(0.0),
                h: (screen.size.h - top - most(3)).max(0.0),
            },
        }
    }

    /// How large the content of a window can be to fit on the screen.
    fn most(&self, window: &Window) -> Size {
        let Area { at, size } = self.free(window.space);
        let Size { w, h } = size;
        let h = match window.is_sheet() {
            true => (at.y + h - window.at.y).max(0.0),
            false => (h - window.bar()).max(0.0),
        };
        let look = &window.look;
        let (around, over) = match window.has_frame() {
            true if window.is_box() => (look.frame_box(), look.frame_box()),
            // It hangs below the title bar of another one.
            true if window.is_sheet() => (0.0, 0.0),
            true => (look.frame().0, (look.frame().1 + look.frame_bottom()) / 2.0),
            false => (0.0, 0.0),
        };
        Size {
            w: (w - 2.0 * around).max(0.0),
            h: (h - 2.0 * over).max(0.0),
        }
    }

    /// Put a box in the middle of the screen, and a bit above that. Returns the size that it should get if it
    /// is too large. What doesn't fit is scrolled until the app has drawn that, or always.
    fn center(&mut self, id: &str) -> Option<Size> {
        if !self.knows_screen() {
            return None;
        }
        let (free, most) = (
            self.free(self.windows[id].space),
            self.most(&self.windows[id]),
        );
        let window = self.windows.get_mut(id)?;
        let size = Size {
            w: window.size.w.min(most.w),
            h: window.size.h.min(most.h),
        };
        let frame = (free.size.w - most.w) / 2.0;
        window.at = Point {
            x: (free.at.x + frame + (most.w - size.w) / 2.0).round(),
            y: (free.at.y + frame + (most.h - size.h) * 0.4).round(),
        };
        window.is_placed = true;
        window.limit = (size != window.size).then_some(size);
        (window.resizable && window.limit.is_some()).then(|| window.clamp(size))
    }

    /// Put a sheet where its parent is. Returns the size that it should get if it is too large.
    fn hang(&mut self, id: &str) -> Option<Size> {
        let window = &self.windows[id];
        let free = self.free(window.space);
        let parent = self.windows.get(window.parent.as_ref()?)?;
        let at = parent.place_for_sheet(window.size, free);
        let is_wider = window.size.w > parent.size.w;
        let window = self.windows.get_mut(id)?;
        (window.at, window.is_wider) = (at, is_wider);
        let window = &self.windows[id];
        let most = self.most(window);
        let is_too_large = window.size.w > most.w || window.size.h > most.h;
        (self.knows_screen() && window.resizable && is_too_large).then(|| {
            window.clamp(Size {
                w: window.size.w.min(most.w),
                h: window.size.h.min(most.h),
            })
        })
    }

    fn sheets_of(&self, id: &str) -> Vec<String> {
        let is_one = |w: &&String| {
            let window = &self.windows[*w];
            window.is_sheet() && window.parent.as_deref() == Some(id)
        };
        self.stack.iter().filter(is_one).cloned().collect()
    }

    /// A window is somewhere else, so its sheets are, too.
    fn hang_sheets(&mut self, id: &str) -> io::Result<()> {
        let window = &self.windows[id];
        // The menu bar pushes them down, too.
        let glides = (window.glides() && !window.is_torn) || window.room.next().is_some();
        for sheet in self.sheets_of(id) {
            let place = |daemon: &Self| {
                let window = &daemon.windows[&sheet];
                (window.at, window.limit, window.is_wider, window.follows)
            };
            let before = place(self);
            let size = self.hang(&sheet);
            if let Some(window) = self.windows.get_mut(&sheet) {
                window.follows = glides;
            }
            if let Some(window) = self.windows.get_mut(&sheet).filter(|w| w.limit.is_some()) {
                window.limit = size;
            }
            if place(self) != before {
                self.write_position(&sheet)?;
            }
        }
        Ok(())
    }

    /// Make a window smaller if it is too large, and its bar visible. Returns the size
    /// that it should get.
    fn fit(&mut self, id: &str) -> Option<Size> {
        let free = self.free(self.windows[id].space);
        let most = self.most(&self.windows[id]);
        let window = self.windows.get_mut(id).expect("it is there");
        if window.mode != Mode::Floating {
            return None;
        }
        window.keep_reachable(free);
        let is_too_large = window.size.w > most.w || window.size.h > most.h;
        (window.resizable && is_too_large).then(|| {
            window.clamp(Size {
                w: window.size.w.min(most.w),
                h: window.size.h.min(most.h),
            })
        })
    }

    /// An app has made its window larger by itself, so it may go over the edges now. What was on
    /// the screen stays there, and what fits on it isn't cut off.
    fn keep_visible(&mut self, id: &str, old: Size, new: Option<Size>) {
        let free = self.free(self.windows[id].space);
        let window = self.windows.get_mut(id).expect("it is there");
        let (size, bar) = (new.unwrap_or(window.size), window.bar());
        let shift = |at: f64, old: f64, new: f64, start: f64, all: f64| {
            let was_visible = at >= start && at + old <= start + all;
            match was_visible {
                true => at.min(start + all - new).max(start).round(),
                false => at,
            }
        };
        let (at, area) = (window.at, free.size);
        window.at = Point {
            x: shift(at.x, old.w, size.w, free.at.x, area.w),
            y: shift(at.y, old.h + bar, size.h + bar, free.at.y, area.h),
        };
    }

    /// Find a place for a new window. Returns the size that it should get if it is too large.
    fn place(&mut self, id: &str) -> Option<Size> {
        let new_size = self.fit_theme(id);
        let (free, bar) = (self.free_for(&self.windows[id]), self.windows[id].bar());
        let size = new_size.unwrap_or(self.windows[id].size);
        let parent = self.windows[id].parent.clone();
        let parent = parent.and_then(|p| self.windows.get(&p));
        let (around, around_size) = match parent {
            Some(parent) => (parent.content(), parent.size),
            None => (free.at, free.size),
        };
        let shift = match parent {
            Some(_) => 0.0,
            None => (self.placed % 8) as f64 * CASCADE - CASCADE * 2.0,
        };
        self.placed += u32::from(parent.is_none());
        let limit =
            |v: f64, size: f64, start: f64, all: f64| v.min(start + all - size).max(start).round();
        let x = around.x + (around_size.w - size.w) / 2.0 + shift;
        let y = around.y + (around_size.h - size.h - bar) / 2.0 + shift;
        let window = self.windows.get_mut(id).expect("it is there");
        window.at = Point {
            x: limit(x, size.w, free.at.x, free.size.w),
            y: limit(y, size.h + bar, free.at.y, free.size.h),
        };
        (window.is_placed, window.is_inside) = (true, true);
        new_size
    }

    fn destroy(&mut self, id: &str) -> io::Result<()> {
        self.saved.remove(id);
        self.land(id)?;
        self.fly_home(id);
        self.leave_full(id);
        // The overview of an app is about its other windows then.
        let same = (self.overview.as_ref())
            .filter(|o| o.app.as_deref() == Some(id))
            .map(|_| self.same_app(id));
        let Some(window) = self.windows.remove(id) else {
            return Ok(());
        };
        if window.phone.is_some() {
            return self.destroy_on_phone(id, window);
        }
        self.forget_zoom(id);
        self.prefixes.remove(&window.prefix);
        self.stack.retain(|w| w != id);
        let drags = self.drags.iter().filter(|(_, d)| d.window == id);
        let seats: Vec<_> = drags.map(|(seat, _)| seat.clone()).collect();
        for seat in seats {
            self.drags.remove(&seat);
            self.end_snap(&seat)?;
        }
        if let Some(overview) = &mut self.overview {
            overview.let_go(id);
            if let Some(same) = same {
                overview.app = same.into_iter().rfind(|w| w != id);
            }
        }
        if self.swipe.as_ref().is_some_and(|s| s.window == id) {
            self.release_swipe(false)?;
        }
        let state = format!("{}-state", window.prefix);
        Emitter::new(&mut self.out).frame(|em| em.destroy("state", &state))?;
        // It may have been why others are in front of the panels.
        self.restack()?;
        if window.active {
            let parent = window.parent.filter(|p| self.windows.contains_key(p));
            return match parent {
                Some(parent) if self.overview.is_none() => self.activate(&parent, &window.seat),
                // One can go on choosing.
                _ if self.overview.is_some() => Ok(()),
                _ => {
                    self.stay_on_desk(window.space);
                    self.activate_next(&window.seat)
                }
            };
        }
        Ok(())
    }

    /// Someone has used a window in this space, so what comes next is on the same device, also if they have touched the
    /// phone next to it.
    fn stay_on_desk(&mut self, space: u64) {
        if self.display(self.spaces.current).is_phone() && !self.display(space).is_phone() {
            let shown = self.spaces.shown_on(&self.display(space).key);
            self.spaces.show(shown);
        }
    }

    /// The window itself, or a dialog that it waits for.
    fn waits_for(&self, id: &str) -> String {
        let mut id = id;
        // Apps could make a circle.
        for _ in 0..16 {
            let dialog = self.stack.iter().rev().find(|w| {
                let window = &self.windows[*w];
                window.modal && !window.minimized && window.parent.as_deref() == Some(id)
            });
            match dialog {
                Some(dialog) => id = dialog,
                None => break,
            }
        }
        id.to_owned()
    }

    /// The window that a dialog belongs to in the end, or the window itself.
    fn group(&self, id: &str) -> String {
        let mut id = id;
        // Apps could make a circle.
        for _ in 0..16 {
            match self.windows.get(id).and_then(|w| w.parent.as_ref()) {
                Some(parent) if self.windows.contains_key(parent) => id = parent,
                _ => break,
            }
        }
        id.to_owned()
    }

    /// The window that something is a sheet of, or the window itself
    fn with_sheet(&self, id: &str) -> String {
        self.up(id, Window::is_sheet)
    }

    /// The same, also for dialogs that a theme wants as windows or boxes instead
    fn owner(&self, id: &str) -> String {
        self.up(id, Window::is_wrapped)
    }

    /// The first window that isn't one of those, from a dialog to its parent, and so on
    fn up(&self, id: &str, is_part: impl Fn(&Window) -> bool) -> String {
        let mut id = id;
        while let Some(window) = self.windows.get(id).filter(|w| is_part(w)) {
            // They can't make a circle, as the parent was there first.
            match window.parent.as_ref() {
                Some(parent) if self.windows.contains_key(parent) => id = parent,
                _ => break,
            }
        }
        id.to_owned()
    }

    /// Bring a window to the front, and ask its app to take the focus.
    fn activate(&mut self, id: &str, seat: &str) -> io::Result<()> {
        if self.windows.get(id).is_some_and(|w| w.phone.is_some()) {
            return self.activate_on_phone(id, seat);
        }
        if !self.windows.contains_key(id) {
            // It was closed while someone pressed it, such as its card.
            return Ok(());
        }
        let group = self.group(id);
        let mut shown = self.stack.clone();
        shown.retain(|w| self.windows[w].minimized && self.is_in(w, &group));
        for w in &shown {
            self.windows.get_mut(w).expect("it is there").minimized = false;
        }
        let id = self.waits_for(id);
        let id = id.as_str();
        self.close_overview()?;
        self.peek = None;
        self.end_swipe();
        self.show_handles()?;
        let space = self.windows[id].space;
        if self.spaces.current != space {
            self.spaces.show(space);
        }
        self.used_by(id, seat);
        self.raise(id)?;
        if !shown.is_empty() {
            self.restack()?;
            if shown.contains(&group) {
                self.fly_back(&group, &shown);
            }
        }
        for w in &shown {
            self.write_position(w)?;
            self.save(w)?;
            self.configure(w, None)?;
        }
        let seat = (!seat.is_empty()).then(|| Prop::val("seat", seat));
        self.emit("activate", id, &seat.into_iter().collect::<Vec<_>>())
    }

    fn used_by(&mut self, id: &str, seat: &str) {
        if let Some(window) = self.windows.get_mut(id).filter(|_| !seat.is_empty()) {
            seat.clone_into(&mut window.seat);
        }
    }

    /// Whether a window is `other`, or a dialog of it, or of one of those.
    fn is_in(&self, window: &str, other: &str) -> bool {
        let mut window = window;
        // Apps could make a circle.
        for _ in 0..16 {
            if window == other {
                return true;
            }
            match self.windows.get(window).and_then(|w| w.parent.as_ref()) {
                Some(parent) => window = parent,
                None => return false,
            }
        }
        false
    }

    /// Bring a window to the front, together with what it belongs to, and its dialogs.
    fn raise(&mut self, id: &str) -> io::Result<()> {
        let space = self.windows.get(id).map(|w| w.space);
        if let Some(space) = space.filter(|s| self.has_several() && self.spaces.is_shown(*s)) {
            self.spaces.show(space);
        }
        let group = self.group(id);
        let (mut above, mut stack): (Vec<_>, Vec<_>) =
            (self.stack.iter().cloned()).partition(|w| self.is_in(w, &group));
        // A window doesn't cover its own dialogs.
        above.sort_by_key(|w| match self.is_in(w, id) {
            false => 0,
            true if w == id => 1,
            true => 2,
        });
        stack.append(&mut above);
        let changed = stack != self.stack;
        self.stack = stack;
        let active: Vec<(String, bool)> = (self.windows.iter())
            .filter(|(w, window)| window.active != (*w == id))
            .map(|(w, _)| (w.clone(), w == id))
            .collect();
        for (w, active) in &active {
            let window = self.windows.get_mut(w).expect("it is there");
            window.active = *active;
            window.is_noticed |= *active;
        }
        if changed || self.windows.get(id).is_some_and(|w| w.order == 0) {
            self.restack()?;
        }
        for (w, _) in active {
            self.write_position(&w)?;
            self.configure(&w, None)?;
        }
        Ok(())
    }

    /// Give all windows the `order` that they have in the stack.
    fn restack(&mut self) -> io::Result<()> {
        let covers: Vec<bool> = self.stack.iter().map(|w| self.covers_panels(w)).collect();
        for (i, id) in self.stack.clone().iter().enumerate() {
            let window = self.windows.get_mut(id).expect("it is there");
            // There is space for what isn't a window, below and in between.
            let mut order = 1000 + 10 * i as i64;
            if covers[i] {
                order += ABOVE_PANELS;
            }
            if window.order != order {
                window.order = order;
                self.write_position(id)?;
                self.save(id)?;
            }
        }
        Ok(())
    }

    fn set_mode(&mut self, id: &str, mode: Mode) -> io::Result<()> {
        if self.windows[id].phone.is_some() {
            return self.fill_phone(id, mode == Mode::Fullscreen);
        }
        let from = self.seen(id, Instant::now());
        self.set_mode_from(id, mode, from)
    }

    /// `from` is where one sees the window now.
    fn set_mode_from(&mut self, id: &str, mode: Mode, from: Area) -> io::Result<()> {
        let space = self.windows[id].space;
        let (whole, free) = (self.whole(space), self.free(space));
        let drawn = self.windows[id].frame().size;
        let window = self.windows.get_mut(id).expect("checked by the caller");
        if window.is_wrapped() {
            return Ok(());
        }
        let is_floating = matches!(mode, Mode::Floating | Mode::Fullscreen);
        if window.mode == mode || (!window.resizable && !is_floating) {
            return self.configure(id, None);
        }
        if window.mode == Mode::Floating {
            window.floating = (window.at, window.wanted.unwrap_or(window.size));
        }
        if mode == Mode::Fullscreen {
            window.mode_before = window.mode;
        }
        let was_full = window.mode == Mode::Fullscreen;
        (window.mode, window.is_torn) = (mode, false);
        match (was_full, mode) {
            (false, Mode::Fullscreen) => self.enter_full(id),
            (true, _) => self.leave_full(id),
            _ => {}
        }
        let window = self.windows.get_mut(id).expect("it is there");
        let mut size = window.arrange(whole, free);
        // The app may not have drawn the last one that it was asked for.
        window.wanted = None;
        if mode == Mode::Floating {
            let old = window.size;
            window.size = size.unwrap_or(old);
            // The screen may have been larger.
            let smaller = match window.is_placed {
                true => self.fit(id),
                false => self.place(id),
            };
            size = smaller.or(size);
            self.keep_inside(id, size);
            self.windows.get_mut(id).expect("it is there").size = old;
        }
        if !was_full && mode != Mode::Fullscreen && self.can_morph(id) {
            let window = &self.windows[id];
            let Size { w, h } = size.unwrap_or(window.size);
            let to = Area {
                at: window.at,
                size: Size {
                    w,
                    h: h + window.bar(),
                },
            };
            self.fly(id, Way::Resizes, from, to);
        }
        self.start_morph(id, from, drawn);
        self.restack()?;
        self.write_position(id)?;
        self.save(id)?;
        self.configure(id, size)
    }

    /// It gets the size back that it had before the full screen.
    fn leave_full_screen(&mut self, id: &str) -> io::Result<()> {
        let mode = self.windows[id].mode_before;
        self.set_mode(id, mode)
    }

    fn toggle_maximized(&mut self, id: &str) -> io::Result<()> {
        if !self.windows[id].resizable || self.windows[id].is_wrapped() {
            return Ok(());
        }
        let mode = match self.windows[id].mode {
            Mode::Floating => Mode::Maximized,
            Mode::Fullscreen => self.windows[id].mode_before,
            _ => Mode::Floating,
        };
        self.set_mode(id, mode)
    }

    fn minimize(&mut self, id: &str, seat: &str) -> io::Result<()> {
        if self.windows[id].phone.is_some() {
            return self.leave_page(id, seat);
        }
        let id = &self.owner(id);
        let mut hidden = self.stack.clone();
        // Its dialogs can't do without it.
        hidden.retain(|w| self.is_in(w, id) && !self.windows[w].minimized);
        let had_active = hidden.iter().any(|w| self.windows[w].active);
        let now = Instant::now();
        if hidden.contains(id) {
            self.fly_away(id, self.seen(id, now));
        }
        for w in &hidden {
            self.set_pace(w, Duration::ZERO, now);
            let window = self.windows.get_mut(w).expect("it is there");
            window.minimized = true;
            window.active = false;
        }
        // It may have been in front of the panels.
        self.restack()?;
        for w in &hidden {
            self.write_position(w)?;
            self.save(w)?;
            self.configure(w, None)?;
        }
        if !had_active {
            let space = self.windows[id].space;
            let is_empty = self.shown_in(space).next().is_none();
            if is_empty && self.spaces.is_full(space) {
                // Another screen would show nothing from now on.
                self.spaces.replace(space, self.spaces.desktop_near(space));
            }
            return Ok(());
        }
        self.stay_on_desk(self.windows[id].space);
        let current = self.spaces.current;
        if self.shown_in(current).next().is_none() {
            // There is nothing in the space of a window that had the screen for itself.
            self.spaces.show(self.spaces.desktop_near(current));
        }
        self.activate_next(seat)
    }

    /// Let a window follow the pointer of a seat until its button is released.
    ///
    /// If this is at `pending`, it may still be a click on something, until the pointer moves.
    fn grab(
        &mut self,
        id: &str,
        seat: &str,
        edges: Option<Edges>,
        pending: Option<Point>,
    ) -> io::Result<()> {
        if self.windows[id].is_box() {
            return Ok(());
        }
        // A sheet can't be moved alone.
        let id = match edges {
            None => &*self.with_sheet(id),
            Some(_) if self.windows[id].is_sheet() => return Ok(()),
            Some(_) => id,
        };
        if let Some(old) = self.drags.remove(seat).map(|d| d.window) {
            // Such as with another finger.
            self.let_go(&old);
            if old != id {
                self.write_position(&old)?;
                self.configure(&old, None)?;
            }
        }
        let window = self.windows.get_mut(id).expect("checked by the caller");
        if edges.is_some() && (window.mode != Mode::Floating || !window.can_resize()) {
            return Ok(());
        }
        window.is_grabbed = true;
        window.resizing = edges.is_some();
        let pull = edges.map(|edges| Pull::new(edges, window.size));
        (window.dragged, window.dropped) = (pull, None);
        let drag = Drag {
            window: id.to_owned(),
            edges,
            from: pending,
            at: window.at,
            size: window.size,
            pointer: pending.unwrap_or_default(),
            is_pending: pending.is_some(),
            courses: Default::default(),
            has_crossed: false,
        };
        self.drags.insert(seat.to_owned(), drag);
        let root = format!("{}-root", window.prefix);
        Emitter::new(&mut self.out).frame(|em| {
            window.write_position(em)?;
            match pending {
                Some(_) => Ok(()),
                None => em.message("capture", &root, &[] as &[Prop]),
            }
        })
    }

    fn drag(&mut self, seat: &str, to: Point, held: Held) -> io::Result<()> {
        let Some(drag) = self.drags.get_mut(seat) else {
            return Ok(());
        };
        drag.pointer = to;
        let from = *drag.from.get_or_insert(to);
        let (dx, dy) = (to.x - from.x, to.y - from.y);
        let id = drag.window.clone();
        let Some(window) = self.windows.get_mut(&id) else {
            return Ok(());
        };
        if drag.is_pending {
            if dx.abs().max(dy.abs()) < CLICK {
                return Ok(());
            }
            drag.is_pending = false;
            let root = format!("{}-root", window.prefix);
            Emitter::new(&mut self.out).frame(|em| em.message("capture", &root, &[] as &[Prop]))?;
        }
        if drag.edges.is_some() {
            // It may have got another mode meanwhile.
            return match window.mode {
                Mode::Floating => self.pull(seat, Point { x: dx, y: dy }, held),
                _ => Ok(()),
            };
        }
        if window.mode != Mode::Floating {
            if dx.abs().max(dy.abs()) < 8.0 {
                return Ok(());
            }
            // It gets smaller, and stays below the pointer.
            let size = window.floating.1;
            let part = ((to.x - window.at.x) / window.size.w.max(1.0)).clamp(0.0, 1.0);
            let at = Point {
                x: from.x - size.w * part,
                y: from.y - BAR / 2.0,
            };
            drag.at = at;
            self.tear_off(&id, at);
            self.leave_full(&id);
            self.restack()?;
            self.configure(&id, (size.w > 0.0).then_some(size))?;
        }
        if self.drag_across(&id, to)
            && let Some(drag) = self.drags.get_mut(seat)
        {
            drag.has_crossed = true;
        }
        let free = self.free(self.windows[&id].space);
        let start = self.drags[seat].at;
        let to_there = Point {
            x: start.x + dx,
            y: start.y + dy,
        };
        let at = self.stop_at_edges(seat, to_there, held);
        // The bar has to stay within reach.
        let lowest = free.at.y + (free.size.h - BAR).max(0.0);
        let window = self.windows.get_mut(&id).expect("it is there");
        window.drag_to(Point {
            x: at.x.round(),
            y: at.y.round().clamp(free.at.y, lowest),
        });
        let snaps = window.resizable && !window.is_dialog;
        self.write_position(&id)?;
        match snaps {
            true => self.show_snap(&id, seat, to),
            false => Ok(()),
        }
    }

    /// Someone doesn't drag it any more. Others still may.
    fn let_go(&mut self, id: &str) {
        let mut drags = self.drags.values().filter(|d| d.window == id);
        let is_resizing = drags.clone().any(|d| d.edges.is_some());
        let is_grabbed = drags.next().is_some();
        if let Some(window) = self.windows.get_mut(id) {
            (window.is_grabbed, window.resizing) = (is_grabbed, is_resizing);
            window.dropped = (!is_resizing).then(Instant::now);
        }
    }

    fn drop(&mut self, seat: &str) -> io::Result<()> {
        let Some(drag) = self.drags.remove(seat) else {
            return Ok(());
        };
        let id = drag.window;
        self.let_go(&id);
        let Some(window) = self.windows.get_mut(&id) else {
            return Ok(());
        };
        if drag.is_pending {
            // It has hardly moved.
            return self.write_position(&id);
        }
        let was_resizing = drag.edges.is_some();
        let has_moved = drag.from.is_some_and(|from| from != drag.pointer);
        if has_moved {
            window.returns = None;
            let size = window.wanted;
            if was_resizing {
                window.stop_following();
            }
            self.see_whether_inside(&id, size);
        }
        let Some(window) = self.windows.get_mut(&id) else {
            return Ok(());
        };
        let snaps = !was_resizing && window.resizable && !window.is_dialog && has_moved;
        if snaps {
            let mode = self.end_snap(seat)?;
            let seen = self.seen(&id, Instant::now());
            let window = self.windows.get_mut(&id).expect("it is there");
            if let Some(mode) = mode {
                // It goes back there, but not to another screen.
                if !drag.has_crossed {
                    window.at = drag.at;
                }
                return self.set_mode_from(&id, mode, seen);
            }
        }
        self.write_position(&id)?;
        self.save(&id)?;
        self.configure(&id, None)?;
        let sheets = self.sheets_of(&id);
        sheets.iter().try_for_each(|s| self.configure(s, None))
    }

    /// Someone has changed a setting.
    fn set(&mut self, name: &str, value: &str) -> io::Result<()> {
        match name {
            "buttons" => self.is_right = value == "right",
            "handle" => value.clone_into(&mut self.handle),
            "menu-bars" => return self.use_menu_bars(value),
            "spaces" => {
                self.spaces.is_together = value == "together";
                self.spaces.align();
                return Ok(());
            }
            _ => {
                if let Some(corner) = name.strip_prefix("corner-") {
                    return self.set_corner(corner, value);
                }
            }
        }
        self.update_look()
    }

    /// Draw the controls again if they look different now.
    fn update_look(&mut self) -> io::Result<()> {
        let appearances = self.others.objects_of_type("appearance").into_iter();
        let appearance = appearances.min_by(|a, b| a.id.cmp(&b.id));
        let look = Look {
            has_handle: match self.handle.as_str() {
                "always" => true,
                "never" => false,
                _ => self.has_touch,
            },
            dock: self.dock_side(),
            says_device: self.desk_says_device(),
            ..Look::read(appearance, self.is_right)
        };
        if look.opening != self.look.opening {
            self.end_flights()?;
        }
        let old = std::mem::replace(&mut self.look, look);
        // The `appearance` can also be what says that this is a phone.
        self.update_devices()?;
        let look = Look {
            says_device: self.desk_says_device(),
            ..look
        };
        self.look = look;
        // Those on a phone find out when they are on a desktop again.
        let is_old = |w: &Window| w.phone.is_none() && w.look != look;
        if look == old && !self.windows.values().any(is_old) {
            return Ok(());
        }
        let with_opening = Look {
            opening: look.opening,
            ..old
        };
        let only_moves_change = old != look && with_opening == look;
        self.follow_menus()?;
        for id in self.stack.clone() {
            if !is_old(&self.windows[&id]) {
                continue;
            }
            if !self.windows[&id].look.is_built_like(&look) {
                self.build_again(&id, look)?;
                continue;
            }
            let window = self.windows.get_mut(&id).expect("it is there");
            let exit = window.exit();
            window.look = look;
            if only_moves_change && window.exit() == exit {
                continue;
            }
            let is_overlay = window.decorations == Decorations::Overlay;
            self.write_position(&id)?;
            if is_overlay {
                self.configure(&id, None)?;
            }
        }
        Ok(())
    }

    /// A theme wants another frame. The content of a window stays where it is, if there is still space
    /// for all of it.
    pub fn build_again(&mut self, id: &str, look: Look) -> io::Result<()> {
        let space = self.windows[id].space;
        let (whole, free) = (self.whole(space), self.free(space));
        let window = self.windows.get_mut(id).expect("it is there");
        let (old, bar) = (window.built(), window.usual_bar());
        window.look = look;
        window.chosen_menu_bar = self.bars.choice(&window.app);
        let was = window.decorations;
        let was_wrapped = window.is_wrapped();
        window.use_sheet_look();
        if window.is_box() || (was_wrapped && window.decorations != was) {
            return self.change_dialog(id, &old);
        }
        // It is made again if it is still needed.
        (window.below, window.room) = (None, Default::default());
        let by = bar - window.usual_bar();
        window.move_frame(by);
        let above = match window.look.has_frame() && !window.is_undecorated() {
            true => window.look.frame().1,
            false => 0.0,
        };
        // Those that are already higher than that stay there.
        let least = (free.at.y + above).min((window.floating.0.y - by).max(free.at.y));
        window.floating.0.y = window.floating.0.y.max(least);
        let is_known = self.size.w > 0.0 && window.is_placed;
        let mode = window.mode;
        let size = match mode {
            _ if by == 0.0 || !is_known => None,
            Mode::Floating => {
                let size = self.fit_theme(id);
                self.keep_inside(id, size);
                size
            }
            _ => window.arrange(whole, free),
        };
        self.read_icon(id);
        let window = &self.windows[id];
        let window_at = window.drawn_at();
        Emitter::new(&mut self.out).frame(|em| window.build_again(em, &old))?;
        self.windows.get_mut(id).expect("it is there").shown_at = window_at;
        self.hang_sheets(id)?;
        self.save(id)?;
        self.configure(id, size)
    }

    /// A theme wants another kind of dialogs, so one that is open goes to where those are. `old` is what
    /// there was of its frame.
    fn change_dialog(&mut self, id: &str, old: &[&'static str]) -> io::Result<()> {
        // Whoever moves it has to start again.
        self.drags.retain(|_, drag| drag.window != id);
        self.let_go(id);
        let window = self.windows.get_mut(id).expect("it is there");
        (window.growth, window.limit, window.dragged) = (None, None, None);
        (window.flashes, window.follows) = (None, false);
        let size = if window.is_sheet() {
            let size = self.hang(id);
            self.windows.get_mut(id).expect("it is there").limit = size;
            size
        } else if window.is_box() {
            self.center(id)
        } else if self.size.w > 0.0 && window.size.w > 0.0 {
            self.place(id)
        } else {
            window.is_placed = false;
            None
        };
        self.read_icon(id);
        let window = self.windows.get_mut(id).expect("it is there");
        window.shown_at = window.drawn_at();
        Emitter::new(&mut self.out).frame(|em| window.build_again(em, old))?;
        self.hang_sheets(id)?;
        self.save(id)?;
        self.configure(id, size)
    }

    /// Someone has pressed what waits for a dialog, so that shows where it is.
    fn flash(&mut self, id: &str) -> io::Result<()> {
        let dialog = self.waits_for(id);
        let Some(window) = self.windows.get_mut(&dialog) else {
            return Ok(());
        };
        if !window.is_dialog || window.bar() == 0.0 {
            return Ok(());
        }
        window.flashes = Some((4, Instant::now() + views::BLINKS));
        self.write_position(&dialog)
    }

    /// Find the icon of the app of a window, if there is one in the title bar, and its name for dialogs.
    fn read_icon(&mut self, id: &str) {
        let icon = self.look.has_icons().then(|| self.icon_of(id)).flatten();
        let is_dialog = self.windows.get(id).is_some_and(|w| w.is_dialog);
        let parent = self.windows.get(id).and_then(|w| w.parent.as_deref());
        let app = || self.app_of(id).or_else(|| self.app_of(parent?));
        let name = is_dialog.then(|| match app() {
            Some(app) => text(app, "name").to_owned(),
            // Most are called like the app.
            None => (parent.and_then(|p| self.windows.get(p)))
                .map_or(String::new(), |w| w.title.clone()),
        });
        if let Some(window) = self.windows.get_mut(id) {
            window.app_icon = icon;
            window.app_name = name.unwrap_or_default();
        }
    }

    /// The icons of apps may be others now.
    fn read_icons(&mut self) -> io::Result<()> {
        if !self.look.has_icons() {
            return Ok(());
        }
        for id in self.stack.clone() {
            if self.windows[&id].phone.is_some() {
                continue;
            }
            let old = self.windows[&id].app_icon.clone();
            self.read_icon(&id);
            let window = &self.windows[&id];
            if window.app_icon != old && window.bar() > 0.0 {
                Emitter::new(&mut self.out).frame(|em| window.draw_bar(em))?;
            }
        }
        Ok(())
    }

    /// Change what someone does with the controls of a window, and draw them.
    fn use_controls(&mut self, id: &str, change: impl FnOnce(&mut Use)) -> io::Result<()> {
        let Some(window) = self.windows.get_mut(id) else {
            return Ok(());
        };
        let old = window.usage;
        change(&mut window.usage);
        match window.usage == old {
            true => Ok(()),
            false => Emitter::new(&mut self.out).frame(|em| window.draw_controls(em)),
        }
    }

    /// Someone has pressed one of the buttons. With `has_alt`, the one for the size does something else.
    fn press(&mut self, id: &str, button: &str, seat: &str, has_alt: bool) -> io::Result<()> {
        match button {
            "close" => self.emit("close", id, &[]),
            "minimize" => self.minimize(id, seat),
            "maximize" => self.press_size(id, has_alt),
            _ => Ok(()),
        }
    }

    /// Events of the buttons and of the bar at the bottom. `None` if it is for something else.
    fn control_event(
        &mut self,
        kind: &EventKind,
        id: &str,
        part: &str,
        props: &[Prop],
    ) -> io::Result<Option<bool>> {
        let seat = prop(props, "seat").unwrap_or_default();
        let is_touch = prop(props, "pointer-type") == Some("touch");
        let buttons = ["close", "minimize", "maximize"];
        let action = buttons.into_iter().find(|b| *b == part);
        let is_primary = prop(props, "button").is_none_or(|b| b == "0");
        // The menu of the button for the size opens if one points at it for long enough.
        match (kind, part) {
            (EventKind::PointerEnter, "maximize") if self.has_pressed_through(point(props)) => {
                self.use_controls(id, |u| *u = Use::default())?;
                self.press(id, "maximize", seat, flag(props, "mod-alt"))?;
                return Ok(Some(true));
            }
            (EventKind::PointerEnter, "maximize") if !is_touch => {
                self.expect_menu(Some(id), seat, false);
            }
            (EventKind::PointerDown, "maximize") if is_primary => {
                self.expect_menu(Some(id), seat, true);
            }
            (_, "maximize") | (EventKind::PointerLeave, "buttons" | "buttons2") => {
                self.expect_menu(None, seat, false);
            }
            _ => {}
        }
        match (kind, part) {
            (EventKind::PointerDown, "menu") => {
                // Two presses only close a window at a button that is nothing but its menu.
                let is_button = self.look.has_menu_button();
                let at = (is_primary && is_button).then(|| point(props));
                self.emit_activate(id, seat)?;
                self.open_button_menu(id, seat, at)?;
            }
            (EventKind::PointerEnter | EventKind::PointerLeave, "menu")
            | (EventKind::PointerUp | EventKind::Click, "menu") => {}
            (EventKind::PointerDown, _) if action.is_some() && !is_primary => {
                if part == "maximize" {
                    self.open_window_menu(id, seat, None)?;
                }
            }
            (EventKind::PointerEnter, "buttons" | "buttons2") => {
                self.keeps_buttons(id, true);
                self.use_controls(id, |u| u.is_open = true)?
            }
            (EventKind::PointerLeave, "buttons" | "buttons2") => {
                // Their menu is about them, so they stay with it.
                let stays = self.keeps_buttons(id, false);
                self.use_controls(id, |u| {
                    if !u.by_touch {
                        (u.is_open, u.at, u.is_down) = (stays, None, false);
                    }
                })?
            }
            (EventKind::PointerEnter, "fullbar") => self.use_full_bar(Some(id)),
            (EventKind::PointerLeave, "fullbar") => self.use_full_bar(None),
            (EventKind::PointerEnter, _) if action.is_some() => {
                self.use_controls(id, |u| (u.at, u.is_down) = (action, false))?;
            }
            (EventKind::PointerLeave, _) if action.is_some() => self.use_controls(id, |u| {
                if u.at == action {
                    (u.at, u.is_down) = (None, false);
                }
            })?,
            (EventKind::PointerDown, _) if action.is_some() => {
                // The first touch only shows what there is, unless one can see that already.
                let signs = self.look.signs;
                self.use_controls(id, |u| {
                    let was_hidden = match signs {
                        Signs::Dots => true,
                        Signs::Squares
                        | Signs::Flat
                        | Signs::Arrows
                        | Signs::Blocks
                        | Signs::Strip
                        | Signs::Wedges => false,
                        // Themes can hide those of windows that aren't active.
                        Signs::Boxes => u.was_behind,
                    };
                    u.skips_click = was_hidden && is_touch && !u.by_touch;
                    if u.skips_click {
                        (u.is_open, u.by_touch) = (true, true);
                    }
                    u.is_down = !u.skips_click;
                })?;
            }
            (EventKind::PointerUp, _) if action.is_some() => {
                self.use_controls(id, |u| u.is_down = false)?;
            }
            (EventKind::Click, _) if let Some(action) = action => {
                let Some(window) = self.windows.get_mut(id) else {
                    return Ok(Some(false));
                };
                if std::mem::take(&mut window.usage.skips_click) {
                    return Ok(Some(true));
                }
                self.use_controls(id, |u| *u = Use::default())?;
                self.press(id, action, seat, flag(props, "mod-alt"))?;
            }
            (EventKind::PointerDown, "handle") => {
                if prop(props, "button") != Some("0") {
                    return Ok(Some(false));
                }
                self.emit_activate(id, seat)?;
                self.show_handles()?;
                self.begin_swipe(id, seat, point(props))?;
            }
            (EventKind::PointerEnter, "handle") => self.show_handles()?,
            _ => return Ok(None),
        }
        Ok(Some(true))
    }

    /// Close what someone has opened with a finger, unless this is in it.
    fn close_controls(&mut self, target: &str) -> io::Result<()> {
        let target = target.split_once(':').map_or(target, |(_, id)| id);
        let part = self.split(target);
        let is_in = part.is_some_and(|(_, p)| {
            p == "buttons"
                || p == "buttons2"
                || ["close", "minimize", "maximize"]
                    .iter()
                    .any(|b| p.starts_with(b))
        });
        let within = part.filter(|_| is_in).map(|(prefix, _)| prefix.to_owned());
        let opened: Vec<_> = (self.windows.iter())
            .filter(|(_, w)| w.usage.by_touch)
            .filter(|(_, w)| Some(&w.prefix) != within.as_ref())
            .map(|(id, _)| id.clone())
            .collect();
        for id in opened {
            self.use_controls(&id, |u| *u = Use::default())?;
        }
        Ok(())
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &EventKind, part: &str, props: &[Prop]) -> io::Result<bool> {
        let part = part.split_once(':').map_or(part, |(_, id)| id);
        if part == "screen" && *kind == EventKind::Resize {
            self.resize_screen(Size {
                w: number(props, "width").unwrap_or(0.0),
                h: number(props, "height").unwrap_or(0.0),
            })?;
            if std::mem::take(&mut self.has_other_scale) {
                self.fit_all()?;
            }
            return Ok(true);
        }
        if let Some(handled) = self.stage_event(kind, part, props)? {
            return Ok(handled);
        }
        let window = self.split(part).and_then(|(p, _)| self.prefixes.get(p));
        let on_phone = window.is_some_and(|w| self.windows[w].phone.is_some());
        if on_phone || !self.has_desk() {
            return self.phone_event(kind, part, props);
        }
        if let Some(handled) = self.drag_event(kind, part, props) {
            return handled;
        }
        if let Some(handled) = self.swipe_event(kind, part, props)? {
            return Ok(handled);
        }
        if let Some(handled) = self.overview_event(kind, part, props)? {
            return Ok(handled);
        }
        if let Some(handled) = self.title_event(kind, part, props)? {
            return Ok(handled);
        }
        let Some((prefix, part)) = part.split_once("-").and_then(|_| self.split(part)) else {
            return Ok(false);
        };
        let Some(id) = self.prefixes.get(prefix).cloned() else {
            return Ok(false);
        };
        let part = part.to_owned();
        if let Some(handled) = self.remote_event(kind, &id, &part)? {
            return Ok(handled);
        }
        let seat = prop(props, "seat").unwrap_or_default();
        let is_primary = prop(props, "button") == Some("0");
        if *kind == EventKind::PointerDown {
            if !self.has_touch && prop(props, "pointer-type") == Some("touch") {
                self.has_touch = true;
                self.update_look()?;
            }
            if part == "root" {
                self.show_handles()?;
                self.close_controls(prop(props, "target").unwrap_or_default())?;
                if let Some(window) = self.windows.get_mut(&id) {
                    window.usage.was_behind = !window.active;
                    // A button may get this one, which we don't know about then.
                    window.usage.was_clicked = false;
                }
            }
        }
        // What the app does nothing with next to our buttons is for the window, unless there is a title
        // bar for that.
        let is_at_top = {
            let window = &self.windows[&id];
            let y = point(props).y - window.content().y - window.pushed();
            window.bar() == 0.0 && y < window.toolbar()
        };
        let is_full = self.windows[&id].mode == Mode::Fullscreen;
        if part == "root"
            && matches!(kind, EventKind::PointerMove | EventKind::PointerLeave)
            && self.windows[&id].is_pushed()
        {
            let is_there = is_at_top && *kind == EventKind::PointerMove;
            self.use_full_bar(is_there.then_some(id.as_str()));
        }
        // What waits for a dialog doesn't get clicks. Its buttons work, and it can be moved.
        let waits = !matches!(part.as_str(), "close" | "minimize" | "maximize" | "handle")
            && !flag(props, "mod-meta")
            && self.waits_for(&id) != id;
        if *kind == EventKind::PointerDown && waits {
            self.activate(&id, seat)?;
            self.flash(&id)?;
            // It comes here first, also if it is for our own bar.
            let target = prop(props, "target").unwrap_or_default();
            let target = target.split_once(':').map_or(target, |(_, id)| id);
            let is_ours = self
                .split(target)
                .is_some_and(|(p, _)| p == self.windows[&id].prefix);
            if part == "root" {
                if !is_ours && is_at_top && is_primary && !is_full {
                    self.grab(&id, seat, None, None)?;
                }
                return Ok(!is_ours);
            }
        }
        if matches!(part.as_str(), "proxy" | "clip") {
            let window = &self.windows[&id];
            let (prefix, path) = (window.prefix.clone(), window.shown_path().to_owned());
            return self.proxy_event(kind, (&prefix, &part), &path, props);
        }
        if let Some(handled) = self.tab_event(kind, &id, &part, props)? {
            return Ok(handled);
        }
        if !waits && let Some(handled) = self.title_pressed(kind, &id, &part, props)? {
            return Ok(handled);
        }
        if let Some(handled) = self.control_event(kind, &id, &part, props)? {
            return Ok(handled);
        }
        let is_in_strip = part == "content" && is_at_top;
        let has_menu = part == "bar" || part == "fullbar" || is_in_strip;
        match (kind, part.as_str()) {
            (EventKind::PointerDown, _) if has_menu && prop(props, "button") == Some("2") => {
                if self.windows[&id].is_dialog {
                    return Ok(true);
                }
                self.open_window_menu(&id, seat, Some(point(props)))?;
                Ok(true)
            }
            (EventKind::PointerDown, "content") if is_primary && is_in_strip => {
                self.emit_activate(&id, seat)?;
                // One that fills the screen stays there, as with its title bar.
                if !is_full {
                    self.grab(&id, seat, None, Some(point(props)))?;
                }
                Ok(true)
            }
            (EventKind::Click, "content") if is_in_strip => {
                if let Some(window) = self.windows.get_mut(&id) {
                    window.usage.was_clicked = true;
                }
                Ok(true)
            }
            // Two clicks on a button of the app aren't about the window.
            (EventKind::DblClick, "content")
                if is_in_strip && self.windows[&id].usage.was_clicked =>
            {
                self.zoom_by_title(&id)?;
                Ok(true)
            }
            (_, "content") => Ok(false),
            (EventKind::PointerDown, "root") if is_primary && flag(props, "mod-meta") => {
                // Any part of it will do, and it stays behind others.
                self.press_title(prop(props, "target"), seat, point(props));
                self.grab(&id, seat, None, None)?;
                Ok(true)
            }
            (EventKind::PointerDown, "root") => {
                // Whatever is below the pointer gets it, too.
                self.used_by(&id, seat);
                let window = self.windows.get_mut(&id).expect("it has a prefix");
                let waits = !window.active && flag(props, "on-draggable");
                let was_waiting = std::mem::replace(&mut window.raises_on_click, waits);
                if waits || was_waiting {
                    self.write_position(&id)?;
                }
                if !waits {
                    self.raise(&id)?;
                }
                Ok(false)
            }
            (EventKind::Click, "root") => {
                let window = self.windows.get_mut(&id).expect("it has a prefix");
                if std::mem::take(&mut window.raises_on_click) {
                    self.write_position(&id)?;
                    self.raise(&id)?;
                }
                Ok(false)
            }
            (EventKind::PointerDown, "bar") if is_primary => {
                self.emit_activate(&id, seat)?;
                self.grab(&id, seat, None, Some(point(props)))?;
                Ok(true)
            }
            (EventKind::PointerDown, "fullbar") => Ok(true),
            (EventKind::DblClick, "bar" | "fullbar") => {
                // It does what there is no button for.
                match self.look.buttons == Buttons::SplitZoom && part == "bar" {
                    true => self.minimize(&id, seat)?,
                    false => self.zoom_by_title(&id)?,
                }
                Ok(true)
            }
            (EventKind::PointerDown, name) if name.starts_with(menubar::MENUS) => Ok(true),
            (EventKind::PointerDown, edges) if is_primary => {
                let edges = Edges::parse(edges);
                if self.look.frame_moves() && !edges.is_corner() {
                    self.emit_activate(&id, seat)?;
                    self.grab(&id, seat, None, Some(point(props)))?;
                    return Ok(true);
                }
                self.grab(&id, seat, Some(edges), None)?;
                Ok(true)
            }
            (EventKind::PointerMove, "root") if self.drags.contains_key(seat) => {
                let is_up = prop(props, "buttons").is_none();
                if is_up && self.drags[seat].is_pending {
                    // Whoever got to know that the button was released hasn't told us.
                    self.drop(seat)?;
                } else {
                    self.drag(seat, point(props), Held::read(props))?;
                }
                Ok(true)
            }
            // It was so fast that nothing else says that it has moved.
            (EventKind::PointerLeave, "root")
                if self.drags.get(seat).is_some_and(|d| d.is_pending) =>
            {
                match prop(props, "buttons") {
                    Some(_) => self.drag(seat, point(props), Held::read(props))?,
                    // It was only a click.
                    None => self.drop(seat)?,
                }
                Ok(true)
            }
            (EventKind::PointerUp | EventKind::LostPointerCapture, "root") => {
                // Losing the capture isn't about any seat.
                let seat = match prop(props, "seat") {
                    Some(seat) => Some(seat.to_owned()),
                    None => {
                        let mut drags = self.drags.iter();
                        drags.find(|(_, d)| d.window == id).map(|(s, _)| s.clone())
                    }
                };
                let handled = seat.as_ref().is_some_and(|s| self.drags.contains_key(s));
                let seat = seat.unwrap_or_default();
                let title = self.clicked_title(&seat);
                self.drop(&seat)?;
                if let Some((path, at)) = title.filter(|_| *kind == EventKind::PointerUp) {
                    self.open_path_menu(&path, &seat, at)?;
                }
                Ok(handled)
            }
            (EventKind::KeyDown, "root") => self.key(&id, seat, props),
            _ => Ok(false),
        }
    }

    /// `app_-main-bar` → `app_-main` and `bar`. Parts can have a `-`, too.
    fn split<'a>(&self, part: &'a str) -> Option<(&'a str, &'a str)> {
        let dashes = part.match_indices('-').map(|(i, _)| i).rev();
        dashes
            .map(|i| (&part[..i], &part[i + 1..]))
            .find(|(prefix, _)| self.prefixes.contains_key(*prefix))
    }

    /// All windows of the app that one belongs to, but no dialogs
    fn same_app(&self, id: &str) -> Vec<String> {
        let id = self.group(id);
        let app = self.windows.get(&id).map(|w| w.app.clone());
        let client = id.split(':').next();
        let is_same = |w: &String| {
            let window = &self.windows[w];
            window.parent.is_none()
                && w.split(':').next() == client
                && Some(&window.app) == app.as_ref()
                && (*w == id || !window.app.is_empty())
        };
        self.stack.iter().filter(|w| is_same(w)).cloned().collect()
    }

    fn emit_activate(&mut self, id: &str, seat: &str) -> io::Result<()> {
        let id = self.waits_for(id);
        self.used_by(&id, seat);
        self.emit("activate", &id, &[Prop::val("seat", seat)])
    }

    /// Keys for windows, before the app gets them.
    fn key(&mut self, id: &str, seat: &str, props: &[Prop]) -> io::Result<bool> {
        let (alt, meta) = (flag(props, "mod-alt"), flag(props, "mod-meta"));
        let ctrl = flag(props, "mod-ctrl");
        let key = prop(props, "key").unwrap_or_default();
        if key == "Escape" && self.peek.is_some() {
            self.act("show-desktop", seat)?;
            return Ok(true);
        }
        if ctrl && meta && !alt && key == "f" {
            match self.windows.get(id).map(|w| w.mode) {
                Some(Mode::Fullscreen) => self.leave_full_screen(id)?,
                _ => self.set_mode(id, Mode::Fullscreen)?,
            }
            return Ok(true);
        }
        if self.keys == KeyStyle::Mac {
            // Command with arrows moves in text there.
            match key {
                _ if ctrl && alt && key.starts_with("Arrow") => {}
                "m" if meta && !ctrl => {
                    self.minimize(id, seat)?;
                    return Ok(true);
                }
                "q" if meta && !ctrl && !flag(props, "mod-shift") && self.opener.is_some() => {
                    // It knows which processes there are, and what else the app has.
                    let opener = self.opener.clone().unwrap_or_default();
                    let window = [Prop::val("window", self.group(id))];
                    self.quits += 1;
                    let seq = self.quits;
                    Emitter::new(&mut self.out)
                        .frame(|em| em.request("quit", seq, &opener, &window))?;
                    return Ok(true);
                }
                "h" | "q" if meta && !ctrl && !flag(props, "mod-shift") => {
                    let on_phone = |w: &String| self.windows[w].phone.is_some();
                    let mut all = self.same_app(id);
                    let is_here = self.windows.get(id).map(|w| w.phone.is_some());
                    all.retain(|w| key == "q" || Some(on_phone(w)) == is_here);
                    for w in all {
                        match key {
                            "h" => self.minimize(&w, seat)?,
                            _ => self.emit("close", &w, &[])?,
                        }
                    }
                    return Ok(true);
                }
                _ if key.starts_with("Arrow") => return Ok(false),
                _ => {}
            }
        }
        if ctrl && alt && meta && self.has_several() {
            let to = match key {
                "ArrowLeft" => "previous",
                "ArrowRight" => "next",
                _ => "",
            };
            if !to.is_empty() {
                self.move_to_screen(id, to, seat)?;
                return Ok(true);
            }
        }
        let for_arrows = meta || (ctrl && alt);
        match key {
            "F4" if alt => self.emit("close", id, &[])?,
            _ if for_arrows && key.starts_with("Arrow") => {
                let mode = self.windows.get(id).map(|w| w.mode).unwrap_or_default();
                self.set_mode(id, towards(mode, key))?;
            }
            _ if ctrl && alt && !meta => {
                let Some(mode) = by_key(prop(props, "code").unwrap_or_default()) else {
                    return Ok(false);
                };
                self.set_mode(id, mode)?;
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn read_scale(&mut self) {
        let displays = self.others.objects_of_type("display").into_iter();
        let scale = displays.map(|d| text(d, "scale")).next();
        let new = scale.unwrap_or_default().to_owned();
        if new != self.scale {
            let old = std::mem::replace(&mut self.scale, new);
            self.has_other_scale |= !old.is_empty();
        }
    }

    /// Make windows smaller that are too large since everything is larger, and show all of them.
    fn fit_all(&mut self) -> io::Result<()> {
        for id in self.stack.clone() {
            let window = &self.windows[&id];
            let free = self.free(window.space);
            // `lay_out_all` has done that on a phone.
            if window.is_box() || !window.is_placed || window.phone.is_some() {
                continue;
            }
            let Some(size) = self.fit(&id) else {
                continue;
            };
            let window = self.windows.get_mut(&id).expect("it is there");
            let end = Point {
                x: free.at.x + free.size.w - size.w,
                y: free.at.y + free.size.h - size.h - window.bar(),
            };
            window.at = Point {
                x: window.at.x.min(end.x).max(free.at.x),
                y: window.at.y.min(end.y).max(free.at.y),
            };
            self.write_position(&id)?;
            self.save(&id)?;
            self.configure(&id, Some(size))?;
        }
        Ok(())
    }

    /// There are more or fewer screens, or they are somewhere else.
    fn change_screens(&mut self) -> io::Result<()> {
        if self.read_screens()? {
            self.follow_screens()?;
            self.arrange_all()?;
            self.show_active();
        }
        match std::mem::take(&mut self.has_other_scale) {
            true => self.fit_all(),
            false => Ok(()),
        }
    }

    /// Whoever has the focus in the full screen of a screen that is gone goes on seeing that on another one.
    fn show_active(&mut self) {
        if self.overview.is_some() || self.peek.is_some() {
            return;
        }
        let is_active = |w: &&Window| w.active && w.phone.is_none();
        let space = self.windows.values().find(is_active).map(|w| w.space);
        if let Some(space) = space.filter(|s| !self.spaces.is_shown(*s)) {
            self.spaces.show(space);
        }
    }

    /// What each screen is may be something else, or the main one another one.
    fn follow_screens(&mut self) -> io::Result<()> {
        match self.look.says_device == self.desk_says_device() {
            true => self.update_devices(),
            false => self.update_look(),
        }
    }

    fn resize_screen(&mut self, size: Size) -> io::Result<()> {
        if size.w <= 0.0 || size.h <= 0.0 {
            // Reserved space can be known before the screen is.
            return Ok(());
        }
        let is_first = !self.knows_screen();
        self.size = size;
        if self.read_screens()? {
            self.follow_screens()?;
        }
        self.arrange_all()?;
        // Until there was a screen, nobody could have the focus.
        match is_first {
            true => self.activate_next(""),
            false => Ok(()),
        }
    }
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let mut daemon = Daemon::new(io::stdout());
    Emitter::new(io::stdout())
        .frame(|em| {
            em.claim_many(&["app-window", "document-title", panels::KIND])?;
            for name in MESSAGES {
                em.handle(&format!("app-window?{name}"))?;
            }
            em.observe("key-bindings")?;
            em.observe("opener")?;
            em.observe("screen")?;
            for name in OTHERS {
                em.observe(name)?;
            }
            byo_write!(em,
                +setting buttons domain=windows key=buttons default=left
                +setting handle domain=windows key=handle default=auto
                +setting corner-top-left domain=windows key=corner-top-left default=none
                +setting corner-top-right domain=windows key=corner-top-right default=none
                +setting corner-bottom-left domain=windows key=corner-bottom-left default=none
                +setting menu-bars domain=windows key=menu-bars default=""
                +setting spaces domain=windows key=spaces default=separate
                +setting corner-bottom-right domain=windows key=corner-bottom-right default=none
            )?;
            // Only there to know how large the screen is.
            byo_write!(em,
                +view screen class="absolute left-0 top-0 w-full h-full pointer-events-none"
                    order="-1000" events="resize" focusable
            )
        })
        .expect("can't write to stdout");

    if let Err(e) = daemon.write_shortcuts() {
        tracing::warn!("can't write: {e}");
    }
    let (sender, inputs) = mpsc::channel();
    std::thread::spawn(move || {
        let mut buffer = [0u8; 8192];
        loop {
            match io::stdin().lock().read(&mut buffer) {
                Ok(0) => break,
                Ok(n) if sender.send(buffer[..n].to_vec()).is_err() => break,
                Ok(_) => {}
                Err(e) => {
                    tracing::warn!("can't read stdin: {e}");
                    break;
                }
            }
        }
    });
    let mut scanner = Scanner::new();
    loop {
        let now = Instant::now();
        let wait = match daemon.next_wake() {
            Some(at) => at.saturating_duration_since(now),
            None => Duration::from_secs(3600),
        };
        match inputs.recv_timeout(wait) {
            Ok(input) => scanner.feed(&input, &mut daemon),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        // Also if there is always something to read
        if let Err(e) = daemon.wake(Instant::now()) {
            tracing::warn!("can't write: {e}");
        }
    }
}

#[cfg(test)]
mod tests;
