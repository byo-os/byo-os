//! Dragging something from an X11 app to one of Wayland.
//!
//! X11 apps look for the window below the pointer by themselves, and tell it about what is
//! being dragged. Where there is a Wayland window, we put an invisible one of X11 that covers
//! everything, and pass on what it is told. Wayland apps don't see a difference to dragging
//! from another Wayland app. The X11 app still gets the pointer's events, as it needs them.

use std::collections::VecDeque;
use std::io::Write as _;
use std::os::fd::OwnedFd;
use std::time::{Duration, Instant};

use byo::memory::Stash;
use byo::mime::with_names;
use smithay::reexports::wayland_server::protocol::wl_data_device::WlDataDevice;
use smithay::reexports::wayland_server::protocol::wl_data_device_manager::DndAction;
use smithay::reexports::wayland_server::protocol::wl_data_offer::{self, WlDataOffer};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Client, DataInit, Dispatch, DisplayHandle, Resource};
use smithay::utils::{Logical, Point, SERIAL_COUNTER};
use x11rb::connection::Connection as _;
use x11rb::errors::ReplyError;
use x11rb::protocol::xproto::{
    AtomEnum, ConfigureWindowAux, ConnectionExt as _, PropertyNotifyEvent, SelectionNotifyEvent,
    StackMode,
};

use crate::clipboard::{best_kind, is_name, write_all};
use crate::input::millis;
use crate::state::State;
use crate::xdnd::{MAX_SIZE, Xdnd};

/// A drag that an X11 app has started.
pub struct Incoming {
    /// Whose pointer it is.
    pub who: usize,
    /// The Wayland surface below the pointer, and where the pointer is on it.
    below: Option<(WlSurface, Point<f64, Logical>)>,
    /// There isn't one, nor an X11 window. Someone else may be there.
    is_outside: bool,
    /// Someone else would take it.
    others_accept: bool,
    is_covered: bool,
    /// The app's window, once it has found ours.
    source: Option<u32>,
    types: Vec<(u32, String)>,
    pub kinds: Vec<String>,
    over: Option<Over>,
    is_dropped: bool,
}

/// The surface that knows about it.
pub struct Over {
    pub surface: WlSurface,
    /// It is usually one. They have the same content.
    pub devices: Vec<(WlDataDevice, WlDataOffer)>,
    pub accepts: bool,
    /// What it was told would happen.
    pub action: DndAction,
    /// What the keys that are down stand for.
    pub proposed: DndAction,
}

impl Over {
    pub fn enter(
        display: &DisplayHandle,
        surface: WlSurface,
        at: Point<f64, Logical>,
        kinds: &[String],
        actions: DndAction,
    ) -> Self {
        Self {
            devices: enter(display, &surface, at, kinds, actions),
            surface,
            accepts: false,
            action: DndAction::None,
            proposed: DndAction::Copy,
        }
    }

    /// GTK answers every time it is told what would happen, so it only is when that changes.
    pub fn choose(&mut self, offer: &WlDataOffer, action: DndAction) {
        if self.action != action {
            self.action = action;
            offer.action(action);
        }
    }
}

/// Something that a Wayland app wants to have.
pub struct Wanted {
    /// Where it is: what is being dragged, or a clipboard.
    selection: u32,
    kind: u32,
    file: OwnedFd,
    data: Option<Stash>,
    /// It is too large to come at once.
    is_in_parts: bool,
    /// When something came the last time.
    since: Instant,
}

impl Wanted {
    /// Returns whether there was space for it. A part of it would be worse than nothing.
    fn add(&mut self, data: &[u8]) -> bool {
        let stash = match self.data.take() {
            Some(stash) => Ok(stash),
            None => Stash::new(),
        };
        let result = stash.and_then(|mut s| s.write_all(data).map(|()| s));
        if let Err(e) = &result {
            tracing::warn!("can't paste from an X11 app: {e}");
        }
        self.data = result.ok();
        self.data.is_some()
    }
}

/// An app that doesn't answer shouldn't keep others from it.
const PATIENCE: Duration = Duration::from_secs(5);

pub type Queue = VecDeque<Wanted>;

type Result<T = (), E = ReplyError> = std::result::Result<T, E>;

impl Incoming {
    pub fn new(who: usize) -> Self {
        Self {
            who,
            below: None,
            is_outside: false,
            others_accept: false,
            is_covered: false,
            source: None,
            types: Vec::new(),
            kinds: Vec::new(),
            over: None,
            is_dropped: false,
        }
    }

