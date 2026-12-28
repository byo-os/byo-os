//! One panel for all monitors, and one for each phone next to them. See `apart.rs`.
//!
//! All hear about all objects, and the settings. Keys and notifications are for the screen that someone uses.

use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use byo::Prop;
use byo::protocol::Command;

use crate::apart::{self, Named};
use crate::{Panel, phone, text};

/// What only the first one makes, and the others use
const COMMON: [&str; 2] = ["quiet", crate::system::MENU];

struct Other<W: Write> {
    prefix: String,
    panel: Panel<Named<W>>,
}

pub struct Panels<W: Write> {
    out: Arc<Mutex<W>>,
    first: Panel<Named<W>>,
    others: Vec<Other<W>>,
}

impl<W: Write> Panels<W> {
    pub fn new(out: W) -> Self {
        let out = Arc::new(Mutex::new(out));
        let named = Named::new(out.clone(), String::new(), &COMMON);
        Self {
            out,
            first: Panel::new(named),
            others: Vec::new(),
        }
    }

    pub fn start(&mut self) {
        self.first.start();
    }

    fn all(&mut self) -> impl Iterator<Item = &mut Panel<Named<W>>> {
        let others = self.others.iter_mut().map(|o| &mut o.panel);
        std::iter::once(&mut self.first).chain(others)
    }

    /// Which of the others is on the screen that someone uses, if it is one of them
    fn used(&self) -> Option<usize> {
        let screen = self.first.manager().map(|m| text(m, "screen"))?;
        let is_it = |o: &Other<W>| o.panel.own.as_deref() == Some(screen);
        self.others.iter().position(is_it)
    }

    pub fn update(&mut self, commands: Vec<Command>, now: Instant) {
        let used = self.used();
        self.first.is_unused = used.is_some();
        for (i, other) in self.others.iter_mut().enumerate() {
            other.panel.is_unused = used != Some(i);
        }
        let mut own: Vec<Vec<Command>> = self.others.iter().map(|_| Vec::new()).collect();
        let mut first = Vec::new();
        let mut settings: Vec<(String, Vec<Prop>)> = Vec::new();
        for mut command in commands {
            let mut others = self.others.iter();
            if let Some(i) = others.position(|o| apart::is_for(&mut command, &o.prefix)) {
                own[i].push(command);
                continue;
            }
            match &command {
                Command::Event {
                    kind, id, props, ..
                } if kind.as_str() == "change" => {
                    let id = id.rsplit(':').next().unwrap_or(id);
                    // Not what one has done to a slider or a switch
                    if !id.starts_with("ctl-") {
                        settings.push((id.to_owned(), props.clone()));
                    }
                }
                Command::Event { kind, id, .. } if kind.as_str() == "activate" => {
                    let id = id.rsplit(':').next().unwrap_or(id);
                    if let Some(i) = used.filter(|_| id.starts_with("key-") || id == "menu-key") {
                        own[i].push(command);
                        continue;
                    }
                }
                Command::Event { .. } | Command::Message { .. } => {}
                // Objects, and answers, which have numbers that only one of them has asked with
                _ => own.iter_mut().for_each(|o| o.push(command.clone())),
            }
            first.push(command);
        }
        self.first.update(first, now);
        for (other, own) in self.others.iter_mut().zip(own) {
            other.panel.update(own, now);
            for (id, props) in &settings {
                other.panel.event("change", id, props, now);
            }
        }
        self.follow();
    }

    /// Have one for each phone next to a monitor.
    fn follow(&mut self) {
        let wanted = apart::others(&self.first.tree);
        let is_wanted = |o: &Other<W>| wanted.iter().any(|w| Some(w) == o.panel.own.as_ref());
        let old = std::mem::take(&mut self.others);
        let (stay, gone): (Vec<_>, Vec<_>) = old.into_iter().partition(is_wanted);
        self.others = stay;
        let has_gone = !gone.is_empty();
        for mut other in gone {
            // Someone has to say when their time is over.
            self.first.popups.extend(other.panel.popups.drain());
            other.panel.end_phone();
        }
        let is_phone = apart::Role::new(&self.first.tree, None).is_phone;
        if has_gone && self.others.is_empty() && !is_phone {
            self.first.batch(|em| em.unobserve_many(&phone::OBSERVED));
        }
        for screen in wanted {
            let is_it = |o: &Other<W>| o.panel.own.as_ref() == Some(&screen);
            if !self.others.iter().any(is_it) {
                self.add(screen);
            }
        }
    }

