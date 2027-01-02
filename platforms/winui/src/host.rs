//! Brings the engine and WinUI together: takes what the engine says, and shows it.
//!
//! XAML calls us back in the middle of many calls. So whatever listens to it only puts something on a list, which a step takes from there.
//! What is borrowed while XAML is called (`windows`, `ink`) is never needed by those that listen, or they do without it then.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Instant;

use byo_compositor::engine::{Engine, Frame as News, Input, KeyLeft, Look, NodeId, Options};
use byo_host_win32::scene::Scene;
use byo_host_win32::shot::Shot;
use byo_host_win32::theme::Theme;
use byo_winui_bindings::*;
use windows_core::{EventRevoker, Interface, Result};
use windows_time::TimeSpan;

use crate::access::Peers;
use crate::deeds::{Deed, PATIENCE};
use crate::dialogs::{self, Dialogs};
use crate::ink::{Ink, Subject};
use crate::input::Pointers;
use crate::look::Changed;
use crate::menus::{self, Menus};
use crate::pane::Pane;
use crate::plan::Node;
use crate::surroundings;
use crate::typing::Typist;
use crate::view::Around;
use crate::waker::{Waker, enqueue};
use crate::widgets::{self, Bench, Env, Sizes};
use crate::window::Window;
use crate::writer::Writing;
use crate::xaml::OrSay;

// It is there until the program ends, as XAML may still call us while it does.
thread_local! {
    static HOST: OnceCell<&'static Host> = const { OnceCell::new() };
}

/// The host, once there is one
pub fn host() -> Option<&'static Host> {
    HOST.try_with(|host| host.get().copied()).ok().flatten()
}

/// Something that XAML has said, for the next step
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Happened {
    /// A window may have another size or state.
    Sized(NodeId),
    /// A window has got the focus, or lost it.
    Focused(NodeId, bool),
    /// Something else in a window has the focus of XAML.
    FocusMoved,
    /// Controls have their templates now, so they can be measured.
    CanMeasure,
    /// The colors of the system are others.
    Recolored,
    /// The pointer is in another row.
    OverRow,
    /// A menu that the engine wanted has closed.
    MenuClosed(NodeId),
    /// The dialog with this number has closed.
    DialogDone(usize),
    /// The graphics card has forgotten all pictures.
    Lost,
}

fn take_both<A, B>(new: &mut Vec<A>, gone: &mut Vec<B>) -> (Vec<A>, Vec<B>) {
    (std::mem::take(new), std::mem::take(gone))
}

/// What is different from what windows show
#[derive(Default)]
pub struct Fresh {
    changed: Changed,
    natives: HashSet<NodeId>,
    pub windows: HashSet<NodeId>,
}

pub struct Host {
    pub engine: RefCell<Engine>,
    pub scene: RefCell<Scene>,
    pub nodes: RefCell<HashMap<NodeId, Node>>,
    pub windows: RefCell<HashMap<NodeId, Window>>,
    pub ink: RefCell<Ink>,
    pub env: RefCell<Env>,
    pub bench: Rc<Bench>,
    /// The window that the controls are in which are only measured
    pub bench_in: Cell<Option<NodeId>>,
    pub fresh: RefCell<Fresh>,
    pub inputs: RefCell<Vec<Input>>,
    pub happened: RefCell<Vec<Happened>>,
    pub pointers: RefCell<Pointers>,
    pub typist: RefCell<Typist>,
    /// Whether each `checkbox` and `switch` is on
    pub known: RefCell<HashMap<NodeId, Option<bool>>>,
    /// The window that someone uses
    pub active: Cell<Option<NodeId>>,
    /// Someone goes through the window with the keyboard, so one sees what has the focus.
    pub uses_keys: Cell<bool>,
    pub writing: Writing,
    /// Whose menu is open: a `select`, a menu, or one in a bar
    pub menu: Cell<Option<NodeId>>,
    pub menus: Menus,
    pub dialogs: Dialogs,
    /// For screen readers
    pub peers: Peers,
    pub pane: Pane,
    pub shot: RefCell<Option<Shot>>,
    /// The row of a sidebar that the pointer is in, and the one that shows that
    pub row: Cell<Option<NodeId>>,
    shown_row: Cell<Option<NodeId>>,
    pub cursor: RefCell<String>,
    pub is_dark: Cell<Option<bool>>,
    pub has_app_id: Cell<bool>,
    pub is_stepping: Cell<bool>,
    pub is_moving: Cell<bool>,
    pub is_over: Cell<bool>,
    pub waker: Waker,
    pub timer: IDispatcherQueueTimer,
    /// It is there while something moves.
    pub frames: RefCell<Option<EventRevoker>>,
    pub settings: UISettings,
    _events: Vec<EventRevoker>,
}

