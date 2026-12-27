//! Dragging something from a Wayland app to one of X11, with
//! [XDND](https://freedesktop.org/wiki/Specifications/XDND/).
//! The other direction is in `from_x11.rs`.

use std::collections::{HashMap, HashSet};
use std::io::{self, Read as _};
use std::os::fd::{AsFd as _, OwnedFd};
use std::time::Duration;

use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::calloop::{Interest, Mode, PostAction};
use smithay::reexports::rustix::pipe;
use smithay::reexports::wayland_server::protocol::wl_data_device_manager::DndAction;
use smithay::reexports::wayland_server::protocol::wl_data_source::WlDataSource;
use smithay::reexports::wayland_server::{DisplayHandle, Resource as _};
use smithay::wayland::selection::data_device::with_source_metadata;
use x11rb::connection::{Connection as _, RequestConnection as _};
use x11rb::errors::{ConnectionError, ReplyError};
use x11rb::protocol::Event;
use x11rb::protocol::xfixes::{ConnectionExt as _, SelectionEventMask};
use x11rb::protocol::xproto::{
    AtomEnum, ClientMessageEvent, ConnectionExt as _, CreateWindowAux, EventMask, PropMode,
    SELECTION_NOTIFY_EVENT, SelectionNotifyEvent, SelectionRequestEvent, WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use byo::mime::with_names;

use crate::clipboard::best_kind;
use crate::from_x11::{Incoming, Queue};
use crate::root::Role;
use crate::state::State;

/// The version of the protocol that we know.
const VERSION: u32 = 5;

/// More than this isn't read from an app.
pub const MAX_SIZE: usize = 64 << 20;

/// How long an app can take to write what was dropped.
const WRITING: Duration = Duration::from_secs(1);

x11rb::atom_manager! {
    pub Atoms: AtomsCookie {
        TARGETS,
        XdndAware,
        XdndSelection,
        XdndTypeList,
        XdndEnter,
        XdndPosition,
        XdndStatus,
        XdndLeave,
        XdndDrop,
        XdndFinished,
        XdndActionCopy,
        INCR,
        CLIPBOARD,
        UTF8_STRING,
        TEXT,
        BYO_DROP,
    }
}

pub struct Xdnd {
    pub x11: RustConnection,
    pub atoms: Atoms,
    /// Nobody sees it. Apps think that they get everything from it.
    pub window: u32,
    drag: Option<Drag>,
    /// To tell drags apart.
    count: u32,
    pub incoming: Option<Incoming>,
    /// An app has ended that had the clipboard.
    has_owner_ended: bool,
    /// Drags of others that an app has taken, or not.
    finished: Vec<(String, bool)>,
    /// What Wayland apps want from an X11 app.
    pub wanted: Queue,
    /// When that was dropped, or 0 for now.
    pub time: u32,
}

/// Something that a Wayland app lets someone drag.
enum Source {
    Wayland(WlDataSource),
    /// The `drag` of another client of the orchestrator.
    Other(String),
}

struct Drag {
    number: u32,
    /// Whose pointer it is.
    who: usize,
    source: Source,
    kinds: Vec<String>,
    /// What X11 calls them, and some more names for text.
    types: Vec<(u32, String)>,
    /// By type. There is `None` until the app has written it.
    data: HashMap<u32, Option<Vec<u8>>>,
    /// Those that wait for data.
    requests: Vec<SelectionRequestEvent>,
    target: Option<Target>,
    is_dropped: bool,
}

/// The window that it is over.
struct Target {
    window: u32,
    accepts: bool,
    /// It hasn't said what it thinks of the last position.
    is_waiting: bool,
    /// Where the pointer went in the meantime.
    next: Option<(i16, i16)>,
}

/// A type that has to be read from the app: the drag, the type, and the app's name for it.
type Wanted = (u32, u32, String);

impl Xdnd {
    pub fn new(display: u32) -> Result<Self, Box<dyn std::error::Error>> {
        let (x11, screen) = RustConnection::connect(Some(&format!(":{display}")))?;
        let atoms = Atoms::new(&x11)?.reply()?;
        let window = x11.generate_id()?;
        let root = x11.setup().roots[screen].root;
        let (class, none) = (WindowClass::INPUT_ONLY, CreateWindowAux::new());
        let none = none
            .override_redirect(1)
            .event_mask(EventMask::PROPERTY_CHANGE);
        x11.create_window(0, window, root, -1, -1, 1, 1, 0, class, 0, &none)?
            .check()?;
        let (aware, kind) = (atoms.XdndAware, AtomEnum::ATOM);
        x11.change_property32(PropMode::REPLACE, window, aware, kind, &[VERSION])?;
        // To know when someone starts to drag something.
        x11.xfixes_query_version(5, 0)?.reply()?;
        let owner = SelectionEventMask::SET_SELECTION_OWNER;
        x11.xfixes_select_selection_input(window, atoms.XdndSelection, owner)?;
        // And when an app ends that has the clipboard.
        let end = SelectionEventMask::SELECTION_WINDOW_DESTROY
            | SelectionEventMask::SELECTION_CLIENT_CLOSE;
        x11.xfixes_select_selection_input(window, atoms.CLIPBOARD, end)?;
        x11.flush()?;
        Ok(Self {
            x11,
            atoms,
            window,
            drag: None,
            count: 0,
            incoming: None,
            has_owner_ended: false,
            finished: Vec::new(),
            wanted: Queue::new(),
            time: 0,
        })
    }

    pub fn fd(&self) -> io::Result<OwnedFd> {
        self.x11.stream().as_fd().try_clone_to_owned()
    }

    pub fn start(
        &mut self,
        who: usize,
        source: WlDataSource,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let kinds = with_source_metadata(&source, |m| m.mime_types.clone())?;
        self.start_with(who, Source::Wayland(source), kinds)
    }

    /// Something of someone else is over one of our windows, if we don't know that already.
    pub fn start_other(
        &mut self,
        who: usize,
        id: &str,
        kinds: &[String],
    ) -> Result<(), Box<dyn std::error::Error>> {
        if self.has_other(id) {
            return Ok(());
        }
        self.start_with(who, Source::Other(id.to_owned()), kinds.to_vec())
    }

    pub fn has_other(&self, id: &str) -> bool {
        let drag = self.drag.as_ref();
        drag.is_some_and(|d| matches!(&d.source, Source::Other(other) if other == id))
    }

    /// Whether the app below would take it.
    pub fn accepts(&self) -> bool {
        let target = self.drag.as_ref().and_then(|d| d.target.as_ref());
        target.is_some_and(|t| t.accepts)
    }

    fn start_with(
        &mut self,
        who: usize,
        source: Source,
        kinds: Vec<String>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        self.cancel()?;
        let names = with_names(&kinds);
        let atoms: Result<Vec<_>, _> = (names.iter())
            .map(|name| self.x11.intern_atom(false, name.as_bytes()))
            .collect();
        let mut types = Vec::new();
        for (name, atom) in names.into_iter().zip(atoms?) {
            types.push((atom.reply()?.atom, name));
        }
        self.count += 1;
        self.drag = Some(Drag {
            number: self.count,
            who,
            source,
            kinds,
            types,
            data: HashMap::new(),
            requests: Vec::new(),
            target: None,
            is_dropped: false,
        });
        Ok(())
    }

    pub fn send(&self, window: u32, kind: u32, data: [u32; 5]) -> Result<(), ConnectionError> {
        let message = ClientMessageEvent::new(32, window, kind, data);
        self.x11
            .send_event(false, window, EventMask::NO_EVENT, message)?;
        self.x11.flush()
    }

    /// The pointer is over a window of X11, or not over one.
    pub fn over(
        &mut self,
        who: usize,
        window: Option<u32>,
        at: (i16, i16),
    ) -> Result<(), Box<dyn std::error::Error>> {
        let drag = self.drag.as_ref().filter(|d| d.who == who);
        let Some(drag) = drag.filter(|d| !d.is_dropped) else {
            return Ok(());
        };
        let old = drag.target.as_ref().map(|t| t.window);
        if old != window {
            if let Some(old) = old {
                self.send(old, self.atoms.XdndLeave, [self.window, 0, 0, 0, 0])?;
            }
            let target = match window {
                Some(window) => self.enter(window)?,
                None => None,
            };
            if let Some(drag) = &mut self.drag {
                drag.target = target;
            }
            self.tell_source();
        }
        let Some(target) = self.drag.as_mut().and_then(|d| d.target.as_mut()) else {
            return Ok(());
        };
        if target.is_waiting {
            target.next = Some(at);
            return Ok(());
        }
        target.is_waiting = true;
        let window = target.window;
        self.send_position(window, at)?;
        Ok(())
    }

    fn send_position(&self, window: u32, (x, y): (i16, i16)) -> Result<(), ConnectionError> {
        let at = (x as u16 as u32) << 16 | y as u16 as u32;
        let data = [self.window, 0, at, 0, self.atoms.XdndActionCopy];
        self.send(window, self.atoms.XdndPosition, data)
    }

    fn enter(&self, window: u32) -> Result<Option<Target>, Box<dyn std::error::Error>> {
        let Some(drag) = &self.drag else {
            return Ok(None);
        };
        let atoms = &self.atoms;
        let aware = self
            .x11
            .get_property(false, window, atoms.XdndAware, AtomEnum::ANY, 0, 1)?
            .reply()?;
        let Some(version) = aware.value32().and_then(|mut v| v.next()) else {
            return Ok(None);
        };
        let version = version.min(VERSION);
        self.x11
            .set_selection_owner(self.window, atoms.XdndSelection, 0u32)?;
        let types: Vec<u32> = drag.types.iter().map(|(atom, _)| *atom).collect();
        let (list, kind) = (atoms.XdndTypeList, AtomEnum::ATOM);
        self.x11
            .change_property32(PropMode::REPLACE, self.window, list, kind, &types)?;
        let first = |i: usize| types.get(i).copied().unwrap_or(0);
        let flags = version << 24 | u32::from(types.len() > 3);
        let data = [self.window, flags, first(0), first(1), first(2)];
        self.send(window, atoms.XdndEnter, data)?;
        Ok(Some(Target {
            window,
            accepts: false,
            is_waiting: false,
            next: None,
        }))
    }

    /// Let the app show whether it could be dropped.
    fn tell_source(&self) {
        let Some(drag) = self.drag.as_ref().filter(|d| !d.is_dropped) else {
            return;
        };
        let Source::Wayland(source) = &drag.source else {
            return;
        };
        if !source.is_alive() {
            return;
        }
        let accepts = drag.target.as_ref().is_some_and(|t| t.accepts);
        let kind = drag.kinds.first().filter(|_| accepts);
        source.target(kind.cloned());
        if source.version() >= 3 {
            source.action(match accepts {
                true => DndAction::Copy,
                false => DndAction::None,
            });
        }
    }

    /// The button is about to be released. Returns what to read before the app hears of it,
    /// because it thinks then that nobody wants anything.
    pub fn drop(&mut self, who: usize) -> Result<Vec<Wanted>, ConnectionError> {
        let drag = self.drag.as_mut().filter(|d| d.who == who);
        let Some(drag) = drag.filter(|d| !d.is_dropped) else {
            return Ok(Vec::new());
        };
        let Some(target) = &drag.target else {
            self.drag = None;
            return Ok(Vec::new());
        };
        let (window, accepts, is_waiting) = (target.window, target.accepts, target.is_waiting);
        if !accepts && !is_waiting {
            self.cancel()?;
            return Ok(Vec::new());
        }
        drag.is_dropped = true;
        let mut seen = HashSet::new();
        let mut wanted = Vec::new();
        // Others still have it later.
        let types = match drag.source {
            Source::Wayland(_) => &drag.types[..],
            Source::Other(_) => &[],
        };
        for (atom, name) in types {
            // One of the names for the same thing is enough.
            let Some(kind) = best_kind(&drag.kinds, name) else {
                continue;
            };
            if seen.insert(kind) && !drag.data.contains_key(atom) {
                drag.data.insert(*atom, None);
                wanted.push((drag.number, *atom, kind.to_owned()));
            }
        }
        if !is_waiting {
            self.send(window, self.atoms.XdndDrop, [self.window, 0, 0, 0, 0])?;
        }
        Ok(wanted)
    }

    /// Who has dropped something that an app still has to write.
    fn who_waits(&self) -> Option<usize> {
        let drag = self.drag.as_ref().filter(|d| d.is_dropped);
        let drag = drag.filter(|d| d.data.values().any(Option::is_none));
        drag.map(|d| d.who)
    }

    /// Someone doesn't drag it any more.
    pub fn leave(&mut self, who: usize) -> Result<(), ConnectionError> {
        match self.drag.as_ref().is_some_and(|d| d.who == who) {
            true => self.cancel(),
            false => Ok(()),
        }
    }

    /// It ends without anything being dropped.
    fn cancel(&mut self) -> Result<(), ConnectionError> {
        let drag = self.drag.take();
        if let Some(Drag {
            source: Source::Other(id),
            is_dropped: true,
            ..
        }) = &drag
        {
            self.finished.push((id.clone(), false));
        }
        match drag.and_then(|d| d.target) {
            Some(t) => self.send(t.window, self.atoms.XdndLeave, [self.window, 0, 0, 0, 0]),
            None => Ok(()),
        }
    }

    fn status(&mut self, flags: u32) -> Result<(), ConnectionError> {
        let Some(drag) = &mut self.drag else {
            return Ok(());
        };
        let is_dropped = drag.is_dropped;
        let Some(target) = &mut drag.target else {
            return Ok(());
        };
        target.is_waiting = false;
        target.accepts = flags & 1 != 0;
        let (window, accepts, next) = (target.window, target.accepts, target.next.take());
        if let Some(at) = next {
            target.is_waiting = true;
            self.send_position(window, at)?;
        } else if is_dropped && accepts {
            self.send(window, self.atoms.XdndDrop, [self.window, 0, 0, 0, 0])?;
        } else if is_dropped {
            self.cancel()?;
        }
        self.tell_source();
        Ok(())
    }

    /// The window of who has copied something.
    pub fn clipboard_owner(&self) -> Option<u32> {
        let owner = self.x11.get_selection_owner(self.atoms.CLIPBOARD);
        Some(owner.ok()?.reply().ok()?.owner)
    }

    /// Handle what has come from X11. Returns what has to be read. `who` may have started to
    /// drag something in an X11 app.
    pub fn events(
        &mut self,
        display: &DisplayHandle,
        who: Option<usize>,
    ) -> Result<Vec<Wanted>, ConnectionError> {
        let mut wanted = Vec::new();
        check(self.give_up_late())?;
        while let Some(event) = self.x11.poll_for_event()? {
            match event {
                Event::ClientMessage(message) => {
                    let data = message.data.as_data32();
                    let kind = message.type_;
                    let result = if kind == self.atoms.XdndEnter {
                        self.entered(data)
                    } else if kind == self.atoms.XdndPosition {
                        self.moved(display, data)
                    } else if kind == self.atoms.XdndDrop {
                        self.dropped(data[0], data[2])
                    } else {
                        if kind == self.atoms.XdndLeave {
                            self.left(data[0]);
                        }
                        Ok(())
                    };
                    check(result)?;
                    let target = self.drag.as_ref().and_then(|d| d.target.as_ref());
                    if message.format != 32 || target.is_none_or(|t| t.window != data[0]) {
                        continue;
                    }
                    if message.type_ == self.atoms.XdndStatus {
                        self.status(data[1])?;
                    } else if message.type_ == self.atoms.XdndFinished
                        && let Some(drag) = self.drag.take()
                        && let Source::Other(id) = drag.source
                    {
                        self.finished.push((id, true));
                    }
                }
                Event::SelectionRequest(request) => {
                    wanted.extend(self.requested(request)?);
                }
                Event::SelectionNotify(event) => check(self.got(event))?,
                Event::PropertyNotify(event) => check(self.property_changed(&event))?,
                Event::XfixesSelectionNotify(event) if event.selection == self.atoms.CLIPBOARD => {
                    self.has_owner_ended = true;
                }
                Event::XfixesSelectionNotify(event) => match who {
                    Some(who) if event.owner != 0 && event.owner != self.window => {
                        check(self.begin(who))?;
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        Ok(wanted)
    }

    fn requested(
        &mut self,
        request: SelectionRequestEvent,
    ) -> Result<Option<Wanted>, ConnectionError> {
        let Some(drag) = &mut self.drag else {
            self.answer(&request, None)?;
            return Ok(None);
        };
        if request.target == self.atoms.TARGETS {
            let mut types: Vec<u32> = drag.types.iter().map(|(atom, _)| *atom).collect();
            types.push(request.target);
            let bytes = types.iter().flat_map(|t| t.to_ne_bytes()).collect();
            self.answer(&request, Some((AtomEnum::ATOM.into(), 32, bytes)))?;
            return Ok(None);
        }
        let name = drag.types.iter().find(|(atom, _)| *atom == request.target);
        let Some(kind) = name.and_then(|(_, name)| best_kind(&drag.kinds, name)) else {
            self.answer(&request, None)?;
            return Ok(None);
        };
        // It may be there with another name.
        let same = drag.types.iter().find(|(atom, name)| {
            drag.data.contains_key(atom) && best_kind(&drag.kinds, name) == Some(kind)
        });
        let atom = same.map_or(request.target, |(atom, _)| *atom);
        let wanted = match drag.data.get(&atom) {
            Some(Some(data)) => {
                let data = data.clone();
                self.answer(&request, Some((request.target, 8, data)))?;
                return Ok(None);
            }
            Some(None) => None,
            None => Some((drag.number, atom, kind.to_owned())),
        };
        if wanted.is_some() {
            drag.data.insert(atom, None);
        }
        drag.requests.push(request);
        Ok(wanted)
    }

    /// An app has written what it was asked for.
    fn loaded(&mut self, number: u32, atom: u32, data: Vec<u8>) -> Result<(), ConnectionError> {
        let Some(drag) = self.drag.as_mut().filter(|d| d.number == number) else {
            return Ok(());
        };
        drag.data.insert(atom, Some(data));
        for request in std::mem::take(&mut drag.requests) {
            self.requested(request)?;
        }
        Ok(())
    }

    /// The answer has a type and the size of its units in bits.
    fn answer(
        &self,
        request: &SelectionRequestEvent,
        data: Option<(u32, u8, Vec<u8>)>,
    ) -> Result<(), ConnectionError> {
        // Old clients don't say which one.
        let mut property = match request.property {
            0 => request.target,
            property => property,
        };
        let most = self.x11.maximum_request_bytes().saturating_sub(1024);
        match data.filter(|(_, _, bytes)| bytes.len() <= most) {
            Some((kind, format, bytes)) => {
                let count = bytes.len() as u32 / (format as u32 / 8);
                self.x11.change_property(
                    PropMode::REPLACE,
                    request.requestor,
                    property,
                    kind,
                    format,
                    count,
                    &bytes,
                )?;
            }
            None => property = 0,
        }
        let event = SelectionNotifyEvent {
            response_type: SELECTION_NOTIFY_EVENT,
            sequence: 0,
            time: request.time,
            requestor: request.requestor,
            selection: request.selection,
            target: request.target,
            property,
        };
        self.x11
            .send_event(false, request.requestor, EventMask::NO_EVENT, event)?;
        self.x11.flush()
    }
}

/// Only a broken connection is bad. Windows can be gone at any time.
fn check(result: Result<(), ReplyError>) -> Result<(), ConnectionError> {
    match result {
        Err(ReplyError::ConnectionError(e)) => Err(e),
        Err(e) => {
            tracing::debug!("can't drag from an X11 app: {e}");
            Ok(())
        }
        Ok(()) => Ok(()),
    }
}

impl State {
    /// Something is being dragged over the surface of a window or popup.
    pub fn drag_over_x11(&mut self, who: usize, over: Option<&str>) {
        let Some(xdnd) = &mut self.x11.xdnd else {
            return;
        };
        let root = over.and_then(|id| self.roots.iter().find(|r| r.id == id));
        let window = root.and_then(|r| match &r.role {
            Role::X11(window) => Some(window.window_id()),
            _ => None,
        });
        let at = self.people[who].last - self.outputs.corner().to_f64();
        let at = at.upscale(self.scale);
        if let Err(e) = xdnd.over(who, window, (at.x.round() as i16, at.y.round() as i16)) {
            tracing::debug!("can't drag over an X11 window: {e}");
        }
    }

    /// Something was dropped, maybe on an X11 app. Returns whether to wait with telling its app
    /// so, because GTK forgets what it was then.
    pub fn drop_on_x11(&mut self, who: usize) -> bool {
        let result = self.x11.xdnd.as_mut().map(|x| x.drop(who));
        self.load_dragged(result);
        let drag = self
            .x11
            .xdnd
            .as_ref()
            .filter(|x| x.who_waits() == Some(who));
        let Some(number) = drag.map(|x| x.count) else {
            return false;
        };
        let timer = Timer::from_duration(WRITING);
        let result = self.handle.insert_source(timer, move |_, _, state| {
            // There may be another one by now.
            if state.x11.xdnd.as_ref().is_none_or(|x| x.count == number) {
                state.release_dropped(who);
            }
            TimeoutAction::Drop
        });
        result.is_ok()
    }

    pub fn update_xdnd(&mut self) {
        let who = self.who_drags_x11();
        let display = &self.display;
        let result = self.x11.xdnd.as_mut().map(|x| x.events(display, who));
        if let Some(xdnd) = &mut self.x11.xdnd {
            self.clipboards.has_x11_ended |= std::mem::take(&mut xdnd.has_owner_ended);
            for (id, is_taken) in std::mem::take(&mut xdnd.finished) {
                self.finish_visit(&id, is_taken.then_some("copy"));
            }
        }
        self.load_dragged(result);
    }

    fn load_dragged(&mut self, wanted: Option<Result<Vec<Wanted>, ConnectionError>>) {
        match wanted {
            Some(Ok(wanted)) => wanted.into_iter().for_each(|w| self.load(w)),
            // Xwayland has ended.
            Some(Err(_)) => self.x11.xdnd = None,
            None => {}
        }
    }

    /// Read what is dragged from its app.
    fn load(&mut self, (number, atom, kind): Wanted) {
        let drag = self.x11.xdnd.as_ref().and_then(|x| x.drag.as_ref());
        let Some(drag) = drag else {
            return;
        };
        let Ok((read, write)) = pipe::pipe_with(pipe::PipeFlags::CLOEXEC) else {
            return;
        };
        match &drag.source {
            Source::Wayland(source) if source.is_alive() => source.send(kind, write.as_fd()),
            Source::Wayland(_) => return,
            Source::Other(id) => {
                let id = id.clone();
                self.ask_for(id, kind, write);
            }
        }
        let mut data = Vec::new();
        let source = Generic::new(std::fs::File::from(read), Interest::READ, Mode::Level);
        let result = self.handle.insert_source(source, move |_, file, state| {
            let mut buffer = [0; 65536];
            // SAFETY: It isn't closed.
            let count = unsafe { file.get_mut() }.read(&mut buffer).unwrap_or(0);
            data.extend_from_slice(&buffer[..count]);
            if count > 0 && data.len() <= MAX_SIZE {
                return Ok(PostAction::Continue);
            }
            if data.len() > MAX_SIZE {
                // A part of it would be worse than nothing.
                data.clear();
            }
            if let Some(xdnd) = &mut state.x11.xdnd {
                let _ = xdnd.loaded(number, atom, std::mem::take(&mut data));
                let waiting = xdnd.who_waits();
                for who in (0..state.people.len()).filter(|who| Some(*who) != waiting) {
                    state.release_dropped(who);
                }
            }
            Ok(PostAction::Remove)
        });
        if let Err(e) = result {
            tracing::warn!("can't read from an app: {e}");
        }
    }
}
