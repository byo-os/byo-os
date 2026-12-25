//! The clipboard, and what was selected last, which the middle button pastes.
//!
//! Whoever has copied something has a `clipboard` object that says what kinds of data there
//! are. Others ask for one of them with `?paste`. When someone else copies, the object goes
//! away, so there is at most one for each seat. See
//! `system/compositor/CLIPBOARD.md`.

use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::OwnedFd;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use byo::Prop;
use byo::memory::{self, Stash};
use byo::mime::{self, TEXT};
use smithay::input::Seat;
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::calloop::{Interest, Mode, PostAction};
use smithay::reexports::rustix::{fs, pipe};
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::reexports::wayland_server::protocol::wl_data_source::WlDataSource;
use smithay::reexports::wayland_server::{Client, Resource};
use smithay::wayland::seat::WaylandFocus;
use smithay::wayland::selection::data_device::{
    clear_data_device_selection, request_data_device_client_selection, set_data_device_selection,
    with_source_metadata,
};
use smithay::wayland::selection::primary_selection::{
    clear_primary_selection, request_primary_client_selection, set_primary_selection,
};
use smithay::wayland::selection::{SelectionHandler, SelectionSource, SelectionTarget};

use crate::out::{flag, prop};
use crate::root::Role;
use crate::state::State;

/// What is larger is a file for clients of the orchestrator.
const SMALL: usize = 64 * 1024;

/// The most that goes through the pipes if they can't open files.
const MAX_INLINE: usize = 32 * 1024 * 1024;

/// How long they can take to open it.
const LENT: Duration = Duration::from_secs(10);

/// How long an app has to wait at most before it is closed, so that `byo-clipboard` can take
/// over what was copied in it.
const CLOSING: Duration = Duration::from_secs(1);

/// Password managers have this besides the text.
const SECRET: &str = "x-kde-passwordManagerHint";

#[derive(Debug, Clone, PartialEq)]
enum Owner {
    /// A Wayland app.
    Wayland,
    X11,
    /// Another client of the orchestrator, by the ID of its object.
    Other(String),
}

/// What one can paste.
#[derive(Debug, Clone)]
struct Offer {
    person: usize,
    is_primary: bool,
    owner: Owner,
    kinds: Vec<String>,
    /// The object that tells others about it, if it isn't theirs.
    id: String,
    /// To tell it from what was there before.
    number: u32,
    /// What the Wayland app has for it, if that is known.
    source: Option<ObjectId>,
}

/// Someone who waits for the answer to a `?paste`.
struct Waiting {
    fd: OwnedFd,
    id: String,
    kind: String,
    is_inline: bool,
}

#[derive(Default)]
pub struct Clipboards {
    offers: Vec<Offer>,
    next: u32,
    waiting: std::collections::HashMap<u64, Waiting>,
    /// Windows that will be closed once someone else has what was copied.
    closing: Vec<String>,
    /// Whether the X11 app has ended rather than cleared its clipboard.
    pub has_x11_ended: bool,
}

/// Which kind to ask for if someone wants this one.
pub fn best_kind<'a>(kinds: &'a [String], wanted: &str) -> Option<&'a str> {
    mime::choose(kinds, wanted)
}

/// Whether it is something that can be offered to Wayland clients.
pub fn is_name(kind: &str) -> bool {
    !kind.is_empty() && kind.len() < 1000 && !kind.contains(['\0', ','])
}

fn open_pipe() -> Option<(OwnedFd, OwnedFd)> {
    let (read, write) = pipe::pipe_with(pipe::PipeFlags::CLOEXEC).ok()?;
    // It is faster this way, but not everyone may do that.
    let _ = pipe::fcntl_setpipe_size(&write, 1 << 20);
    Some((read, write))
}

