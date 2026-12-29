//! One launcher for all monitors, with a dock, and one for each phone next to them, with a home screen. See
//! `apps/panel/src/apart.rs`.
//!
//! All hear about all objects, and the settings. The key is for the screen that someone uses.

use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use byo::Prop;
use byo::protocol::Command;
use byo_kit::out::SharedOut;

use crate::apart::{self, Named};
use crate::{Files, Launcher, local, text};

/// The settings that the home screen changes. Only the first one has objects for them.
const COMMON: [&str; 3] = ["dock-apps", "set-home-pages", "set-home-dock"];

struct Other {
    prefix: String,
    launcher: Launcher,
}

pub struct Launchers<W> {
    out: Arc<Mutex<W>>,
    files: Option<Files>,
    first: Launcher,
    others: Vec<Other>,
}

impl<W: Write + Send + 'static> Launchers<W> {
    pub fn new(out: W, files: Option<Files>) -> Self {
        let out = Arc::new(Mutex::new(out));
        let named = Named::new(out.clone(), String::new(), &COMMON);
        Self {
            out,
            files: files.clone(),
            first: Launcher::new(SharedOut::new(named), files),
            others: Vec::new(),
        }
    }

    pub fn start(&self) {
        self.first.start();
    }

    fn all(&mut self) -> impl Iterator<Item = &mut Launcher> {
        let others = self.others.iter_mut().map(|o| &mut o.launcher);
        std::iter::once(&mut self.first).chain(others)
    }

    /// Which of the others is on the screen that someone uses, if it is one of them
    fn used(&self) -> Option<usize> {
        let screen = self.first.manager().map(|m| text(m, "screen"))?;
        let is_it = |o: &Other| o.launcher.own.as_deref() == Some(screen);
        self.others.iter().position(is_it)
    }

    pub fn update(&mut self, commands: Vec<Command>) {
        let used = self.used();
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
                Command::Event { kind, id, .. } if kind.as_str() == "activate" => {
                    if let Some(i) = used.filter(|_| local(id) == "key") {
                        own[i].push(command);
                        continue;
                    }
                }
                Command::Event {
                    kind, id, props, ..
                } if kind.as_str() == "change" => {
                    settings.push((local(id).to_owned(), props.clone()));
                }
                Command::Event { .. } | Command::Message { .. } => {}
                // Objects, and answers, which have numbers that only one of them has asked with
                _ => own.iter_mut().for_each(|o| o.push(command.clone())),
            }
            first.push(command);
        }
        self.first.update(first);
        for (other, own) in self.others.iter_mut().zip(own) {
            other.launcher.update(own);
            for (id, props) in &settings {
                other.launcher.event("change", id, props);
            }
        }
        self.share();
        self.follow();
    }

    /// How often each app was started is the same for all.
    fn share(&mut self) {
        if self.others.is_empty() {
            return;
        }
        let mut counts = self.first.counts.clone();
        for other in &self.others {
            for (app, count) in &other.launcher.counts {
                let known = counts.entry(app.clone()).or_default();
                *known = (*known).max(*count);
            }
        }
        for launcher in self.all() {
            launcher.counts.clone_from(&counts);
        }
    }

    /// Have one for each phone next to a monitor.
    fn follow(&mut self) {
        let wanted = apart::others(&self.first.tree);
        self.others.retain_mut(|other| {
            let is_wanted = wanted
                .iter()
                .any(|w| Some(w) == other.launcher.own.as_ref());
            if !is_wanted {
                other.launcher.end_home();
            }
            is_wanted
        });
        for screen in wanted {
            let is_it = |o: &Other| o.launcher.own.as_ref() == Some(&screen);
            if !self.others.iter().any(is_it) {
                self.add(screen);
            }
        }
    }

    fn add(&mut self, screen: String) {
        let prefix = apart::prefix(&screen);
        let named = Named::new(self.out.clone(), prefix.clone(), &COMMON);
        let mut launcher = Launcher::new(SharedOut::new(named), self.files.clone());
        let first = &self.first;
        launcher.own = Some(screen);
        launcher.seqs = first.seqs.clone();
        launcher.kept.clone_from(&first.kept);
        launcher.counts.clone_from(&first.counts);
        launcher.home.begin(&first.home);
        launcher.update(apart::replay(&first.tree));
        self.others.push(Other { prefix, launcher });
    }

    pub fn next(&self) -> Option<Instant> {
        let others = self.others.iter().map(|o| &o.launcher);
        let all = std::iter::once(&self.first).chain(others);
        all.flat_map(|l| [l.next_move(), l.home.next()])
            .flatten()
            .min()
    }

    pub fn tick(&mut self, now: Instant) {
        for launcher in self.all() {
            match launcher.home.is_on {
                true => launcher.tick_home(now),
                false => launcher.move_dock(now),
            }
        }
    }

    pub fn draw(&mut self) {
        for other in &mut self.others {
            other.launcher.draw();
        }
        self.first.draw();
    }
}