impl Host {
    /// Make the host and go on with the first step. It needs the loop of this thread.
    pub fn start() -> Result<()> {
        let waker = Waker::new()?;
        let theme = Rc::new(Theme::default());
        let settings = UISettings::new()?;
        let env = Env {
            theme,
            pictures: Rc::default(),
            is_dark: false,
            is_rtl: false,
            accent: surroundings::accent(&settings, false),
            arrows: Rc::default(),
        };
        let bench = Rc::new(Bench::new()?);
        let wake = waker.clone();
        let mut engine = Engine::new(Options {
            input: Box::new(std::io::stdin()),
            output: Box::new(std::io::stdout()),
            wake: Box::new(move || wake.wake()),
            types: std::iter::once("window".to_owned())
                .chain(widgets::types())
                .chain(
                    menus::TYPES
                        .into_iter()
                        .chain(dialogs::TYPES)
                        .map(str::to_owned),
                )
                .collect(),
            widgets: Box::new(Sizes {
                bench: bench.clone(),
                env: env.clone(),
            }),
            font: Some(surroundings::font()),
            assets: None,
        });
        engine.input(surroundings::now(&settings));
        let timer: IDispatcherQueueTimer = waker
            .queue
            .cast::<IDispatcherQueue>()?
            .CreateTimer()?
            .cast()?;
        timer.SetIsRepeating(false)?;
        let queue = waker.queue.clone();
        let events = vec![
            timer.Tick(|_, _| {
                if let Some(host) = host() {
                    host.step();
                }
            })?,
            CompositionTarget::SurfaceContentsLost(|_, _| {
                if let Some(host) = host() {
                    host.happened(Happened::Lost);
                }
            })?,
            // This comes from another thread.
            settings
                .cast::<IUISettings3>()?
                .ColorValuesChanged(move |_, _| {
                    let handler = DispatcherQueueHandler::new(|| {
                        if let Some(host) = host() {
                            host.happened(Happened::Recolored);
                        }
                    });
                    enqueue(&queue, &handler);
                })?,
        ];
        let host: &Host = Box::leak(Box::new(Self {
            engine: RefCell::new(engine),
            scene: RefCell::default(),
            nodes: RefCell::default(),
            windows: RefCell::default(),
            ink: RefCell::new(Ink::new()?),
            env: RefCell::new(env),
            bench,
            bench_in: Cell::new(None),
            fresh: RefCell::default(),
            inputs: RefCell::default(),
            happened: RefCell::default(),
            pointers: RefCell::default(),
            typist: RefCell::default(),
            known: RefCell::default(),
            active: Cell::new(None),
            uses_keys: Cell::new(false),
            writing: Writing::default(),
            menu: Cell::new(None),
            menus: Menus::default(),
            dialogs: Dialogs::default(),
            peers: Peers::default(),
            pane: Pane::default(),
            shot: RefCell::new(Shot::wanted()),
            row: Cell::new(None),
            shown_row: Cell::new(None),
            cursor: RefCell::new("default".to_owned()),
            is_dark: Cell::new(None),
            has_app_id: Cell::new(false),
            is_stepping: Cell::new(false),
            is_moving: Cell::new(false),
            is_over: Cell::new(false),
            waker,
            timer,
            frames: RefCell::default(),
            settings,
            _events: events,
        }));
        HOST.with(|cell| {
            let _ = cell.set(host);
        });
        host.step();
        Ok(())
    }

    /// Input for the engine, which it gets soon
    pub fn input(&self, input: Input) {
        self.inputs.borrow_mut().push(input);
        self.waker.wake();
    }

    pub fn happened(&self, what: Happened) {
        {
            let mut all = self.happened.borrow_mut();
            if !all.contains(&what) {
                all.push(what);
            }
        }
        self.waker.wake();
    }