/// Write it all, without anything else having to wait for whoever reads it.
pub fn write_all(fd: OwnedFd, mut data: impl Read + Send + 'static) {
    std::thread::spawn(move || {
        let flags = fs::fcntl_getfl(&fd).unwrap_or(fs::OFlags::empty());
        let _ = fs::fcntl_setfl(&fd, flags - fs::OFlags::NONBLOCK);
        // They may not want all of it.
        let _ = io::copy(&mut data, &mut File::from(fd));
    });
}

/// What an app writes into a pipe.
struct Reading {
    data: Vec<u8>,
    /// If it is more than a little.
    stash: Option<Stash>,
    is_inline: bool,
    buffer: Vec<u8>,
}

impl Reading {
    /// Returns whether that was all.
    fn read(&mut self, file: &mut File) -> io::Result<bool> {
        let count = match file.read(&mut self.buffer) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => return Ok(false),
            result => result?,
        };
        let new = &self.buffer[..count];
        if let Some(stash) = &mut self.stash {
            stash.write_all(new)?;
            return Ok(count == 0);
        }
        let length = self.data.len() + count;
        if self.is_inline && length > MAX_INLINE {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        self.data.extend_from_slice(new);
        if !self.is_inline && length > SMALL {
            let mut stash = Stash::new()?;
            stash.write_all(&std::mem::take(&mut self.data))?;
            self.stash = Some(stash);
        }
        Ok(count == 0)
    }

    /// The answer, and what has to stay open for it.
    fn answer(&mut self, kind: &str) -> io::Result<(Prop, Option<File>)> {
        if let Some(stash) = self.stash.take() {
            let file = stash.into_file()?;
            return Ok((Prop::val("path", memory::path_of(&file)), Some(file)));
        }
        let is_text = mime::is_text(kind) || kind.starts_with("text/");
        let answer = match String::from_utf8(std::mem::take(&mut self.data)) {
            Ok(text) if is_text => Prop::val("text", text),
            Ok(text) => Prop::val("data", BASE64.encode(text)),
            Err(e) => Prop::val("data", BASE64.encode(e.as_bytes())),
        };
        Ok((answer, None))
    }
}

impl State {
    fn offer(&self, person: usize, is_primary: bool) -> Option<&Offer> {
        let mut offers = self.clipboards.offers.iter();
        offers.find(|o| o.person == person && o.is_primary == is_primary)
    }

    /// Someone has copied something, or there isn't anything any more.
    fn set_offer(&mut self, person: usize, is_primary: bool, new: Option<(Owner, Vec<String>)>) {
        if is_primary && !self.has_primary {
            return;
        }
        let is_it = |o: &Offer| o.person == person && o.is_primary == is_primary;
        let old = self.clipboards.offers.iter().position(is_it);
        let old = old.map(|index| self.clipboards.offers.remove(index));
        let old = old.filter(|o| !matches!(o.owner, Owner::Other(_)));
        self.clipboards.next += 1;
        let number = self.clipboards.next;
        let offer = new.map(|(owner, mut kinds)| {
            kinds.retain(|k| is_name(k));
            let id = match &owner {
                Owner::Other(id) => id.clone(),
                _ => format!("c{number}"),
            };
            Offer {
                person,
                is_primary,
                owner,
                kinds,
                id,
                number,
                source: None,
            }
        });
        let name = self.people[person].name.clone();
        self.out.batch(|em| {
            if let Some(old) = old {
                em.destroy("clipboard", &old.id)?;
            }
            let ours = offer
                .as_ref()
                .filter(|o| !matches!(o.owner, Owner::Other(_)));
            let Some(offer) = ours else {
                return Ok(());
            };
            let mut props = vec![
                Prop::val("seat", name),
                Prop::val("types", offer.kinds.join(",")),
            ];
            props.extend(is_primary.then(|| Prop::flag("primary")));
            let is_secret = offer.kinds.iter().any(|k| k == SECRET);
            props.extend(is_secret.then(|| Prop::flag("secret")));
            em.upsert("clipboard", &offer.id, &props)
        });
        let kinds = offer.as_ref().map(|o| mime::with_names(&o.kinds));
        let owner = offer.as_ref().map(|o| o.owner.clone());
        self.clipboards.offers.extend(offer);
        if !is_primary && matches!(owner, Some(Owner::Other(_))) {
            self.close_waiting();
        }
        if owner != Some(Owner::Wayland) {
            let (display, seat) = (self.display.clone(), self.people[person].seat.clone());
            match (kinds.clone(), is_primary) {
                (Some(kinds), false) => set_data_device_selection(&display, &seat, kinds, number),
                (Some(kinds), true) => set_primary_selection(&display, &seat, kinds, number),
                (None, false) => clear_data_device_selection(&display, &seat),
                (None, true) => clear_primary_selection(&display, &seat),
            }
        }
        if owner != Some(Owner::X11) && person == 0 {
            self.tell_x11(is_primary, kinds);
        }
    }

