//! The clipboard, and what was selected last, which the middle button pastes.
//!
//! Whoever has copied something has a `clipboard` object that says what kinds of data there
//! are. Others ask for one of them with `?paste`. When someone else copies, the object goes
//! away, so there is at most one for each seat. See
//! `system/compositor/CLIPBOARD.md`.

use std::io::{Read, Write};
use std::os::fd::OwnedFd;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use byo::Prop;
use smithay::input::Seat;
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::{Interest, Mode, PostAction};
use smithay::reexports::rustix::{fs, pipe};
use smithay::wayland::selection::data_device::{
    clear_data_device_selection, request_data_device_client_selection, set_data_device_selection,
};
use smithay::wayland::selection::primary_selection::{
    clear_primary_selection, request_primary_client_selection, set_primary_selection,
};
use smithay::wayland::selection::{SelectionHandler, SelectionSource, SelectionTarget};

use crate::out::{flag, prop};
use crate::state::State;

/// Text in the kind that everyone understands.
const TEXT: &str = "text/plain;charset=utf-8";

/// More than this isn't copied.
const MAX_SIZE: usize = 32 * 1024 * 1024;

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
}

#[derive(Default)]
pub struct Clipboards {
    offers: Vec<Offer>,
    next: u32,
    /// Who waits for the answer to a `?paste`.
    waiting: std::collections::HashMap<u64, OwnedFd>,
}

/// Which kind to ask for if someone wants this one.
pub fn best_kind<'a>(kinds: &'a [String], wanted: &str) -> Option<&'a str> {
    if let Some(kind) = kinds.iter().find(|k| *k == wanted) {
        return Some(kind);
    }
    let is_text = |k: &str| {
        let k = k.to_ascii_lowercase();
        k.starts_with("text/plain") || matches!(&*k, "utf8_string" | "string" | "text")
    };
    let mut texts = kinds.iter().filter(|k| is_text(k));
    is_text(wanted)
        .then(|| texts.next())
        .flatten()
        .map(|k| k.as_str())
}

/// Whether it is something that can be offered to Wayland clients.
pub fn is_name(kind: &str) -> bool {
    !kind.is_empty() && kind.len() < 1000 && !kind.contains('\0')
}

/// Text has several names. Those who only know one should be able to paste it.
pub fn with_text_names(kinds: &[String]) -> Vec<String> {
    let mut all = kinds.to_vec();
    if best_kind(kinds, TEXT).is_some() {
        for name in [TEXT, "text/plain", "UTF8_STRING", "STRING", "TEXT"] {
            if !all.iter().any(|k| k == name) {
                all.push(name.to_owned());
            }
        }
    }
    all
}

/// Write it all, without anything else having to wait for whoever reads it.
pub fn write_all(fd: OwnedFd, data: Vec<u8>) {
    std::thread::spawn(move || {
        let flags = fs::fcntl_getfl(&fd).unwrap_or(fs::OFlags::empty());
        let _ = fs::fcntl_setfl(&fd, flags - fs::OFlags::NONBLOCK);
        // They may not want all of it.
        let _ = std::fs::File::from(fd).write_all(&data);
    });
}

impl State {
    fn offer(&self, person: usize, is_primary: bool) -> Option<&Offer> {
        let mut offers = self.clipboards.offers.iter();
        offers.find(|o| o.person == person && o.is_primary == is_primary)
    }

    /// Someone has copied something, or there isn't anything any more.
    fn set_offer(&mut self, person: usize, is_primary: bool, new: Option<(Owner, Vec<String>)>) {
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
            em.upsert("clipboard", &offer.id, &props)
        });
        let kinds = offer.as_ref().map(|o| with_text_names(&o.kinds));
        let owner = offer.as_ref().map(|o| o.owner.clone());
        self.clipboards.offers.extend(offer);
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
            let kinds = self.offer(0, is_primary).map(|o| with_text_names(&o.kinds));
            self.tell_x11(is_primary, kinds);
        }
    }

    pub fn offered_by_x11(&mut self, target: SelectionTarget, kinds: Vec<String>) {
        let is_primary = target == SelectionTarget::Primary;
        self.set_offer(0, is_primary, Some((Owner::X11, kinds)));
    }

    pub fn cleared_by_x11(&mut self, target: SelectionTarget) {
        let is_primary = target == SelectionTarget::Primary;
        if self
            .offer(0, is_primary)
            .is_some_and(|o| o.owner == Owner::X11)
        {
            self.set_offer(0, is_primary, None);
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
                let seq = self.out.next("paste");
                let props = [Prop::val("type", kind)];
                self.out.batch(|em| em.request("paste", seq, &id, &props));
                self.clipboards.waiting.insert(seq, fd);
                Ok(())
            }
        };
        if let Err(e) = result {
            tracing::warn!("can't paste: {e}");
        }
    }

    /// `.paste`: what someone else had copied.
    pub fn pasted(&mut self, seq: u64, props: &[Prop]) {
        let Some(fd) = self.clipboards.waiting.remove(&seq) else {
            return;
        };
        let data = match (prop(props, "text"), prop(props, "data")) {
            (Some(text), _) => text.as_bytes().to_vec(),
            (_, Some(data)) => BASE64.decode(data).unwrap_or_default(),
            _ => Vec::new(),
        };
        write_all(fd, data);
    }

    /// `?paste`: someone else wants what one of our apps has copied.
    pub fn paste(&mut self, seq: u64, id: &str, props: &[Prop]) {
        let offer = self.clipboards.offers.iter().find(|o| o.id == id).cloned();
        let wanted = prop(props, "type").unwrap_or(TEXT).to_owned();
        let kind = offer.as_ref().and_then(|o| best_kind(&o.kinds, &wanted));
        let refuse = |state: &mut Self, error: &str| {
            let error = [Prop::val("error", error)];
            state.out.batch(|em| em.response("paste", seq, &error));
        };
        let (Some(offer), Some(_)) = (&offer, kind) else {
            return refuse(self, "no-such-type");
        };
        let Ok((read, write)) = pipe::pipe_with(pipe::PipeFlags::CLOEXEC) else {
            return refuse(self, "no-pipe");
        };
        let target = match offer.is_primary {
            true => SelectionTarget::Primary,
            false => SelectionTarget::Clipboard,
        };
        self.read_clipboard(offer.person, target, wanted.clone(), write);
        let is_text =
            best_kind(std::slice::from_ref(&wanted), TEXT).is_some() || wanted.starts_with("text/");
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
            let answer = match String::from_utf8(std::mem::take(&mut data)) {
                Ok(text) if is_text => Prop::val("text", text),
                Ok(text) => Prop::val("data", BASE64.encode(text.as_bytes())),
                Err(e) => Prop::val("data", BASE64.encode(e.as_bytes())),
            };
            state.out.batch(|em| em.response("paste", seq, &[answer]));
            Ok(PostAction::Remove)
        });
        if let Err(e) = result {
            tracing::warn!("can't read from an app: {e}");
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
        let new = source.map(|s| (Owner::Wayland, s.mime_types()));
        self.set_offer(person, is_primary, new);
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
