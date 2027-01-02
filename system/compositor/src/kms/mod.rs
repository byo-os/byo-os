//! The compositor right on a Linux console, without winit, wgpu, cage, Wayland or X11. See `KMS.md`.
//!
//! [`session`] is who lets us use the devices, [`card`] and [`fbdev`] are screens, and [`input`] is what people do. To everyone
//! else, each screen is a window that fills a monitor, as with winit. The loop is here: it waits for all of them at once.

mod card;
mod console;
mod fbdev;
mod head;
mod hotplug;
mod input;
mod library;
mod session;

use std::cell::RefCell;
use std::os::fd::{AsFd, AsRawFd, RawFd};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bevy::app::{AppExit, PluginsState};
use bevy::prelude::*;
use bevy::tasks::tick_global_task_pools_on_main_thread;
use bevy::window::{CursorIcon, CursorOptions, Monitor, PrimaryWindow, RequestRedraw, WindowMode};

use crate::pointer::Pointer;
use crate::screens::{
    Abilities, FollowsMonitors, ForMonitor, ScreenSettingsProps, Screens, full_window, id_of,
    way_to_content,
};
use crate::software::output::Outputs;
use crate::style::theme::Made;
use crate::wake::Waker;
use card::{Card, KmsHead};
use console::{Bell, Guard};
use fbdev::{FbHead, Opened};
use head::{Head, Mode, Shared, depth_of, format_for};
use hotplug::Hotplug;
use input::{Hands, Source};
use session::{Change, Session};

/// It updates at least this often, like an app with windows that nobody uses.
const REST: Duration = Duration::from_secs(5);

/// While someone else has the screen, things only move this often.
const AWAY: Duration = Duration::from_millis(250);

/// After a screen was plugged in, its driver says so several times.
const SETTLES: Duration = Duration::from_millis(150);

/// How often to try to open a new card, and how long to wait in between
const TRIES: u32 = 5;
const AGAIN: Duration = Duration::from_secs(1);

/// What someone wants a screen to show
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Wish {
    mode: Option<Mode>,
    depth: Option<u32>,
}

impl Wish {
    fn of(mode: Option<&str>, depth: Option<&str>) -> Self {
        Self {
            mode: mode.and_then(Mode::parse),
            depth: depth.and_then(|d| d.parse().ok()),
        }
    }

    fn or(self, other: Self) -> Self {
        Self {
            mode: self.mode.or(other.mode),
            depth: self.depth.or(other.depth),
        }
    }
}

/// What the arguments say: `--kms`, or `--kms=/dev/dri/card1` for a certain one, and `--mode 1024x768` and `--depth 16` for
/// all screens that nobody has said anything else about
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Options {
    path: Option<PathBuf>,
    wish: Wish,
}

impl Options {
    /// `None` if there is no `--kms`. A session says it with `BYO_KMS`, which is `wanted` here: `1` or a path. That only counts
    /// for the compositor that has the whole screen, as others can be started in the same session.
    pub fn from_args(args: &[String], wanted: Option<&str>) -> Result<Option<Self>, String> {
        let is_whole = args.iter().any(|arg| arg == "--fullscreen");
        let wanted = wanted.filter(|w| is_whole && !matches!(*w, "" | "0"));
        let mut found = wanted.map(|wanted| Self {
            path: wanted.starts_with('/').then(|| wanted.into()),
            ..Self::default()
        });
        let mut wish = Wish::default();
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let (name, value) = match arg.split_once('=') {
                Some((name, value)) => (name, Some(value)),
                None => (arg.as_str(), None),
            };
            match name {
                "--kms" => {
                    found.get_or_insert_default().path = value.map(PathBuf::from);
                }
                "--mode" | "--depth" => {
                    let value = match value {
                        Some(value) => value,
                        None => args.next().map_or("", String::as_str),
                    };
                    let new = match name {
                        "--mode" => Wish::of(Some(value), None),
                        _ => Wish::of(None, Some(value)),
                    };
                    if new == Wish::default() {
                        return Err(format!("{name} {value}"));
                    }
                    wish = new.or(wish);
                }
                _ => {}
            }
        }
        Ok(found.map(|options| Self { wish, ..options }))
    }
}

/// The console is ours, and the screens can be opened.
pub struct Start {
    options: Options,
    session: Session,
    /// Without KMS
    plain: Option<Opened>,
    guard: Option<Guard>,
}

