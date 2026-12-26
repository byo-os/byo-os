//! What Smithay's window manager leaves out, over a connection of our own.

use std::collections::HashMap;
use std::io;
use std::os::fd::{AsFd as _, OwnedFd};

use byo_kit::icons::Picture;
use smithay::utils::{Logical, Size};
use smithay::xwayland::X11Surface;
use x11rb::connection::Connection as _;
use x11rb::errors::{ConnectionError, ReplyError, ReplyOrIdError};
use x11rb::protocol::Event;
use x11rb::protocol::sync::{ConnectionExt as _, CreateAlarmAux, Int64, TESTTYPE, VALUETYPE};
use x11rb::protocol::xproto::{
    AtomEnum, ChangeWindowAttributesAux, ClientMessageEvent, ConnectionExt as _, EventMask,
    Gravity, PropMode,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

/// How large icons are at most, in pixels
const ICON: u32 = 96;

/// How much is read of them. Some have one with 1024 pixels as well.
const MOST_ICONS: u32 = 2 * 1024 * 1024;

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        COMPOUND_TEXT,
        WM_PROTOCOLS,
        _NET_ACTIVE_WINDOW,
        _NET_CLOSE_WINDOW,
        _NET_CURRENT_DESKTOP,
        _NET_NUMBER_OF_DESKTOPS,
        _NET_SUPPORTED,
        _NET_WM_ICON,
        _NET_WM_STATE,
        _NET_WM_STATE_MODAL,
        _NET_WM_SYNC_REQUEST,
        _NET_WM_SYNC_REQUEST_COUNTER,
        _XWAYLAND_ALLOW_COMMITS,
        _GTK_UNIQUE_BUS_NAME,
        _GTK_MENUBAR_OBJECT_PATH,
        _GTK_WINDOW_OBJECT_PATH,
        _GTK_APPLICATION_OBJECT_PATH,
        _KDE_NET_WM_APPMENU_SERVICE_NAME,
        _KDE_NET_WM_APPMENU_OBJECT_PATH,
    }
}

pub struct Connection {
    x11: RustConnection,
    root: u32,
    atoms: Atoms,
    /// The window in front, or 0 if that isn't one of X11.
    active: u32,
    /// By the ID of the window. There is `None` for those that can't do it.
    resizes: HashMap<u32, Option<Resize>>,
    /// What apps want to happen to a window.
    pub wishes: Vec<(u32, Wish)>,
}

pub enum Wish {
    /// It should come to the front.
    Activate {
        /// Whether someone has done something that led to it.
        is_wanted: bool,
    },
    Close,
    /// It has another icon.
    Icon,
}

/// A window that tells when it has drawn itself in its new size. Xwayland doesn't show it
/// until then, because what is new would be black.
struct Resize {
    alarm: u32,
    /// What its counter will be after the last request.
    value: u32,
    is_waiting: bool,
    /// The size that it should get after that.
    next: Option<Size<i32, Logical>>,
}

impl Connection {
    pub fn new(display: u32) -> Result<Self, Box<dyn std::error::Error>> {
        let (x11, screen) = RustConnection::connect(Some(&format!(":{display}")))?;
        let atoms = Atoms::new(&x11)?.reply()?;
        // The server wants to know the version before anything else.
        x11.sync_initialize(3, 1)?.reply()?;
        // For what apps ask the window manager.
        let root = x11.setup().roots[screen].root;
        let events = EventMask::SUBSTRUCTURE_NOTIFY | EventMask::PROPERTY_CHANGE;
        let events = ChangeWindowAttributesAux::new().event_mask(events);
        x11.change_window_attributes(root, &events)?.check()?;
        // Programs that control windows, such as xdotool, look for these.
        let (cardinal, atom) = (AtomEnum::CARDINAL, AtomEnum::ATOM);
        let (count, current) = (atoms._NET_NUMBER_OF_DESKTOPS, atoms._NET_CURRENT_DESKTOP);
        x11.change_property32(PropMode::REPLACE, root, count, cardinal, &[1])?;
        x11.change_property32(PropMode::REPLACE, root, current, cardinal, &[0])?;
        let more = [atoms._NET_CLOSE_WINDOW, count, current];
        x11.change_property32(PropMode::APPEND, root, atoms._NET_SUPPORTED, atom, &more)?;
        x11.flush()?;
        Ok(Self {
            x11,
            root,
            atoms,
            active: 0,
            resizes: HashMap::new(),
            wishes: Vec::new(),
        })
    }