    /// Whether the app has said what it is.
    pub fn is_known(&self) -> bool {
        self.source.is_some() && !self.kinds.is_empty()
    }

    fn leave(&mut self) {
        for (device, _) in self.over.take().into_iter().flat_map(|o| o.devices) {
            if device.is_alive() {
                device.leave();
            }
        }
    }
}

impl Drop for Incoming {
    fn drop(&mut self) {
        if !self.is_dropped {
            self.leave();
        }
    }
}

impl Xdnd {
    /// An X11 app has something that can be dropped.
    pub fn begin(&mut self, who: usize) -> Result {
        match self.incoming.as_ref().is_some_and(|i| i.is_dropped) {
            // The app has never said that it has everything.
            true => self.finish_incoming(false)?,
            false => self.end_incoming()?,
        }
        self.incoming = Some(Incoming::new(who));
        Ok(())
    }

    /// It is over, whether it has been dropped or not.
    pub fn end_incoming(&mut self) -> Result {
        if self.incoming.take().is_some() {
            self.x11.unmap_window(self.window)?;
            self.x11.flush()?;
        }
        Ok(())
    }

    /// Whoever was dragging something doesn't any more. What was dropped may still be read.
    pub fn abort_incoming(&mut self, who: usize) -> Result {
        let mut incoming = self.incoming.iter();
        match incoming.any(|i| i.who == who && !i.is_dropped) {
            true => self.end_incoming(),
            false => Ok(()),
        }
    }

    /// The pointer is over a Wayland surface, or not over one.
    fn move_incoming(
        &mut self,
        below: Option<(WlSurface, Point<f64, Logical>)>,
        is_outside: bool,
    ) -> Result {
        let Some(incoming) = self.incoming.as_mut().filter(|i| !i.is_dropped) else {
            return Ok(());
        };
        let is_covered = below.is_some() || is_outside;
        incoming.below = below;
        incoming.is_outside = is_outside;
        if incoming.is_covered != is_covered {
            incoming.is_covered = is_covered;
            if is_covered {
                let top = ConfigureWindowAux::new().stack_mode(StackMode::ABOVE);
                let top = top.x(0).y(0).width(u32::from(u16::MAX)).height(32767);
                self.x11.configure_window(self.window, &top)?;
                self.x11.map_window(self.window)?;
            } else {
                self.x11.unmap_window(self.window)?;
            }
            self.x11.flush()?;
        }
        Ok(())
    }

    /// `XdndEnter`
    pub fn entered(&mut self, data: [u32; 5]) -> Result {
        let mut types: Vec<u32> = data[2..].iter().copied().filter(|t| *t != 0).collect();
        if data[1] & 1 != 0 {
            let (list, kind) = (self.atoms.XdndTypeList, AtomEnum::ATOM);
            let list = self
                .x11
                .get_property(false, data[0], list, kind, 0, 1024)?
                .reply()?;
            types = list.value32().into_iter().flatten().collect();
        }
        let names: std::result::Result<Vec<_>, _> =
            types.iter().map(|t| self.x11.get_atom_name(*t)).collect();
        let mut named = Vec::new();
        for (atom, name) in types.into_iter().zip(names?) {
            let name = String::from_utf8_lossy(&name.reply()?.name).into_owned();
            if is_name(&name) {
                named.push((atom, name));
            }
        }
        if let Some(incoming) = &mut self.incoming {
            incoming.leave();
            incoming.source = Some(data[0]);
            incoming.kinds = named.iter().map(|(_, n): &(_, String)| n.clone()).collect();
            incoming.types = named;
        }
        Ok(())
    }

    fn is_from(&self, window: u32) -> bool {
        self.incoming
            .as_ref()
            .is_some_and(|i| i.source == Some(window) && !i.is_dropped)
    }

    /// `XdndPosition`: the time has come to tell the Wayland app.
    pub fn moved(&mut self, display: &DisplayHandle, data: [u32; 5]) -> Result {
        if !self.is_from(data[0]) {
            return Ok(());
        }
        let Some(incoming) = &mut self.incoming else {
            return Ok(());
        };
        let known = incoming.over.as_ref().map(|o| &o.surface);
        if known != incoming.below.as_ref().map(|(s, _)| s) {
            incoming.leave();
        }
        match (&incoming.over, &incoming.below) {
            (Some(over), Some((_, at))) => {
                for (device, _) in over.devices.iter().filter(|d| d.0.is_alive()) {
                    device.motion(millis(), at.x, at.y);
                }
            }
            (None, Some((surface, at))) if surface.is_alive() => {
                let (surface, kinds) = (surface.clone(), &incoming.kinds);
                incoming.over = Some(Over::enter(display, surface, *at, kinds, DndAction::Copy));
            }
            _ => {}
        }
        self.tell_x11()
    }