impl Start {
    /// Call this while there are no other threads.
    pub fn new(options: Options) -> Result<Self, String> {
        let is_plain = |path: &Path| path.to_string_lossy().starts_with("/dev/fb");
        let plain = match &options.path {
            Some(path) => is_plain(path).then(|| path.clone()),
            None => card::cards().is_empty().then(|| "/dev/fb0".into()),
        };
        let wrong = |path: &Path, e: std::io::Error| format!("{}: {e}", path.display());
        let plain = match plain {
            Some(path) => Some(Opened::new(&path).map_err(|e| wrong(&path, e))?),
            None => None,
        };
        let kept = plain.as_ref().and_then(|p| p.kept().ok());
        let (session, guard) =
            session::start(kept).map_err(|e| format!("I can't have this console: {e}"))?;
        Ok(Self {
            options,
            session,
            plain,
            guard,
        })
    }

    /// Have the app run here. It has to have windows, but no loop of its own, and draw without a GPU.
    pub fn build(self, app: &mut App) {
        let bell = Arc::new(Bell::new().expect("a program can have that many files"));
        let waker = bell.clone();
        app.insert_resource(Waker::new(move || waker.ring()))
            .insert_resource(FollowsMonitors)
            .insert_non_send(Outputs::default());
        app.set_runner(move |app| self.run(app, bell));
    }

    fn run(self, mut app: App, bell: Arc<Bell>) -> AppExit {
        while app.plugins_state() == PluginsState::Adding {
            tick_global_task_pools_on_main_thread();
        }
        app.finish();
        app.cleanup();
        let mut kms = match Kms::new(self, bell) {
            Ok(kms) => kms,
            Err(e) => {
                error!("there is nothing to show anything on: {e}");
                return AppExit::error();
            }
        };
        kms.find_screens(app.world_mut());
        if kms.screens.is_empty() {
            warn!("no screen is connected, so I wait for one");
        }
        kms.run(&mut app)
    }
}

/// A screen, and what stands for it
struct Seen {
    head: Shared,
    window: Entity,
    monitor: Entity,
    /// The card, and what is plugged into it. `None` without KMS
    plug: Option<(Rc<Card>, card::Plug, drm::control::crtc::Handle)>,
    /// What was asked for last, so that it is only tried once
    asked: Option<Wish>,
}

