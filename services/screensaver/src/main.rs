//! Screen savers, and turning off the display or letting the computer sleep when nobody is there. See `SCREENSAVER.md`.

mod memory;
mod player;
mod power;
mod slides;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant, SystemTime};

use byo::protocol::RequestKind;
use byo::screens::{Screen, Screens};
use byo::{Command, Prop};
use byo_kit::objects::local;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has, number};
use byo_kit::wallpaper::Fit;
use byo_scenes::savers::{self, About};

use player::{Player, Tell, Wish};
use power::{Power, Real};

const SEAT: &str = "compositor:seat";
/// What others send messages to
const ALL: &str = "all";
/// What the lock screen shows
const NOW: &str = "now";
const PREVIEW: &str = "screensaver-view";

/// In front of everything but questions of the system
const ORDER: &str = "1900000000";

/// Settings, by our name, and the domain, key and default of each
const SETTINGS: [(&str, &str, &str, &str); 12] = [
    ("saver", "screensaver", "saver", "aurora"),
    ("after", "screensaver", "after", "5"),
    ("text", "screensaver", "text", ""),
    ("options", "screensaver", "options", ""),
    ("folder", "screensaver", "folder", ""),
    ("display-off", "screensaver", "display-off", "15"),
    ("sleep-power", "screensaver", "sleep-power", "0"),
    ("sleep-battery", "screensaver", "sleep-battery", "20"),
    ("wallpaper", "desktop", "wallpaper", ""),
    ("wallpaper-dark", "desktop", "wallpaper-dark", ""),
    ("fit", "desktop", "fit", "cover"),
    ("color", "desktop", "color", ""),
];

/// How long someone can see the login screen before the saver comes back
const LOCKED_AFTER: Duration = Duration::from_secs(60);
/// Whoever starts it may still have the pointer in the hand.
const CALM: Duration = Duration::from_millis(1200);
/// How long to wait if nobody answers how long it was quiet
const AGAIN: Duration = Duration::from_secs(5);
/// More lines than this are more than we can draw in time.
const LINES: u32 = 1080;
const PREVIEW_LINES: u32 = 360;

enum Input {
    Commands(Vec<Command>),
    /// There is something to see from the player with this number.
    Ready(u64, (u32, u32)),
    End,
}

/// What happens after a while
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Stage {
    Saver,
    Dark,
    Sleep,
}

/// What is on the screen instead of what someone works with
enum Shown {
    Nothing,
    /// The number of the player, the ID of the saver, and how large its pictures are once there are some
    Saver(Player, &'static str, Option<(u32, u32)>),
    /// Only black. Displays are off if they can be.
    Dark,
}

/// A small one, in the settings or wherever someone wants it
struct Preview {
    number: u64,
    saver: String,
    text: String,
    options: String,
    /// So that it looks the same if only an option changes
    seed: u64,
    class: String,
    layout: Vec<Prop>,
    size: (f64, f64),
    scale: f64,
    player: Option<Player>,
    /// The one that is shown already
    shown: Option<Player>,
}

struct Service<P: Power> {
    out: SharedOut,
    power: P,
    inputs: Option<Sender<Input>>,
    settings: BTreeMap<&'static str, String>,
    heard: usize,
    screens: Screens,
    is_light: bool,
    locks: Vec<String>,
    /// Whether each battery is being used
    batteries: BTreeMap<String, bool>,
    /// Wallpapers from the web
    from_web: BTreeMap<String, Vec<Prop>>,
    shown: Shown,
    previews: BTreeMap<String, Preview>,
    next: u64,
    seq: u64,
    /// The requests that we wait for an answer to
    idle: Vec<(u64, Stage)>,
    active: Option<u64>,
    /// When to ask for these, as it isn't possible right now
    ask_at: Option<Instant>,
    watch_at: Option<Instant>,
    told: Vec<(&'static str, Vec<Prop>)>,
}

/// A number that is another one each time
fn seed() -> u64 {
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    now.map_or(1, |now| now.as_micros() as u64)
}

/// The one with this name, or any that has something to see
fn choose(name: &str, seed: u64) -> &'static About {
    savers::find(name).unwrap_or_else(|| {
        // Some need to be told what to show.
        let is_plain = |a: &&About| matches!(a.id, "black" | "message");
        let all: Vec<_> = savers::all().filter(|a| !is_plain(a)).collect();
        all[(seed as usize / 7) % all.len()]
    })
}

/// How long a setting is, in minutes. `None` is never.
fn minutes(text: &str) -> Option<Duration> {
    let minutes = text.trim().parse::<f64>().ok().filter(|m| *m > 0.0)?;
    Some(Duration::from_secs_f64((minutes * 60.0).clamp(5.0, 1e7)))
}

/// Where a picture has to be, and how large, so that it fills an area
fn cover(picture: (u32, u32), (width, height): (f64, f64)) -> [Prop; 4] {
    let shape = f64::from(picture.0) / f64::from(picture.1.max(1));
    let (w, h) = match width >= height * shape {
        true => (width, width / shape),
        false => (height * shape, height),
    };
    let of = |name, value: f64| val(name, format!("{value:.1}"));
    [
        of("left", (width - w) / 2.0),
        of("top", (height - h) / 2.0),
        of("width", w),
        of("height", h),
    ]
}

fn pixels(screen: &Screen) -> (u32, u32) {
    let (w, h) = match screen.pixels {
        (w, h) if w > 0.0 && h > 0.0 => (w, h),
        _ => {
            let place = &screen.place;
            (place.width * screen.scale, place.height * screen.scale)
        }
    };
    ((w as u32).max(1), (h as u32).max(1))
}

impl<P: Power> Service<P> {
    fn new(out: SharedOut, power: P) -> Self {
        Self {
            out,
            power,
            inputs: None,
            settings: SETTINGS.iter().map(|s| (s.0, s.3.to_owned())).collect(),
            heard: 0,
            screens: Screens::default(),
            is_light: false,
            locks: Vec::new(),
            batteries: BTreeMap::new(),
            from_web: BTreeMap::new(),
            shown: Shown::Nothing,
            previews: BTreeMap::new(),
            next: 1,
            seq: 0,
            idle: Vec::new(),
            active: None,
            ask_at: None,
            watch_at: None,
            told: Vec::new(),
        }
    }