    fn add(&mut self, screen: String) {
        let prefix = apart::prefix(&screen);
        let named = Named::new(self.out.clone(), prefix.clone(), &COMMON);
        let first = &self.first;
        let mut panel = Panel::new(named);
        panel.seqs = first.seqs.clone();
        panel.own = Some(screen);
        (panel.numbers, panel.last) = (first.numbers.clone(), first.last);
        let tree = apart::replay(&first.tree);
        panel.tree.apply(&tree, str::to_owned, |_, _| ());
        panel.controls.is_quiet = first.controls.is_quiet;
        panel.calendar = first.calendar.again();
        panel.time.clone_from(&first.time);
        panel.start_phone();
        self.others.push(Other { prefix, panel });
    }

    pub fn show_time(&mut self, time: &jiff::Zoned) {
        for panel in self.all() {
            panel.calendar.now = time.datetime();
            panel.calendar.follow();
            panel.time = panel.clock.show(time);
        }
    }

    /// How long until the clock shows something else
    pub fn left(&self, time: &jiff::Zoned) -> Duration {
        self.first.clock.left(time)
    }

    pub fn expire(&mut self, now: Instant) {
        self.all().for_each(|p| p.expire(now));
    }

    pub fn next_expiry(&self) -> Option<Instant> {
        let others = self.others.iter().filter_map(|o| o.panel.next_expiry());
        others.chain(self.first.next_expiry()).min()
    }

    pub fn draw(&mut self) {
        // All of them have the same pictures, which are only sent once.
        let mut has_signs = self.first.phone.has_signs;
        for other in &mut self.others {
            other.panel.phone.has_signs |= has_signs;
            other.panel.draw();
            has_signs = other.panel.phone.has_signs;
        }
        self.first.phone.has_signs |= has_signs;
        self.first.draw();
    }
}

#[cfg(test)]
mod tests {
    use byo::parser::parse;

    use super::*;

