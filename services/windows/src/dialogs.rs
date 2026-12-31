//! Dialogs about programs that do not respond, and what they are drawn with.

use std::io::{self};
use std::time::Instant;

use byo::emitter::Emitter;
use byo::protocol::{EventKind, Prop};
use byo_kit::objects::text;

use super::{Daemon, flag, point, prop};
use crate::controls::Use;
use crate::signs::Signs;
use crate::views;

impl Daemon {
    /// A theme wants another kind of dialogs, so one that is open goes to where those are. `old` is what
    /// there was of its frame.
    pub(super) fn change_dialog(&mut self, id: &str, old: &[&'static str]) -> io::Result<()> {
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
    pub(super) fn flash(&mut self, id: &str) -> io::Result<()> {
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
    pub(super) fn read_icon(&mut self, id: &str) {
        let icon = self.look.has_icons().then(|| self.icon_of(id)).flatten();
        let is_dialog = self
            .windows
            .get(id)
            .is_some_and(|w| w.is_dialog || w.has_heading);
        let parent = self.windows.get(id).and_then(|w| w.parent.as_deref());
        let app = || self.app_of(id).or_else(|| self.app_of(parent?));
        let name = is_dialog.then(|| match app() {
            Some(app) => text(app, "name").to_owned(),
            // Most are called like the app.
            None => (parent.and_then(|p| self.windows.get(p)))
                .map_or(String::new(), |w| w.title.clone()),
        });
        let accent = self.accent_for(id);
        if let Some(window) = self.windows.get_mut(id) {
            window.accent = accent;
            window.app_icon = icon;
            window.app_name = name.unwrap_or_default();
        }
    }

    /// The accent color of a window: its own, that of the window that it belongs to, or that of its app
    fn accent_for(&self, id: &str) -> Option<String> {
        let mut id = id;
        // It could be its own parent.
        for _ in 0..4 {
            let window = self.windows.get(id)?;
            if window.own_accent.is_some() {
                return window.own_accent.clone();
            }
            match window.parent.as_deref() {
                Some(parent) if self.windows.contains_key(parent) => id = parent,
                _ => break,
            }
        }
        let accent = text(self.app_of(id)?, "accent");
        (!accent.is_empty()).then(|| accent.to_owned())
    }

    /// That of something next to the windows of an app, such as a panel
    pub(super) fn accent_near(&self, id: &str, parent: Option<&str>) -> Option<Prop> {
        let window = parent.and_then(|p| self.windows.get(p)).or_else(|| {
            let (client, _) = id.split_once(':')?;
            let is_ours = |w: &&String| w.split_once(':').is_some_and(|(c, _)| c == client);
            self.windows.get(self.stack.iter().rev().find(is_ours)?)
        });
        window?.accent_prop()
    }

    /// The accent colors of apps may be others now.
    pub(super) fn read_accents(&mut self) -> io::Result<()> {
        for id in self.stack.clone() {
            let accent = self.accent_for(&id);
            let Some(window) = self.windows.get_mut(&id).filter(|w| w.accent != accent) else {
                continue;
            };
            window.accent = accent;
            let new = window.accent_prop().unwrap_or(Prop::remove("accent"));
            let root = format!("{}-root", window.prefix);
            Emitter::new(&mut self.out).frame(|em| em.patch("view", &root, &[new]))?;
        }
        Ok(())
    }

    /// The icons of apps may be others now.
    pub(super) fn read_icons(&mut self) -> io::Result<()> {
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
    pub(super) fn use_controls(
        &mut self,
        id: &str,
        change: impl FnOnce(&mut Use),
    ) -> io::Result<()> {
        let Some(window) = self.windows.get_mut(id) else {
            return Ok(());
        };
        let old = window.usage;
        change(&mut window.usage);
        if window.usage == old {
            return Ok(());
        }
        Emitter::new(&mut self.out).frame(|em| window.draw_controls(em))?;
        self.listen_for_alt()
    }

    /// Only the window with the keyboard hears of Alt, whichever has the buttons that someone is at. Nobody needs to know of each key that is
    /// released otherwise.
    fn listen_for_alt(&mut self) -> io::Result<()> {
        let is_at = self.windows.values().any(|w| w.usage.is_open);
        for window in self.windows.values_mut() {
            let hears = is_at && window.active && window.phone.is_none();
            if std::mem::replace(&mut window.hears_release, hears) != hears {
                let events = [Prop::val("events", window.events())];
                let root = format!("{}-root", window.prefix);
                Emitter::new(&mut self.out).frame(|em| em.patch("view", &root, &events))?;
            }
        }
        Ok(())
    }

    /// Someone has pressed or released Alt.
    pub(super) fn hold_alt(&mut self, has_alt: bool) -> io::Result<()> {
        let open = self.windows.iter().filter(|(_, w)| w.usage.is_open);
        let open: Vec<String> = open.map(|(id, _)| id.clone()).collect();
        open.iter()
            .try_for_each(|id| self.use_controls(id, |u| u.has_alt = has_alt))
    }

    /// Someone has pressed one of the buttons. With `has_alt`, the one for the size does something else.
    pub(super) fn press(
        &mut self,
        id: &str,
        button: &str,
        seat: &str,
        has_alt: bool,
    ) -> io::Result<()> {
        match button {
            "close" => self.emit("close", id, &[]),
            "minimize" => self.minimize(id, seat),
            "maximize" => self.press_size(id, has_alt),
            _ => Ok(()),
        }
    }

    /// Events of the buttons and of the bar at the bottom. `None` if it is for something else.
    pub(super) fn control_event(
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
                let has_alt = flag(props, "mod-alt");
                self.use_controls(id, |u| (u.is_open, u.has_alt) = (true, has_alt))?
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
                let has_alt = flag(props, "mod-alt");
                self.use_controls(id, |u| {
                    (u.at, u.is_down, u.has_alt) = (action, false, has_alt)
                })?;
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
                        Signs::Boxes | Signs::Beads => u.was_behind,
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
    pub(super) fn close_controls(&mut self, target: &str) -> io::Result<()> {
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
}
