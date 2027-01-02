//! Brings all parts together: who hears of what, and when something has to be done.

use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use byo::Prop;
use byo::protocol::Command;
use byo_kit::copied::Copied;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has, number};

use crate::captions::Captions;
use crate::cues::Motion;
use crate::draw::{Made, Mark, Overlay};
use crate::dwell::Dwelling;
use crate::focus::Focus;
use crate::head::Faces;
use crate::hover::Hover;
use crate::hub::{Ask, DOMAIN, Hub, Place, place_of, places_of};
use crate::inspect::{self, Inspector};
use crate::reader::Reader;
use crate::say::Say;
use crate::scanning::Scanning;
use crate::voice::Voice;
use crate::{Input, look, settings};

pub const SEAT: &str = "compositor:seat";
/// A field knows what was typed by then.
const TYPED: Duration = Duration::from_millis(50);

pub struct Service {
    hub: Hub,
    sender: Sender<Input>,
    made: Made,
    overlay: Overlay,
    say: Say,
    reader: Reader,
    voice: Voice,
    captions: Captions,
    inspector: Inspector,
    is_inspected: bool,
    scanning: Scanning,
    dwell: Dwelling,
    hover: Hover,
    motion: Motion,
    faces: Faces,
    focus: Focus,
    copied: Copied,
    /// Where someone writes or what has the focus, for the magnifier
    caret: Option<Place>,
    asks_at: Option<Instant>,
    /// What was before the caret when it was asked last
    before: Option<(String, String)>,
    /// Modifiers that stick, as signs
    sticky: String,
    is_changed: bool,
}

impl Service {
    pub fn new(out: SharedOut, sender: Sender<Input>) -> Self {
        Self {
            hub: Hub::new(out),
            sender,
            made: Made::default(),
            overlay: Overlay::default(),
            say: Say::default(),
            reader: Reader::new(),
            voice: Voice::default(),
            captions: Captions::default(),
            inspector: Inspector::default(),
            is_inspected: false,
            scanning: Scanning::default(),
            dwell: Dwelling::default(),
            hover: Hover::default(),
            motion: Motion::default(),
            faces: Faces::default(),
            focus: Focus::default(),
            copied: Copied::default(),
            caret: None,
            asks_at: None,
            before: None,
            sticky: String::new(),
            is_changed: false,
        }
    }

    pub fn start(&mut self) {
        let out = self.hub.out.clone();
        byo_kit::formats::observe(&out);
        out.batch(|em| em.observe_many(&["screen", inspect::KIND]));
        out.batch(|em| {
            for (key, default) in settings::ALL {
                let props = [
                    val("domain", DOMAIN),
                    val("key", key),
                    val("default", default),
                ];
                em.upsert("setting", &format!("set-{key}"), &props)?;
            }
            Ok(())
        });
        for (key, default) in settings::ALL {
            self.hub.settings.insert(key.to_owned(), default.to_owned());
        }
        self.is_changed = true;
    }