    /// Whether a window that isn't shown yet says that its parent has to wait for it. Smithay only
    /// knows about this if it changes later, and overwrites it.
    pub fn is_modal(&self, window: u32) -> bool {
        let state = self.atoms._NET_WM_STATE;
        let cookie = (self.x11).get_property(false, window, state, AtomEnum::ATOM, 0, 64);
        let reply = cookie.ok().and_then(|c| c.reply().ok());
        let mut states = reply.iter().filter_map(|r| r.value32()).flatten();
        states.any(|s| s == self.atoms._NET_WM_STATE_MODAL)
    }

    /// Becomes readable when there may be something for [`Self::drawn`].
    pub fn fd(&self) -> io::Result<OwnedFd> {
        self.x11.stream().as_fd().try_clone_to_owned()
    }

    /// Where it has its menus on D-Bus. Others can say that later, with the number of the window.
    pub fn bus(&self, window: &X11Surface) -> Vec<byo::Prop> {
        let id = window.window_id();
        let atoms = &self.atoms;
        let asked = [
            ("service", atoms._GTK_UNIQUE_BUS_NAME),
            ("service", atoms._KDE_NET_WM_APPMENU_SERVICE_NAME),
            ("menu-bar", atoms._KDE_NET_WM_APPMENU_OBJECT_PATH),
            ("gtk-menu-bar", atoms._GTK_MENUBAR_OBJECT_PATH),
            ("gtk-window", atoms._GTK_WINDOW_OBJECT_PATH),
            ("gtk-app", atoms._GTK_APPLICATION_OBJECT_PATH),
        ];
        // All are asked first, to wait only once.
        let asked = asked.map(|(prop, atom)| {
            let cookie = self
                .x11
                .get_property(false, id, atom, AtomEnum::ANY, 0, 256);
            (prop, cookie)
        });
        let mut found = vec![("x11", id.to_string())];
        for (prop, cookie) in asked {
            let reply = cookie.ok().and_then(|c| c.reply().ok());
            let text = reply.and_then(|r| String::from_utf8(r.value).ok());
            if let Some(text) = text.filter(|t| !t.is_empty())
                && !found.iter().any(|(p, _)| *p == prop)
            {
                found.push((prop, text));
            }
        }
        crate::menus::props(found.iter().map(|(p, v)| (*p, v.as_str())))
    }

    fn supports_sync(&self, window: u32) -> Result<Option<Resize>, ReplyOrIdError> {
        let property = |name, kind| self.x11.get_property(false, window, name, kind, 0, 64);
        let protocols = property(self.atoms.WM_PROTOCOLS, AtomEnum::ATOM)?;
        let counter = property(self.atoms._NET_WM_SYNC_REQUEST_COUNTER, AtomEnum::CARDINAL)?;
        let (protocols, counter) = (protocols.reply()?, counter.reply()?);
        let mut protocols = protocols.value32().into_iter().flatten();
        let counter = counter.value32().and_then(|mut v| v.next());
        let has_it = protocols.any(|p| p == self.atoms._NET_WM_SYNC_REQUEST);
        let Some(counter) = counter.filter(|_| has_it) else {
            return Ok(None);
        };
        self.x11
            .sync_set_counter(counter, Int64 { hi: 0, lo: 0 })?
            .check()?;
        let alarm = self.x11.generate_id()?;
        // It goes off for each number.
        let one = Int64 { hi: 0, lo: 1 };
        let when = CreateAlarmAux::new()
            .counter(counter)
            .value_type(VALUETYPE::ABSOLUTE)
            .value(one)
            .test_type(TESTTYPE::POSITIVE_COMPARISON)
            .delta(one)
            .events(1);
        self.x11.sync_create_alarm(alarm, &when)?.check()?;
        Ok(Some(Resize {
            alarm,
            value: 0,
            is_waiting: false,
            next: None,
        }))
    }