    fn tell_x11(&mut self) -> Result {
        let Some(incoming) = &self.incoming else {
            return Ok(());
        };
        let Some(source) = incoming.source else {
            return Ok(());
        };
        let accepts = incoming.over.as_ref().is_some_and(|o| o.accepts);
        let accepts = accepts || incoming.others_accept;
        // It should tell about every movement.
        let flags = 2 | u32::from(accepts);
        let action = if accepts {
            self.atoms.XdndActionCopy
        } else {
            0
        };
        let status = [self.window, flags, 0, 0, action];
        self.send(source, self.atoms.XdndStatus, status)?;
        Ok(())
    }

    /// Whether someone else than Wayland and X11 apps would take it.
    pub fn others_accept(&mut self, accept: bool) -> Result {
        match &mut self.incoming {
            Some(incoming) => incoming.others_accept = accept,
            None => return Ok(()),
        }
        self.tell_x11()
    }

    /// `XdndLeave`
    pub fn left(&mut self, window: u32) {
        if self.is_from(window)
            && let Some(incoming) = &mut self.incoming
        {
            incoming.leave();
            incoming.source = None;
        }
    }

    /// `XdndDrop`
    pub fn dropped(&mut self, window: u32, time: u32) -> Result {
        if !self.is_from(window) {
            return Ok(());
        }
        self.time = time;
        let Some(incoming) = &mut self.incoming else {
            return Ok(());
        };
        if incoming.others_accept {
            // They say when they have it.
            incoming.is_dropped = true;
            self.x11.unmap_window(self.window)?;
            self.x11.flush()?;
            return Ok(());
        }
        let over = incoming.over.as_ref().filter(|o| o.accepts);
        let Some(over) = over.filter(|o| o.surface.is_alive()) else {
            return self.finish_incoming(false);
        };
        for (device, _) in over.devices.iter().filter(|d| d.0.is_alive()) {
            device.drop();
            // GTK shows that it could be dropped until then.
            device.leave();
        }
        incoming.is_dropped = true;
        self.x11.unmap_window(self.window)?;
        self.x11.flush()?;
        Ok(())
    }

    pub fn finish_incoming(&mut self, is_taken: bool) -> Result {
        if let Some(source) = self.incoming.as_ref().and_then(|i| i.source) {
            let action = if is_taken {
                self.atoms.XdndActionCopy
            } else {
                0
            };
            let data = [self.window, u32::from(is_taken), action, 0, 0];
            self.send(source, self.atoms.XdndFinished, data)?;
        }
        self.end_incoming()
    }

    fn accept(&mut self, offer: &WlDataOffer, accepts: bool) -> Result {
        let over = self.incoming.as_mut().and_then(|i| i.over.as_mut());
        let Some(over) = over.filter(|o| o.devices.iter().any(|(_, o)| o == offer)) else {
            return Ok(());
        };
        if over.accepts != accepts {
            over.accepts = accepts;
            self.tell_x11()?;
        }
        Ok(())
    }

    fn choose(&mut self, offer: &WlDataOffer, action: DndAction) {
        let over = self.incoming.as_mut().and_then(|i| i.over.as_mut());
        let over = over.filter(|o| o.devices.iter().any(|(_, o)| o == offer));
        if let Some(over) = over {
            over.choose(offer, action);
        }
    }

    /// The app doesn't need it any more.
    fn done(&mut self, offer: &WlDataOffer) -> Result {
        let Some(incoming) = &self.incoming else {
            return Ok(());
        };
        let mut devices = incoming.over.iter().flat_map(|o| &o.devices);
        match incoming.is_dropped && devices.any(|(_, o)| o == offer) {
            true => self.finish_incoming(true),
            false => Ok(()),
        }
    }

    fn receive(&mut self, offer: &WlDataOffer, kind: &str, file: OwnedFd) -> Result {
        let Some(incoming) = &self.incoming else {
            return Ok(());
        };
        let mut devices = incoming.over.iter().flat_map(|o| &o.devices);
        let kind = best_kind(&incoming.kinds, kind).filter(|_| devices.any(|(_, o)| o == offer));
        let atom = incoming.types.iter().find(|(_, n)| Some(&**n) == kind);
        match atom {
            Some((kind, _)) => self.want(self.atoms.XdndSelection, *kind, file),
            None => Ok(()),
        }
    }