    /// Have what the settings need, and nothing else.
    fn settle(&mut self) {
        let hub = &mut self.hub;
        let typing =
            hub.is("hover-typing") || hub.is("zoom") && hub.is("zoom-follow") || hub.is("reader");
        let is_inspected = Inspector::is_wanted(hub);
        let shown = hub.is("reader")
            || hub.is("voice-control")
            || hub.is("switch-control")
            || hub.is("hover-text")
            || hub.is("dwell")
            || is_inspected
            || typing;
        let windows = shown || hub.is("single-app") || !hub.get("focus-mode").is_empty();
        let mut extra = vec!["screen", inspect::KIND];
        if hub.is("reader") && hub.is("reader-notifications") {
            extra.push("notification");
        }
        if hub.is("live-captions") {
            extra.push("lock");
        }
        if hub.is("reader") {
            // Whether images can be described
            extra.push("writing-tools");
        }
        hub.observe(windows, shown, &extra);
        #[cfg(target_os = "linux")]
        {
            let wants =
                hub.is("bridge") && (hub.is("reader") || hub.is("voice-control") || is_inspected);
            if wants && hub.bridge.is_none() {
                hub.bridge = Some(crate::bus::Bridge::start(self.sender.clone()));
            } else if !wants {
                hub.bridge = None;
            }
        }
        let made = &mut self.made;
        let pointer =
            Hover::needs_pointer(hub) || hub.is("dwell") || !hub.get("head-pointer").is_empty();
        made.have("pointer-watcher", "where", pointer.then(Vec::new), &hub.out);
        let listen = typing.then(|| vec![flag("listen")]);
        made.have("key-grab", "typed", listen, &hub.out);
        if hub.is("switch-control") {
            let props = vec![
                val("domain", "keyboard"),
                val("key", "panel"),
                val("default", "false"),
            ];
            made.have("setting", "keyboard-panel", Some(props), &hub.out);
        }
        for (key, _) in settings::ALL
            .iter()
            .filter(|(k, _)| k.starts_with("shortcut-"))
        {
            let keys = hub.get(key);
            let props = (!keys.is_empty()).then(|| {
                let mut props = vec![val("keys", keys), flag("always")];
                if matches!(*key, "shortcut-zoom-in" | "shortcut-zoom-out") {
                    props.push(flag("repeat"));
                }
                props
            });
            made.have("shortcut", key, props, &hub.out);
        }
        self.reader.objects(hub, &mut self.say, made);
        self.voice.objects(hub, made);
        self.captions.objects(hub, made);
        self.inspector.objects(hub, made);
        self.scanning.objects(hub, made);
        self.dwell.objects(hub, made);
        self.motion.objects(hub, &self.sender);
        self.faces.objects(hub, made, &self.sender);
    }

    pub fn draw(&mut self) {
        self.is_changed |= self.reader.is_on() != self.hub.is("reader");
        if std::mem::take(&mut self.is_changed) {
            self.settle();
        }
        if std::mem::take(&mut self.hub.is_new) {
            let is_inspected = Inspector::is_wanted(&self.hub);
            if std::mem::replace(&mut self.is_inspected, is_inspected) != is_inspected {
                self.settle();
            }
            self.inspector.update(&mut self.hub);
            self.inspector.objects(&self.hub, &mut self.made);
            self.inspector.changed();
            self.reader.changed();
            self.voice.changed();
            self.focus.update(&mut self.hub, &mut self.made);
        }
        // What has to be taken depends on what the reader is at.
        self.reader
            .objects(&mut self.hub, &mut self.say, &mut self.made);
        look::update(&self.hub, &mut self.made, self.caret);
        let (hub, overlay) = (&self.hub, &mut self.overlay);
        self.reader.draw(hub, &self.say, overlay);
        self.voice.draw(hub, overlay);
        self.captions.draw(hub, overlay);
        self.inspector.draw(overlay);
        self.scanning.draw(hub, overlay);
        self.dwell.draw(hub, overlay);
        self.hover.draw(hub, overlay);
        self.motion.draw(hub, overlay);
        self.faces.draw(hub, overlay);
        let is_there = !self.sticky.is_empty() && hub.is("sticky-keys");
        let screen = hub.screens.main().filter(|_| is_there);
        let sign = screen.map(|s| s.whole()).map(|s| Mark {
            place: [s.x + s.width - 200.0, s.y + 48.0, 184.0, 64.0],
            class: "flex-row items-center justify-center rounded-xl bg-surface border border-line shadow-lg"
                .to_owned(),
            text: self.sticky.clone(),
            text_class: "text-3xl text-fg",
        });
        overlay.set("sticky", sign.into_iter().collect());
        overlay.draw(&hub.screens, &hub.out);
        if let Some(text) = self.reader.clip.take() {
            let mut page = Page::new(());
            self.copied.put(&mut page, text, SEAT);
            page.send(&self.hub.out);
        }
    }

    pub fn next(&self) -> Option<Instant> {
        let all = [
            self.reader.next(),
            self.voice.next(),
            self.captions.next(),
            self.inspector.next(),
            self.scanning.next(),
            self.dwell.next(&self.hub),
            self.hover.next(),
            self.motion.next(),
            self.faces.next(),
            self.asks_at,
        ];
        all.into_iter().flatten().min()
    }

