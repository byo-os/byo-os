//! Dragging something between our apps and other clients of the orchestrator.
//!
//! Wayland and X11 apps drag things among themselves without anyone else noticing. For the
//! others, there is also a `drag` object, as in `system/compositor/CLIPBOARD.md`. If one of
//! them would take what is dragged, our apps are told that the pointer isn't over any of them.
//! The other way round, `dragover` on a window becomes what its app knows.

use std::os::fd::{AsFd as _, OwnedFd};
use std::time::{Duration, Instant};

use byo::Prop;
use byo::mime;
use byo::protocol::EventKind;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::wayland_server::protocol::wl_data_device_manager::DndAction;
use smithay::reexports::wayland_server::protocol::wl_data_offer::{self, WlDataOffer};
use smithay::reexports::wayland_server::protocol::wl_data_source::WlDataSource;
use smithay::reexports::wayland_server::{Resource as _, WEnum};
use smithay::utils::{Logical, Point};
use smithay::wayland::selection::data_device::with_source_metadata;

use crate::clipboard::{best_kind, is_name};
use crate::from_x11::Over;
use crate::input::{Answer, millis};
use crate::out::{number, prop};
use crate::root::Role;
use crate::state::State;

/// How often to look whether something takes too long.
const CHECK: Duration = Duration::from_millis(200);

/// `dragover` comes again and again, so what doesn't get it is over another window.
const GONE: Duration = Duration::from_millis(500);

/// How long the compositor can take to say what became of it.
const DECIDING: Duration = Duration::from_secs(1);

/// How long someone can do nothing with what they took.
const TAKING: Duration = Duration::from_secs(10);

/// How long an app has to forget what it dragged. If it is told that it was cancelled before
/// that, it believes it.
const FORGETTING: Duration = Duration::from_millis(500);

enum From {
    Wayland(WlDataSource),
    /// It is in `Xdnd::incoming`.
    X11,
}

#[derive(PartialEq)]
enum Phase {
    Dragged,
    /// Now it depends on someone else.
    Released(Instant),
    Done(Instant),
}

/// Something that one of our apps lets someone drag, as others see it.
struct Lent {
    id: String,
    who: usize,
    from: From,
    kinds: Vec<String>,
    /// What someone else would do with it.
    action: Option<&'static str>,
    phase: Phase,
}

/// Something of someone else that is over one of our windows.
struct Visit {
    /// Its object.
    id: String,
    who: usize,
    kinds: Vec<String>,
    actions: DndAction,
    /// When it was last there.
    seen: Instant,
    /// The Wayland surface. X11 windows are in `Xdnd::drag`.
    over: Option<Over>,
    is_dropped: bool,
}

#[derive(Default)]
pub struct Bridge {
    lent: Vec<Lent>,
    visits: Vec<Visit>,
    count: u32,
    is_watching: bool,
}

const ACTIONS: [(DndAction, &str); 3] = [
    (DndAction::Copy, "copy"),
    (DndAction::Move, "move"),
    (DndAction::Ask, "link"),
];

fn action_name(name: Option<&str>) -> Option<&'static str> {
    let known = ACTIONS.iter().map(|(_, known)| *known);
    known.into_iter().find(|known| Some(*known) == name)
}

fn action_of(name: Option<&str>) -> DndAction {
    let action = ACTIONS.iter().find(|(_, known)| Some(*known) == name);
    action.map_or(DndAction::None, |(action, _)| *action)
}

impl Lent {
    /// Let the app show what would happen.
    fn tell_source(&self) {
        let From::Wayland(source) = &self.from else {
            return;
        };
        if !source.is_alive() {
            return;
        }
        let kind = self.kinds.first().filter(|_| self.action.is_some());
        source.target(kind.cloned());
        if source.version() >= 3 {
            source.action(action_of(self.action));
        }
    }
}

impl Visit {
    fn leave(&mut self) {
        for (device, _) in self.over.take().into_iter().flat_map(|o| o.devices) {
            if device.is_alive() {
                device.leave();
            }
        }
    }

