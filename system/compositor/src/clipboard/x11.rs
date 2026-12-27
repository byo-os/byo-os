//! The clipboard of an X11 desktop, on a connection of our own.
//!
//! Whoever has copied something there owns a “selection”, and others ask them for it. A second thread listens, so
//! that programs get what we have at any time.

use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bevy::log::debug;
use byo::mime;
use x11rb::connection::{Connection as _, RequestConnection as _};
use x11rb::errors::ReplyError;
use x11rb::protocol::Event;
use x11rb::protocol::xfixes::{ConnectionExt as _, SelectionEventMask};
use x11rb::protocol::xproto::{
    AtomEnum, ConnectionExt as _, CreateWindowAux, EventMask, PropMode, Property,
    SELECTION_NOTIFY_EVENT, SelectionNotifyEvent, SelectionRequestEvent, WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::{CURRENT_TIME, NONE};

use super::exchange::{Form, Host};

/// How long a program can take for its next answer
const PATIENCE: Duration = Duration::from_secs(3);

/// More than this isn't read.
const MOST: usize = 64 << 20;

/// What a request has besides its data, and a bit more
const HEADER: usize = 64;

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        CLIPBOARD,
        TARGETS,
        INCR,
        BYO_PASTE,
    }
}

type Result<T, E = ReplyError> = std::result::Result<T, E>;

/// What we have for others, by what they call it
type Given = Vec<(u32, Arc<Vec<u8>>)>;

/// What both threads have
struct Shared {
    x11: RustConnection,
    /// Nobody sees it. Others think that they get everything from it.
    window: u32,
    atoms: Atoms,
    /// How often others have copied something
    count: AtomicI64,
    given: Mutex<Given>,
}

pub struct Selection {
    shared: Arc<Shared>,
    /// What comes for us while we wait for data
    events: Receiver<Event>,
    types: Vec<(u32, String)>,
}

impl Selection {
    pub fn new() -> Result<Self, Box<dyn std::error::Error>> {
        let (x11, screen) = x11rb::connect(None)?;
        let atoms = Atoms::new(&x11)?.reply()?;
        let window = x11.generate_id()?;
        let root = x11.setup().roots[screen].root;
        let props = CreateWindowAux::new()
            .override_redirect(1)
            .event_mask(EventMask::PROPERTY_CHANGE);
        let class = WindowClass::INPUT_ONLY;
        x11.create_window(0, window, root, -1, -1, 1, 1, 0, class, 0, &props)?
            .check()?;
        x11.xfixes_query_version(5, 0)?.reply()?;
        let changes = SelectionEventMask::SET_SELECTION_OWNER
            | SelectionEventMask::SELECTION_WINDOW_DESTROY
            | SelectionEventMask::SELECTION_CLIENT_CLOSE;
        x11.xfixes_select_selection_input(window, atoms.CLIPBOARD, changes)?;
        x11.flush()?;
        let shared = Arc::new(Shared {
            x11,
            window,
            atoms,
            count: AtomicI64::new(0),
            given: Mutex::default(),
        });
        let (sender, events) = channel();
        let other = shared.clone();
        let thread = std::thread::Builder::new().name("byo-x11-clipboard".into());
        thread.spawn(move || {
            if let Err(e) = other.listen(&sender) {
                debug!("the clipboard of X11 is gone: {e}");
            }
        })?;
        Ok(Self {
            shared,
            events,
            types: Vec::new(),
        })
    }