    pub fn wait(&mut self, now: Instant) {
        let hub = &mut self.hub;
        self.reader.wait(hub, &mut self.say, now);
        self.voice.wait(hub, now);
        self.captions.wait(now);
        self.inspector.wait(hub, &mut self.say, now);
        self.scanning.wait(hub, now);
        self.dwell.wait(hub, now);
        self.hover.wait(hub, now);
        self.faces.wait(hub, now);
        if self.asks_at.is_some_and(|at| at <= now) {
            self.asks_at = None;
            if let Some(focus) = hub.focus.clone() {
                let props = [val("seat", SEAT), val("around", "200")];
                hub.ask("text-context", &focus, &props, Ask::Typed);
            }
        }
    }

    pub fn update(&mut self, input: Input) {
        match input {
            Input::Commands(commands) => {
                if byo_kit::formats::is_new(&commands) {
                    self.is_changed = true;
                }
                let was_locked = self.hub.is_locked;
                self.hub.apply(&commands);
                self.is_changed |= self.hub.is_locked != was_locked;
                commands.iter().for_each(|c| self.command(c));
            }
            #[cfg(target_os = "linux")]
            Input::Bus(what, props) => self.answer("page-contents", what, &props),
            #[cfg(target_os = "linux")]
            Input::Motion(motion) => {
                if let Some(a) = motion.accelerometer {
                    self.motion.measured(a, Instant::now());
                }
            }
            Input::Face(news) => {
                self.faces.heard(&mut self.hub, news);
                self.is_changed = true;
            }
            Input::End => {}
        }
    }