    /// Whether a window is still busy with its last size. It gets this one later.
    pub fn resize_later(&mut self, window: &X11Surface, size: Option<Size<i32, Logical>>) -> bool {
        match self.resizes.get_mut(&window.window_id()) {
            Some(Some(resize)) if resize.is_waiting => {
                resize.next = size.or(resize.next);
                true
            }
            _ => false,
        }
    }

    /// A window is about to get another size. If it can tell when it has drawn that,
    /// returns a number for [`Self::give_up`].
    pub fn resizing(&mut self, window: &X11Surface) -> Result<Option<u32>, ReplyOrIdError> {
        let id = window.window_id();
        if !self.resizes.contains_key(&id) {
            let resize = self.supports_sync(id)?;
            self.resizes.insert(id, resize);
        }
        let Some(Some(resize)) = self.resizes.get_mut(&id) else {
            return Ok(None);
        };
        resize.value += 1;
        resize.is_waiting = true;
        let value = resize.value;
        self.allow_commits(window, false)?;
        let data = [self.atoms._NET_WM_SYNC_REQUEST, 0, value, 0, 0];
        let message = ClientMessageEvent::new(32, id, self.atoms.WM_PROTOCOLS, data);
        // It has to be there before the new size, which comes over another connection.
        self.x11
            .send_event(false, id, EventMask::NO_EVENT, message)?
            .check()?;
        Ok(Some(value))
    }

    fn allow_commits(&self, window: &X11Surface, allowed: bool) -> Result<(), ConnectionError> {
        // The window manager puts windows in others.
        let window = window
            .mapped_window_id()
            .unwrap_or_else(|| window.window_id());
        let (property, kind) = (self.atoms._XWAYLAND_ALLOW_COMMITS, AtomEnum::CARDINAL);
        let value = [u32::from(allowed)];
        self.x11
            .change_property32(PropMode::REPLACE, window, property, kind, &value)?;
        self.x11.flush()
    }

    /// Say which window is in front.
    pub fn set_active(&mut self, window: &X11Surface, is_active: bool) {
        let id = window.window_id();
        match is_active {
            true => self.active = id,
            false if self.active == id => self.active = 0,
            false => return,
        }
        let _ = self.write_active();
    }

    fn write_active(&self) -> Result<(), ConnectionError> {
        let (name, kind) = (self.atoms._NET_ACTIVE_WINDOW, AtomEnum::WINDOW);
        let active = [self.active];
        self.x11
            .change_property32(PropMode::REPLACE, self.root, name, kind, &active)?;
        self.x11.flush()
    }

    /// Smithay always names the last window that something has happened to, even if it has just
    /// lost the focus, or is only the root.
    fn correct_active(&self) -> Result<(), ConnectionError> {
        let (name, kind) = (self.atoms._NET_ACTIVE_WINDOW, AtomEnum::WINDOW);
        let old = self.x11.get_property(false, self.root, name, kind, 0, 1)?;
        let old = match old.reply() {
            Ok(old) => old.value32().and_then(|mut v| v.next()),
            Err(ReplyError::ConnectionError(e)) => return Err(e),
            Err(_) => None,
        };
        match old == Some(self.active) {
            true => Ok(()),
            false => self.write_active(),
        }
    }