#[cfg(test)]
mod tests {
    use byo::parser::parse;

    use super::*;

    struct Test {
        all: Launchers<Vec<u8>>,
    }

    impl Test {
        fn send(&mut self, payload: &str) -> String {
            self.all.update(parse(payload).unwrap());
            self.all.draw();
            let data = std::mem::take(&mut *self.all.out.lock().unwrap());
            String::from_utf8(data).unwrap()
        }

        fn dock(&mut self) -> Vec<String> {
            let items = self.all.first.items();
            items.into_iter().map(|i| i.app).collect()
        }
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
    fn docked(is_phone_main: bool) -> (Test, String) {
        let mut t = Test {
            all: Launchers::new(Vec::new(), None),
        };
        t.all.start();
        t.send(
            "+application apps:a name=Alpha app-id=alpha icon=$img(apps:1)
             +application apps:b name=Beta app-id=beta
             !change 0 dock-apps value=\"a\\nb\"
             !resize 0 bar width=1000 height=800",
        );
        t.all.first.stacks = Vec::new();
        let (phone, monitor, device) = match is_phone_main {
            true => ("main", "", "device=phone"),
            false => ("", "main", ""),
        };
        let mut out = t.send(&format!(
            "+appearance s:look {device}
             +screen c:d x=0 y=0 width=1000 height=800 scale=1 {monitor}
             +screen c:p x=1064 y=0 width=390 height=844 scale=1 device=phone {phone}
             +window-manager w:manager screen=c:d"
        ));
        out += &t.send("!resize 1 on-p__home width=390 height=844");
        (t, out)
    }

    #[test]
    fn a_dock_and_a_home_screen() {
        for is_phone_main in [true, false] {
            let (mut t, out) = docked(is_phone_main);
            has(&out, "+view on-p__home ");
            has(&out, "screen=c:p");
            has(&out, "+view on-p__home-");
            has_not(&out, "+view home ");
            has_not(&out, "-view bar");
            has_not(&out, "-layer glass");
            assert!(t.all.first.place.on.has("c:d") && !t.all.first.home.is_on);
            assert!(t.all.others[0].launcher.home.is_on);

            // Without the phone, there is only a dock, and the other way round.
            if is_phone_main {
                let out = t.send("-screen c:d");
                has(&out, "-view on-p__home");
                has(&out, "+view home ");
                assert!(t.all.first.home.is_on && t.all.others.is_empty());
            } else {
                let out = t.send("-screen c:p");
                has(&out, "-view on-p__home");
                has_not(&out, "+view home ");
                assert!(!t.all.first.home.is_on && t.all.others.is_empty());
            }
        }
    }

    #[test]
    fn windows_open_where_their_icon_is() {
        let (mut t, _) = docked(true);
        let a = t.all.first.number("a");
        let out = t.send(&format!("!click 0 app-{a} button=0 seat=c:s"));
        has(&out, "?launch 0 apps:a screen=c:d seat=c:s");
        let phone = &mut t.all.others[0].launcher;
        phone.launch("b", None, false, Some("c:s"));
        let out = t.send("!ack x 0");
        // Both count together, as the answers are for one program.
        has(&out, "?launch 1 apps:b ");
        has(&out, "screen=c:p seat=c:s");
    }

    #[test]
    fn the_key_is_for_the_screen_that_is_used() {
        let (mut t, _) = docked(false);
        let out = t.send("!activate 0 key seat=c:s");
        assert!(t.all.first.is_open);
        has_not(&out, ".go-home");
        t.send("!activate 1 key seat=c:s");
        t.send("+window-manager w:manager screen=c:p");
        let out = t.send("!activate 2 key seat=c:s");
        has(&out, ".go-home w:manager");
        assert!(!t.all.first.is_open);
    }

    const NOTES: &str = "+window-info w:1 window=x:1 app-id=alpha order=3 title=List
        screen=c:p device=phone front";