    pub fn activated(&self, window: NodeId, is_focused: bool) {
        if is_focused {
            self.active.set(Some(window));
        } else if self.active.get() == Some(window) {
            self.active.set(None);
            self.typist.borrow_mut().forget();
        }
        self.happened(Happened::Focused(window, is_focused));
        self.input(Input::Focus { window, is_focused });
    }

    pub fn woken(&self) {
        self.waker.is_heard();
        self.step();
    }

    /// Let the engine go on, and show what is different.
    fn step(&self) {
        // In the middle of one, its end looks for more.
        if self.is_over.get() || self.is_stepping.replace(true) {
            return;
        }
        // A window that gets its size makes for another round, but not for endless ones.
        for _ in 0..4 {
            self.take_happened();
            let inputs = std::mem::take(&mut *self.inputs.borrow_mut());
            let (mut news, is_over) = {
                let mut engine = self.engine.borrow_mut();
                for input in inputs {
                    engine.input(input);
                }
                (engine.update(), engine.is_over())
            };
            if is_over {
                self.end();
                return;
            }
            self.is_moving.set(news.is_moving);
            let keys: Vec<KeyLeft> = std::mem::take(&mut news.keys);
            let (new_menus, menus_gone) = take_both(&mut news.menus, &mut news.menus_gone);
            let (new_dialogs, dialogs_gone) = take_both(&mut news.dialogs, &mut news.dialogs_gone);
            for deed in self.take(news) {
                self.perform(deed);
            }
            self.take_menus(new_menus, menus_gone);
            self.take_dialogs(new_dialogs, dialogs_gone);
            self.show();
            self.place_writer();
            self.finish();
            self.place_pane();
            self.open_menu();
            self.open_dialogs();
            for key in &keys {
                self.key_left(key);
            }
            self.tell_readers();
            if !self.has_more() {
                break;
            }
        }
        self.shoot();
        self.is_stepping.set(false);
        if self.has_more() {
            self.waker.wake();
        }
        self.plan();
    }

    fn has_more(&self) -> bool {
        !self.inputs.borrow().is_empty() || !self.happened.borrow().is_empty()
    }

    /// The app is gone, so the loop ends, and the program with it.
    fn end(&self) {
        self.is_over.set(true);
        self.frames.borrow_mut().take();
        let exit = Application::Current().and_then(|app| app.cast::<IApplication>()?.Exit());
        if exit.or_say("end the loop of WinUI").is_none() {
            std::process::exit(0);
        }
    }

    fn take_happened(&self) {
        let all = std::mem::take(&mut *self.happened.borrow_mut());
        for what in all {
            match what {
                Happened::Sized(id) => self.sized(id),
                Happened::Focused(id, is_focused) => {
                    if let Some(window) = self.windows.borrow().get(&id) {
                        window.holder.title.set_active(is_focused);
                    }
                }
                Happened::CanMeasure => {
                    eprintln!("controls can be measured");
                    self.name_arrows();
                    self.inputs.borrow_mut().push(Input::Restyle);
                }
                Happened::Recolored => {
                    let now = surroundings::now(&self.settings);
                    self.inputs.borrow_mut().extend([Input::Restyle, now]);
                    let is_dark = self.env.borrow().is_dark;
                    self.recolor(is_dark);
                }
                Happened::OverRow => self.show_row(),
                // Each step looks where it is.
                Happened::FocusMoved => {}
                Happened::MenuClosed(id) => self.menu_has_closed(id),
                Happened::DialogDone(number) => self.dialog_done(number),
                Happened::Lost => {
                    eprintln!("the graphics card has lost all pictures");
                    self.lose();
                }
            }
        }
    }

    /// Controls that are there already hear it with their next props, which are the same.
    fn name_arrows(&self) {
        let Some(names) = self.bench.arrows() else {
            return;
        };
        let _ = self.env.borrow().arrows.set(names);
        let windows = self.windows.borrow();
        let mut fresh = self.fresh.borrow_mut();
        fresh.windows.extend(windows.keys());
        for window in windows.values() {
            fresh.natives.extend(window.view.natives());
        }
    }

