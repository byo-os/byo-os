//! A window that offers what is missing, one thing after the other. Once someone has said yes to the first, the others follow
//! by themselves. What there is stands in `services/components/list`.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use byo::Prop;
use byo_kit::component::list::Entry;
use byo_kit::component::{Heard, Installer, News};
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::{Page, Part, Parts};
use byo_kit::props::get;

const WINDOW: &str = "setup";
const SIZE: (&str, &str) = ("460", "340");

/// Something that was said about what is on its way, and by which installer
#[derive(Debug, Clone, PartialEq)]
pub struct Said(u64, News);

pub type Tell = Arc<dyn Fn(Said) + Send + Sync>;

/// Those that there were in this process, so that nobody listens to an old one
static NUMBERS: AtomicU64 = AtomicU64::new(1);

/// What became of an event or news
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// It wasn't about this.
    Other,
    GoesOn,
    /// All of it is there now, and the window is gone.
    Done,
    /// Someone doesn't want it.
    Closed,
}

pub struct Setup {
    title: &'static str,
    app: &'static str,
    /// What is still missing. The first is the one that is shown.
    missing: Vec<&'static Entry>,
    is_there: fn(&Entry) -> bool,
    installer: Installer,
    number: u64,
    tell: Tell,
    is_open: bool,
    parts: Parts,
}

fn installer(entry: &'static Entry, app: &'static str, tell: &Tell) -> (Installer, u64) {
    let number = NUMBERS.fetch_add(1, Ordering::Relaxed);
    let mut installer = Installer::new(&entry.component, app);
    let tell = tell.clone();
    installer.tell(move |news| tell(Said(number, news)));
    (installer, number)
}

impl Setup {
    /// Open the window. `None` if nothing is missing.
    pub fn open(
        title: &'static str,
        app: &'static str,
        needed: Vec<&'static Entry>,
        tell: Tell,
        seat: &str,
        out: &SharedOut,
    ) -> Option<Self> {
        Self::open_with(title, app, needed, Entry::is_there, tell, seat, out)
    }

    fn open_with(
        title: &'static str,
        app: &'static str,
        needed: Vec<&'static Entry>,
        is_there: fn(&Entry) -> bool,
        tell: Tell,
        seat: &str,
        out: &SharedOut,
    ) -> Option<Self> {
        let missing: Vec<_> = needed.into_iter().filter(|e| !is_there(e)).collect();
        let (installer, number) = installer(missing.first().copied()?, app, &tell);
        let mut setup = Self {
            title,
            app,
            missing,
            is_there,
            installer,
            number,
            tell,
            is_open: false,
            parts: Parts::default(),
        };
        setup.show(seat, out);
        Some(setup)
    }

    /// Open the window, or bring it to the front.
    pub fn show(&mut self, seat: &str, out: &SharedOut) {
        let mut page = Page::new(());
        if self.is_open {
            page.message("activate", WINDOW, &[val("seat", seat)]);
            return page.send(out);
        }
        self.is_open = true;
        let mut window = vec![
            val("title", self.title),
            val("app-id", self.app),
            val("width", SIZE.0),
            val("height", SIZE.1),
            val("min-width", "340"),
            val("min-height", "220"),
        ];
        if !seat.is_empty() {
            window.push(val("seat", seat));
        }
        page.put_with("app-window", WINDOW, &window, |page| {
            let body = [
                val(
                    "class",
                    "w-full h-full skin-window-content dir-auto rounded-b-concentric overflow-clip",
                ),
                flag("focusable"),
                flag("autofocus"),
            ];
            page.put_with("view", "setup-body", &body, |page| {
                let inside = "flex-col items-center justify-center p-dialog";
                page.scroll("setup-all", "w-full h-full", inside, |_| ());
            });
        });
        page.send(out);
        self.parts.clear();
        self.draw(out);
    }

    pub fn draw(&mut self, out: &SharedOut) {
        if !self.is_open {
            return;
        }
        let shown = self.installer.shown();
        let part = Part::new("view", "setup-content", |id, page| {
            let class = "w-full flex-col items-center gap-3";
            page.view(id, class, |page| shown.draw("", page));
        });
        let mut page = Page::new(());
        self.parts.update("setup-all", vec![part], &mut page);
        page.send(out);
    }

    fn hide(&mut self, out: &SharedOut) {
        if std::mem::take(&mut self.is_open) {
            out.batch(|em| em.destroy("app-window", WINDOW));
        }
    }