    fn command(&mut self, command: &Command) {
        match command {
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => self.event(kind.as_str(), *seq, id, props),
            Command::Response {
                kind, seq, props, ..
            } => {
                if let Some(what) = self.hub.answered(kind.as_str(), *seq) {
                    self.answer(kind.as_str(), what, props);
                }
            }
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let target = targets.first().map_or("", |t| t);
                let answer = self.copied.answer(kind.as_str(), target, props);
                let answer = answer.unwrap_or_else(|| vec![val("error", "unhandled")]);
                self.hub
                    .out
                    .batch(|em| em.response(kind.as_str(), *seq, &answer));
            }
            // Someone else has copied something.
            Command::Upsert { kind, id, props } if &**kind == "notification" => {
                let _ = id;
                self.reader.notified(&self.hub, &mut self.say, props);
            }
            _ => {}
        }
    }

    fn event(&mut self, kind: &str, seq: u64, id: &str, props: &[Prop]) {
        // What was tapped is for someone else.
        if has(props, "tap") {
            return self.tapped(kind, id, props);
        }
        let id = id.rsplit(':').next().unwrap_or(id);
        let hub = &mut self.hub;
        let mut is_handled = true;
        match (kind, id) {
            ("change", id) if id.starts_with("set-") => {
                let value = get(props, "value").unwrap_or_default();
                hub.settings
                    .insert(id["set-".len()..].to_owned(), value.to_owned());
                self.is_changed = true;
            }
            ("activate", "end-single-app") => {
                hub.set("single-app", "false");
                (self.is_changed, hub.is_new) = (true, true);
            }
            ("activate", inspect::ESCAPE) => self.inspector.end_picking(hub),
            ("activate", id) => {
                if look::shortcut(hub, id) {
                    (self.is_changed, hub.is_new) = (true, true);
                }
            }
            ("keydown", "reader-keys" | "reader-quick") => {
                self.reader.key(hub, &mut self.say, id, props);
            }
            ("keydown", "switches") => {
                let of = |name| get(props, name).unwrap_or_default();
                if !has(props, "repeat") {
                    self.scanning.key(hub, of("key"), of("code"));
                }
            }
            ("keydown", "typed") => self.typed(props),
            ("keydown", "find-in") => {
                let kind = match get(props, "key") {
                    Some("Enter") => "submit",
                    Some("Escape") => "close",
                    _ => "",
                };
                is_handled = !kind.is_empty();
                self.reader.find_event(hub, &mut self.say, kind, &[]);
            }
            ("input", "find-text") | ("close", "find") => {
                self.reader.find_event(hub, &mut self.say, kind, props);
            }
            ("finger", _) => self.reader.finger(hub, &mut self.say, props),
            ("pointed", _) => {
                let x = number(props, "x").unwrap_or(0.0);
                let y = number(props, "y").unwrap_or(0.0);
                self.dwell.moved(hub, x, y, has(props, "pressed"));
                self.hover.moved(hub, x, y);
                self.faces.moved(x, y);
                // The magnifier follows the pointer again.
                self.caret = None;
            }
            (_, id) if id.starts_with(inspect::COVER) => {
                self.inspector.pointed(hub, kind, id, props)
            }
            ("heard", "captions") => {
                let text = get(props, "text").unwrap_or_default();
                self.captions.heard(text, has(props, "partial"));
            }
            ("heard", _) => {
                let text = get(props, "text").unwrap_or_default();
                self.voice.heard(hub, text, has(props, "partial"));
            }
            ("spoken", _) => {
                if self.say.ended(hub) {
                    self.reader.was_read(hub, &mut self.say);
                }
            }
            ("sticky", _) => {
                let of = |name| get(props, name).unwrap_or_default();
                self.sticky = signs(of("once"), of("locked"));
            }
            ("press" | "close", id) => {
                let _ = self.reader.panel(hub, kind, id) || self.dwell.press(hub, kind, id);
            }
            _ => is_handled = kind != "keyup",
        }
        let answer = [val("handled", is_handled.to_string())];
        self.hub.out.batch(|em| em.ack(kind, seq, &answer));
    }

    fn tapped(&mut self, kind: &str, id: &str, props: &[Prop]) {
        // Everyone else has a focus of their own.
        if get(props, "seat").is_some_and(|s| s != SEAT) {
            return;
        }
        match kind {
            "focus" => {
                if self.hub.focus.as_deref() == Some(id) {
                    return;
                }
                self.hub.focus = Some(id.to_owned());
                self.before = None;
                self.reader.focused(&mut self.hub, &mut self.say, id);
                if self.hub.is("zoom") {
                    self.hub.ask("measure", id, &[], Ask::Caret);
                }
                self.asks_at = self.is_field().then(|| Instant::now() + TYPED);
            }
            "blur" if self.hub.focus.as_deref() == Some(id) => self.hub.focus = None,
            _ => {}
        }
    }

    fn is_field(&self) -> bool {
        let focus = self.hub.focus.as_ref().and_then(|f| self.hub.tree.get(f));
        focus
            .and_then(crate::outline::role_of)
            .is_some_and(|r| r.is_field())
    }

    /// Someone has pressed a key, which went to where it belongs.
    fn typed(&mut self, props: &[Prop]) {
        let key = get(props, "key").unwrap_or_default();
        if matches!(key, "Control" | "ControlLeft" | "ControlRight") {
            self.reader
                .act(&mut self.hub, &mut self.say, crate::reader::Do::Stop);
            return;
        }
        if self.is_field() {
            self.asks_at = Some(Instant::now() + TYPED);
            self.hover.typed(&self.hub);
        }
    }

    fn answer(&mut self, kind: &str, what: Ask, props: &[Prop]) {
        let hub = &mut self.hub;
        match what {
            Ask::Page(view) => {
                if hub.page_came(&view, props) {
                    self.reader.changed();
                    self.inspector.changed();
                }
            }
            Ask::Press(press) => hub.place_came(press, None, props),
            Ask::Around(press, on_page) => hub.place_came(press, Some(on_page), props),
            Ask::Mark => self.reader.place_came(hub, kind, props),
            Ask::MarkedPage => self.reader.page_place_came(props),
            Ask::Nothing => {}
            Ask::Inspected(view) => self.inspector.page_place_came(hub, &view, props),
            Ask::InspectedPlace(at, size) => self.inspector.place_came(at, size, props),
            Ask::Inspecting => self.inspector.places_came(hub, props),
            Ask::Picture(view) => self.reader.picture_came(hub, &mut self.say, &view, props),
            Ask::Description => self.reader.description_came(hub, &mut self.say, props),
            Ask::Touched => self.reader.touched_came(hub, &mut self.say, props),
            Ask::Hovered => {
                let places = places_of(props);
                self.hover.places_came(hub, &places);
                self.dwell.hovered(hub, &places);
            }
            Ask::Color => self.hover.color_came(hub, props),
            Ask::Numbers => self.voice.places_came(hub, &places_of(props)),
            Ask::Scan => self.scanning.places_came(hub, &places_of(props)),
            Ask::HoverTyped => self.hover.context_came(props),
            Ask::Typed => self.context_came(props),
            Ask::Caret | Ask::CaretPlace => self.caret = place_of(props).or(self.caret),
        }
    }

    /// What is around the caret now: read what was typed, or where it has gone.
    fn context_came(&mut self, props: &[Prop]) {
        if has(props, "error") {
            return;
        }
        let of = |name| get(props, name).unwrap_or_default();
        if self.hub.is("zoom")
            && let (Some(caret), Some(index)) = (get(props, "caret"), get(props, "caret-index"))
        {
            self.hub
                .ask("measure", caret, &[val("index", index)], Ask::CaretPlace);
        }
        let now = (
            of("before").to_owned(),
            format!("{}{}", of("selected"), of("after")),
        );
        let Some(before) = self.before.replace(now.clone()) else {
            return;
        };
        if !self.hub.is("reader") || before == now {
            return;
        }
        let text = echo(&before, &now, of("selected"), self.hub.get("reader-typing"));
        let text = match text {
            Echo::Character(c) => self.say.character(c),
            Echo::Text(text) => self.say.readable(&self.hub, &text),
            Echo::Nothing => return,
        };
        self.say.now(&self.hub, &text);
    }
}