    /// Write what is dragged to a file.
    pub fn receive_dragged(&mut self, kind: &str, file: OwnedFd) -> Result {
        let types = self.incoming.iter().flat_map(|i| &i.types);
        let atom = types
            .clone()
            .find(|(_, n)| n == kind)
            .map(|(atom, _)| *atom);
        match atom {
            Some(atom) => self.want(self.atoms.XdndSelection, atom, file),
            None => Ok(()),
        }
    }

    /// Write what is in a clipboard to a file.
    pub fn paste(&mut self, is_primary: bool, kind: &str, file: OwnedFd) -> Result {
        let selection = match is_primary {
            true => AtomEnum::PRIMARY.into(),
            false => self.atoms.CLIPBOARD,
        };
        let kind = match kind {
            // This is how Smithay calls them.
            "text/plain;charset=utf-8" => self.atoms.UTF8_STRING,
            "text/plain" => self.atoms.TEXT,
            kind => {
                let atom = self.x11.intern_atom(false, kind.as_bytes())?;
                atom.reply()?.atom
            }
        };
        self.want(selection, kind, file)
    }

    fn want(&mut self, selection: u32, kind: u32, file: OwnedFd) -> Result {
        self.give_up_late()?;
        self.wanted.push_back(Wanted {
            selection,
            kind,
            file,
            data: None,
            is_in_parts: false,
            since: Instant::now(),
        });
        if self.wanted.len() == 1 {
            self.ask()?;
        }
        Ok(())
    }

    /// Go on with the next one if an app doesn't answer.
    pub fn give_up_late(&mut self) -> Result {
        let late = |w: &mut Wanted| w.since.elapsed() > PATIENCE;
        match self.wanted.pop_front_if(late) {
            Some(_) => self.ask(),
            None => Ok(()),
        }
    }

    /// Ask for the first one that is wanted. The others have to wait, as they may be the same.
    fn ask(&mut self) -> Result {
        if let Some(wanted) = self.wanted.front_mut() {
            wanted.since = Instant::now();
            let (selection, place) = (wanted.selection, self.atoms.BYO_DROP);
            let time = match selection == self.atoms.XdndSelection {
                true => self.time,
                false => 0,
            };
            self.x11.delete_property(self.window, place)?;
            self.x11
                .convert_selection(self.window, selection, wanted.kind, place, time)?;
            self.x11.flush()?;
        }
        Ok(())
    }

    fn next(&mut self) -> Result {
        let wanted = self.wanted.pop_front();
        if let Some((data, file)) = wanted.and_then(|w| w.data.zip(Some(w.file))) {
            match data.into_file() {
                Ok(data) => write_all(file, data),
                Err(e) => tracing::warn!("can't paste from an X11 app: {e}"),
            }
        }
        self.ask()
    }

    /// The X11 app has answered.
    pub fn got(&mut self, event: SelectionNotifyEvent) -> Result {
        let is_it = |w: &Wanted| w.kind == event.target && w.selection == event.selection;
        if !self.wanted.front().is_some_and(is_it) {
            return Ok(());
        }
        if event.property == 0 {
            return self.next();
        }
        let (data, kind) = self.take()?;
        let is_in_parts = kind == self.atoms.INCR;
        if let Some(wanted) = self.wanted.front_mut() {
            wanted.is_in_parts = is_in_parts;
            if !is_in_parts {
                wanted.add(&data);
                return self.next();
            }
        }
        Ok(())
    }

    /// There is another part.
    pub fn property_changed(&mut self, event: &PropertyNotifyEvent) -> Result {
        // It is 1 if it was deleted.
        let is_new = event.atom == self.atoms.BYO_DROP && u8::from(event.state) == 0;
        if !is_new || self.wanted.front().is_none_or(|w| !w.is_in_parts) {
            return Ok(());
        }
        let (data, _) = self.take()?;
        let is_last = data.is_empty();
        if let Some(wanted) = self.wanted.front_mut() {
            wanted.since = Instant::now();
            if is_last || !wanted.add(&data) {
                return self.next();
            }
        }
        Ok(())
    }

    fn take(&self) -> Result<(Vec<u8>, u32)> {
        let place = self.atoms.BYO_DROP;
        let most = MAX_SIZE as u32 / 4;
        let reply = self
            .x11
            .get_property(true, self.window, place, AtomEnum::ANY, 0, most)?
            .reply()?;
        Ok((reply.value, reply.type_))
    }
}