    #[test]
    fn the_app_on_the_phone_is_in_the_dock() {
        for is_phone_main in [true, false] {
            let (mut t, out) = docked(is_phone_main);
            has_not(&out, "slot-continuing");
            let out = t.send(NOTES);
            has(&out, "+view slot-continuing ");
            has(&out, "+view continuing-line ");
            has(&out, "+icon continuing-phone name=\"sf:iphone fd:phone\"");
            has_not(&out, "on-p__continuing");
            // It isn't one of those that run here.
            assert_eq!(t.dock(), ["a", "b"]);
            assert!(t.all.first.items().iter().all(|i| i.windows.is_empty()));
            let out = t.send("!pointerenter 0 continuing");
            has(&out, "content=\"Alpha — From Phone\"");
            let out = t.send("!click 0 continuing button=0 seat=c:s");
            has(&out, ".to-screen x:1 to=c:d seat=c:s");
            // Now it is here.
            let out = t.send("@window-info w:1 screen=c:d ~device");
            has(&out, "-view slot-continuing");
            assert_eq!(t.all.first.items()[0].windows, ["w:1"]);
            // On the home screen of the phone, nothing is in front.
            let out = t.send("@window-info w:1 screen=c:p device=phone ~front");
            has_not(&out, "+view slot-continuing");
        }
    }

    #[test]
    fn a_dialog_comes_with_its_window() {
        let (mut t, _) = docked(false);
        t.send(NOTES);
        t.send(
            "@window-info w:1 ~front
             +window-info w:2 window=x:2 parent=x:1 app-id=alpha order=4 screen=c:p front",
        );
        has(
            &t.send("!click 0 continuing button=0"),
            ".to-screen x:1 to=c:d",
        );
    }

    #[test]
    fn it_is_in_a_taskbar_and_next_to_icons_too() {
        let (mut t, _) = docked(true);
        t.send(NOTES);
        let out = t.send("!change 0 dock-style value=taskbar");
        has(&out, "+view tasks ");
        has(&out, "+view continuing ");
        let out = t.send("!pointerenter 0 continuing");
        has(&out, "Alpha — From Phone");
        has(
            &t.send("!click 0 continuing button=0"),
            ".to-screen x:1 to=c:d",
        );
        t.send("!pointerleave 0 continuing");

        let out = t.send("!change 0 dock-style value=icons");
        has(&out, "+view icon-continuing");
        let out = t.send("!dblclick 0 icon-continuing button=0 seat=c:s");
        has(&out, ".to-screen x:1 to=c:d seat=c:s");
    }

    #[test]
    fn another_computer_can_have_something_too() {
        let mut t = Test {
            all: Launchers::new(Vec::new(), None),
        };
        t.all.start();
        t.send(
            "+screen c:a x=0 y=0 width=1000 height=800 scale=1 main
             +application apps:a name=Alpha app-id=alpha
             !change 0 dock-apps value=a",
        );
        let out = t.send(
            "+continue-item g:o1 from-device=\"Ana’s Laptop\" from-kind=laptop app=Maps
                app-id=org.byo.Maps icon=\"app:byo-maps\"",
        );
        has(&out, "+view slot-continuing ");
        has(&out, "sf:laptopcomputer");
        let out = t.send("!pointerenter 0 continuing");
        has(&out, "Maps — From Ana’s Laptop");
        let out = t.send("!click 0 continuing button=0 seat=c:s");
        has(&out, "!activate 0 g:o1 seat=c:s");
        has(&t.send("-continue-item g:o1"), "-view slot-continuing");
    }

    #[test]
    fn several_monitors_have_no_such_icon() {
        let mut t = Test {
            all: Launchers::new(Vec::new(), None),
        };
        t.all.start();
        t.send(
            "+screen c:a x=0 y=0 width=1000 height=800 scale=1 main
             +screen c:b x=1000 y=0 width=1000 height=800 scale=1
             +application apps:a name=Alpha app-id=alpha
             !change 0 dock-apps value=a",
        );
        let out = t.send("+window-info w:1 window=x:1 app-id=alpha order=1 screen=c:b front");
        has_not(&out, "continuing");
        assert!(t.all.others.is_empty());
        let a = t.all.first.number("a");
        t.send("-window-info w:1");
        let out = t.send(&format!("!click 0 app-{a} button=0"));
        has(&out, "?launch 0 apps:a");
        has_not(&out, "screen=");
    }
}
