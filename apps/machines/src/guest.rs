//! The screen of a machine in the window, and what people do there: keys, the pointer and the clipboard go to it, but only
//! while it has the focus. Control and Option (or Alt) together, without anything else, take the keys back.

use std::path::Path;
use std::time::Instant;

use byo::Prop;
use byo::memory::Shared;
use byo::mime::{self, TEXT};
use byo_kit::out::val;
use byo_kit::page::Page;
use byo_kit::props::{get, has, number};
use byo_rfb::Event;

use crate::display::{fit, wish};
use crate::draw::pixels;
use crate::{App, engine, local};

/// How far a wheel is turned for a step
const STEP: f64 = 20.0;

/// Longer texts aren't sent as they are.
const LONGEST: usize = 4 << 20;

/// What is known about the screen and the pointer of a machine
#[derive(Default)]
pub struct Guest {
    pub can_resize: bool,
    /// It only knows how far the pointer has moved, not where it is.
    pub is_relative: bool,
    /// The value of the prop, or empty for the usual one
    pub cursor: String,
    /// The `buffer` that is in it, and how many there were
    pub buffer: Option<(String, Shared)>,
    cursors: u64,
    /// What was too little for a pixel or a step so far
    moved: (f64, f64),
    turned: (f64, f64),
    chord: Chord,
}

/// The keys that take the keyboard back, if they are pressed and released without any other
#[derive(Default)]
struct Chord {
    has_control: bool,
    has_alt: bool,
    is_alone: bool,
}

impl Chord {
    fn is_both(&self) -> bool {
        self.has_control && self.has_alt
    }

    fn press(&mut self, code: &str) {
        let was_both = self.is_both();
        match code {
            "ControlLeft" | "ControlRight" => self.has_control = true,
            "AltLeft" | "AltRight" => self.has_alt = true,
            _ => self.is_alone = false,
        }
        if self.is_both() && !was_both {
            self.is_alone = true;
        }
    }

    /// Returns whether that was it.
    fn release(&mut self, code: &str) -> bool {
        let is_it = self.is_both() && self.is_alone;
        match code {
            "ControlLeft" | "ControlRight" => self.has_control = false,
            "AltLeft" | "AltRight" => self.has_alt = false,
            _ => return false,
        }
        self.is_alone = false;
        is_it
    }
}

/// The whole part of what has come together, and what is left for the next time
fn whole(sum: &mut f64, by: f64) -> i32 {
    *sum += by;
    let whole = sum.trunc();
    *sum -= whole;
    whole.clamp(-10_000.0, 10_000.0) as i32
}

impl App {
    /// Which of the machines can be seen, if any
    pub fn visible(&self) -> Option<usize> {
        if !self.is_open || self.shows_details {
            return None;
        }
        let at = self.at(self.chosen.as_deref()?)?;
        let run = self.entries[at].run.as_ref();
        run.is_some_and(crate::Run::can_be_seen).then_some(at)
    }

    /// How large the picture is in the window
    pub fn picture_size(&self) -> Option<(f64, f64)> {
        let entry = &self.entries[self.visible()?];
        let size = entry.run.as_ref()?.display.as_ref()?.size();
        let (width, height, scale) = self.area?;
        let is_sharp = entry.machine.as_ref().is_ok_and(|m| m.is_sharp);
        let ratio = if is_sharp { scale } else { 1.0 };
        let (width, height) = fit(size, ratio, (width, height));
        (width >= 1.0 && height >= 1.0).then_some((width, height))
    }

    /// Put what is new on the screen into its `buffer`.
    pub fn show_screen(&mut self, page: &mut Page) {
        let at = self.visible();
        let new = at.map(|at| self.entries[at].folder.clone());
        let is_other = self.shown != new;
        if is_other {
            if let Some(old) = &self.shown {
                page.remove("buffer", &pixels(&engine::key(old)));
            }
            self.shown = new;
            self.resized = Some(Instant::now());
        }
        let Some(entry) = at.map(|at| &mut self.entries[at]) else {
            return;
        };
        let display = entry.run.as_mut().and_then(|r| r.display.as_mut());
        if let Some(display) = display {
            if is_other {
                display.start_over();
            }
            if let Some(props) = display.show() {
                page.put("buffer", &pixels(&entry.key), &props);
            }
        }
    }

    fn show_only_screen(&mut self) {
        let mut page = Page::new(());
        self.show_screen(&mut page);
        page.send(&self.out);
    }

    /// Those that nobody sees don't have to draw.
    pub fn pause_hidden(&self) {
        let visible = self.visible();
        for (at, entry) in self.entries.iter().enumerate() {
            if let Some(display) = entry.run.as_ref().and_then(|r| r.display.as_ref()) {
                display.pause(visible != Some(at) && self.peek.is_none());
            }
        }
    }

