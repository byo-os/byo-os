//! “Devices”: a window with one's devices, and those that others have shared. What one does with a device opens in the app for
//! that. The pages and sheets are from `byo-devices-pages`, which Settings has, too, for the account and people.

mod draw;
#[cfg(test)]
mod tests;

use std::io;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use byo::{Command, Prop};
use byo_devices_pages::{Home, Pages, Place};
use byo_kit::device;
use byo_kit::out::{SharedOut, val};
use byo_kit::page::Page;
use byo_kit::props::{get, number};
use byo_kit::routes;

const APP: &str = "org.byo.Devices";
/// How long to wait for the service before the window comes, if something should be shown or begun
const PATIENCE: Duration = Duration::from_millis(1500);

struct App {
    out: SharedOut,
    pages: Pages,
    drawn: draw::Drawn,
    /// What to show or begin once the service has said what there is: an address, or a name with `--`. Until when to wait for that
    wanted: Option<(String, Instant)>,
    is_open: bool,
    /// The window only came for a sheet that another app wanted, and goes with it.
    is_only_sheet: bool,
    /// The sidebar is shown, if there is only space for one of both.
    is_choosing: bool,
    is_full: bool,
    width: f64,
}

impl App {
    fn new(out: SharedOut) -> Self {
        Self {
            pages: Pages::new(out.clone(), "w", Home::Devices),
            out,
            drawn: draw::Drawn::default(),
            wanted: None,
            is_open: false,
            is_only_sheet: false,
            is_choosing: true,
            is_full: false,
            width: 0.0,
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    /// The window comes, unless something else is wanted that Settings has.
    fn start(&mut self, wanted: Option<String>) {
        // `opener` and the account are needed in any case, and have to be known first.
        self.out
            .batch(|em| em.observe_many(&["link-account", "opener"]));
        let props = [val("app-id", APP)];
        self.page(|page| page.put("app", "main", &props));
        match wanted {
            Some(wanted) => {
                self.pages.observe();
                self.wanted = Some((wanted, Instant::now() + PATIENCE));
            }
            None => self.show(),
        }
    }

    fn show(&mut self) {
        if self.is_open {
            return self.page(|page| page.message("activate", "w", &[]));
        }
        self.is_open = true;
        self.is_only_sheet = false;
        self.page(draw::window);
        self.pages.open();
        self.draw();
    }

    fn close(&mut self) {
        self.pages.close();
        self.is_open = false;
        self.drawn = draw::Drawn::default();
        device::forget("w");
        self.page(|page| {
            page.remove("menu", "bar");
            page.remove("app-window", "w");
        });
    }

    fn draw(&mut self) {
        if self.is_open {
            let mut page = Page::new(());
            let mut drawn = std::mem::take(&mut self.drawn);
            drawn.update(self, &mut page);
            self.drawn = drawn;
            page.send(&self.out);
        }
    }

    fn is_narrow(&self) -> bool {
        self.width > 0.0 && self.width < draw::NARROW
    }

    /// Do what was wanted from the beginning, as soon as that is possible.
    fn begin(&mut self) {
        let is_known = self.pages.model().account.is_some();
        let is_time = |(_, until): &mut (String, Instant)| is_known || *until <= Instant::now();
        let Some((wanted, _)) = self.wanted.take_if(is_time) else {
            return;
        };
        match wanted.strip_prefix("--") {
            Some(name) => self.act_first(name, ""),
            None => self.open(&wanted),
        }
    }

    /// Nobody needs an empty window if Settings goes on with it.
    fn act_first(&mut self, name: &str, seat: &str) {
        // Only these, so that no other program can begin something else
        let is_one = matches!(name, "add-device" | "add-person" | "get-help");
        let is_elsewhere = self.pages.model().is_ready() && name == "get-help";
        let (was_open, was_only_sheet) = (self.is_open, self.is_only_sheet);
        if !is_one || !is_elsewhere {
            // Sheets need the window.
            self.show();
        }
        if is_one && (!self.pages.act(name, seat) || is_elsewhere && !self.pages.is_leaving()) {
            self.show();
        }
        // The page has nothing about people, so whoever has added one goes back to where they were.
        let is_only_sheet = name == "add-person" && (was_only_sheet || !was_open);
        self.is_only_sheet = is_only_sheet && self.pages.is_busy();
    }

    fn open(&mut self, url: &str) {
        let is_plain = matches!(url, "" | "byo-devices:");
        let has_begun = !is_plain && self.pages.open_address(url);
        if !has_begun || !self.pages.is_leaving() {
            self.show();
        }
    }

    /// Whether there is anything left to do
    fn stays(&self) -> bool {
        self.is_open || self.wanted.is_some() || self.pages.is_leaving()
    }

    // -- What people do ---------------------------------------------------------------------------

    fn act(&mut self, name: &str, seat: &str) -> bool {
        match name {
            "close" => self.close(),
            "toolbar" => {
                self.page(|page| page.message("customize", "bar-top", &[val("seat", seat)]));
            }
            "full" => {
                let is_full = self.is_full;
                self.page(|page| page.toggle_full("w", is_full));
            }
            _ => return self.pages.act(name, seat),
        }
        true
    }

    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        match (id, kind) {
            ("main", "activate") => self.show(),
            ("main", "open") => self.open(get(props, "url").unwrap_or_default()),
            ("main", "action") => self.act_first(get(props, "name").unwrap_or_default(), seat),
            ("main", "quit") | ("w", "close") => self.close(),
            ("w", "configure") => {
                self.is_full = get(props, "mode") == Some("fullscreen");
                self.page(|page| page.resize("w", props));
                if device::configured("w", props) {
                    self.draw();
                }
            }
            ("w", "activate") => self.page(|page| page.focus("places", seat)),
            ("body", "resize") => {
                self.width = number(props, "width").unwrap_or(0.0);
                self.draw();
            }
            ("body", "keydown") => return self.key(props, seat),
            ("nav", "navigate") => {
                return self.go_to(get(props, "route").unwrap_or_default());
            }
            ("nav", "back") => self.go_back(),
            ("places", "select") => {
                let at = get(props, "selected").and_then(|s| s.parse::<usize>().ok());
                if let Some(place) = at.and_then(|at| draw::place_at(&self.pages, at)) {
                    self.is_choosing = false;
                    self.pages.show(place);
                }
                self.draw();
            }
            (_, "press" | "activate") => {
                return match id.split_once('-') {
                    Some(("do" | "menu" | "go", name)) => self.act(name, seat),
                    _ => false,
                };
            }
            _ => return false,
        }
        true
    }

    fn route(&self) -> String {
        routes::of([self.pages.place().name()])
    }

    /// Go to a route that anyone can have written. Returns whether there is such a place.
    fn go_to(&mut self, route: &str) -> bool {
        let place = match routes::parts(route).as_deref() {
            Some([]) => Some(Place::This),
            Some([name]) => Place::read(name),
            _ => None,
        };
        let Some(place) = place.filter(|p| draw::has(&self.pages, p)) else {
            return false;
        };
        self.is_choosing = false;
        self.pages.show(place);
        self.draw();
        true
    }

    /// From what a device may do to the device, and from there to the list
    fn go_back(&mut self) {
        self.is_choosing = true;
        self.draw();
    }

    fn key(&mut self, props: &[Prop], seat: &str) -> bool {
        if let Some(name) = byo_kit::menus::pressed(&draw::MENUS, props) {
            return self.act(name, seat);
        }
        let is_back = get(props, "key") == Some("Escape") && self.is_narrow() && !self.is_choosing;
        if is_back {
            self.go_back();
        }
        is_back
    }

    fn command(&mut self, command: &Command) {
        if self.pages.hear(command) {
            return;
        }
        match command {
            Command::Request { kind, seq, .. } => {
                let answer = [val("error", "unhandled")];
                self.out
                    .batch(|em| em.response(kind.as_str(), *seq, &answer));
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let id = id.rsplit(':').next().unwrap_or_default();
                let handled = self.event(kind.as_str(), id, props);
                let answer = [val("handled", handled.to_string())];
                self.out.batch(|em| em.ack(kind.as_str(), *seq, &answer));
            }
            _ => {}
        }
    }

    /// Returns whether to go on.
    fn commands(&mut self, commands: &[Command]) -> bool {
        for command in commands {
            self.command(command);
        }
        if byo_kit::formats::is_new(commands) {
            self.pages.speak();
            if self.is_open {
                let title = [val("title", byo_kit::tr!("Devices"))];
                self.page(|page| page.patch("app-window", "w", &title));
            }
        }
        self.look()
    }

    fn tick(&mut self) -> bool {
        self.pages.tick();
        self.look()
    }

    /// Follow what has changed. Returns whether to go on.
    fn look(&mut self) -> bool {
        // This also reads what has come.
        let mut has_changed = self.pages.has_changed();
        self.begin();
        if self.pages.take_move().is_some() {
            self.is_choosing = false;
            has_changed = true;
        }
        if has_changed {
            self.draw();
        }
        if self.is_open && self.is_only_sheet && !self.pages.is_busy() {
            self.close();
        }
        self.stays()
    }

    /// How long nothing changes by itself
    fn wait(&self) -> Duration {
        match &self.wanted {
            Some((_, until)) => until.saturating_duration_since(Instant::now()),
            None => self.pages.wait().unwrap_or(Duration::from_secs(20)),
        }
    }
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = mpsc::channel();
    let out = SharedOut::new(io::stdout());
    byo_kit::formats::observe(&out);
    let mut app = App::new(out);
    std::thread::spawn(move || byo_kit::input::read(|commands| drop(sender.send(commands))));
    app.start(std::env::args().nth(1));
    loop {
        let input = inputs.recv_timeout(app.wait());
        app.pages.now = byo_devices_pages::now();
        let stays = match input {
            Ok(commands) => app.commands(&commands),
            Err(RecvTimeoutError::Timeout) => app.tick(),
            Err(RecvTimeoutError::Disconnected) => false,
        };
        if !stays {
            break;
        }
    }
}