    /// The windows that have drawn themselves in their new size since the last time.
    pub fn drawn(&mut self) -> Result<Vec<u32>, ConnectionError> {
        let mut drawn = Vec::new();
        while let Some(event) = self.x11.poll_for_event()? {
            let event = match event {
                Event::SyncAlarmNotify(event) => event,
                Event::ClientMessage(m) if m.type_ == self.atoms._NET_ACTIVE_WINDOW => {
                    let [source, time, ..] = m.data.as_data32();
                    // 2 is for taskbars and the like.
                    let is_wanted = source == 2 || time != 0;
                    self.wishes.push((m.window, Wish::Activate { is_wanted }));
                    continue;
                }
                Event::ClientMessage(m) if m.type_ == self.atoms._NET_CLOSE_WINDOW => {
                    self.wishes.push((m.window, Wish::Close));
                    continue;
                }
                Event::PropertyNotify(p) if p.atom == self.atoms._NET_ACTIVE_WINDOW => {
                    self.correct_active()?;
                    continue;
                }
                Event::PropertyNotify(p) if p.atom == self.atoms._NET_WM_ICON => {
                    self.wishes.push((p.window, Wish::Icon));
                    continue;
                }
                _ => continue,
            };
            let is_it =
                |r: &&mut Resize| r.alarm == event.alarm && event.counter_value.lo >= r.value;
            let mut resizes = self.resizes.iter_mut();
            let resize = resizes.find_map(|(id, r)| Some((id, r.as_mut().filter(is_it)?)));
            if let Some((id, resize)) = resize
                && std::mem::take(&mut resize.is_waiting)
            {
                drawn.push(*id);
            }
        }
        Ok(drawn)
    }

    /// Show the window in its new size. Returns the one that it should get next.
    pub fn finish(&mut self, window: &X11Surface) -> Option<Size<i32, Logical>> {
        if let Err(e) = self.allow_commits(window, true) {
            tracing::warn!("can't show an X11 window: {e}");
        }
        let resize = self.resizes.get_mut(&window.window_id())?;
        resize.as_mut()?.next.take()
    }

    /// Don't wait for a window any longer, if it is still about this number, and never again.
    pub fn give_up(&mut self, window: &X11Surface, value: u32) -> Option<Size<i32, Logical>> {
        let slot = self.resizes.get(&window.window_id())?.as_ref()?;
        if !slot.is_waiting || slot.value != value {
            return None;
        }
        let next = self.finish(window);
        self.forget(window);
        self.resizes.insert(window.window_id(), None);
        next
    }

    /// The window is gone.
    pub fn forget(&mut self, window: &X11Surface) {
        if let Some(Some(resize)) = self.resizes.remove(&window.window_id()) {
            let _ = self.x11.sync_destroy_alarm(resize.alarm);
            let _ = self.x11.flush();
        }
    }

    /// Prepare a window for getting a frame. LibreOffice wants its own to stay where they are
    /// on the screen when what they are in moves, so they would leave their frame.
    pub fn prepare(&self, window: &X11Surface) -> Result<(), ReplyError> {
        let gravity = ChangeWindowAttributesAux::new().win_gravity(Gravity::NORTH_WEST);
        // It has to be done before the window manager goes on, so wait for it.
        let done = self
            .x11
            .change_window_attributes(window.window_id(), &gravity)?;
        self.x11.flush()?;
        done.check()
    }

    /// The icon of a window. After that, there is a wish if it changes.
    pub fn icon(&self, window: u32) -> Option<Picture> {
        let events = ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE);
        let _ = self.x11.change_window_attributes(window, &events);
        let (name, kind) = (self.atoms._NET_WM_ICON, AtomEnum::CARDINAL);
        let asked = self
            .x11
            .get_property(false, window, name, kind, 0, MOST_ICONS);
        let reply = asked.ok()?.reply().ok()?;
        best_icon(&reply.value32()?.collect::<Vec<_>>())
    }

    /// The title, if it has the encoding that Smithay doesn't know.
    pub fn title(&self, window: &X11Surface) -> Option<String> {
        let (id, name) = (window.window_id(), AtomEnum::WM_NAME);
        let title = self
            .x11
            .get_property(false, id, name, AtomEnum::ANY, 0, 2048);
        let title = title.ok()?.reply().ok()?;
        (title.type_ == self.atoms.COMPOUND_TEXT).then(|| compound_text(&title.value))
    }
}