    fn sent(panels: &Panels<Vec<u8>>) -> String {
        let data = std::mem::take(&mut *panels.out.lock().unwrap());
        let data = String::from_utf8(data).unwrap();
        for part in data.split("\x1b_B").skip(1) {
            let (part, _) = part.split_once("\x1b\\").unwrap();
            parse(part).unwrap_or_else(|e| panic!("{e}: {part}"));
        }
        data.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    fn feed(panels: &mut Panels<Vec<u8>>, commands: &str, now: Instant) -> String {
        panels.update(parse(commands).unwrap(), now);
        panels.expire(now);
        panels.draw();
        sent(panels)
    }

    #[track_caller]
    fn has(out: &str, part: &str) {
        assert!(out.contains(part), "no {part:?} in {out}");
    }

    #[track_caller]
    fn has_not(out: &str, part: &str) {
        assert!(!out.contains(part), "{part:?} in {out}");
    }

    /// A phone `c:p` next to a monitor `c:d`, either of them the main one, and what was sent for that
    fn docked(is_phone_main: bool, now: Instant) -> (Panels<Vec<u8>>, String) {
        let mut panels = Panels::new(Vec::new());
        panels.start();
        panels.draw();
        sent(&panels);
        let (phone, monitor, device) = match is_phone_main {
            true => ("main", "", "device=phone"),
            false => ("", "main", ""),
        };
        let mut out = feed(
            &mut panels,
            &format!(
                "+appearance s:look color-scheme=light {device}
                 +screen c:d x=0 y=0 width=1000 height=800 scale=1 {monitor}
                 +screen c:p x=1064 y=0 width=390 height=844 scale=1 device=phone {phone}
                 +window-manager w:manager screen=c:d"
            ),
            now,
        );
        out += &feed(
            &mut panels,
            "!resize 0 on-p__phone-bar width=390 height=44
             !resize 1 on-p__phone-over width=390 height=844",
            now,
        );
        (panels, out)
    }

    #[test]
    fn a_phone_and_a_monitor_have_their_own_bars() {
        let now = Instant::now();
        for is_phone_main in [true, false] {
            let (mut panels, out) = docked(is_phone_main, now);
            has(&out, "+view on-p__phone-bar ");
            has(&out, "@view on-p__phone-bar screen=c:p");
            has(&out, "+reserve on-p__space top=44 safe screen=c:p");
            has(&out, "+text on-p__phone-clock ");
            has(&out, "@view bar screen=c:d");
            has_not(&out, "+view phone-bar ");
            has_not(&out, "-view bar");
            has_not(&out, "on-p__bar ");
            has_not(&out, "+view other-");
            // The bar of the monitor has to say where it is if that isn't the main screen.
            let space = "+reserve space top=32 screen=c:d";
            assert_eq!(out.contains(space), is_phone_main, "{out}");

            // Without the monitor, it is only a phone.
            if is_phone_main {
                let out = feed(&mut panels, "-screen c:d", now);
                has(&out, "-view on-p__phone-bar");
                has(&out, "-reserve on-p__space");
                has(&out, "-view bar");
                has(&out, "+view phone-bar ");
                has(&out, "+reserve space top=44 safe");
                has_not(&out, "#unobserve");
                assert!(panels.others.is_empty());
            } else {
                let out = feed(&mut panels, "-screen c:p", now);
                has(&out, "-view on-p__phone-bar");
                has(&out, "#unobserve audio-stream");
                has(&out, "@view bar ~screen");
                has_not(&out, "+view phone-bar ");
            }
        }
    }

    #[test]
    fn notifications_come_where_someone_is() {
        let now = Instant::now();
        let (mut panels, _) = docked(true, now);
        let out = feed(&mut panels, "+notification a:n summary=Hi", now);
        has(&out, "+view note-");
        has_not(&out, "swipe-");
        feed(
            &mut panels,
            "+window-manager w:manager screen=c:p home",
            now,
        );
        let out = feed(&mut panels, "+notification a:o summary=Ho", now);
        has(&out, "+view on-p__swipe-");
        has_not(&out, "+view note-");
        // Both have all of them in their lists.
        assert_eq!(
            panels.first.numbers.len(),
            panels.others[0].panel.numbers.len()
        );
        // Nobody is told twice.
        let out = feed(&mut panels, "+notification a:t summary=x transient", now);
        assert!(out.matches("!close").count() <= 1, "{out}");
    }

    #[test]
    fn each_shows_the_menus_of_its_window() {
        let now = Instant::now();
        let (mut panels, _) = docked(false, now);
        let out = feed(
            &mut panels,
            "+window-info w:1 window=a:main app-id=org.x.A order=2 active front screen=c:d
             +menu a:bar window=main { +menu-item a:file label=File { +menu-item a:new label=New } }
             +window-info w:2 window=b:main app-id=org.x.B order=1 front screen=c:p device=phone
             +menu b:bar window=main { +menu-item b:go label=Go { +menu-item b:up label=Up } }",
            now,
        );
        has(&out, "content=File");
        has_not(&out, "content=Go");
        has(&out, "+view on-p__phone-app ");
        // The window there is used from then on. Its menus come down at the place of the phone.
        let out = feed(
            &mut panels,
            "!pointerdown 0 on-p__phone-app client-x=1104 client-y=20 seat=c:s",
            now,
        );
        has(&out, "!ack pointerdown 0");
        has(&out, ".activate b:main seat=c:s");
        has(
            &out,
            "+popup on-p__phone-menus-1 titles y=44 from-y=20 window=b:main x=1064 screen=c:p",
        );
        has(&out, "label=Go type=menu from=b:go");
        has_not(&out, "from=a:file");
        // The monitor still shows those of the window that is in front there.
        let out = feed(
            &mut panels,
            "@window-info w:1 ~active @window-info w:2 active +window-manager w:manager screen=c:p",
            now,
        );
        has_not(&out, "-view title-");
        has_not(&out, "content=Go");
        let out = feed(&mut panels, "!close 0 on-p__phone-menus-1 reason=done", now);
        has(&out, "-popup on-p__phone-menus-1");
    }

    #[test]
    fn settings_are_for_all() {
        let now = Instant::now();
        let (mut panels, _) = docked(false, now);
        let out = feed(&mut panels, "!change 0 quiet value=true type=bool", now);
        assert_eq!(out.matches("!ack change 0").count(), 1, "{out}");
        assert!(panels.first.controls.is_quiet && panels.others[0].panel.controls.is_quiet);
    }
}