/// What sticks, in the usual order. What is locked has a dot after it.
fn signs(once: &str, locked: &str) -> String {
    let all = [("ctrl", '⌃'), ("alt", '⌥'), ("shift", '⇧'), ("meta", '⌘')];
    let has = |list: &str, name: &str| list.split([' ', ',']).any(|n| n == name);
    let signs = all.iter().filter_map(|(name, sign)| {
        let is_locked = has(locked, name);
        (is_locked || has(once, name)).then(|| match is_locked {
            true => format!("{sign}•"),
            false => sign.to_string(),
        })
    });
    signs.collect()
}

#[derive(Debug, PartialEq)]
enum Echo {
    Character(char),
    Text(String),
    Nothing,
}

/// What to read after a key: the letter or word that was typed, what was deleted, or what the caret has gone over. Each is the
/// text before the caret and after it.
fn echo(old: &(String, String), new: &(String, String), selected: &str, typing: &str) -> Echo {
    if !selected.is_empty() {
        return Echo::Text(selected.to_owned());
    }
    let whole = |t: &(String, String)| format!("{}{}", t.0, t.1);
    let line = || {
        let before = new.0.lines().last().filter(|_| !new.0.ends_with('\n'));
        let after = new.1.lines().next().unwrap_or_default();
        Echo::Text(format!("{}{after}", before.unwrap_or_default()))
    };
    let between = |a: &str, b: &str| a.strip_prefix(b).map(str::to_owned);
    if whole(old) == whole(new) {
        // Only the caret has moved.
        let gone = between(&new.0, &old.0).or_else(|| between(&old.0, &new.0));
        let gone = gone.unwrap_or_default();
        if gone.contains('\n') {
            return line();
        }
        let next = new.1.chars().next();
        return match gone.chars().count() {
            1 => next.map_or(Echo::Nothing, Echo::Character),
            _ => {
                let word = new.1.split_whitespace().next().unwrap_or_default();
                Echo::Text(word.to_owned())
            }
        };
    }
    if let Some(added) = between(&new.0, &old.0).filter(|a| !a.is_empty()) {
        let mut all = added.chars();
        let (first, more) = (all.next().unwrap_or(' '), all.next().is_some());
        if more {
            return Echo::Text(added);
        }
        let ends = !first.is_alphanumeric();
        let word = old.0.rsplit(|c: char| !c.is_alphanumeric()).next();
        let word = word.filter(|w| !w.is_empty() && ends);
        return match (typing, word) {
            ("off", _) => Echo::Nothing,
            ("words" | "both", Some(word)) => Echo::Text(word.to_owned()),
            ("words", None) => Echo::Nothing,
            _ => Echo::Character(first),
        };
    }
    match between(&old.0, &new.0) {
        Some(gone) if gone.chars().count() == 1 => {
            Echo::Character(gone.chars().next().unwrap_or(' '))
        }
        Some(gone) => Echo::Text(gone),
        // The window of text around the caret has moved.
        None => match new.0.chars().last() {
            Some(c) if typing != "off" => Echo::Character(c),
            _ => Echo::Nothing,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo::parser::parse;
    use byo_kit::out::test_out;

    struct Test<F: Fn() -> String>(Service, F);

    impl<F: Fn() -> String> Test<F> {
        fn send(&mut self, text: &str) -> String {
            self.0.update(Input::Commands(parse(text).unwrap()));
            self.0.wait(Instant::now() + Duration::from_millis(100));
            self.0.draw();
            (self.1)()
        }
    }

    fn start() -> Test<impl Fn() -> String> {
        let (out, take) = test_out();
        let (sender, _) = std::sync::mpsc::channel();
        let mut service = Service::new(out, sender);
        service.start();
        service.draw();
        Test(service, take)
    }

    #[test]
    fn nothing_is_watched_unless_it_is_needed() {
        let mut t = start();
        let out = (t.1)();
        assert!(!out.contains("view") && !out.contains("#tap"), "{out}");
        assert!(
            !out.contains("+key-grab") && out.contains("shortcut-reader"),
            "{out}"
        );
        let out = t.send("!change 1 set-reader value=true");
        assert!(out.contains("#observe") && out.contains("#tap"), "{out}");
        assert!(out.contains("+key-grab reader-keys"), "{out}");
        assert!(out.contains(".speak speech:main"), "{out}");
        let out = t.send("!change 2 set-reader value=false");
        assert!(
            out.contains("-key-grab reader-keys") && out.contains("#unobserve"),
            "{out}"
        );
    }

    #[test]
    fn zoom_and_colors() {
        let mut t = start();
        t.send("+screen c:s width=1000 height=800 main");
        let out = t.send("!activate 0 shortcut-zoom");
        assert!(out.contains("+zoom zoom scale=2 kind=full"), "{out}");
        assert!(out.contains(".set set-zoom value=true"), "{out}");
        let out = t.send("!activate 1 shortcut-zoom-in");
        assert!(out.contains("scale=2.5"), "{out}");
        let out = t.send("!change 0 set-zoom-kind value=docked");
        assert!(out.contains("+screen-inset zoom-inset bottom=240"), "{out}");
        let out = t.send("!activate 2 shortcut-zoom");
        assert!(
            out.contains("-zoom zoom") && out.contains("-screen-inset"),
            "{out}"
        );
        let out = t
            .send("!change 1 set-color-filter value=deuteranopia !change 2 set-invert value=smart");
        assert!(
            out.contains("filter=\"deuteranopia smart-invert\""),
            "{out}"
        );
    }

    #[test]
    fn what_was_typed() {
        let of = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        let e = |old, new, typing| echo(&old, &new, "", typing);
        assert_eq!(e(of("ca", ""), of("cat", ""), "both"), Echo::Character('t'));
        assert_eq!(
            e(of("cat", ""), of("cat ", ""), "both"),
            Echo::Text("cat".into())
        );
        assert_eq!(e(of("cat", ""), of("ca", ""), "both"), Echo::Character('t'));
        assert_eq!(
            e(of("", "cat"), of("c", "at"), "both"),
            Echo::Character('a')
        );
        assert_eq!(
            e(of("a\nb", ""), of("a", "\nb"), "both"),
            Echo::Text("a".into())
        );
        assert_eq!(e(of("ca", ""), of("cat", ""), "off"), Echo::Nothing);
    }

    #[test]
    fn signs_of_what_sticks() {
        assert_eq!(signs("shift", "ctrl"), "⌃•⇧");
        assert_eq!(signs("", ""), "");
    }

    #[test]
    fn nothing_behind_the_lock() {
        let mut t = start();
        t.send(
            "+screen c:s width=1000 height=800 main
            !change 0 set-reader value=true !change 1 set-voice-control value=true",
        );
        t.send(
            "+window-info windows:i window=a:win view=root title=Mail active app-id=mail order=1
            +menu a:bar window=a:win { +menu-item a:m label=Send }
            +view windows:root { +view a:s role=button aria-label='Secret letter' }",
        );
        let out = t.send("!keydown 0 reader-keys key=Home code=Home taken");
        assert!(out.contains("Secret letter"), "{out}");
        let mut out = t.send(
            "+lock locker:l { +view locker:f role=button aria-label='Unlock' }
            +notification x:n summary='From Ana' body='Hello'",
        );
        for key in ["Home", "End", "ArrowRight", "KeyA", "KeyW", "Enter"] {
            out += &t.send(&format!(
                "!keydown 1 reader-keys key={key} code={key} taken"
            ));
        }
        out += &t.send("!heard 0 voice text='send' final");
        for secret in ["Secret", "Mail", "Ana", "Hello", "a:s", "a:m", "root"] {
            assert!(!out.contains(secret), "{secret}: {out}");
        }
        assert!(out.contains("Unlock"), "{out}");
        // Whoever made it has crashed, which opens nothing.
        let out = t.send("-lock locker:l !keydown 2 reader-keys key=Home code=Home taken");
        assert!(!out.contains("Secret") && !out.contains("Mail"), "{out}");
        t.send("+lock locker:l");
        let out = t.send("@lock locker:l open -lock locker:l");
        assert!(out.contains("Mail"), "{out}");
    }

    #[test]
    fn whoever_turned_the_reader_on_by_accident_gets_out() {
        let mut t = start();
        t.send("+screen c:s width=1000 height=800 main");
        let out = t.send("!activate 0 shortcut-reader");
        assert!(out.contains("To turn it off, press Meta F5."), "{out}");
        assert!(out.contains("+floating-panel reader-hello"), "{out}");
        let out = t.send("!press 0 reader-off");
        assert!(out.contains(".set set-reader value=false"), "{out}");
        assert!(out.contains("-key-grab reader-keys"), "{out}");
        assert!(out.contains("-floating-panel reader-hello"), "{out}");
        // One tap is enough, as one doesn't know of double-taps.
        t.send(
            "!activate 1 shortcut-reader
            +view accessibility:reader-off-in { +view controls:off role=button aria-label='Turn Off' }",
        );
        let out = t.send("!finger 0 reader-touch finger=1 type=start x=900 y=100");
        let seq = out
            .split("?places ")
            .nth(1)
            .and_then(|s| s.split(' ').next());
        t.send(&format!(
            ".places {} all='controls:off 880 90 60 24' !finger 1 reader-touch finger=1 type=end x=900 y=100",
            seq.unwrap()
        ));
        std::thread::sleep(Duration::from_millis(600));
        let out = t.send("");
        assert!(out.contains(".set set-reader value=false"), "{out}");
        // Whoever uses it doesn't need that any more.
        t.send("!activate 2 shortcut-reader");
        let mut out = String::new();
        for n in 0..10 {
            out += &t.send(&format!(
                "!keydown {n} reader-keys key=ArrowRight code=ArrowRight taken"
            ));
        }
        assert!(out.contains("-floating-panel reader-hello"), "{out}");
        let out = t.send("!change 9 set-reader-captions value=true");
        assert!(
            out.contains("captions") && out.contains("Caps Lock"),
            "{out}"
        );
    }

    #[test]
    fn images_are_described() {
        let mut t = start();
        t.send("!change 0 set-reader value=true !change 1 set-reader-detail value=normal");
        t.send(
            "+writing-tools assistant:writing available
            +window-info windows:i window=a:win view=root title=Cats active app-id=org.cats order=1
            +view windows:root { +view a:pic role=img }",
        );
        let key = |n, code| format!("!keydown {n} reader-keys key=x code={code} taken");
        let out = t.send(&key(0, "Home"));
        assert!(out.contains("image without a description"), "{out}");
        let out = t.send(&key(1, "KeyV"));
        assert!(
            out.contains("?describe 0 assistant:writing view=a:pic window=a:win app=org.cats"),
            "{out}"
        );
        // That one is there by itself is nobody else's business.
        assert!(!out.contains("?screenshot"), "{out}");
        let out = t.send(".describe 0 text='A cat on a sofa.' who=Ada !spoken 0 said !spoken 1 said !spoken 2 said !spoken 3 said !spoken 4 said");
        assert!(
            out.contains("Generated description: A cat on a sofa."),
            "{out}"
        );
        t.send("@writing-tools assistant:writing ~available");
        let out = t.send(&key(2, "KeyV"));
        assert!(!out.contains("?describe"), "{out}");
    }

    #[test]
    fn live_captions() {
        let mut t = start();
        t.send("+screen c:s width=1000 height=800 main");
        let out = t.send("!change 0 set-live-captions value=true");
        assert!(
            out.contains("+voice-listener captions source=computer"),
            "{out}"
        );
        // Nobody has to know what is on the screen for that.
        assert!(!out.contains("view,text") && !out.contains("#tap"), "{out}");
        let out = t.send("!heard 0 captions text='To be or' partial");
        assert!(out.contains("content=\"To be or\""), "{out}");
        let out = t.send("+lock locker:l");
        assert!(out.contains("-voice-listener captions"), "{out}");
        assert!(out.contains("-view live-captions"), "{out}");
        let out = t.send("@lock locker:l open");
        assert!(out.contains("+voice-listener captions"), "{out}");
    }

    #[test]
    fn windows_are_inspected() {
        let mut t = start();
        let out = t.send("+screen c:s width=1000 height=800 main");
        assert!(!out.contains("view"), "{out}");
        let look = "+accessibility-inspector app-i:look window=a:w";
        let out = t.send(look);
        assert!(out.contains("#observe") && out.contains("view"), "{out}");
        let window = "+window-info windows:i window=a:w view=f title=Notes order=1
            +window-info windows:j window=app-i:w view=g title=Inspector order=2 active
            +view windows:f { +view a:save role=button events=click { +text a:t content=Save } }
            +view windows:g { +view app-i:b role=button aria-label=Other }";
        let out = t.send(window);
        assert!(
            out.contains("!outline") && out.contains("app-i:look window=a:w"),
            "{out}"
        );
        assert!(out.contains("a:save") && !out.contains("app-i:b"), "{out}");
        // It is shown on the screen.
        let out = t.send("@accessibility-inspector app-i:look shown=a:save");
        assert!(
            out.contains(".reveal a:save") && out.contains("?measure 0 a:save"),
            "{out}"
        );
        let out = t.send(".measure 0 x=10 y=20 width=80 height=30");
        assert!(out.contains("+view inspect-0"), "{out}");
        // And chosen there.
        let out = t.send("@accessibility-inspector app-i:look picking");
        assert!(
            out.contains("+view inspect-cover-0") && out.contains("inspect-escape"),
            "{out}"
        );
        let out = t.send(
            "!pointerdown 0 inspect-cover-0 x=20 y=30 !pointerup 0 inspect-cover-0 x=20 y=30",
        );
        assert!(
            out.contains("?places 0 compositor:pointer x=20 y=30"),
            "{out}"
        );
        let places = ".places 0 all='accessibility:inspect-cover-0 0 0 1000 800\na:t 12 22 40 20\na:save 10 20 80 30'";
        let out = t.send(places);
        assert!(out.contains("?places 1") && !out.contains("!pick"), "{out}");
        // It was released since.
        let out = t.send(&places.replace(".places 0", ".places 1"));
        assert!(
            out.contains("!pick 0 app-i:look window=a:w id=a:save final"),
            "{out}"
        );
        // Nothing is said about what is behind the lock.
        let out = t.send("+lock locker:l");
        assert!(
            out.contains("-view inspect-0") && !out.contains("#unobserve"),
            "{out}"
        );
        let out = t.send("-lock locker:l -accessibility-inspector app-i:look");
        assert!(!out.contains("!outline"), "{out}");
    }
}