    /// The next event that has something in it for us
    fn wait<T>(&self, until: Instant, find: impl Fn(Event) -> Option<T>) -> Option<T> {
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let event = self.events.recv_timeout(left).ok()?;
            if let Some(found) = find(event) {
                return Some(found);
            }
        }
    }

    /// The data of the clipboard as this type, if its owner has it.
    fn get(&self, target: u32) -> Result<Option<Vec<u8>>> {
        let Shared {
            x11, window, atoms, ..
        } = &*self.shared;
        let (window, place) = (*window, atoms.BYO_PASTE);
        // From someone who was too slow
        self.events.try_iter().for_each(drop);
        x11.delete_property(window, place)?;
        x11.convert_selection(window, atoms.CLIPBOARD, target, place, CURRENT_TIME)?;
        x11.flush()?;
        let answer = self.wait(Instant::now() + PATIENCE, |event| match event {
            Event::SelectionNotify(e) if e.target == target => Some(e.property),
            _ => None,
        });
        if answer.unwrap_or(NONE) == NONE {
            return Ok(None);
        }
        let read = || {
            let most = (MOST / 4) as u32;
            x11.get_property(true, window, place, AtomEnum::ANY, 0, most)?
                .reply()
        };
        let all = read()?;
        if all.type_ != atoms.INCR {
            return Ok((all.bytes_after == 0).then_some(all.value));
        }
        // It comes in parts, each once we have deleted the one before, and ends with an empty one.
        let mut data = Vec::new();
        loop {
            let has_part = self.wait(Instant::now() + PATIENCE, |event| match event {
                Event::PropertyNotify(e) if e.atom == place && e.state == Property::NEW_VALUE => {
                    Some(())
                }
                _ => None,
            });
            if has_part.is_none() {
                return Ok(None);
            }
            let part = read()?.value;
            if part.is_empty() {
                return Ok(Some(data));
            }
            data.extend(part);
            if data.len() > MOST {
                return Ok(None);
            }
        }
    }

    fn all_types(&self) -> Result<Vec<(u32, String)>> {
        let x11 = &self.shared.x11;
        let targets = self.get(self.shared.atoms.TARGETS)?.unwrap_or_default();
        let targets = targets.as_chunks::<4>().0.iter();
        let mut all = Vec::new();
        for target in targets.map(|t| u32::from_ne_bytes(*t)) {
            // Some programs offer what isn't an atom.
            if let Ok(name) = x11.get_atom_name(target)?.reply() {
                all.push((target, String::from_utf8_lossy(&name.name).into_owned()));
            }
        }
        Ok(all)
    }

    fn give(&self, forms: &[Form]) -> Result<bool> {
        let Shared {
            x11, window, atoms, ..
        } = &*self.shared;
        let mut given = Vec::new();
        for form in forms {
            let data = Arc::new(form.data.clone());
            let names = match mime::names(form.kind) {
                [] => std::slice::from_ref(&form.kind),
                names => names,
            };
            for name in names {
                let atom = x11.intern_atom(false, name.as_bytes())?.reply()?.atom;
                given.push((atom, data.clone()));
            }
        }
        *self.shared.given.lock().unwrap() = given;
        x11.set_selection_owner(*window, atoms.CLIPBOARD, CURRENT_TIME)?;
        let owner = x11.get_selection_owner(atoms.CLIPBOARD)?.reply()?.owner;
        Ok(owner == *window)
    }
}

impl Shared {
    fn listen(&self, events: &Sender<Event>) -> Result<()> {
        loop {
            match self.x11.wait_for_event()? {
                Event::XfixesSelectionNotify(e) if e.owner != self.window => {
                    self.count.fetch_add(1, Ordering::SeqCst);
                }
                Event::SelectionRequest(request) => self.answer(&request)?,
                event @ (Event::SelectionNotify(_) | Event::PropertyNotify(_)) => {
                    if events.send(event).is_err() {
                        return Ok(());
                    }
                }
                _ => {}
            }
        }
    }

    /// Another program wants what we have.
    fn answer(&self, request: &SelectionRequestEvent) -> Result<()> {
        let x11 = &self.x11;
        let given = self.given.lock().unwrap().clone();
        let to = request.requestor;
        // Very old programs don't say where they want it.
        let place = match request.property {
            NONE => request.target,
            property => property,
        };
        let data = given.iter().find(|(target, _)| *target == request.target);
        let property = if request.target == self.atoms.TARGETS {
            let targets = given.iter().map(|(target, _)| *target);
            let targets: Vec<_> = targets.chain([self.atoms.TARGETS]).collect();
            x11.change_property32(PropMode::REPLACE, to, place, AtomEnum::ATOM, &targets)?;
            place
        } else if let Some((target, data)) = data
            && data.len() + HEADER < x11.maximum_request_bytes()
        {
            x11.change_property8(PropMode::REPLACE, to, place, *target, data)?;
            place
        } else {
            NONE
        };
        let event = SelectionNotifyEvent {
            response_type: SELECTION_NOTIFY_EVENT,
            sequence: 0,
            time: request.time,
            requestor: to,
            selection: request.selection,
            target: request.target,
            property,
        };
        x11.send_event(false, to, EventMask::NO_EVENT, event)?;
        x11.flush()?;
        Ok(())
    }
}

impl Host for Selection {
    const NAME: &'static str = "Host desktop";

    fn count(&mut self) -> i64 {
        self.shared.count.load(Ordering::SeqCst)
    }

    fn types(&mut self) -> Vec<String> {
        self.types = self.all_types().unwrap_or_else(|e| {
            debug!("can't ask what was copied: {e}");
            Vec::new()
        });
        self.types.iter().map(|(_, name)| name.clone()).collect()
    }

    fn read(&mut self, kind: &str) -> Option<Vec<u8>> {
        let names: Vec<_> = self.types.iter().map(|(_, name)| name).collect();
        let name = mime::choose(&names, kind)?;
        let (target, _) = self.types.iter().find(|(_, n)| n == name)?;
        self.get(*target).ok().flatten()
    }

    fn write(&mut self, forms: &[Form]) -> bool {
        self.give(forms).unwrap_or(false)
    }
}