    /// Look how large a window is now, and tell the engine if that is new.
    pub fn sized(&self, id: NodeId) {
        let mut windows = self.windows.borrow_mut();
        if let Some(window) = windows.get_mut(&id) {
            let said = window.sized();
            if !said.is_empty() {
                self.fresh.borrow_mut().windows.insert(id);
            }
            self.inputs.borrow_mut().extend(said);
        }
    }

    fn lose(&self) {
        self.ink.borrow_mut().lose();
        let mut windows = self.windows.borrow_mut();
        for window in windows.values_mut() {
            window.view.lose();
        }
        self.fresh.borrow_mut().windows.extend(windows.keys());
    }

    /// Take in what is new. What has to be done with windows comes back.
    fn take(&self, news: News) -> Vec<Deed> {
        if let Some(is_dark) = news.is_dark {
            self.recolor(is_dark);
        }
        if let Some(is_rtl) = news.is_rtl {
            self.env.borrow_mut().is_rtl = is_rtl;
        }
        let mut scene = self.scene.borrow_mut();
        let scene = &mut *scene;
        let mut nodes = self.nodes.borrow_mut();
        let mut fresh = self.fresh.borrow_mut();
        let mut ink = self.ink.borrow_mut();
        let mut heard = self.peers.news.borrow_mut();
        for (id, font) in &news.fonts {
            ink.fonts.add(*id, font);
        }
        let pictures = self.env.borrow().pictures.clone();
        pictures.add(&news.images);
        scene.images.extend(news.images);
        if let Some(is_dark) = news.is_dark {
            self.is_dark.set(Some(is_dark));
        }
        let mut changed = Vec::new();
        for element in news.changed {
            let id = element.id;
            changed.push(id);
            // Where it was is empty now.
            fresh.windows.extend(scene.window_of(id));
            if let Look::Widget(widget) = &element.look {
                fresh.natives.insert(id);
                let said = widgets::missing_icon(id, widget, &self.env.borrow());
                self.inputs.borrow_mut().extend(said);
            } else if element.slot.is_some() {
                // Where a widget has space for its own things
                fresh.natives.extend(element.parent);
            }
            heard.put(scene, &element);
            fresh.changed.put(scene, &mut nodes, element);
        }
        for id in &news.removed {
            fresh.windows.extend(scene.window_of(*id));
        }
        for id in news.removed {
            heard.remove(id);
            fresh.changed.remove(scene, &mut nodes, id);
            self.known.borrow_mut().remove(&id);
            self.menu_closed(id);
        }
        for id in changed {
            fresh.windows.extend(scene.window_of(id));
        }
        for id in news.unused {
            scene.images.remove(&id);
            pictures.remove(id);
            ink.forget(id);
        }
        if let Some(typing) = news.typing {
            self.writing.typing_changed(typing);
        }
        let mut deeds: Vec<Deed> = news.windows.into_iter().map(Deed::Put).collect();
        deeds.extend(news.closed.into_iter().map(Deed::Close));
        deeds.extend(news.asked.into_iter().map(|(id, ask)| Deed::Ask(id, ask)));
        deeds.extend(news.cursor.map(Deed::Cursor));
        deeds
    }

    /// Controls in which we chose the colors need others.
    fn recolor(&self, is_dark: bool) {
        let accent = surroundings::accent(&self.settings, is_dark);
        let mut env = self.env.borrow_mut();
        (env.is_dark, env.accent) = (is_dark, accent);
        let windows = self.windows.borrow();
        self.fresh.borrow_mut().windows.extend(windows.keys());
    }

    /// The pointer has gone from one row to another.
    fn show_row(&self) {
        let now = self.row.get();
        let before = self.shown_row.replace(now);
        let windows = self.windows.borrow();
        for (row, is_over) in [(before, false), (now, true)] {
            let native = row.and_then(|id| windows.values().find_map(|w| w.view.native(id)));
            if let Some(native) = native {
                native.hover(is_over).or_say("color a row");
            }
        }
    }

    /// Whether a menu of a control has all keys and pointers
    pub fn has_menu(&self) -> bool {
        self.menu.get().is_some()
    }

    pub fn menu_closed(&self, node: NodeId) {
        if self.menu.get() == Some(node) {
            self.menu.set(None);
            self.waker.wake();
        }
    }

    /// Do something once XAML is done with what it does now.
    pub fn later(&self, what: impl Fn() + Send + Sync + 'static) {
        self.waker.call(what);
    }