    fn owns(&self, offer: &WlDataOffer) -> bool {
        let mut devices = self.over.iter().flat_map(|o| &o.devices);
        devices.any(|(_, o)| o == offer)
    }
}

impl State {
    // -- What our apps let others have -------------------------------------------

    fn share_drag(&mut self, who: usize, from: From, mut kinds: Vec<String>, actions: &str) {
        kinds.retain(|k| is_name(k));
        self.bridge.count += 1;
        let id = format!("d{}", self.bridge.count);
        let props = [
            Prop::val("seat", self.people[who].name.as_str()),
            Prop::val("types", kinds.join(",")),
            Prop::val("actions", actions),
            // Most apps do nothing else while something of theirs is dragged, and some are in a loop of its
            // own then. So whoever holds it has to take a copy.
            Prop::val("hold", "copy"),
        ];
        self.out.batch(|em| em.upsert("drag", &id, &props));
        self.bridge.lent.push(Lent {
            id,
            who,
            from,
            kinds,
            action: None,
            phase: Phase::Dragged,
        });
        self.watch_drags();
    }

    /// A Wayland app lets someone drag something.
    pub fn lend_from_wayland(&mut self, who: usize, source: WlDataSource) {
        let Ok((kinds, actions)) =
            with_source_metadata(&source, |m| (m.mime_types.clone(), m.dnd_action))
        else {
            return;
        };
        let names = ACTIONS.iter().filter(|(a, _)| actions.contains(*a));
        let mut names: Vec<_> = names.map(|(_, name)| *name).collect();
        if names.is_empty() {
            // Old apps don't say so.
            names.push("copy");
        }
        self.share_drag(who, From::Wayland(source), kinds, &names.join(","));
    }

    /// Keep the object for what an X11 app lets someone drag up to date.
    pub fn lend_from_x11(&mut self) {
        let xdnd = self.x11.xdnd.as_ref();
        let now = xdnd
            .and_then(|x| x.incoming.as_ref())
            .filter(|i| i.is_known());
        let is_lent = |l: &Lent| matches!(l.from, From::X11);
        match now.map(|i| (i.who, i.kinds.clone())) {
            Some((who, kinds)) if !self.bridge.lent.iter().any(is_lent) => {
                self.share_drag(who, From::X11, kinds, "copy");
            }
            None => self.take_back(|l| matches!(l.from, From::X11)),
            _ => {}
        }
    }

    /// Nobody else can have it any more.
    fn take_back(&mut self, is_it: impl Fn(&Lent) -> bool) {
        for lent in self.bridge.lent.extract_if(.., |l| is_it(l)) {
            // It is already gone if someone has taken it.
            if !matches!(lent.phase, Phase::Done(_)) {
                self.out.batch(|em| em.destroy("drag", &lent.id));
            }
        }
    }

    /// The app doesn't drag it any more.
    pub fn take_back_from(&mut self, who: usize) {
        self.take_back(|l| l.who == who && matches!(l.from, From::Wayland(_)));
    }

    /// Whether someone else would take what is dragged, so it can't be for one of our windows.
    pub fn is_over_others(&self, who: usize) -> bool {
        let mut lent = self.bridge.lent.iter();
        lent.any(|l| l.who == who && l.action.is_some())
    }

    /// The button was released. Returns whether to wait with telling the app so, because that
    /// would be the end of it if it wasn't over a window that the app knows of.
    pub fn drop_elsewhere(&mut self, who: usize, is_over_ours: bool) -> bool {
        let is_it = |l: &&mut Lent| l.who == who && l.phase == Phase::Dragged;
        let Some(lent) = self.bridge.lent.iter_mut().find(is_it) else {
            return false;
        };
        if is_over_ours && lent.action.is_none() {
            return false;
        }
        lent.phase = Phase::Released(Instant::now());
        true
    }