/// There can be several, each with its width and height before the pixels.
fn best_icon(mut data: &[u32]) -> Option<Picture> {
    let mut best: Option<(u32, u32, &[u32])> = None;
    while let [width, height, rest @ ..] = data {
        let count = (*width as usize).checked_mul(*height as usize)?;
        if count == 0 || count > rest.len() {
            break;
        }
        let (pixels, others) = rest.split_at(count);
        // The smallest that is large enough, or else the largest
        let is_better = |old: u32| match old >= ICON {
            true => (ICON..old).contains(width),
            false => *width > old,
        };
        if best.is_none_or(|(old, ..)| is_better(old)) {
            best = Some((*width, *height, pixels));
        }
        data = others;
    }
    let (width, height, pixels) = best?;
    let rgba = pixels.iter().flat_map(|p| {
        let [a, r, g, b] = p.to_be_bytes();
        [r, g, b, a]
    });
    let rgba = rgba.collect();
    let picture = Picture {
        width,
        height,
        rgba,
    };
    Some(picture.shrink(ICON))
}

/// Decode the parts that are Latin-1 or UTF-8. Hardly anything has others these days.
fn compound_text(mut text: &[u8]) -> String {
    let mut decoded = String::new();
    while !text.is_empty() {
        if let Some(rest) = text.strip_prefix(b"\x1b%G") {
            let end = rest.windows(3).position(|w| w == b"\x1b%@");
            decoded += &String::from_utf8_lossy(&rest[..end.unwrap_or(rest.len())]);
            text = end.map_or(&[], |end| &rest[end + 3..]);
        } else if text[0] == 0x1b {
            // Another character set: up to three more bytes say which.
            let end = text[1..].iter().position(|b| (0x30..0x7f).contains(b));
            text = end.map_or(&[], |end| &text[end + 2..]);
        } else {
            decoded.push(char::from(text[0]));
            text = &text[1..];
        }
    }
    decoded
}

#[cfg(test)]
mod tests {
    use super::{best_icon, compound_text};

    #[test]
    fn titles() {
        assert_eq!(compound_text(b"Caf\xe9"), "Café");
        assert_eq!(
            compound_text("A \x1b%G—\x1b%@ B\x1b-A c".as_bytes()),
            "A — B c"
        );
        assert_eq!(compound_text(b"\x1b"), "");
    }

    #[test]
    fn icons() {
        let icon = |side: u32| {
            let pixels = std::iter::repeat_n(0x8011_2233, (side * side) as usize);
            [side, side].into_iter().chain(pixels).collect::<Vec<u32>>()
        };
        let all = [icon(16), icon(128), icon(100), icon(48)].concat();
        let best = best_icon(&all).unwrap();
        assert_eq!((best.width, best.rgba.len()), (96, 96 * 96 * 4));
        let small = best_icon(&[icon(16), icon(48)].concat()).unwrap();
        assert_eq!(
            (small.width, &small.rgba[..4]),
            (48, &[0x11, 0x22, 0x33, 0x80][..])
        );
        // Broken ones
        assert!(best_icon(&[]).is_none() && best_icon(&[0, 0]).is_none());
        assert!(best_icon(&[u32::MAX, u32::MAX, 1]).is_none());
        let cut = [icon(16), vec![64, 64, 1]].concat();
        assert_eq!(best_icon(&cut).unwrap().width, 16);
    }
}