/// Show a client what is over it.
fn enter(
    display: &DisplayHandle,
    surface: &WlSurface,
    at: Point<f64, Logical>,
    kinds: &[String],
    actions: DndAction,
) -> Vec<(WlDataDevice, WlDataOffer)> {
    let Some(client) = surface.client() else {
        return Vec::new();
    };
    // Smithay knows them, but doesn't tell.
    let mut ids = Vec::new();
    let backend = display.backend_handle();
    let _ = backend.with_all_objects_for(client.id(), |id| {
        if id.interface().name == WlDataDevice::interface().name {
            ids.push(id);
        }
    });
    let devices = ids.into_iter();
    let devices = devices.filter_map(|id| WlDataDevice::from_id(display, id).ok());
    let kinds = with_names(kinds);
    devices
        .filter_map(|device| {
            let version = device.version();
            let offer =
                client.create_resource::<WlDataOffer, Offer, State>(display, version, Offer);
            let offer = offer.ok()?;
            device.data_offer(&offer);
            for kind in &kinds {
                offer.offer(kind.clone());
            }
            if version >= 3 {
                offer.source_actions(actions);
            }
            let serial = SERIAL_COUNTER.next_serial().into();
            device.enter(serial, surface, at.x, at.y, Some(&offer));
            Some((device, offer))
        })
        .collect()
}

/// Marks the offers that aren't Smithay's.
pub struct Offer;

impl Dispatch<WlDataOffer, Offer> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        offer: &WlDataOffer,
        request: wl_data_offer::Request,
        _: &Offer,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        use wl_data_offer::Request::*;
        if state.visited(offer, &request) {
            if let Receive { mime_type, fd } = request {
                state.read_visit(offer, &mime_type, fd);
            }
            return;
        }
        let Some(xdnd) = &mut state.x11.xdnd else {
            return;
        };
        let result = match request {
            Accept { mime_type, .. } => xdnd.accept(offer, mime_type.is_some()),
            Receive { mime_type, fd } => xdnd.receive(offer, &mime_type, fd),
            SetActions { dnd_actions, .. } => {
                let can_copy = dnd_actions
                    .into_result()
                    .is_ok_and(|a| a.contains(DndAction::Copy));
                let action = match can_copy {
                    true => DndAction::Copy,
                    false => DndAction::None,
                };
                xdnd.choose(offer, action);
                Ok(())
            }
            Finish | Destroy => xdnd.done(offer),
            _ => Ok(()),
        };
        if let Err(e) = result {
            tracing::debug!("can't drag from an X11 app: {e}");
        }
    }

    fn destroyed(
        state: &mut Self,
        _: smithay::reexports::wayland_server::backend::ClientId,
        offer: &WlDataOffer,
        _: &Offer,
    ) {
        if state.visited(offer, &wl_data_offer::Request::Destroy) {
            return;
        }
        if let Some(xdnd) = &mut state.x11.xdnd {
            let _ = xdnd.done(offer);
        }
    }
}

impl State {
    /// Something from an X11 app is being dragged.
    pub fn drag_from_x11(&mut self, who: usize, at: Point<f64, Logical>) {
        let incoming = self.x11.xdnd.as_ref().and_then(|x| x.incoming.as_ref());
        if incoming.is_none_or(|i| i.who != who) {
            return;
        }
        // The picture of what is being dragged is probably there, too.
        let below = self.surface_below(at, |r| !r.is_x11() || r.kind() != "view");
        let below = below.filter(|(.., id)| self.roots.iter().any(|r| r.id == *id && !r.is_x11()));
        let below = below.map(|(surface, origin, _)| (surface, at - origin));
        let is_over_others = self.is_over_others(who);
        let is_outside = is_over_others || self.surface_at(at).is_none();
        let below = below.filter(|_| !is_over_others);
        if let Some(xdnd) = &mut self.x11.xdnd
            && let Err(e) = xdnd.move_incoming(below, is_outside)
        {
            tracing::debug!("can't drag from an X11 app: {e}");
        }
    }

    /// Who is holding a button that they pressed in an X11 app.
    pub fn who_drags_x11(&self) -> Option<usize> {
        self.people.iter().position(|p| {
            let hover = p.hover.as_ref();
            !p.buttons.is_empty()
                && hover.is_some_and(|id| self.roots.iter().any(|r| r.id == *id && r.is_x11()))
        })
    }
}