    /// Something has happened to a `drag` of ours.
    pub fn lent_event(&mut self, kind: &EventKind, id: &str, props: &[Prop]) -> Answer {
        let Some(lent) = self.bridge.lent.iter_mut().find(|l| l.id == id) else {
            return false.into();
        };
        let who = lent.who;
        lent.action = action_name(prop(props, "action"));
        let is_taken = lent.action.is_some();
        match (&lent.from, kind) {
            (From::Wayland(_), EventKind::DragTarget) => {
                // Our own window may already have said what it thinks.
                if is_taken || !self.people[who].is_dragging_over_ours() {
                    lent.tell_source();
                }
            }
            (From::Wayland(source), EventKind::DragEnd) if is_taken => {
                lent.phase = Phase::Released(Instant::now());
                if source.is_alive() && source.version() >= 3 {
                    source.dnd_drop_performed();
                }
            }
            (From::Wayland(_), EventKind::DragEnd) => {
                let is_waiting = matches!(lent.phase, Phase::Released(_));
                self.take_back_from(who);
                if is_waiting {
                    self.release_dropped(who);
                }
            }
            (From::X11, EventKind::DragTarget | EventKind::DragEnd) => {
                if let Some(xdnd) = &mut self.x11.xdnd {
                    let _ = xdnd.others_accept(is_taken);
                }
            }
            _ => return false.into(),
        }
        true.into()
    }

    /// `.dropped`: someone has everything that they wanted.
    pub fn taken_by_other(&mut self, id: &str, props: &[Prop]) {
        let Some(lent) = self.bridge.lent.iter_mut().find(|l| l.id == id) else {
            return;
        };
        let action = action_name(prop(props, "action"));
        lent.phase = Phase::Done(Instant::now());
        self.out.batch(|em| em.destroy("drag", id));
        match &lent.from {
            From::Wayland(source) if source.is_alive() => {
                if source.version() < 3 {
                    return;
                }
                if action.is_some() {
                    if action != lent.action {
                        source.action(action_of(action));
                    }
                    source.dnd_finished();
                } else {
                    source.cancelled();
                }
            }
            From::Wayland(_) => {}
            From::X11 => {
                if let Some(xdnd) = &mut self.x11.xdnd {
                    let _ = xdnd.finish_incoming(action.is_some());
                }
            }
        }
    }

    /// The kind of data that someone wants of what is dragged, and how to get it into a pipe.
    /// There is nothing if it isn't one of these.
    pub fn read_lent(
        &mut self,
        id: &str,
        wanted: &str,
        open: impl FnOnce() -> Option<OwnedFd>,
    ) -> Option<Option<String>> {
        let lent = self.bridge.lent.iter_mut().find(|l| l.id == id)?;
        if let Phase::Released(since) = &mut lent.phase {
            *since = Instant::now();
        }
        let Some(kind) = best_kind(&lent.kinds, wanted).map(str::to_owned) else {
            return Some(None);
        };
        let Some(fd) = open() else {
            return Some(None);
        };
        match &lent.from {
            From::Wayland(source) if source.is_alive() => source.send(kind.clone(), fd.as_fd()),
            From::Wayland(_) => {}
            From::X11 => {
                if let Some(xdnd) = &mut self.x11.xdnd {
                    let _ = xdnd.receive_dragged(&kind, fd);
                }
            }
        }
        Some(Some(kind))
    }

    // -- What others let our apps have ----------------------------------------------