    fn tell_x11(&mut self, is_primary: bool, kinds: Option<Vec<String>>) {
        let Some(wm) = self.x11.wm() else {
            return;
        };
        let target = match is_primary {
            true => SelectionTarget::Primary,
            false => SelectionTarget::Clipboard,
        };
        if let Err(e) = wm.new_selection(target, kinds) {
            tracing::warn!("can't offer the clipboard to X11 apps: {e}");
        }
    }

    pub fn share_clipboard_with_x11(&mut self) {
        for is_primary in [false, true] {
            let kinds = self
                .offer(0, is_primary)
                .map(|o| mime::with_names(&o.kinds));
            self.tell_x11(is_primary, kinds);
        }
    }

    pub fn offered_by_x11(&mut self, target: SelectionTarget, kinds: Vec<String>) {
        let is_primary = target == SelectionTarget::Primary;
        self.clipboards.has_x11_ended &= is_primary;
        self.set_offer(0, is_primary, Some((Owner::X11, kinds)));
    }

    pub fn cleared_by_x11(&mut self, target: SelectionTarget) {
        let is_primary = target == SelectionTarget::Primary;
        if self
            .offer(0, is_primary)
            .is_some_and(|o| o.owner == Owner::X11)
        {
            let number = self.offer(0, is_primary).map(|o| o.number);
            // We hear about the reason in another way, but that may take a moment.
            self.later(move |state| {
                let offer = state
                    .offer(0, is_primary)
                    .filter(|o| Some(o.number) == number);
                let Some(id) = offer.map(|o| o.id.clone()) else {
                    return;
                };
                if state.clipboards.has_x11_ended {
                    state.tell_leaving(&id);
                }
                state.set_offer(0, is_primary, None);
            });
        }
    }

    /// The owner ends. `byo-clipboard` has to know that to tell it from a clipboard that was
    /// cleared.
    fn tell_leaving(&mut self, id: &str) {
        let props = [Prop::flag("leaving")];
        self.out.batch(|em| em.patch("clipboard", id, &props));
    }

    /// Smithay doesn't tell when an app with a clipboard has ended.
    pub fn check_clipboards(&mut self) {
        let backend = self.display.backend_handle();
        let gone = self.clipboards.offers.iter().find_map(|o| {
            let source = o.source.as_ref()?;
            let is_gone = o.owner == Owner::Wayland && backend.object_info(source.clone()).is_err();
            is_gone.then(|| (o.person, o.is_primary, o.id.clone(), source.clone()))
        });
        let Some((person, is_primary, id, source)) = gone else {
            return;
        };
        if backend.get_client(source).is_err() {
            self.tell_leaving(&id);
        }
        self.set_offer(person, is_primary, None);
    }