    /// Go to the next one that is missing, and start to get it if `goes_on`.
    fn next(&mut self, goes_on: bool, out: &SharedOut) -> Outcome {
        let is_there = self.is_there;
        self.missing.retain(|e| !is_there(e));
        let Some(first) = self.missing.first().copied() else {
            self.hide(out);
            return Outcome::Done;
        };
        (self.installer, self.number) = installer(first, self.app, &self.tell);
        if goes_on && self.is_open {
            self.installer.act("get-component", out);
        }
        self.draw(out);
        if self.is_open {
            Outcome::GoesOn
        } else {
            Outcome::Closed
        }
    }

    /// `id` is without the name of the program.
    pub fn event(&mut self, kind: &str, id: &str, props: &[Prop], out: &SharedOut) -> Outcome {
        if self.installer.event(kind, id, out) {
            self.draw(out);
            let is_over = !self.is_open && !self.installer.is_running();
            return if is_over {
                Outcome::Closed
            } else {
                Outcome::GoesOn
            };
        }
        match (kind, id) {
            ("configure", WINDOW) => {
                if let (Some(width), Some(height)) = (get(props, "width"), get(props, "height")) {
                    let size = [val("width", width), val("height", height)];
                    out.batch(|em| em.patch("app-window", WINDOW, &size));
                }
            }
            ("activate", WINDOW) => {
                let seat: Vec<Prop> = get(props, "seat")
                    .map(|s| val("seat", s))
                    .into_iter()
                    .collect();
                out.batch(|em| em.message("focus", "setup-body", &seat));
            }
            ("close", WINDOW) => {
                self.installer.act("stop-component", out);
                self.hide(out);
                // Packages may not be stopped at once.
                if !self.installer.is_running() {
                    return Outcome::Closed;
                }
            }
            ("press", "do-again") => return self.next(false, out),
            ("press", id) => {
                let name = id.strip_prefix("do-").unwrap_or_default();
                if !self.installer.act(name, out) {
                    return Outcome::Other;
                }
                self.draw(out);
            }
            _ => return Outcome::Other,
        }
        Outcome::GoesOn
    }

    pub fn hear(&mut self, Said(number, news): Said, out: &SharedOut) -> Outcome {
        if number != self.number {
            return Outcome::GoesOn;
        }
        match self.installer.hear(news, out) {
            Heard::Nothing => Outcome::GoesOn,
            Heard::Installed => self.next(true, out),
            Heard::Changed if !self.is_open && !self.installer.is_running() => Outcome::Closed,
            Heard::Changed => {
                self.draw(out);
                Outcome::GoesOn
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo_kit::component::{What, list};
    use byo_kit::out::test_out;
    use std::cell::Cell;

    thread_local! {
        /// How many are there, in the order in which they are missing
        static THERE: Cell<usize> = const { Cell::new(0) };
    }

    const NEEDED: [&str; 2] = ["voice-en-US-kristin", "piper"];

    fn is_there(entry: &Entry) -> bool {
        let at = NEEDED.iter().position(|id| *id == entry.id);
        at.is_some_and(|at| at < THERE.get())
    }

    fn open(out: &SharedOut) -> Option<Setup> {
        let needed = NEEDED.map(|id| list::find(id).unwrap()).to_vec();
        Setup::open_with(
            "Speech",
            "app",
            needed,
            is_there,
            Arc::new(|_| ()),
            "s",
            out,
        )
    }

    #[test]
    fn it_can_be_closed() {
        let (out, take) = test_out();
        THERE.set(2);
        assert!(open(&out).is_none() && take().is_empty());
        THERE.set(0);
        let mut setup = open(&out).unwrap();
        let shown = take();
        assert!(shown.contains("+app-window setup title=Speech"), "{shown}");
        assert!(shown.contains("Install Kristin (US English) to"), "{shown}");
        assert_eq!(setup.event("press", "other", &[], &out), Outcome::Other);
        assert_eq!(setup.event("close", "setup", &[], &out), Outcome::Closed);
        assert!(take().contains("-app-window setup"));
    }

    #[test]
    fn news_of_an_old_one() {
        let (out, take) = test_out();
        THERE.set(0);
        let mut setup = open(&out).unwrap();
        let old = setup.number;
        // Someone has installed the first one in another way.
        THERE.set(1);
        assert_eq!(setup.event("press", "do-again", &[], &out), Outcome::GoesOn);
        assert!(take().contains("Install Piper to"));
        let news = News {
            run: 1,
            what: What::Ended(Ok(())),
        };
        assert_eq!(setup.hear(Said(old, news), &out), Outcome::GoesOn);
        THERE.set(2);
        assert_eq!(setup.event("press", "do-again", &[], &out), Outcome::Done);
        assert!(take().contains("-app-window setup"));
    }
}