    /// `dragover` on a window.
    pub fn dragged_over(&mut self, who: usize, id: &str, props: &[Prop]) -> Answer {
        let Some(drag) = prop(props, "drag").filter(|d| !self.is_own(d)) else {
            return false.into();
        };
        let at = number(props, "client-x").zip(number(props, "client-y"));
        let at = Point::<f64, Logical>::from(at.unwrap_or_default());
        let mut index = self.bridge.visits.iter().position(|v| v.id == drag);
        if index.is_none() {
            let list = |name| {
                let list = prop(props, name).unwrap_or_default().split(',');
                list.map(|i| i.trim().to_owned()).filter(|i| is_name(i))
            };
            let mut actions = DndAction::empty();
            list("actions").for_each(|a| actions |= action_of(Some(&a)));
            self.bridge.visits.push(Visit {
                id: drag.to_owned(),
                who,
                kinds: list("types").collect(),
                actions,
                seen: Instant::now(),
                over: None,
                is_dropped: false,
            });
            index = Some(self.bridge.visits.len() - 1);
            self.watch_drags();
        }
        let hit = self.surface_below(at, |r| r.id == id);
        let x11 = self
            .roots
            .iter()
            .find(|r| r.id == id)
            .and_then(|r| match &r.role {
                Role::X11(window) => Some(window.window_id()),
                _ => None,
            });
        let Some(visit) = index.map(|i| &mut self.bridge.visits[i]) else {
            return false.into();
        };
        if visit.is_dropped {
            return false.into();
        }
        visit.seen = Instant::now();
        let action = action_name(prop(props, "action")).unwrap_or("copy");

        if let Some(xdnd) = &mut self.x11.xdnd {
            if x11.is_some() {
                visit.leave();
                let _ = xdnd.start_other(who, &visit.id, &visit.kinds);
            }
            let at = (at - self.outputs.corner().to_f64()).upscale(self.scale);
            let _ = xdnd.over(who, x11, (at.x.round() as i16, at.y.round() as i16));
            if x11.is_some() {
                let mut answer = Answer::from(xdnd.accepts());
                answer.action = answer.handled.then_some("copy");
                return answer;
            }
        }

        let Some((surface, origin, _)) = hit else {
            visit.leave();
            return false.into();
        };
        let at = at - origin;
        if visit.over.as_ref().is_some_and(|o| o.surface != surface) {
            visit.leave();
        }
        match &visit.over {
            Some(over) => {
                for (device, _) in over.devices.iter().filter(|d| d.0.is_alive()) {
                    device.motion(millis(), at.x, at.y);
                }
            }
            None => {
                let kinds = &visit.kinds;
                visit.over = Some(Over::enter(
                    &self.display,
                    surface,
                    at,
                    kinds,
                    visit.actions,
                ));
            }
        }
        let Some(over) = &mut visit.over else {
            return false.into();
        };
        over.proposed = action_of(Some(action));
        let is_old = over.devices.iter().any(|(_, offer)| offer.version() < 3);
        let name = ACTIONS.iter().find(|(a, _)| *a == over.action);
        let mut answer = Answer::from(over.accepts && (is_old || name.is_some()));
        answer.action = name.map(|(_, name)| *name).filter(|_| answer.handled);
        answer
    }

    /// `dragleave` or `drop` on a window.
    pub fn drag_ended_over(&mut self, kind: &EventKind, props: &[Prop]) -> Answer {
        let id = prop(props, "drag").unwrap_or_default();
        let Some(index) = self.bridge.visits.iter().position(|v| v.id == id) else {
            return false.into();
        };
        let visit = &mut self.bridge.visits[index];
        let who = visit.who;
        if *kind != EventKind::Drop {
            self.forget_visit(index);
            return true.into();
        }
        visit.is_dropped = true;
        visit.seen = Instant::now();
        if let Some(over) = &visit.over {
            for (device, _) in over.devices.iter().filter(|d| d.0.is_alive()) {
                device.drop();
                device.leave();
            }
        } else if self.x11.xdnd.as_ref().is_some_and(|x| x.has_other(id)) {
            self.drop_on_x11(who);
        } else {
            let id = id.to_owned();
            self.finish_visit(&id, None);
        }
        true.into()
    }

    fn forget_visit(&mut self, index: usize) {
        let mut visit = self.bridge.visits.remove(index);
        visit.leave();
        if let Some(xdnd) = self.x11.xdnd.as_mut().filter(|x| x.has_other(&visit.id)) {
            let _ = xdnd.leave(visit.who);
        }
    }

    /// Our app has everything that it wanted, or didn't want it after all.
    pub fn finish_visit(&mut self, id: &str, action: Option<&'static str>) {
        let visits = &mut self.bridge.visits;
        let count = visits.len();
        visits.retain(|v| v.id != id);
        if visits.len() != count {
            let action: Vec<_> = action.map(|a| Prop::val("action", a)).into_iter().collect();
            self.out.message("dropped", id, &action);
        }
    }