    /// The object with which an app offers this.
    fn source_of(&self, person: usize, kinds: &[String]) -> Option<ObjectId> {
        let focus = self.people[person].seat.get_keyboard()?.current_focus();
        let focus = focus.and_then(|f| WaylandFocus::wl_surface(&f)?.client());
        let mut clients: Vec<_> = focus.iter().map(Client::id).collect();
        let backend = self.display.backend_handle();
        backend.with_all_clients(|id| clients.push(id));
        let mut others = Vec::new();
        for client in clients {
            let mut sources = Vec::new();
            let _ = backend.with_all_objects_for(client, |id| match id.interface().name {
                "wl_data_source" => sources.push(id),
                "zwlr_data_control_source_v1" | "ext_data_control_source_v1" => others.push(id),
                _ => {}
            });
            let is_it = |id: &ObjectId| {
                let source = WlDataSource::from_id(&self.display, id.clone());
                let kinds = source.map(|s| with_source_metadata(&s, |m| m.mime_types == kinds));
                matches!(kinds, Ok(Ok(true)))
            };
            if let Some(source) = sources.into_iter().rev().find(is_it) {
                return Some(source);
            }
        }
        // One can't see what is in these.
        others.dedup();
        others.pop().filter(|_| others.is_empty())
    }

    /// Close a window. If it is the last one of an app that has the clipboard, that is
    /// probably its end.
    pub fn close(&mut self, id: &str) {
        let Some(role) = self.roots.iter().find(|r| r.id == id).map(|r| &r.role) else {
            return;
        };
        let offer = self.clipboards.offers.iter().filter(|o| !o.is_primary);
        let offer = offer.filter(|o| match (&o.owner, role) {
            (Owner::Wayland, Role::Toplevel(window)) => {
                let client = window.wl_surface().client();
                let owner = o.source.as_ref();
                let owner = owner.and_then(|s| self.display.backend_handle().get_client(s.clone()).ok());
                let is_same = |role: &Role| matches!(role, Role::Toplevel(w) if w.wl_surface().client() == client);
                owner.is_some()
                    && owner == client.as_ref().map(Client::id)
                    && self.roots.iter().filter(|r| is_same(&r.role)).count() == 1
            }
            (Owner::X11, Role::X11(window)) => {
                let app = window.window_id() >> 21;
                let is_same = |role: &Role| matches!(role, Role::X11(w) if w.window_id() >> 21 == app && !w.is_override_redirect());
                let owner = self.x11.xdnd.as_ref().and_then(|x| x.clipboard_owner());
                owner.is_some_and(|owner| owner >> 21 == app)
                    && self.roots.iter().filter(|r| is_same(&r.role)).count() == 1
            }
            _ => false,
        });
        let offer = offer.map(|o| o.id.clone()).next();
        self.clipboards.closing.push(id.to_owned());
        let Some(offer) = offer else {
            return self.close_waiting();
        };
        self.tell_leaving(&offer);
        let timer = Timer::from_duration(CLOSING);
        let result = self.handle.insert_source(timer, |_, _, state| {
            state.close_waiting();
            TimeoutAction::Drop
        });
        if result.is_err() {
            self.close_waiting();
        }
    }

    fn close_waiting(&mut self) {
        for id in std::mem::take(&mut self.clipboards.closing) {
            match self.root(&id).map(|r| &r.role) {
                Some(Role::Toplevel(window)) => window.send_close(),
                Some(Role::X11(window)) => {
                    if let Err(e) = window.close() {
                        tracing::warn!("can't close an X11 window: {e}");
                    }
                }
                _ => {}
            }
        }
    }

    /// `+clipboard` of someone else.
    pub fn offered_by_other(&mut self, id: &str, props: &[Prop]) {
        let person = self.person(prop(props, "seat").unwrap_or("compositor:seat"));
        let kinds = prop(props, "types").unwrap_or_default().split(',');
        let kinds: Vec<_> = kinds.map(|k| k.trim().to_owned()).collect();
        let new = (Owner::Other(id.to_owned()), kinds);
        self.set_offer(person, flag(props, "primary"), Some(new));
    }