    /// Have the machine use all of the space.
    pub fn ask_size(&mut self) {
        let (Some(at), Some((width, height, scale))) = (self.visible(), self.area) else {
            return;
        };
        let entry = &self.entries[at];
        let is_sharp = entry.machine.as_ref().is_ok_and(|m| m.is_sharp);
        let size = wish(if is_sharp { scale } else { 1.0 }, (width, height));
        let run = entry.run.as_ref().filter(|r| r.guest.can_resize);
        if let Some(display) = run.and_then(|r| r.display.as_ref())
            && display.size() != size
        {
            display.resize(size.0, size.1);
        }
    }

    /// The compositor has read a picture.
    pub fn released(&mut self, buffer: &str, frame: u64) {
        let entry = self.entries.iter_mut().find(|e| pixels(&e.key) == buffer);
        let run = entry.and_then(|e| e.run.as_mut());
        let display = run.and_then(|r| r.display.as_mut());
        if display.is_some_and(|d| d.released(frame)) {
            self.show_only_screen();
        }
    }

    // -- What the machine says ------------------------------------------------

    pub fn screen(&mut self, folder: &Path, event: Event) {
        let Some(at) = self.at(folder) else {
            return;
        };
        let is_shown = self.shown.as_deref() == Some(folder);
        let is_typing = is_shown && self.typing.is_some();
        let Some(run) = &mut self.entries[at].run else {
            return;
        };
        match event {
            Event::Picture => {
                if is_shown {
                    self.show_only_screen();
                }
                return;
            }
            Event::Size(..) => {}
            Event::Cursor(cursor) => return self.set_cursor(at, &cursor),
            Event::IsRelative(is_relative) => run.guest.is_relative = is_relative,
            Event::CanResize => {
                run.guest.can_resize = true;
                self.resized = Some(Instant::now());
                return;
            }
            // Only someone who works there can have copied something.
            Event::HasText(true) if is_typing => return self.copied_there(folder),
            Event::HasText(_) => return,
            Event::Text(text) => {
                let is_it = self.text_there.as_ref().is_some_and(|(_, f)| f == folder);
                if is_it {
                    self.answer_text(Some(text));
                }
                return;
            }
            Event::WantsText if is_typing => return self.fetch_text(folder),
            // The machine itself ends a moment later, if it does.
            Event::Closed(_) => run.display = None,
            Event::WantsText
            | Event::NeedsPassword
            | Event::Connected { .. }
            | Event::Name(_)
            | Event::Bell => return,
        }
        self.draw();
    }

    fn set_cursor(&mut self, at: usize, cursor: &byo_rfb::Cursor) {
        let key = self.entries[at].key.clone();
        let Some(run) = &mut self.entries[at].run else {
            return;
        };
        let guest = &mut run.guest;
        guest.cursors += 1;
        let id = format!("cursor-{key}-{}", guest.cursors);
        let old = guest.buffer.take();
        let mut new = None;
        match cursor.buffer(&id, guest.cursors) {
            Some((shared, props, value)) => {
                guest.cursor = value;
                guest.buffer = Some((id.clone(), shared));
                new = Some(props);
            }
            None if cursor.is_hidden() => guest.cursor = "none".to_owned(),
            None => guest.cursor.clear(),
        }
        if let Some(props) = new {
            self.page(|page| page.put("buffer", &id, &props));
        }
        self.draw();
        if let Some((old, _)) = old {
            self.page(|page| page.remove("buffer", &old));
        }
    }

    // -- What people do there -------------------------------------------------

    /// Let go of all keys, as they go elsewhere from now on.
    pub fn leave_machine(&mut self, seat: &str) {
        let at = self.shown.as_deref().and_then(|folder| self.at(folder));
        let run = at.and_then(|at| self.entries[at].run.as_mut());
        if let Some(run) = run {
            run.guest.chord = Chord::default();
            if let Some(display) = &run.display {
                display.release_all();
            }
        }
        if self.typing.take().is_some() && !seat.is_empty() {
            self.page(|page| page.focus("body", seat));
        }
    }

    /// Returns whether it was for the machine.
    pub fn screen_event(&mut self, kind: &str, props: &[Prop], seat: &str) -> bool {
        match kind {
            "focus" => {
                self.typing = Some(seat.to_owned());
                self.offer_text();
                self.draw();
                return true;
            }
            "blur" => {
                if self.typing.as_deref() == Some(seat) {
                    self.leave_machine("");
                    self.draw();
                }
                return true;
            }
            "pointerdown" => self.page(|page| page.focus("screen", seat)),
            _ => {}
        }
        let is_control = self.settings.get("command-key") == "control";
        let Some(at) = self.visible() else {
            return false;
        };
        let Some(run) = self.entries[at].run.as_mut() else {
            return false;
        };
        let (Some(display), guest) = (&run.display, &mut run.guest) else {
            return false;
        };
        if matches!(kind, "keydown" | "keyup") {
            let key = get(props, "key").unwrap_or_default();
            let (key, code) = match get(props, "code").unwrap_or_default() {
                "MetaLeft" if is_control => ("Control", "ControlLeft"),
                "MetaRight" if is_control => ("Control", "ControlRight"),
                code => (key, code),
            };
            if kind == "keydown" {
                guest.chord.press(code);
                display.press(key, code);
            } else {
                display.release(code);
                if guest.chord.release(code) {
                    self.leave_machine(seat);
                    self.draw();
                }
            }
            return true;
        }
        let of = |name: &str| number(props, name).unwrap_or(0.0);
        let held = byo_rfb::buttons(props);
        let (width, height) = display.size();
        let place = |at: f64, side: f64, all: u32| match side > 0.0 {
            true => at / side * f64::from(all),
            false => at,
        };
        let x = place(of("x"), of("width"), width);
        let y = place(of("y"), of("height"), height);
        match kind {
            "pointerdown" | "pointerup" | "pointermove" if guest.is_relative => {
                let right = whole(&mut guest.moved.0, of("movement-x"));
                let down = whole(&mut guest.moved.1, of("movement-y"));
                if (right, down) != (0, 0) || kind != "pointermove" {
                    display.push(right, down, held);
                }
            }
            "pointerdown" | "pointerup" | "pointermove" => display.point(x, y, held),
            "scroll" => {
                let right = whole(&mut guest.turned.0, -of("delta-x") / STEP);
                let down = whole(&mut guest.turned.1, -of("delta-y") / STEP);
                if (right, down) != (0, 0) {
                    display.scroll((x, y), held, right, down);
                }
            }
            _ => return false,
        }
        true
    }