/// The pointer as it was asked for, and for a screen that is turned so far
type HandOf = (Option<CursorIcon>, &'static str, u8, u32);

struct Kms {
    screens: Vec<Seen>,
    cards: Vec<Rc<Card>>,
    hotplug: Option<Hotplug>,
    input: Box<dyn Source>,
    hands: Hands,
    /// What the keyboards show
    lights: input::Lights,
    hand: Option<(HandOf, Option<Arc<Pointer>>)>,
    bell: Arc<Bell>,
    options: Options,
    /// When to look again what is plugged in
    looks: Option<Instant>,
    /// How often a new card couldn't be opened, as nobody has given us the right to do that yet
    tries: u32,
    /// These have to be the last ones that end.
    session: Session,
    _guard: Option<Guard>,
}

impl Kms {
    fn new(start: Start, bell: Arc<Bell>) -> Result<Self, String> {
        let Start {
            options,
            session,
            plain,
            guard,
        } = start;
        let mut cards = Vec::new();
        let mut screens = Vec::new();
        if let Some(plain) = plain {
            let head = FbHead::new(plain)?;
            screens.push(Seen {
                head: Shared(Rc::new(RefCell::new(head))),
                window: Entity::PLACEHOLDER,
                monitor: Entity::PLACEHOLDER,
                plug: None,
                asked: None,
            });
        } else {
            let paths = match &options.path {
                Some(path) => vec![path.clone()],
                None => card::cards(),
            };
            let mut wrong = String::new();
            for path in paths {
                match Card::open(&path, session.clone()) {
                    Ok(card) => cards.push(Rc::new(card)),
                    Err(e) => {
                        info!("{e}");
                        wrong = e;
                    }
                }
            }
            if cards.is_empty() {
                return Err(wrong);
            }
        }
        let hotplug = Hotplug::new();
        if let Err(e) = &hotplug {
            warn!("nobody says what is plugged in later: {e}");
        }
        Ok(Self {
            screens,
            cards,
            hotplug: hotplug.ok(),
            input: input::open(&session),
            hands: Hands::new(),
            lights: input::Lights::default(),
            hand: None,
            bell,
            options,
            looks: None,
            tries: 0,
            session,
            _guard: guard,
        })
    }

    /// Drivers can be loaded later, and take the card away from the one that only shows the picture of the firmware.
    fn find_cards(&mut self) {
        if self.cards.is_empty() && self.screens.iter().any(|s| s.plug.is_none()) {
            // Without KMS
            return;
        }
        self.cards.retain(|card| card.is_there());
        if self.options.path.is_some() || !self.session.is_active() {
            return;
        }
        let mut has_failed = false;
        for path in card::cards() {
            if self.cards.iter().any(|card| card.path == path) {
                continue;
            }
            match Card::open(&path, self.session.clone()) {
                Ok(card) => self.cards.push(Rc::new(card)),
                Err(e) => {
                    info!("{e}");
                    has_failed = true;
                }
            }
        }
        self.tries = if has_failed { self.tries + 1 } else { 0 };
        if has_failed && self.tries < TRIES {
            self.looks = Some(Instant::now() + AGAIN);
        }
    }

    /// Have a window for each screen that is there now.
    fn find_screens(&mut self, world: &mut World) {
        let is_first = self.screens.iter().all(|s| s.window == Entity::PLACEHOLDER);
        let mut left = std::mem::take(&mut self.screens);
        let mut all = Vec::new();
        for card in &self.cards {
            let plugs = card.plugs(!is_first).unwrap_or_default();
            let (new, mut kept) = (plugs.into_iter(), Vec::new());
            let mut wanted = Vec::new();
            for plug in new {
                let is_it = |s: &Seen| matches!(&s.plug, Some((c, p, _)) if Rc::ptr_eq(c, card) && *p == plug);
                match left.iter().position(is_it) {
                    Some(at) => kept.push(left.remove(at)),
                    None => wanted.push(plug),
                }
            }
            let used: Vec<_> = (kept.iter())
                .filter_map(|s| s.plug.as_ref().map(|p| p.2))
                .collect();
            all.append(&mut kept);
            if wanted.is_empty() {
                continue;
            }
            // Those that are other ones at the same plug keep their window.
            let mut windows = Vec::new();
            left.retain(|old| {
                let same = old.plug.as_ref().filter(|(c, ..)| Rc::ptr_eq(c, card));
                let same = same.and_then(|(_, old, _)| wanted.iter().find(|w| w.name == old.name));
                if let Some(plug) = same {
                    windows.push((plug.name.clone(), old.window, old.monitor));
                    // Its screen has to be free before.
                    world.non_send_mut::<Outputs>().0.remove(&old.window);
                }
                same.is_none()
            });
            for mut head in card.heads(&wanted, &used) {
                let window = windows.iter().find(|w| w.0 == head.plug.name);
                let (window, monitor) =
                    window.map_or((Entity::PLACEHOLDER, Entity::PLACEHOLDER), |w| (w.1, w.2));
                if !self.session.is_active() {
                    head.leave();
                }
                all.push(Seen {
                    plug: Some((card.clone(), head.plug.clone(), head.crtc)),
                    head: Shared(Rc::new(RefCell::<KmsHead>::new(head))),
                    window,
                    monitor,
                    asked: None,
                });
            }
        }
        if all.is_empty() {
            // Those that were there stay, as if they were only turned off. Otherwise, the desktop would end.
            self.screens = left;
        } else {
            for old in left {
                if old.window != Entity::PLACEHOLDER {
                    info!("{} is gone", old.head.0.borrow().name());
                    world.despawn(old.window);
                    world.despawn(old.monitor);
                } else {
                    all.insert(0, old);
                }
            }
            self.screens = all;
        }
        self.apply_wishes(world);
        self.make_windows(world);
    }

    /// Have each window and monitor be as its screen is now.
    fn make_windows(&mut self, world: &mut World) {
        let mut x = 0;
        for (i, seen) in self.screens.iter_mut().enumerate() {
            let head = seen.head.0.borrow();
            let (mode, name) = (head.mode(), head.name().to_owned());
            let scale = pixel_ratio(mode.size, head.millimeters());
            let modes = head.modes();
            let monitor = Monitor {
                name: Some(name.clone()),
                physical_width: mode.size.x,
                physical_height: mode.size.y,
                physical_position: IVec2::new(x, 0),
                refresh_rate_millihertz: (mode.refresh > 0).then_some(mode.refresh),
                scale_factor: scale.into(),
                video_modes: Vec::new(),
            };
            x += mode.size.x as i32;
            let mut depths: Vec<u32> = head.formats().iter().map(|f| depth_of(*f)).collect();
            depths.sort_unstable_by(|a, b| b.cmp(a));
            depths.dedup();
            let mut texts: Vec<String> = Vec::new();
            for mode in modes.iter().map(Mode::to_string) {
                if !texts.contains(&mode) {
                    texts.push(mode);
                }
            }
            let abilities = Abilities {
                mode: mode.to_string(),
                modes: texts,
                depth: depth_of(seen.head.0.borrow().format()),
                depths,
            };
            if seen.window == Entity::PLACEHOLDER {
                info!("{name}: {} with {} bits", abilities.mode, abilities.depth);
                seen.monitor = world.spawn(monitor).id();
                let mut window = full_window(MonitorSelection::Entity(seen.monitor));
                window.focused = i == 0;
                // It is the screen itself, also if that is the one of a phone.
                window.mode =
                    WindowMode::BorderlessFullscreen(MonitorSelection::Entity(seen.monitor));
                let on = ForMonitor::new(seen.monitor, name);
                seen.window = world.spawn((window, on)).id();
                let mut primary = world.query_filtered::<(), With<PrimaryWindow>>();
                if primary.iter(world).next().is_none() {
                    world.entity_mut(seen.window).insert(PrimaryWindow);
                }
            } else {
                world.entity_mut(seen.monitor).insert(monitor);
            }
            drop(head);
            let mut entity = world.entity_mut(seen.window);
            entity.insert(abilities);
            if let Some(mut window) = entity.get_mut::<Window>()
                && window.physical_size() != mode.size
            {
                let resolution = &mut window.resolution;
                resolution.set_scale_factor(scale);
                resolution.set_physical_resolution(mode.size.x, mode.size.y);
                let logical = mode.size.as_vec2() / resolution.scale_factor();
                let (width, height) = logical.into();
                let size = bevy::window::WindowResized {
                    window: seen.window,
                    width,
                    height,
                };
                crate::engine::send(world, size);
            }
            let mut outputs = world.non_send_mut::<Outputs>();
            (outputs.0.entry(seen.window)).or_insert_with(|| Box::new(seen.head.clone()));
        }
    }

    /// Show what the settings say. Returns whether anything is different now.
    fn apply_wishes(&mut self, world: &mut World) -> bool {
        let mut wishes: Vec<_> = world
            .query::<(&ScreenSettingsProps, &Made)>()
            .iter(world)
            .map(|(props, made)| (made.0, props.clone()))
            .collect();
        wishes.sort_by_key(|(made, _)| *made);
        let mut has_changed = false;
        for seen in &mut self.screens {
            let mut head = seen.head.0.borrow_mut();
            let id = id_of(head.name());
            let own = (wishes.iter().rev()).find(|(_, p)| p.name.as_deref() == Some(&*id));
            let own = own.map(|(_, p)| Wish::of(p.mode.as_deref(), p.depth.as_deref()));
            let wish = own.unwrap_or_default().or(self.options.wish);
            if seen.asked == Some(wish) {
                continue;
            }
            seen.asked = Some(wish);
            let mode = wish.mode.unwrap_or(head.modes()[0]);
            let format = format_for(wish.depth, head.formats());
            let usual = head.formats()[0];
            let format = match (wish.depth, format) {
                (Some(_), Some(format)) => format,
                (Some(depth), None) => {
                    warn!("{} can't show {depth} bits", head.name());
                    usual
                }
                (None, _) => usual,
            };
            let before = (head.mode(), head.format());
            if let Err(e) = head.change(mode, format) {
                warn!("the screen stays as it is: {e}");
            }
            has_changed |= before != (head.mode(), head.format());
        }
        has_changed
    }

    fn run(mut self, app: &mut App) -> AppExit {
        if !self.session.is_active() {
            self.leave(app.world_mut());
        }
        let mut is_moving = true;
        loop {
            let start = Instant::now();
            self.hands.repeat(app.world_mut(), start);
            self.hands.settle(app.world_mut());
            app.update();
            if let Some(exit) = app.should_exit() {
                // The screens first, and then the console
                app.world_mut().remove_non_send::<Outputs>();
                return exit;
            }
            let world = app.world_mut();
            if self.apply_wishes(world) {
                self.make_windows(world);
                is_moving = true;
            }
            self.show_pointer(world);
            let redraws = world.get_resource::<Messages<RequestRedraw>>();
            is_moving |= redraws.is_some_and(|m| m.iter_current_update_messages().next().is_some());
            self.wait(world, start, std::mem::take(&mut is_moving));
        }
    }

    /// Wait until it is time for an update: when something has happened, but not before the screens can show it.
    fn wait(&mut self, world: &mut World, start: Instant, is_moving: bool) {
        let mut is_due = is_moving;
        let mut was_drawn = false;
        loop {
            let now = Instant::now();
            let clocks = self.screens.iter().map(|s| s.head.0.borrow().clock());
            let busy = clocks.filter_map(|c| c.left(now)).max();
            was_drawn |= busy.is_some();
            // If nothing was drawn, there is no clock, but still no point in doing it more often.
            let frame = match self.session.is_active() {
                true => self.interval(),
                false => AWAY,
            };
            let early = match was_drawn {
                true => Duration::ZERO,
                false => (start + frame).saturating_duration_since(now),
            };
            let rest = (start + REST).saturating_duration_since(now);
            let next = [self.hands.next_repeat(), self.looks].into_iter().flatten();
            let next = next.map(|at| at.saturating_duration_since(now)).min();
            let time = match is_due {
                true => busy.unwrap_or_default().max(early),
                false => next.map_or(rest, |next| next.min(rest)),
            };
            if time.is_zero() && (is_due || busy.is_none()) {
                break;
            }
            is_due |= self.listen(world, time.max(Duration::from_micros(100)));
            if self.looks.is_some_and(|at| at <= Instant::now()) {
                self.looks = None;
                self.find_cards();
                self.find_screens(world);
                is_due = true;
            }
        }
    }

    /// The shortest time between two pictures of any screen
    fn interval(&self) -> Duration {
        let all = self.screens.iter();
        let all = all.map(|s| s.head.0.borrow().mode().interval());
        all.min().unwrap_or(Mode::default().interval())
    }

    /// Hear what anyone has to say, for so long at most. Returns whether there is something for an update.
    fn listen(&mut self, world: &mut World, time: Duration) -> bool {
        let session = self.session.fd();
        let cards = self.cards.iter().map(|c| c.as_fd().as_raw_fd());
        let mut fds: Vec<RawFd> = vec![self.bell.fd(), session.unwrap_or(-1)];
        fds.push(self.hotplug.as_ref().map_or(-1, Hotplug::fd));
        let first_card = fds.len();
        fds.extend(cards);
        let first_input = fds.len();
        fds.extend(self.input.fds());
        let poll = |fd: &RawFd| libc::pollfd {
            fd: *fd,
            events: libc::POLLIN,
            revents: 0,
        };
        let mut polls: Vec<_> = fds.iter().map(poll).collect();
        // SAFETY: These are as many as are said.
        unsafe {
            let time = libc::timespec {
                tv_sec: time.as_secs() as _,
                tv_nsec: time.subsec_nanos() as _,
            };
            let none = std::ptr::null();
            libc::ppoll(polls.as_mut_ptr(), polls.len() as _, &time, none);
        }
        let has = |i: usize| polls[i].revents != 0;
        let mut is_due = has(0);
        if is_due {
            self.bell.clear();
        }
        for (i, card) in self.cards.iter().enumerate() {
            if has(first_card + i) {
                let flipped = card.flipped();
                for seen in &self.screens {
                    let of = seen.plug.as_ref().filter(|(c, ..)| Rc::ptr_eq(c, card));
                    if of.is_some_and(|(.., crtc)| flipped.contains(crtc)) {
                        seen.head.0.borrow_mut().flipped();
                    }
                }
            }
        }
        if has(2)
            && let Some(hotplug) = &self.hotplug
        {
            for device in hotplug.read() {
                match &*device.subsystem {
                    "drm" => self.looks = Some(Instant::now() + SETTLES),
                    _ if self.session.is_active() => self.input.plugged(&device),
                    _ => {}
                }
            }
        }
        if (first_input..polls.len()).any(has) {
            let events = self.input.read();
            is_due |= !events.is_empty();
            if let Some(console) = self.hands.apply(world, events)
                && let Err(e) = self.session.switch_to(console)
            {
                warn!("can't switch to console {console}: {e}");
            }
            if self.lights != self.hands.lights() {
                self.lights = self.hands.lights();
                self.input.show_lights(self.lights);
            }
            // The pointer doesn't wait for anyone, if the screen has it by itself.
            self.move_pointer();
        }
        if has(1) {
            for change in self.session.read() {
                match change {
                    Change::Away => self.leave(world),
                    Change::Back => self.enter(world),
                }
                is_due = true;
            }
        }
        is_due
    }

    /// Someone wants to see another console.
    fn leave(&mut self, world: &mut World) {
        info!("the screen belongs to someone else now");
        self.hands.let_go(world);
        self.input.leave();
        for seen in &self.screens {
            seen.head.0.borrow_mut().leave();
        }
        self.cards.iter().for_each(|card| card.leave());
        self.session.leave();
    }

    fn enter(&mut self, world: &mut World) {
        info!("the screen is ours again");
        self.cards.iter().for_each(|card| card.enter());
        for seen in &self.screens {
            seen.head.0.borrow_mut().enter();
        }
        self.input.enter();
        self.input.show_lights(self.lights);
        input::focus(world, true);
        // Something may have been plugged in that we haven't heard of.
        if !self.cards.is_empty() {
            self.looks = Some(Instant::now() + SETTLES);
        }
    }

    /// Where the pointer is now, with the picture that it has
    fn move_pointer(&self) {
        let place = self.hands.pointer();
        let pointer = self.hand.as_ref().and_then(|(_, pointer)| pointer.clone());
        for seen in &self.screens {
            let here = place.filter(|(window, _)| *window == seen.window);
            let hand = pointer.clone().zip(here.map(|(_, at)| at));
            seen.head.0.borrow_mut().set_pointer(hand);
        }
    }

    /// What the pointer looks like now, and where it is
    fn show_pointer(&mut self, world: &World) {
        if let Some((window, _)) = self.hands.pointer() {
            let options = world.get::<CursorOptions>(window);
            let is_shown = options.is_none_or(|o| o.visible);
            let icon = world.get::<CursorIcon>(window).cloned();
            let name = world.resource::<crate::cursor::Shown>().0;
            let screens = world.resource::<Screens>();
            let mouse = screens.mouse.unwrap_or_default();
            let on = screens.at(mouse);
            let turn = on.map_or(0, |s| s.turn);
            let scale = on.map_or(1.0, |s| s.base);
            let key = (
                icon.filter(|_| is_shown),
                name,
                turn,
                (scale * 100.0) as u32,
            );
            if self.hand.as_ref().is_none_or(|(old, _)| *old != key) {
                let pointer = is_shown.then(|| {
                    let images = world.resource::<Assets<Image>>();
                    let own = key.0.as_ref().and_then(|i| Pointer::of(i, images, scale));
                    own.or_else(|| Pointer::named(name, scale))
                });
                let pointer = pointer.flatten().map(|p| Arc::new(turned(p, turn)));
                self.hand = Some((key, pointer));
            }
        }
        self.move_pointer();
    }
}

/// A pointer for a screen whose content is turned inside of it
fn turned(pointer: Pointer, turn: u8) -> Pointer {
    if turn % 4 == 0 {
        return pointer;
    }
    let size = match turn % 2 {
        0 => pointer.size,
        _ => pointer.size.yx(),
    };
    let most = (size.as_vec2() - 1.0).max(Vec2::ZERO);
    // From a pixel of the screen to that of the picture
    let from = |at: UVec2| {
        let middle = most / 2.0;
        let way = way_to_content(at.as_vec2() - middle, turn);
        (way + (pointer.size.as_vec2() - 1.0) / 2.0)
            .round()
            .as_uvec2()
    };
    let mut pixels = Vec::with_capacity(pointer.pixels.len());
    let mut hotspot = UVec2::ZERO;
    for y in 0..size.y {
        for x in 0..size.x {
            let at = from(UVec2::new(x, y));
            if at == pointer.hotspot {
                hotspot = UVec2::new(x, y);
            }
            let start = (at.y * pointer.size.x + at.x) as usize * 4;
            pixels.extend_from_slice(&pointer.pixels[start..start + 4]);
        }
    }
    Pointer {
        size,
        hotspot,
        pixels,
    }
}

/// How many pixels there should be for a logical one, from how large a screen is. Without that, one.
fn pixel_ratio(pixels: UVec2, millimeters: Option<UVec2>) -> f32 {
    let Some(size) = millimeters else {
        return 1.0;
    };
    // Some only say what shape they have, such as 16 and 9, in centimeters.
    let is_shape = [
        (160, 90),
        (160, 100),
        (16, 9),
        (16, 10),
        (40, 30),
        (400, 300),
    ];
    if is_shape.contains(&(size.x, size.y)) || size.min_element() < 40 {
        return 1.0;
    }
    let per_inch = pixels.as_vec2().length() / size.as_vec2().length() * 25.4;
    match per_inch {
        ..150.0 => 1.0,
        ..200.0 => 1.5,
        ..330.0 => 2.0,
        _ => 3.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags() {
        let read = |text: &str| {
            let args: Vec<_> = text.split(' ').map(str::to_owned).collect();
            Options::from_args(&args, None)
        };
        assert_eq!(read("--software --mode 800x600"), Ok(None));
        assert_eq!(read("--kms"), Ok(Some(Options::default())));
        let all = read("--kms=/dev/dri/card1 --mode 800x600@75 --depth=16");
        let all = all.unwrap().unwrap();
        assert_eq!(all.path.as_deref(), Some(Path::new("/dev/dri/card1")));
        assert_eq!(all.wish.mode.unwrap().to_string(), "800x600@75");
        assert_eq!(all.wish.depth, Some(16));
        assert!(read("--kms --mode large").is_err());
        assert!(read("--kms --depth").is_err());
        let session = |text: &str, wanted| {
            let args: Vec<_> = text.split(' ').map(str::to_owned).collect();
            Options::from_args(&args, Some(wanted)).unwrap()
        };
        assert_eq!(session("--fullscreen", "1"), Some(Options::default()));
        let other = session("--fullscreen", "/dev/fb0").unwrap();
        assert_eq!(other.path.as_deref(), Some(Path::new("/dev/fb0")));
        assert_eq!(session("--fullscreen", "0"), None);
        assert_eq!(session("--headless", "1"), None);
    }

    #[test]
    fn how_large_things_are() {
        let ratio = |x, y, mm: (u32, u32)| pixel_ratio(UVec2::new(x, y), Some(mm.into()));
        assert_eq!(pixel_ratio(UVec2::new(3840, 2160), None), 1.0);
        assert_eq!(ratio(1920, 1080, (531, 299)), 1.0);
        assert_eq!(ratio(3840, 2160, (597, 336)), 1.5);
        assert_eq!(ratio(2880, 1800, (331, 207)), 2.0);
        assert_eq!(ratio(1080, 2340, (68, 147)), 3.0);
        assert_eq!(ratio(1920, 1080, (160, 90)), 1.0, "only its shape");
    }

    #[test]
    fn a_pointer_on_a_turned_screen() {
        let pixel = |n: u8| [n, n, n, 255];
        let pointer = || Pointer {
            size: UVec2::new(3, 2),
            hotspot: UVec2::new(1, 0),
            pixels: (0..6).flat_map(pixel).collect(),
        };
        for turn in 0..4 {
            let shown = turned(pointer(), turn);
            // All of its pixels are there, and it points at the same one.
            let of = |at: UVec2| shown.pixels[(at.y * shown.size.x + at.x) as usize * 4];
            assert_eq!(of(shown.hotspot), 1, "{turn}");
            let mut all: Vec<_> = shown.pixels.iter().step_by(4).copied().collect();
            all.sort_unstable();
            assert_eq!(all, [0, 1, 2, 3, 4, 5], "{turn}");
        }
        // To the right of the content is down on a screen that shows it turned to the right.
        let shown = turned(pointer(), 1);
        let back =
            crate::screens::to_content(shown.hotspot.as_vec2() + 0.5, shown.size.as_vec2(), 1);
        assert_eq!(back.floor().as_uvec2(), UVec2::new(1, 0));
    }

    #[test]
    fn wishes() {
        let own = Wish::of(Some("640x480"), None);
        let all = Wish::of(Some("800x600"), Some("16"));
        let both = own.or(all);
        assert_eq!(both.mode, own.mode);
        assert_eq!(both.depth, Some(16));
        assert_eq!(Wish::of(Some("no"), Some("no")), Wish::default());
    }
}