    /// What an app says about something that was offered to it. Returns whether that is of
    /// someone else.
    pub fn visited(&mut self, offer: &WlDataOffer, request: &wl_data_offer::Request) -> bool {
        use wl_data_offer::Request::*;
        let visits = &mut self.bridge.visits;
        let Some(visit) = visits.iter_mut().find(|v| v.owns(offer)) else {
            return false;
        };
        let (id, actions, is_dropped) = (visit.id.clone(), visit.actions, visit.is_dropped);
        let Some(over) = &mut visit.over else {
            return false;
        };
        match request {
            Accept { mime_type, .. } => over.accepts = mime_type.is_some(),
            SetActions {
                dnd_actions,
                preferred_action,
            } => {
                let can = match dnd_actions {
                    WEnum::Value(theirs) => *theirs & actions,
                    WEnum::Unknown(_) => DndAction::empty(),
                };
                let preferred = preferred_action.into_result().unwrap_or(DndAction::None);
                let known = ACTIONS.iter().map(|(action, _)| *action);
                let mut best = [over.proposed, preferred].into_iter().chain(known);
                let best = best.find(|a| !a.is_empty() && can.contains(*a));
                over.choose(offer, best.unwrap_or(DndAction::None));
            }
            Finish | Destroy if is_dropped => {
                let name = ACTIONS.iter().find(|(a, _)| *a == over.action);
                let name = name.map_or("copy", |(_, name)| *name);
                self.finish_visit(&id, Some(name));
            }
            _ => {}
        }
        true
    }

    /// An app wants the data.
    pub fn read_visit(&mut self, offer: &WlDataOffer, wanted: &str, fd: OwnedFd) {
        let Some(visit) = self.bridge.visits.iter_mut().find(|v| v.owns(offer)) else {
            return;
        };
        visit.seen = Instant::now();
        if let Some(kind) = mime::choose(&visit.kinds, wanted) {
            let (id, kind) = (visit.id.clone(), kind.to_owned());
            self.ask_for(id, kind, fd);
        }
    }

    // -- What takes too long --------------------------------------------------------

    fn watch_drags(&mut self) {
        if std::mem::replace(&mut self.bridge.is_watching, true) {
            return;
        }
        let timer = Timer::from_duration(CHECK);
        let result = self.handle.insert_source(timer, |_, _, state| {
            state.check_drags();
            let bridge = &mut state.bridge;
            bridge.is_watching = !bridge.lent.is_empty() || !bridge.visits.is_empty();
            match bridge.is_watching {
                true => TimeoutAction::ToDuration(CHECK),
                false => TimeoutAction::Drop,
            }
        });
        if let Err(e) = result {
            tracing::warn!("can't wait: {e}");
        }
    }

    fn check_drags(&mut self) {
        let is_gone = |v: &Visit| !v.is_dropped && v.seen.elapsed() > GONE;
        while let Some(index) = self.bridge.visits.iter().position(is_gone) {
            self.forget_visit(index);
        }
        let is_stuck = |v: &&Visit| v.is_dropped && v.seen.elapsed() > 2 * TAKING;
        while let Some(id) = self
            .bridge
            .visits
            .iter()
            .find(is_stuck)
            .map(|v| v.id.clone())
        {
            self.finish_visit(&id, None);
        }

        let mut late = Vec::new();
        let mut forgotten = Vec::new();
        for lent in &self.bridge.lent {
            let is_alive = match &lent.from {
                From::Wayland(source) => source.is_alive(),
                From::X11 => true,
            };
            match lent.phase {
                Phase::Released(since) if lent.action.is_none() && since.elapsed() > DECIDING => {
                    forgotten.push((lent.id.clone(), lent.who));
                }
                Phase::Released(since) if since.elapsed() > TAKING => late.push(lent.id.clone()),
                Phase::Done(since) if !is_alive || since.elapsed() > FORGETTING => {
                    forgotten.push((lent.id.clone(), lent.who));
                }
                _ => {}
            }
        }
        for id in late {
            self.taken_by_other(&id, &[]);
        }
        for (id, who) in forgotten {
            self.take_back(|l| l.id == id);
            self.release_dropped(who);
        }
    }
}