    /// `-clipboard` of someone else.
    pub fn withdrawn_by_other(&mut self, id: &str) {
        let is_it = |o: &&Offer| o.owner == Owner::Other(id.to_owned());
        let offer = self.clipboards.offers.iter().find(is_it);
        if let Some((person, is_primary)) = offer.map(|o| (o.person, o.is_primary)) {
            self.set_offer(person, is_primary, None);
        }
    }

    /// Write what was copied into a pipe.
    pub fn read_clipboard(
        &mut self,
        person: usize,
        target: SelectionTarget,
        wanted: String,
        fd: OwnedFd,
    ) {
        let is_primary = target == SelectionTarget::Primary;
        let Some(offer) = self.offer(person, is_primary).cloned() else {
            return;
        };
        let Some(kind) = best_kind(&offer.kinds, &wanted).map(str::to_owned) else {
            return;
        };
        let seat = self.people[person].seat.clone();
        let result: Result<(), Box<dyn std::error::Error>> = match offer.owner {
            Owner::Wayland if is_primary => {
                request_primary_client_selection(&seat, kind, fd).map_err(Into::into)
            }
            Owner::Wayland => {
                request_data_device_client_selection(&seat, kind, fd).map_err(Into::into)
            }
            Owner::X11 => match &mut self.x11.xdnd {
                Some(x11) => x11.paste(is_primary, &kind, fd).map_err(Into::into),
                None => Ok(()),
            },
            Owner::Other(id) => {
                self.ask_for(id, kind, fd);
                Ok(())
            }
        };
        if let Err(e) = result {
            tracing::warn!("can't paste: {e}");
        }
    }

    /// Write what someone else has into a pipe.
    pub fn ask_for(&mut self, id: String, kind: String, fd: OwnedFd) {
        self.ask_other(Waiting {
            fd,
            id,
            kind,
            is_inline: false,
        });
    }

    fn ask_other(&mut self, waiting: Waiting) {
        let seq = self.out.next("paste");
        let mut props = vec![Prop::val("type", waiting.kind.clone())];
        props.extend(waiting.is_inline.then(|| Prop::flag("inline")));
        self.out
            .batch(|em| em.request("paste", seq, &waiting.id, &props));
        self.clipboards.waiting.insert(seq, waiting);
    }

    /// `.paste`: what someone else had copied.
    pub fn pasted(&mut self, seq: u64, props: &[Prop]) {
        let Some(waiting) = self.clipboards.waiting.remove(&seq) else {
            return;
        };
        if let Some(path) = prop(props, "path") {
            return match memory::open(path) {
                Ok(file) => write_all(waiting.fd, file),
                // It is on another machine.
                Err(_) if !waiting.is_inline => self.ask_other(Waiting {
                    is_inline: true,
                    ..waiting
                }),
                Err(e) => tracing::warn!("can't read what was copied: {e}"),
            };
        }
        let data = match (prop(props, "text"), prop(props, "data")) {
            (Some(text), _) => text.as_bytes().to_vec(),
            (_, Some(data)) => BASE64.decode(data).unwrap_or_default(),
            _ => Vec::new(),
        };
        write_all(waiting.fd, io::Cursor::new(data));
    }

    /// `?paste`: someone else wants what one of our apps has copied.
    pub fn paste(&mut self, seq: u64, id: &str, props: &[Prop]) {
        let wanted = prop(props, "type").unwrap_or(TEXT);
        let mut pipe = None;
        let open = || {
            let (read, write) = open_pipe()?;
            pipe = Some(read);
            Some(write)
        };
        if let Some(kind) = self.read_lent(id, wanted, open) {
            return match kind.zip(pipe) {
                Some((kind, read)) => self.answer_from(seq, kind, read, flag(props, "inline")),
                None => {
                    let error = [Prop::val("error", "no-such-type")];
                    self.out.batch(|em| em.response("paste", seq, &error));
                }
            };
        }
        let offer = self.clipboards.offers.iter().find(|o| o.id == id).cloned();
        let kind = offer.as_ref().and_then(|o| best_kind(&o.kinds, wanted));
        let refuse = |state: &mut Self, error: &str| {
            let error = [Prop::val("error", error)];
            state.out.batch(|em| em.response("paste", seq, &error));
        };
        let (Some(offer), Some(kind)) = (&offer, kind) else {
            return refuse(self, "no-such-type");
        };
        let kind = kind.to_owned();
        let Some((read, write)) = open_pipe() else {
            return refuse(self, "failed");
        };
        let target = match offer.is_primary {
            true => SelectionTarget::Primary,
            false => SelectionTarget::Clipboard,
        };
        self.read_clipboard(offer.person, target, kind.clone(), write);
        self.answer_from(seq, kind, read, flag(props, "inline"));
    }