    fn start(&mut self) {
        self.out.batch(|em| {
            em.claim(PREVIEW)?;
            em.observe_many(&["screen", "appearance", "wallpaper", "lock", "battery"])?;
            SETTINGS.iter().try_for_each(|(id, domain, key, default)| {
                let props = [
                    val("domain", *domain),
                    val("key", *key),
                    val("default", *default),
                ];
                em.upsert("setting", id, &props)
            })
        });
        self.say();
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    // When nobody is there

    fn is_locked(&self) -> bool {
        !self.locks.is_empty()
    }

    fn is_on_battery(&self) -> bool {
        self.batteries.values().any(|is_used| *is_used)
    }

    /// How long it has to be quiet for each of these
    fn stages(&self) -> Vec<(Stage, Duration)> {
        let of = |name: &str| minutes(&self.settings[name]);
        let sleep = match self.is_on_battery() {
            true => "sleep-battery",
            false => "sleep-power",
        };
        let saver = of("after").map(|after| match self.is_locked() {
            true => after.min(LOCKED_AFTER),
            false => after,
        });
        let all = [
            (Stage::Saver, saver),
            (Stage::Dark, of("display-off")),
            (Stage::Sleep, of(sleep)),
        ];
        all.into_iter()
            .filter_map(|(stage, after)| Some((stage, after?)))
            .collect()
    }

    fn ask(&mut self, kind: &str, props: &[Prop]) -> u64 {
        self.seq += 1;
        let seq = self.seq;
        self.out.batch(|em| em.request(kind, seq, SEAT, props));
        seq
    }

    /// Begin again to wait until nobody is there. The compositor counts from now on.
    fn wait(&mut self) {
        // Without the settings, all would be for something else.
        if self.heard < SETTINGS.len() {
            return;
        }
        self.ask_at = None;
        self.idle.clear();
        for (stage, after) in self.stages() {
            let after = [val("after", after.as_millis().to_string())];
            let seq = self.ask("idle", &after);
            self.idle.push((seq, stage));
        }
    }

    /// It was locked, perhaps because nobody is there. What is waited for already goes on, as it could be due right now.
    fn wait_sooner(&mut self) {
        let saver = self.stages().into_iter().find(|(s, _)| *s == Stage::Saver);
        if let Some((stage, after)) = saver.filter(|_| self.heard >= SETTINGS.len()) {
            let seq = self.ask("idle", &[val("after", after.as_millis().to_string())]);
            self.idle.push((seq, stage));
        }
    }

    fn reached(&mut self, stage: Stage) {
        match stage {
            Stage::Saver if matches!(self.shown, Shown::Nothing) => self.begin(None),
            Stage::Saver => {}
            Stage::Dark => self.darken(),
            Stage::Sleep => self.power.sleep(),
        }
        self.watch();
    }

    /// Hear when someone is back.
    fn watch(&mut self) {
        self.watch_at = None;
        if self.active.is_none() {
            self.active = Some(self.ask("active", &[]));
        }
    }

    fn is_back(&mut self) {
        if matches!(self.shown, Shown::Dark) {
            self.power.display(true);
        }
        self.shown = Shown::Nothing;
        self.cover_up();
        self.wait();
    }

    /// Show a saver: that of the settings, or another one.
    fn begin(&mut self, name: Option<&str>) {
        let Some(main) = self.screens.main() else {
            return;
        };
        let seed = seed();
        let about = choose(name.unwrap_or(&self.settings["saver"]), seed);
        let options = savers::of_saver(&self.settings["options"], about.id);
        let wish = Wish {
            options,
            ..self.wish(about, pixels(main), seed, &self.settings["text"])
        };
        let player = self.play(wish);
        if matches!(self.shown, Shown::Dark) {
            self.power.display(true);
        }
        self.shown = Shown::Saver(player, about.id, None);
        self.say();
    }

    fn darken(&mut self) {
        if matches!(self.shown, Shown::Dark) {
            return;
        }
        self.shown = Shown::Dark;
        self.cover_up();
        self.power.display(false);
    }

    fn wish(&self, about: &'static About, size: (u32, u32), seed: u64, text: &str) -> Wish {
        Wish {
            about,
            size,
            lines: LINES,
            seed,
            text: text.to_owned(),
            options: String::new(),
            wall: self.wall(),
            is_light: self.is_light,
            folder: self.folder(),
            is_calm: self.is_on_battery(),
        }
    }

    fn play(&mut self, wish: Wish) -> Player {
        let number = self.next;
        self.next += 1;
        let inputs = self.inputs.clone();
        Player::start(number, wish, self.out.clone(), move |size| {
            if let Some(inputs) = inputs {
                let _ = inputs.send(Input::Ready(number, size));
            }
        })
    }

    /// The folder that someone has chosen, or the one for pictures
    fn folder(&self) -> PathBuf {
        let own = &self.settings["folder"];
        if let Some(rest) = own.strip_prefix("~/") {
            return byo_kit::folders::home().join(rest);
        }
        if !own.is_empty() {
            return own.into();
        }
        let mut all = byo_kit::folders::special().into_iter();
        let found = all.find(|(_, role)| *role == "pictures");
        found.map_or_else(
            || byo_kit::folders::home().join("Pictures"),
            |(path, _)| path,
        )
    }

    /// What is on the desktop, as `byo-desktop` shows it
    fn wall(&self) -> Option<(PathBuf, Fit)> {
        if let Some(picture) = self.from_web.values().next() {
            let fit = Fit::parse(get(picture, "fit").unwrap_or_default());
            return Some((get(picture, "path")?.into(), fit));
        }
        let set = |name: &str| Some(&*self.settings[name]).filter(|v| !v.is_empty());
        let dark = set("wallpaper-dark").filter(|_| !self.is_light);
        let path = dark.or(set("wallpaper"))?;
        let path = match path.strip_prefix("~/") {
            Some(rest) => byo_kit::folders::home().join(rest),
            None => path.into(),
        };
        Some((path, Fit::parse(&self.settings["fit"])))
    }

    // What one sees

    /// Hide everything on all screens. While the screen is locked, `byo-lock` shows it instead.
    fn cover_up(&mut self) {
        self.say();
        let screens: Vec<_> = self.screens.iter().filter(|s| s.of.is_none()).collect();
        let picture = match &self.shown {
            Shown::Saver(player, _, Some(size)) => Some((player.number, *size)),
            Shown::Dark => None,
            // There is nothing to see yet, or any more.
            _ => {
                self.page(|page| {
                    for screen in &screens {
                        page.remove("view", &format!("cover-{}", screen.key()));
                    }
                });
                return;
            }
        };
        if self.is_locked() {
            return;
        }
        let main = self.screens.main().map(|s| s.key().to_owned());
        self.page(|page| {
            for screen in &screens {
                let id = format!("cover-{}", screen.key());
                let is_main = Some(screen.key()) == main.as_deref();
                let class = "absolute left-0 top-0 w-full h-full bg-black overflow-clip cursor-none \
                             transition-opacity duration-500";
                let mut props = vec![
                    val("class", class),
                    val("enter", "opacity-0"),
                    val("screen", screen.id.clone()),
                    val("order", ORDER),
                    val("events", "pointerdown,keydown,scroll"),
                ];
                if is_main {
                    // What someone types now isn't for the app below.
                    props.extend([flag("focusable"), flag("focus-over")]);
                }
                page.put_with("view", &id, &props, |page| {
                    if let Some((number, size)) = picture {
                        let place = &screen.place;
                        let mut props = vec![
                            val("class", "absolute pointer-events-none cursor-none"),
                            val("background-image", buffer(number)),
                        ];
                        props.extend(cover(size, (place.width, place.height)));
                        page.put("view", &format!("{id}-picture"), &props);
                    }
                });
                if is_main {
                    page.focus(&id, SEAT);
                }
            }
        });
    }

    /// Tell others what there is now.
    fn say(&mut self) {
        let (state, saver) = match &self.shown {
            Shown::Nothing => ("off", None),
            Shown::Saver(_, id, _) => ("on", Some(*id)),
            Shown::Dark => ("dark", None),
        };
        let mut all = vec![val("state", state)];
        all.extend(saver.map(|id| val("saver", id)));
        let mut new = vec![("screensavers", all)];
        if let Shown::Saver(player, _, Some((width, height))) = &self.shown {
            let now = vec![
                val("buffer", player::buffer(player.number)),
                val("width", width.to_string()),
                val("height", height.to_string()),
            ];
            new.push(("screensaver", now));
        }
        if new == self.told {
            return;
        }
        self.out.batch(|em| {
            for (kind, props) in &new {
                let id = if *kind == "screensavers" { ALL } else { NOW };
                em.upsert(kind, id, props)?;
            }
            if new.len() == 1 && self.told.len() > 1 {
                em.destroy("screensaver", NOW)?;
            }
            Ok(())
        });
        self.told = new;
    }

    /// Say to the player where its pictures can be seen.
    fn tell_view(&self) {
        let Shown::Saver(player, _, Some(_)) = &self.shown else {
            return;
        };
        // What `byo-lock` shows is in front of ours then, which would never get an answer.
        let main = self.screens.main().filter(|_| !self.is_locked());
        let view = main.map(|s| format!("cover-{}-picture", s.key()));
        player.tell(Tell::View(view));
    }

    fn ready(&mut self, number: u64, size: (u32, u32)) {
        if let Shown::Saver(player, _, shown) = &mut self.shown
            && player.number == number
        {
            *shown = Some(size);
            self.cover_up();
            return self.tell_view();
        }
        let mut all = self.previews.values_mut();
        let found = all.find(|p| p.player.as_ref().is_some_and(|p| p.number == number));
        if let Some(preview) = found {
            let view = format!("preview-{}-picture", preview.number);
            let props = [val("background-image", buffer(number))];
            preview.shown = preview.player.take();
            if let Some(player) = &preview.shown {
                player.tell(Tell::View(Some(view.clone())));
            }
            self.page(|page| page.patch("view", &view, &props));
        }
    }

    // Previews

    fn expand(&mut self, seq: u64, id: String, props: &[Prop]) {
        let of = |name: &str| get(props, name).unwrap_or_default().to_owned();
        let old = self.previews.remove(&id);
        let (saver, text, options) = (of("saver"), of("text"), of("options"));
        let is_same = old
            .as_ref()
            .is_some_and(|o| (&o.saver, &o.text, &o.options) == (&saver, &text, &options));
        let layout = ["width", "height", "order"];
        let layout = props.iter().filter(|p| layout.contains(&p.key()));
        let mut preview = match old {
            Some(old) => Preview { ..old },
            None => {
                self.next += 1;
                Preview {
                    number: self.next - 1,
                    saver: String::new(),
                    text: String::new(),
                    options: String::new(),
                    seed: seed(),
                    class: String::new(),
                    layout: Vec::new(),
                    size: (0.0, 0.0),
                    scale: 1.0,
                    player: None,
                    shown: None,
                }
            }
        };
        if preview.saver != saver {
            preview.seed = seed();
        }
        (preview.saver, preview.text, preview.options) = (saver, text, options);
        (preview.class, preview.layout) = (of("class"), layout.cloned().collect());
        let mut page = Page::new(());
        let root = format!("preview-{}", preview.number);
        let mut props = vec![
            val(
                "class",
                format!("relative overflow-clip bg-black {}", preview.class),
            ),
            val("events", "resize"),
        ];
        props.extend(preview.layout.iter().cloned());
        page.put_with("view", &root, &props, |page| {
            let mut props = vec![val(
                "class",
                "absolute left-0 top-0 w-full h-full rounded-[inherit] pointer-events-none",
            )];
            props.extend(
                preview
                    .shown
                    .iter()
                    .map(|p| val("background-image", buffer(p.number))),
            );
            page.put("view", &format!("{root}-picture"), &props);
        });
        self.out
            .batch(|em| em.expanded_with(seq, |em| em.raw(&page.commands)));
        self.previews.insert(id.clone(), preview);
        if !is_same {
            self.draw_preview(&id);
        }
    }

    fn draw_preview(&mut self, id: &str) {
        let Some(preview) = self.previews.get(id).filter(|p| p.size.0 >= 1.0) else {
            return;
        };
        let size = (
            preview.size.0 * preview.scale,
            preview.size.1 * preview.scale,
        );
        let seed = preview.seed;
        let about = choose(&preview.saver, seed);
        let wish = Wish {
            options: preview.options.clone(),
            lines: PREVIEW_LINES,
            ..self.wish(about, (size.0 as u32, size.1 as u32), seed, &preview.text)
        };
        let player = self.play(wish);
        if let Some(preview) = self.previews.get_mut(id) {
            preview.player = Some(player);
        }
    }

    // Input

    fn player(&self, number: u64) -> Option<&Player> {
        let now = match &self.shown {
            Shown::Saver(player, ..) => Some(player),
            _ => None,
        };
        let previews = self.previews.values();
        let previews = previews.flat_map(|p| p.player.iter().chain(&p.shown));
        now.into_iter().chain(previews).find(|p| p.number == number)
    }

    fn command(&mut self, command: Command) {
        if self.screens.apply(&command) {
            if matches!(self.shown, Shown::Saver(_, _, Some(_)) | Shown::Dark) {
                self.cover_up();
            }
            return;
        }
        match command {
            Command::Request {
                kind: RequestKind::Expand,
                seq,
                targets,
                props,
            } => {
                let id = targets.first().map(|t| t.to_string()).unwrap_or_default();
                self.expand(seq, id, &props);
            }
            Command::Request { kind, seq, .. } => {
                let error = [val("error", "unhandled")];
                self.out.batch(|em| em.response(kind.as_str(), seq, &error));
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                self.event(kind.as_str(), local(&id), &props);
                let handled = [val("handled", "true")];
                self.out.batch(|em| em.ack(kind.as_str(), seq, &handled));
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } => match kind.as_str() {
                "release" => {
                    let frame = number(&props, "frame").unwrap_or(0.0) as u64;
                    let of = local(&target).strip_prefix("pixels-");
                    let player = of.and_then(|n| self.player(n.parse().ok()?));
                    if let Some(error) = get(&props, "error") {
                        tracing::warn!("the compositor can't show a picture: {error}");
                    }
                    if let Some(player) = player {
                        player.tell(Tell::Release(frame));
                    }
                }
                "start" => {
                    match has(&props, "dark") {
                        true => self.darken(),
                        false => self.begin(get(&props, "saver")),
                    }
                    self.watch_at = Some(Instant::now() + CALM);
                }
                "stop" => {
                    self.active = None;
                    self.is_back();
                }
                _ => {}
            },
            Command::Response {
                kind, seq, props, ..
            } => {
                let is_right = !has(&props, "error");
                match kind.as_str() {
                    "frame" => {
                        if let Some(player) = self.player(player::of_frame(seq)) {
                            player.tell(Tell::Frame(is_right));
                        }
                    }
                    "idle" => {
                        let at = self.idle.iter().position(|(s, _)| *s == seq);
                        let Some((_, stage)) = at.map(|at| self.idle.remove(at)) else {
                            return;
                        };
                        match is_right {
                            true => self.reached(stage),
                            // There is no compositor right now.
                            false => self.ask_at = Some(Instant::now() + AGAIN),
                        }
                    }
                    "active" if self.active == Some(seq) => {
                        self.active = None;
                        match is_right {
                            true => self.is_back(),
                            false => self.watch_at = Some(Instant::now() + AGAIN),
                        }
                    }
                    _ => {}
                }
            }
            Command::Upsert { kind, id, props } | Command::Patch { kind, id, props } => {
                self.object(&kind, &id, props);
            }
            Command::Destroy { kind, id } => match &*kind {
                "lock" => {
                    self.locks.retain(|l| *l != *id);
                    self.lock_changed();
                }
                "battery" => {
                    self.batteries.remove(&*id);
                    self.stages_changed();
                }
                "wallpaper" => drop(self.from_web.remove(&*id)),
                PREVIEW => drop(self.previews.remove(&*id)),
                _ => {}
            },
            _ => {}
        }
    }

    fn object(&mut self, kind: &str, id: &str, props: Vec<Prop>) {
        match kind {
            "appearance" => {
                if let Some(scheme) = get(&props, "color-scheme") {
                    self.is_light = scheme == "light";
                }
            }
            "lock" if !self.locks.iter().any(|l| l == id) => {
                self.locks.push(id.to_owned());
                self.lock_changed();
            }
            "battery" => {
                if let Some(state) = get(&props, "state") {
                    let is_used = state == "discharging";
                    if self.batteries.insert(id.to_owned(), is_used) != Some(is_used) {
                        self.stages_changed();
                    }
                }
            }
            "wallpaper" => drop(self.from_web.insert(id.to_owned(), props)),
            _ => {}
        }
    }

    fn lock_changed(&mut self) {
        // Someone has to see where to type, unless nobody is there.
        if matches!(self.shown, Shown::Nothing) {
            return match self.is_locked() {
                true => self.wait_sooner(),
                false => self.wait(),
            };
        }
        match self.is_locked() {
            true => self.tell_view(),
            false => {
                self.active = None;
                self.is_back();
            }
        }
    }

    fn stages_changed(&mut self) {
        if matches!(self.shown, Shown::Nothing) {
            self.wait();
        }
    }

    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) {
        match kind {
            "change" => {
                let Some((id, ..)) = SETTINGS.iter().find(|s| s.0 == id) else {
                    return;
                };
                let value = get(props, "value").unwrap_or_default().to_owned();
                let is_new = self.settings.insert(id, value.clone()) != Some(value);
                self.heard += 1;
                let is_first = self.heard == SETTINGS.len();
                let is_time = matches!(
                    *id,
                    "after" | "display-off" | "sleep-power" | "sleep-battery"
                );
                if is_first || (is_new && is_time) {
                    self.stages_changed();
                }
            }
            "resize" => {
                let number_of = id.strip_prefix("preview-").and_then(|n| n.parse().ok());
                let side = |name| number(props, name).unwrap_or(0.0);
                let (size, scale) = ((side("width"), side("height")), number(props, "scale"));
                let mut all = self.previews.iter_mut();
                let found = all.find(|(_, p)| Some(p.number) == number_of);
                let Some((id, preview)) = found.filter(|(_, p)| p.size != size) else {
                    return;
                };
                (preview.size, preview.scale) = (size, scale.unwrap_or(1.0));
                let id = id.clone();
                self.draw_preview(&id);
            }
            _ => {}
        }
    }

    /// Do what it is time for. Returns how long there is nothing to do.
    fn tick(&mut self, now: Instant) -> Duration {
        if self.ask_at.is_some_and(|at| at <= now) {
            self.wait();
        }
        if self.watch_at.is_some_and(|at| at <= now) {
            self.watch();
        }
        let next = self.ask_at.into_iter().chain(self.watch_at).min();
        next.map_or(Duration::from_secs(3600), |at| {
            at.saturating_duration_since(now)
        })
    }
}

fn buffer(number: u64) -> String {
    format!("$buf({})", player::buffer(number))
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = mpsc::channel();
    let mut service = Service::new(SharedOut::new(io::stdout()), Real);
    service.inputs = Some(sender.clone());
    service.start();
    std::thread::spawn(move || {
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
        let _ = sender.send(Input::End);
    });
    loop {
        let wait = service.tick(Instant::now());
        match inputs.recv_timeout(wait) {
            Ok(Input::Commands(commands)) => {
                commands.into_iter().for_each(|c| service.command(c));
            }
            Ok(Input::Ready(number, size)) => service.ready(number, size),
            Ok(Input::End) | Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}