    // -- The clipboard --------------------------------------------------------

    /// Someone has copied something in any program.
    pub fn someone_copied(&mut self, id: &str, props: &[Prop]) {
        let texts = self.copied.iter().map(|(id, _)| id);
        let mut own = texts.chain(self.text_there.iter().map(|(id, _)| id));
        if own.any(|own| own == local(id)) || has(props, "primary") {
            return;
        }
        let types = get(props, "types").unwrap_or_default();
        let types: Vec<_> = types.split(',').map(str::trim).collect();
        // Passwords stay here.
        let is_secret = mime::is_secret(&types);
        let has_text = !is_secret && types.iter().any(|t| mime::is_same(t, TEXT));
        self.text_here = has_text.then(|| id.to_owned());
        self.offer_text();
    }

    /// Tell the machine that someone works with whether there is text.
    pub fn offer_text(&mut self) {
        if self.typing.is_none() {
            return;
        }
        let run = self.visible().and_then(|at| self.entries[at].run.as_ref());
        if let Some(display) = run.and_then(|r| r.display.as_ref()) {
            display.has_text(self.text_here.is_some());
        }
    }

    /// The machine wants it.
    fn fetch_text(&mut self, folder: &Path) {
        if let Some(id) = self.text_here.clone() {
            let seq = self.ask("paste", &id, &[val("type", TEXT)]);
            self.pasting.insert(seq, folder.to_owned());
        }
    }

    /// Someone has copied text in a machine. Only if someone pastes it, it is asked for.
    fn copied_there(&mut self, folder: &Path) {
        self.next += 1;
        let id = format!("clip{}", self.next);
        let mut props = vec![val("types", TEXT)];
        let seat = self.typing.as_deref().filter(|s| !s.is_empty());
        props.extend(seat.map(|s| val("seat", s)));
        self.answer_text(None);
        let old = self.text_there.replace((id.clone(), folder.to_owned()));
        self.page(|page| {
            page.put("clipboard", &id, &props);
            if let Some((old, _)) = old {
                page.remove("clipboard", &old);
            }
        });
    }

    /// Returns whether there will be an answer.
    pub fn ask_guest(&mut self, seq: u64, target: &str) -> bool {
        let folder = match &self.text_there {
            Some((id, folder)) if id == target => folder.clone(),
            _ => return false,
        };
        let display = self.run_of(&folder).and_then(|r| r.display.as_ref());
        let Some(display) = display else {
            return false;
        };
        display.ask_text();
        self.waiting.push((seq, Instant::now()));
        true
    }

    /// Give the text to all that wait for it, or tell them that there is none.
    pub fn answer_text(&mut self, text: Option<String>) {
        let answer = match text.filter(|t| t.len() <= LONGEST) {
            Some(text) => vec![val("type", TEXT), val("text", text)],
            None => vec![val("error", "unavailable")],
        };
        for (seq, _) in std::mem::take(&mut self.waiting) {
            self.out.batch(|em| em.response("paste", seq, &answer));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_that_leave() {
        let mut chord = Chord::default();
        chord.press("ControlLeft");
        chord.press("AltLeft");
        // They repeat while they are held.
        chord.press("AltLeft");
        assert!(chord.release("AltLeft"));
        assert!(!chord.release("ControlLeft"));
        // Control, Alt and Delete is for the machine.
        chord.press("ControlLeft");
        chord.press("AltLeft");
        chord.press("Delete");
        assert!(!chord.release("Delete"));
        assert!(!chord.release("AltLeft"));
        assert!(!chord.release("ControlLeft"));
        chord.press("ControlLeft");
        assert!(!chord.release("ControlLeft"));
    }

    #[test]
    fn little_adds_up() {
        let mut sum = 0.0;
        assert_eq!(whole(&mut sum, 0.6), 0);
        assert_eq!(whole(&mut sum, 0.6), 1);
        assert_eq!(whole(&mut sum, -1.4), -1);
    }
}