    /// Answer with what an app writes into a pipe.
    fn answer_from(&mut self, seq: u64, kind: String, read: OwnedFd, is_inline: bool) {
        let mut reading = Reading {
            data: Vec::new(),
            stash: None,
            is_inline,
            buffer: vec![0; 1 << 20],
        };
        let source = Generic::new(File::from(read), Interest::READ, Mode::Level);
        let result = self.handle.insert_source(source, move |_, file, state| {
            // SAFETY: It isn't closed.
            let result = match reading.read(unsafe { file.get_mut() }) {
                Ok(false) => return Ok(PostAction::Continue),
                Ok(true) => reading.answer(&kind),
                Err(e) => Err(e),
            };
            match result {
                Ok((answer, file)) => {
                    let props = [Prop::val("type", kind.clone()), answer];
                    state.out.batch(|em| em.response("paste", seq, &props));
                    file.into_iter().for_each(|file| state.lend(file));
                }
                Err(e) => {
                    tracing::warn!("can't read what was copied: {e}");
                    let error = match e.kind() {
                        io::ErrorKind::FileTooLarge | io::ErrorKind::StorageFull => "too-large",
                        _ => "failed",
                    };
                    let props = [Prop::val("error", error)];
                    state.out.batch(|em| em.response("paste", seq, &props));
                }
            }
            Ok(PostAction::Remove)
        });
        if let Err(e) = result {
            tracing::warn!("can't read from an app: {e}");
        }
    }

    /// Keep it open until others have opened it, too.
    fn lend(&mut self, file: File) {
        let timer = Timer::from_duration(LENT);
        let result = self.handle.insert_source(timer, move |_, _, _| {
            let _ = &file;
            TimeoutAction::Drop
        });
        if let Err(e) = result {
            tracing::warn!("can't wait: {e}");
        }
    }
}

impl SelectionHandler for State {
    /// The number of the offer. Clients can keep an old one.
    type SelectionUserData = u32;

    fn new_selection(
        &mut self,
        target: SelectionTarget,
        source: Option<SelectionSource>,
        seat: Seat<Self>,
    ) {
        let Some(person) = self.people.iter().position(|p| p.seat == seat) else {
            return;
        };
        let is_primary = target == SelectionTarget::Primary;
        let kinds = source.map(|s| s.mime_types());
        let source = kinds.as_ref().filter(|_| !is_primary);
        let source = source.and_then(|kinds| self.source_of(person, kinds));
        self.set_offer(person, is_primary, kinds.map(|k| (Owner::Wayland, k)));
        let mut offers = self.clipboards.offers.iter_mut();
        if let Some(offer) = offers.find(|o| o.person == person && o.is_primary == is_primary) {
            offer.source = source;
        }
    }

    fn send_selection(
        &mut self,
        target: SelectionTarget,
        kind: String,
        fd: OwnedFd,
        seat: Seat<Self>,
        number: &u32,
    ) {
        let person = self.people.iter().position(|p| p.seat == seat);
        let is_primary = target == SelectionTarget::Primary;
        let is_now = |p: &usize| (self.offer(*p, is_primary)).is_some_and(|o| o.number == *number);
        if let Some(person) = person.filter(is_now) {
            self.read_clipboard(person, target, kind, fd);
        }
    }
}