    /// Bring all windows up to date that have something new.
    fn show(&self) {
        let mut fresh = self.fresh.take();
        if fresh.windows.is_empty() {
            return;
        }
        self.delay_shot();
        let scene = self.scene.borrow();
        let nodes = self.nodes.borrow();
        let env = self.env.borrow().clone();
        let mut windows = self.windows.borrow_mut();
        let mut ink = self.ink.borrow_mut();
        ink.next_turn();
        // Once more, if the graphics card has gone
        for _ in 0..2 {
            let mut is_lost = false;
            let all = std::mem::take(&mut fresh.windows);
            for id in &all {
                let Some(window) = windows.get_mut(id) else {
                    continue;
                };
                let plan = window.split(&nodes);
                for id in plan.clear.symmetric_difference(&window.plan.clear) {
                    fresh.changed.turned(&scene, *id);
                }
                let mut around = Around {
                    ink: &mut ink,
                    subject: Subject {
                        scene: &scene,
                        clear: &plan.clear,
                        scale: window.scale,
                    },
                    changed: &fresh.changed,
                    natives: &fresh.natives,
                    env: &env,
                };
                if let Err(e) = window.view.show(&plan, &mut around) {
                    eprintln!("the graphics card is gone: {e}");
                    is_lost = true;
                }
                window.plan = plan;
            }
            if !is_lost {
                break;
            }
            ink.lose();
            for window in windows.values_mut() {
                window.view.lose();
            }
            fresh.windows.extend(windows.keys());
        }
        // What didn't work is tried again with whatever comes next.
        self.fresh.borrow_mut().windows.extend(fresh.windows);
    }

    /// Say when to go on: with each frame, or at some time.
    fn plan(&self) {
        let is_moving = self.is_moving.get();
        let has_frames = self.frames.borrow().is_some();
        if is_moving && !has_frames {
            // XAML is drawing, and ends the program if something has an event for others then, such as what loses the pointer or the
            // focus. So the step comes right after that.
            let waker = self.waker.clone();
            let frames = CompositionTarget::Rendering(move |_, _| waker.wake());
            *self.frames.borrow_mut() = frames.or_say("follow the frames of the display");
        } else if !is_moving && has_frames {
            self.frames.borrow_mut().take();
        }
        let next = self.engine.borrow().next();
        let windows = self.windows.borrow();
        let hidden = windows.values().filter(|w| !w.is_shown);
        let shot = self.shot.borrow().as_ref().and_then(Shot::next);
        let hidden = hidden.map(|w| w.made + PATIENCE);
        let next = hidden.chain(next).chain(shot).min();
        let set = || {
            self.timer.Stop()?;
            if let Some(next) = next {
                let wait = next.saturating_duration_since(Instant::now()).as_millis();
                let wait = i64::try_from(wait).unwrap_or(60_000).clamp(1, 60_000);
                self.timer.SetInterval(TimeSpan::from_millis(wait))?;
                self.timer.Start()?;
            }
            Ok::<(), windows_core::Error>(())
        };
        set().or_say("set a timer");
    }

    /// A finger isn't for a control any more, so it must not be pressed by it.
    pub fn stop(&self, node: NodeId) {
        let Ok(windows) = self.windows.try_borrow() else {
            return;
        };
        let native = windows.values().find_map(|w| w.view.native(node));
        if let Some(native) = native {
            native.let_go().or_say("take a finger from a control");
        }
    }

    /// `x y width height` of something in its window
    pub fn place(&self, node: NodeId) -> Option<[f32; 4]> {
        let scene = self.scene.try_borrow().ok()?;
        scene.place(node).map(|place| place.rect())
    }

    /// Remember whether something is on. Returns what was known before.
    pub fn know(&self, node: NodeId, is_on: Option<bool>) -> Option<bool> {
        self.known.borrow_mut().insert(node, is_on).flatten()
    }

    pub fn is_mixed(&self, node: NodeId) -> bool {
        self.known.borrow().get(&node) == Some(&None)
    }

    pub fn is_on_buttons(&self, window: NodeId, (x, y): (f32, f32)) -> bool {
        let Ok(windows) = self.windows.try_borrow() else {
            return false;
        };
        let window = windows.get(&window);
        window.is_some_and(|window| window.is_on_buttons(x, y))
    }
}
