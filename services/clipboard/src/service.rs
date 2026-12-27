//! What was copied before: what is kept of it, the panel that shows it, and what the app
//! `byo-clipboard-history` gets to know. See `CLIPBOARD_HISTORY.md`.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use byo::memory::{self, Stash};
use byo::mime::TEXT;
use byo::tree::ObjectTree;
use byo::{Command, Prop};
use byo_clipboard::keys;
use byo_clipboard::look::PICTURE;
use byo_clipboard::row::{Kind, Row};
use byo_clipboard::settings::{self, KEYS, Settings};
use byo_kit::icons::{self, Picture};
use byo_kit::keys::KeyStyle;
use byo_kit::objects::text;
use byo_kit::out::{Image, SharedOut, flag, val};
use byo_kit::page::{Page, flag_if};
use byo_kit::props::{get, has, number};
use byo_kit::{apps, bar, mac_keys};

use crate::history::{Entry, Form, History, Source, is_secret, wanted};
use crate::keeper::{Keeper, MAX_INLINE, SMALL, prop, types_of};
use crate::picker::{Anchor, Picker, SCREENFUL};
use crate::store;

/// The object that others ask
const HISTORY: &str = "history";
const KIND: &str = "clipboard-history";

const APP: &str = "apps:byo-clipboard-history";

/// In front of windows and panels, but behind menus and the candidates of input methods, as the characters are
const ORDER: &str = "890000";

/// Numbers of our own requests start here. Those of the keeper are smaller.
const REQUESTS: u64 = 1 << 32;

/// How long someone can take to say what they have copied
const SLOW: Duration = Duration::from_secs(10);

/// How long to wait for the settings. Without anyone who has them, there are the usual ones.
const UNKNOWN: Duration = Duration::from_secs(3);

/// The focus has to be back where it was before something is pasted there.
const PAUSE: Duration = Duration::from_millis(80);

/// For how long a file stays open that someone was told about
const LENT: Duration = Duration::from_secs(10);

pub enum Input {
    Commands(Vec<Command>),
    /// The orchestrator has gone.
    Gone,
    /// A small picture of the entry with this ID, and how large it really is
    Small(u64, Option<Picture>, (u32, u32)),
}

/// Something that was copied, of which not everything has arrived yet
struct Capture {
    clipboard: String,
    source: Source,
    waiting: HashMap<u64, (String, bool)>,
    forms: Vec<Form>,
    until: Instant,
}

/// What an answer is for: the picker with this number
enum Asked {
    Context(u64),
    Caret(u64),
}

pub struct Service {
    out: SharedOut,
    client: String,
    folder: PathBuf,
    pictures: Sender<(u64, Vec<u8>)>,
    keeper: Keeper,
    /// Apps and windows
    tree: ObjectTree,
    settings: Settings,
    /// Which settings are known
    told: HashSet<String>,
    started: Instant,
    /// What is on the disk is here.
    is_loaded: bool,
    history: History,
    version: u64,
    captures: Vec<Capture>,
    style: KeyStyle,
    pickers: Vec<Picker>,
    asked: HashMap<u64, Asked>,
    next: u64,
    sequences: u64,
    images: HashMap<u64, Image>,
    sign: Option<Image>,
    has_tray: bool,
    /// What the icon says about that, so that the panel can show it differently, or not at all
    is_tray_empty: bool,
    has_menu: bool,
    /// The seats that something is to be pasted for, and those that have a keyboard here
    pasting: Vec<(Instant, String)>,
    keyboards: Vec<String>,
    lent: Vec<(Instant, File)>,
    screen: (f64, f64),
    now: Instant,
    /// In seconds since 1970
    clock: i64,
}

fn local(id: &str) -> &str {
    id.split_once(':').map_or(id, |(_, local)| local)
}

/// Makes small pictures of large ones, one after the other, without anyone waiting for it.
pub fn pictures(done: Sender<Input>) -> Sender<(u64, Vec<u8>)> {
    let (sender, all) = channel::<(u64, Vec<u8>)>();
    std::thread::spawn(move || {
        for (id, data) in all {
            let sides = icons::dimensions(&data).unwrap_or_default();
            let small = icons::decode(&data, PICTURE);
            if done.send(Input::Small(id, small, sides)).is_err() {
                break;
            }
        }
    });
    sender
}

impl Service {
    pub fn new(
        out: SharedOut,
        client: String,
        folder: PathBuf,
        pictures: Sender<(u64, Vec<u8>)>,
    ) -> Self {
        Self {
            keeper: Keeper::new(out.clone(), client.clone()),
            out,
            client,
            folder,
            pictures,
            tree: ObjectTree::new(),
            settings: Settings::default(),
            told: HashSet::new(),
            started: Instant::now(),
            is_loaded: false,
            history: History::default(),
            version: 0,
            captures: Vec::new(),
            style: KeyStyle::default(),
            pickers: Vec::new(),
            asked: HashMap::new(),
            next: 0,
            sequences: REQUESTS,
            images: HashMap::new(),
            sign: None,
            has_tray: false,
            is_tray_empty: false,
            has_menu: false,
            pasting: Vec::new(),
            keyboards: Vec::new(),
            lent: Vec::new(),
            screen: (1280.0, 800.0),
            now: Instant::now(),
            clock: 0,
        }
    }

    pub fn set_time(&mut self, now: Instant, clock: i64) {
        (self.now, self.clock) = (now, clock);
    }

    pub fn start(&self) {
        self.out.batch(|em| {
            em.observe_many(&[
                "clipboard",
                "clipboard-item",
                "process",
                "key-bindings",
                "application",
                "window-info",
            ])?;
            settings::wishes().try_for_each(|(id, props)| em.upsert("setting", &id, &props))
        });
        let all = "absolute left-0 top-0 w-full h-full pointer-events-none";
        self.page(|page| {
            page.put(KIND, HISTORY, &[val("version", "0")]);
            // Only there to know how large the screen is
            let screen = [
                val("order", "-1000"),
                val("class", all),
                val("events", "resize"),
            ];
            page.put("view", "screen", &screen);
            page.put("view", "all", &[val("order", ORDER), val("class", all)]);
        });
        self.put_shortcut();
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        let mut page = Page::new(());
        f(&mut page);
        page.send(&self.out);
    }

    fn put_shortcut(&self) {
        let mut props = vec![val("keys", keys::open(&self.settings.shortcut, self.style))];
        flag_if(&mut props, "disabled", !self.settings.has_history);
        self.page(|page| page.put("shortcut", "open", &props));
    }

    fn ask(&mut self, kind: &str, target: &str, props: &[Prop]) -> u64 {
        self.sequences += 1;
        let seq = self.sequences;
        self.out.batch(|em| em.request(kind, seq, target, props));
        seq
    }

    // -- What is kept ---------------------------------------------------------

    /// The settings are known, or nobody has them.
    fn knows(&self) -> bool {
        self.told.len() == KEYS.len() || self.now.duration_since(self.started) > UNKNOWN
    }

    /// The app that something is from: that which has copied it, or that of the active window, as some programs
    /// do this for others. Also its `app-id`.
    fn source(&self, owner: &str) -> (Source, String) {
        let apps = self.tree.objects_of_type("application");
        let own = owner.strip_prefix("app-");
        let own = own.and_then(|name| {
            // A second process has a number at the end.
            let short = name.trim_end_matches(|c: char| c.is_ascii_digit());
            let short = short.strip_suffix('-').unwrap_or(name);
            let find = |name: &str| apps.iter().find(|a| local(&a.id) == name).copied();
            find(name).or_else(|| find(short))
        });
        let window = bar::window(&self.tree);
        let app = own.or_else(|| apps::find(apps.iter().copied(), window?));
        let app_id = match (own, window) {
            (Some(own), _) => text(own, "app-id"),
            (None, Some(window)) => text(window, "app-id"),
            (None, None) => "",
        };
        let last = app_id.rsplit('.').next().unwrap_or_default();
        let source = Source {
            app: app.map_or(last, |a| text(a, "name")).to_owned(),
            icon: app.map(|a| a.id.clone()).unwrap_or_default(),
        };
        (source, app_id.to_owned())
    }

    /// Someone has copied something.
    fn copied(&mut self, id: &str, props: &[Prop]) {
        let owner = id.split_once(':').map_or("", |(owner, _)| owner);
        if owner == self.client || has(props, "primary") {
            return;
        }
        let types = types_of(props);
        let is_secret = has(props, "secret") || is_secret(&types) || owner == "passwords";
        if is_secret || !self.knows() || !self.settings.is_on() {
            return;
        }
        // The compositor has what was copied outside, which the active window has nothing to do with.
        let outside = get(props, "from").filter(|_| !owner.starts_with("app-"));
        let (source, app_id) = match outside {
            Some(name) => {
                let app = name.to_owned();
                let icon = String::new();
                (Source { app, icon }, String::new())
            }
            None => self.source(owner),
        };
        if self.settings.ignores(&app_id) || self.settings.ignores(owner) {
            return;
        }
        let mut waiting = HashMap::new();
        for kind in wanted(&types, self.settings.has_pictures) {
            let seq = self.ask("paste", id, &[val("type", &*kind)]);
            waiting.insert(seq, (kind, false));
        }
        self.captures.push(Capture {
            clipboard: id.to_owned(),
            source,
            waiting,
            forms: Vec::new(),
            until: self.now + SLOW,
        });
    }

    /// An answer to `?paste`. Returns whether it was for us.
    fn pasted(&mut self, seq: u64, props: &[Prop]) -> bool {
        let is_it = |c: &Capture| c.waiting.contains_key(&seq);
        let Some(at) = self.captures.iter().position(is_it) else {
            return false;
        };
        let capture = &mut self.captures[at];
        let (kind, is_inline) = capture.waiting.remove(&seq).expect("it was found");
        let most = u64::from(self.settings.largest) * 1_000_000;
        let data = match (
            prop(props, "path"),
            prop(props, "text"),
            prop(props, "data"),
        ) {
            (Some(path), ..) => match memory::open(path) {
                Ok(_) => memory::read(path, most).ok(),
                // It is on another machine.
                Err(_) if !is_inline => {
                    let target = capture.clipboard.clone();
                    let wish = [val("type", &*kind), flag("inline")];
                    let seq = self.ask("paste", &target, &wish);
                    self.captures[at].waiting.insert(seq, (kind, true));
                    return true;
                }
                Err(_) => None,
            },
            (_, Some(text), _) => Some(text.as_bytes().to_owned()),
            (.., Some(data)) => BASE64.decode(data).ok(),
            _ => None,
        };
        let data = data.filter(|d| d.len() as u64 <= most);
        let capture = &mut self.captures[at];
        capture.forms.extend(data.map(|data| Form { kind, data }));
        if capture.waiting.is_empty() {
            self.finish(at);
        }
        true
    }

    fn finish(&mut self, at: usize) {
        let capture = self.captures.remove(at);
        // Someone may have changed their mind meanwhile.
        if !self.settings.is_on() {
            return;
        }
        if let Some(entry) = Entry::new(capture.forms, capture.source, self.clock) {
            let id = self.add(entry);
            self.save(id);
            self.changed();
        }
    }

    fn add(&mut self, entry: Entry) -> u64 {
        let id = self.history.add(entry);
        let entry = self.history.get(id).filter(|e| e.small.is_none());
        if let Some(picture) = entry.and_then(|e| e.picture()).map(|f| f.data.clone()) {
            // Without the thread, there are just no pictures.
            let _ = self.pictures.send((id, picture));
        }
        id
    }

    fn save(&self, id: u64) {
        let entry = self.history.get(id).filter(|_| self.is_loaded);
        if let Some(entry) = entry
            && let Err(e) = store::save(&self.folder, entry)
        {
            tracing::warn!("can't save what was copied: {e}");
        }
    }

    /// Something in the history is different, or what it is called.
    fn changed(&mut self) {
        let gone = self.history.limit(&self.settings, self.clock);
        self.forget(&gone);
        self.version += 1;
        let mut props = vec![
            val("version", self.version.to_string()),
            val("count", self.history.count().to_string()),
        ];
        flag_if(&mut props, "paused", self.settings.is_paused);
        flag_if(&mut props, "off", !self.settings.has_history);
        self.page(|page| page.put(KIND, HISTORY, &props));
        if self.has_tray && self.is_tray_empty != (self.history.count() == 0) {
            self.draw_tray();
        }
        self.refresh();
    }

    /// These aren't in the history any more.
    fn forget(&mut self, gone: &[u64]) {
        for id in gone {
            if let Some(image) = self.images.remove(id) {
                self.out.lock().forget(image);
            }
            if self.is_loaded {
                store::remove(&self.folder, *id);
            }
        }
    }

    fn remove(&mut self, id: u64) {
        if self.history.remove(id) {
            self.forget(&[id]);
            self.changed();
        }
    }

    fn clear(&mut self, with_pinned: bool) {
        let gone = self.history.clear(with_pinned);
        self.forget(&gone);
        self.captures.clear();
        self.changed();
    }

    fn pin(&mut self, id: u64, is_pinned: bool) {
        if let Some(entry) = self.history.get_mut(id) {
            entry.is_pinned = is_pinned;
            self.save(id);
            self.changed();
        }
    }

    // -- Settings -------------------------------------------------------------

    fn set(&mut self, key: &str, value: &str) {
        let old = self.settings.clone();
        self.settings.set(key, value);
        self.told.insert(key.to_owned());
        match key {
            "save" if !self.settings.is_saved => {
                self.is_loaded = false;
                store::clear(&self.folder);
            }
            "history" if !self.settings.has_history => {
                let numbers: Vec<_> = self.pickers.iter().map(|p| p.number).collect();
                numbers.into_iter().for_each(|n| self.close(n));
                self.clear(true);
                store::clear(&self.folder);
            }
            _ if old != self.settings => self.changed(),
            _ => {}
        }
        // With all limits known, or it could be more than there may be.
        if self.told.len() == KEYS.len() && self.settings.is_saved && !self.is_loaded {
            self.load();
        }
        if ["history", "shortcut"].contains(&key) {
            self.put_shortcut();
        }
        self.draw_tray();
    }

    fn load(&mut self) {
        self.is_loaded = true;
        for entry in store::load(&self.folder) {
            self.add(entry);
        }
        self.changed();
        let all: Vec<_> = self.history.all().map(|e| e.id).collect();
        all.iter().for_each(|id| self.save(*id));
        // Two of them can be one now.
        store::keep(&self.folder, &all);
    }

    /// Someone has changed a setting here. Nobody tells us about our own change.
    fn choose_setting(&mut self, key: &str, value: &str) {
        self.page(|page| page.message("set", &format!("set-{key}"), &[val("value", value)]));
        self.set(key, value);
    }

    // -- The menu bar ---------------------------------------------------------

    fn draw_tray(&mut self) {
        // It would be there for a moment otherwise, even without a history. Whether someone wants to see the icon is up
        // to the panel.
        let is_wanted = self.settings.has_history && self.knows();
        if !is_wanted {
            if std::mem::take(&mut self.has_tray) {
                self.has_menu = false;
                self.page(|page| page.remove("tray-item", "tray"));
            }
            return;
        }
        if self.sign.is_none()
            && let Some(picture) = icons::by_name("sf:doc.on.clipboard", 40)
        {
            self.sign = Some(self.out.lock().upload(&picture));
        }
        let tooltip = match self.settings.is_paused {
            true => "Clipboard: nothing is kept now",
            false => "What was copied",
        };
        let mut props = vec![
            val("app-id", "org.byo.Clipboard"),
            val("title", "Clipboard"),
            val("status", "active"),
            val("tooltip", tooltip),
            flag("has-menu"),
        ];
        props.extend(self.sign.as_ref().map(|s| s.prop("icon")));
        self.is_tray_empty = self.history.count() == 0;
        let is_new = !std::mem::replace(&mut self.has_tray, true);
        match self.is_tray_empty {
            true => props.push(flag("empty")),
            false if is_new => {}
            false => props.push(Prop::remove("empty")),
        }
        self.page(|page| match is_new {
            true => page.put("tray-item", "tray", &props),
            false => page.patch("tray-item", "tray", &props),
        });
    }

    fn open_menu(&mut self) {
        let keys = keys::open(&self.settings.shortcut, self.style);
        let keys = keys.split(' ').next().unwrap_or_default();
        // Menus say Ctrl for the Command key.
        let keys = match self.style {
            KeyStyle::Mac => keys.replace("Ctrl+", "Control+").replace("Meta+", "Ctrl+"),
            KeyStyle::Pc => keys.to_owned(),
        };
        let is_paused = self.settings.is_paused;
        let items = [
            ("open", "Open", &*keys),
            (
                "pause",
                if is_paused {
                    "Keep what is copied"
                } else {
                    "Pause"
                },
                "",
            ),
            ("-", "", ""),
            ("clear", "Forget all but what is pinned", ""),
            ("-", "", ""),
            ("app", "Show all…", ""),
            ("settings", "Settings…", ""),
        ];
        self.has_menu = true;
        self.page(|page| {
            page.patch_with("tray-item", "tray", |page| {
                page.put_with("menu", "tray-menu", &[], |page| {
                    for (i, (name, label, keys)) in items.iter().enumerate() {
                        if *name == "-" {
                            let line = [val("type", "separator")];
                            page.put("menu-item", &format!("line-{i}"), &line);
                            continue;
                        }
                        let mut props = vec![val("label", *label)];
                        props.extend((!keys.is_empty()).then(|| val("shortcut", *keys)));
                        page.put("menu-item", &format!("menu-{name}"), &props);
                    }
                });
            });
        });
    }

    fn close_menu(&mut self) {
        if std::mem::take(&mut self.has_menu) {
            self.page(|page| page.remove("menu", "tray-menu"));
        }
    }

    fn menu(&mut self, name: &str, seat: &str) {
        self.close_menu();
        match name {
            "open" => self.open(seat, Anchor::Bar),
            "pause" => {
                let value = if self.settings.is_paused {
                    "false"
                } else {
                    "true"
                };
                self.choose_setting("paused", value);
            }
            "clear" => self.clear(false),
            "app" => self.launch(seat, false),
            "settings" => self.launch(seat, true),
            _ => {}
        }
    }

    fn launch(&mut self, seat: &str, is_settings: bool) {
        let mut props = vec![val("seat", seat)];
        props.extend(is_settings.then(|| val("action", "settings")));
        self.ask("launch", APP, &props);
    }

    // -- The panel ------------------------------------------------------------

    /// Open it, or close it if it is there. If it is for where someone types, an `ime` is told where that is. It
    /// only exists for this, and leaves all keys to others.
    fn open(&mut self, seat: &str, anchor: Anchor) {
        let open = self.pickers.iter().find(|p| p.seat == seat);
        if let Some(number) = open.map(|p| p.number) {
            return self.close(number);
        }
        if !self.settings.has_history {
            return;
        }
        self.next += 1;
        let picker = Picker::new(self.next, seat.to_owned(), anchor, self.now);
        let (number, ime) = (picker.number, picker.id("ime"));
        self.pickers.push(picker);
        match anchor {
            Anchor::Bar => self.show(number),
            _ => self.page(|page| page.put("ime", &ime, &[val("seat", seat)])),
        }
    }

    fn picker(&mut self, number: u64) -> Option<&mut Picker> {
        self.pickers.iter_mut().find(|p| p.number == number)
    }

    fn close(&mut self, number: u64) {
        let Some(at) = self.pickers.iter().position(|p| p.number == number) else {
            return;
        };
        let picker = self.pickers.remove(at);
        self.page(|page| {
            if picker.anchor != Anchor::Bar {
                page.remove("ime", &picker.id("ime"));
            }
            if picker.is_open {
                page.remove("view", &picker.root());
            }
        });
    }

    /// What the input method gets to know
    fn ime_event(&mut self, number: u64, kind: &str, props: &[Prop]) {
        let Some(picker) = self.picker(number) else {
            return;
        };
        let target = get(props, "target").unwrap_or_default().to_owned();
        match kind {
            // Later, it is the field for the search. A password isn't about to be looked into, but someone can
            // still want to paste one, so it opens in the middle.
            "focus" if !picker.is_open && !target.is_empty() => {
                if get(props, "purpose") == Some("password") {
                    return;
                }
                picker.target = Some(target.clone());
                let seat = [val("seat", &*picker.seat)];
                let seq = self.ask("text-context", &target, &seat);
                self.asked.insert(seq, Asked::Context(number));
            }
            "blur" if picker.target.as_deref() == Some(&*target) => self.close(number),
            _ => {}
        }
    }

    fn answer(&mut self, asked: Asked, props: &[Prop]) {
        match asked {
            Asked::Context(number) => {
                let caret = get(props, "caret").filter(|c| !c.is_empty() && !c.ends_with(':'));
                let Some(caret) = caret else {
                    return self.show(number);
                };
                let index = get(props, "caret-index").map(|i| val("index", i));
                let seq = self.ask("measure", caret, index.as_slice());
                self.asked.insert(seq, Asked::Caret(number));
            }
            Asked::Caret(number) => {
                let side = |name| byo_kit::props::number(props, name);
                let caret = side("x").zip(side("y"));
                let height = side("height").unwrap_or(0.0);
                if let (Some((x, y)), Some(picker)) = (caret, self.picker(number)) {
                    picker.anchor = Anchor::Caret(x, y, height);
                }
                self.show(number);
            }
        }
    }

    fn show(&mut self, number: u64) {
        let screen = self.screen;
        let Some(picker) = self.picker(number).filter(|p| !p.is_open) else {
            return;
        };
        let mut page = Page::new(());
        picker.open(screen, &mut page);
        page.send(&self.out);
        self.draw(number);
        self.focus_field(number);
    }

    fn focus_field(&self, number: u64) {
        if let Some(picker) = self.pickers.iter().find(|p| p.number == number) {
            self.page(|page| page.focus(&picker.id("find"), &picker.seat));
        }
    }

    fn refresh(&mut self) {
        let open = self.pickers.iter().filter(|p| p.is_open);
        let open: Vec<_> = open.map(|p| p.number).collect();
        open.into_iter().for_each(|n| self.draw(n));
    }

    fn draw(&mut self, number: u64) {
        let Some(picker) = self.pickers.iter_mut().find(|p| p.number == number) else {
            return;
        };
        let rows = self.history.find(&picker.text, None);
        picker.set_rows(rows.into_iter().map(Entry::row).collect());
        let entry = picker.row().and_then(|r| self.history.get(r.id));
        let content = entry.map(Entry::content).unwrap_or_default();
        let picture = entry.and_then(|e| Some((e.id, e.small.as_ref()?)));
        let picture = picture.map(|(id, small)| {
            let upload = || self.out.lock().upload(small);
            let image = self.images.entry(id).or_insert_with(upload);
            image.prop("background-image")
        });
        let note = match (picker.text.trim(), self.settings.is_paused) {
            ("", true) => "Nothing is kept now. Go on with “Keep what is copied” in the menu bar.",
            ("", false) => "What you copy will be here.",
            _ => "Nothing that was copied has this in it.",
        };
        let mut page = Page::new(());
        picker.draw(&content, picture, note, self.clock, &mut page);
        page.send(&self.out);
    }

    /// What someone does with the one that is chosen
    fn act(&mut self, number: u64, name: &str, seat: &str) {
        let row = self.picker(number).and_then(|p| p.row().cloned());
        match (name, row) {
            ("app" | "settings", _) => {
                self.close(number);
                self.launch(seat, name == "settings");
            }
            (_, None) => {}
            ("paste" | "plain" | "copy", Some(row)) => {
                let seat = self.picker(number).map(|p| p.seat.clone());
                self.close(number);
                let pastes = name != "copy" && self.settings.pastes;
                self.take(row.id, name == "plain", &seat.unwrap_or_default(), pastes);
            }
            ("pin", Some(row)) => {
                self.pin(row.id, !row.is_pinned);
                self.focus_field(number);
            }
            ("remove", Some(row)) => {
                self.remove(row.id);
                self.focus_field(number);
            }
            _ => {}
        }
    }

    /// Put something back on the clipboard, and maybe paste it where the focus is.
    fn take(&mut self, id: u64, is_plain: bool, seat: &str, pastes: bool) -> bool {
        let Some(forms) = self.history.get(id).map(|e| e.offered(is_plain)) else {
            return false;
        };
        if self.keeper.put(seat, forms).is_none() {
            return false;
        }
        self.history.touch(id, self.clock);
        self.save(id);
        self.changed();
        if pastes {
            self.pasting.push((self.now + PAUSE, seat.to_owned()));
        }
        true
    }

    /// Press the keys for it, as that is what all apps know.
    fn paste(&mut self, seat: &str) {
        let known = self.keyboards.iter().position(|s| s == seat);
        let number = known.unwrap_or_else(|| {
            let props = (!seat.is_empty()).then(|| val("seat", seat));
            let id = format!("keys-{}", self.keyboards.len());
            self.page(|page| page.put("keyboard", &id, props.as_slice()));
            self.keyboards.push(seat.to_owned());
            self.keyboards.len() - 1
        });
        let window = bar::window(&self.tree).map(|w| text(w, "app-id"));
        let is_terminal = window.is_some_and(mac_keys::is_terminal);
        const META: (&str, &str, &str) = ("Meta", "MetaLeft", "mod-meta");
        const CTRL: (&str, &str, &str) = ("Control", "ControlLeft", "mod-ctrl");
        const SHIFT: (&str, &str, &str) = ("Shift", "ShiftLeft", "mod-shift");
        let mods: &[_] = match (self.style, is_terminal) {
            (KeyStyle::Mac, _) => &[META],
            (KeyStyle::Pc, false) => &[CTRL],
            (KeyStyle::Pc, true) => &[CTRL, SHIFT],
        };
        let key = if mods.len() > 1 { "V" } else { "v" };
        let id = format!("keys-{number}");
        let stroke = |key: &str, code: &str, held: usize| {
            let mut props = vec![val("key", key), val("code", code)];
            props.extend(mods[..held].iter().map(|m| flag(m.2)));
            props
        };
        self.page(|page| {
            for (i, (key, code, _)) in mods.iter().enumerate() {
                page.message("keydown", &id, &stroke(key, code, i + 1));
            }
            page.message("keydown", &id, &stroke(key, "KeyV", mods.len()));
            page.message("keyup", &id, &stroke(key, "KeyV", mods.len()));
            for (i, (key, code, _)) in mods.iter().enumerate().rev() {
                page.message("keyup", &id, &stroke(key, code, i));
            }
        });
    }

    /// A key, before the field gets it. Returns whether it was handled.
    fn key(&mut self, number: u64, props: &[Prop]) -> bool {
        let is_held = |name| has(props, name);
        let has_command = is_held("mod-ctrl") || is_held("mod-meta");
        let has_shift = is_held("mod-shift");
        let seat = get(props, "seat").unwrap_or_default();
        if is_held("mod-alt") {
            return false;
        }
        let key = get(props, "key").unwrap_or_default();
        let is_empty = self.picker(number).is_some_and(|p| p.text.is_empty());
        if has_command {
            match key {
                "p" | "P" => self.act(number, "pin", seat),
                "," => self.act(number, "settings", seat),
                "Delete" => self.act(number, "remove", seat),
                // Otherwise, it is for what someone has typed.
                "Backspace" if is_empty => self.act(number, "remove", seat),
                "c" | "C" if is_empty => self.act(number, "copy", seat),
                digit if digit.len() == 1 && digit.as_bytes()[0].is_ascii_digit() => {
                    let index = usize::from(digit.as_bytes()[0] - b'0');
                    let count = self.picker(number).map_or(0, |p| p.rows.len());
                    if index == 0 || index > count {
                        return false;
                    }
                    if let Some(picker) = self.picker(number) {
                        picker.current = index - 1;
                    }
                    self.act(number, "paste", seat);
                }
                _ => return false,
            }
            return true;
        }
        let step = match key {
            "Escape" => {
                self.close(number);
                return true;
            }
            "Enter" => {
                self.act(number, if has_shift { "plain" } else { "paste" }, seat);
                return true;
            }
            // To select in the field
            _ if has_shift => return false,
            "ArrowDown" => 1,
            "ArrowUp" => -1,
            "PageDown" => SCREENFUL as isize,
            "PageUp" => -(SCREENFUL as isize),
            _ => return false,
        };
        if self.picker(number).is_some_and(|p| p.go(step)) {
            self.draw(number);
        }
        true
    }

    /// Something in a panel. Returns whether it was handled.
    fn picker_event(&mut self, number: u64, part: &str, kind: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        let at = |name| number_of(props, name);
        match (part, kind) {
            ("ime", _) => {
                self.ime_event(number, kind, props);
                return false;
            }
            // What is below it shouldn't get that.
            ("panel", "pointerdown") => {}
            ("find", "input") => {
                let text = get(props, "value").unwrap_or_default();
                if let Some(picker) = self.picker(number) {
                    text.clone_into(&mut picker.text);
                    picker.current = 0;
                }
                self.draw(number);
            }
            ("list", "range") => {
                if let Some(picker) = self.picker(number) {
                    picker.range = (at("first"), at("last") + 1);
                }
                self.draw(number);
            }
            ("list", "select") => {
                if let Some(picker) = self.picker(number) {
                    picker.current = at("current");
                }
                self.draw(number);
                // The list has the keys now.
                self.focus_field(number);
            }
            ("list", "open") => {
                if let Some(picker) = self.picker(number) {
                    picker.current = at("index");
                }
                self.act(number, "paste", seat);
            }
            (_, "press") => match part.strip_prefix("do-") {
                Some(name) => self.act(number, name, seat),
                None => return false,
            },
            _ => return false,
        }
        true
    }

    // -- What others ask ------------------------------------------------------

    /// Text or data in an answer. What is large is a file.
    fn give(&mut self, name: &str, data: &[u8], is_inline: bool) -> Option<Prop> {
        if data.len() <= SMALL || is_inline {
            let is_small = data.len() as u64 <= MAX_INLINE;
            return is_small.then(|| val(name, BASE64.encode(data)));
        }
        Some(val(&format!("{name}-path"), self.lend(data)?))
    }

    /// The path of a file with that, which is there for a moment
    fn lend(&mut self, data: &[u8]) -> Option<String> {
        let file = Stash::new().and_then(|mut stash| {
            stash.write_all(data)?;
            stash.into_file()
        });
        let file = file.ok()?;
        let path = memory::path_of(&file);
        self.lent.push((self.now + LENT, file));
        Some(path)
    }

    fn request(&mut self, kind: &str, target: &str, props: &[Prop]) -> Vec<Prop> {
        if kind == "paste" {
            return self.keeper.paste(target, props);
        }
        if local(target) != HISTORY {
            return vec![val("error", "unhandled")];
        }
        let id = get(props, "id").and_then(|id| id.parse().ok()).unwrap_or(0);
        match kind {
            "entries" => {
                let text = get(props, "text").unwrap_or_default();
                let kind = get(props, "kind").and_then(Kind::from_name);
                let found = self.history.find(text, kind).into_iter();
                Row::write_all(&found.map(Entry::row).collect::<Vec<_>>())
            }
            "entry" => {
                let Some(entry) = self.history.get(id) else {
                    return vec![val("error", "no-such-entry")];
                };
                if has(props, "whole") {
                    let form = match entry.picture() {
                        Some(form) if entry.kind == Kind::Picture => form.clone(),
                        _ => Form {
                            kind: TEXT.to_owned(),
                            data: entry.text().into_bytes(),
                        },
                    };
                    return match self.lend(&form.data) {
                        Some(path) => vec![val("type", form.kind), val("path", path)],
                        None => vec![val("error", "failed")],
                    };
                }
                let content = entry.content();
                let mut answer = vec![val("text", content.text), val("id", id.to_string())];
                flag_if(&mut answer, "cut", content.is_cut);
                if entry.kind == Kind::Picture {
                    answer.push(val("width", content.width.to_string()));
                    answer.push(val("height", content.height.to_string()));
                    let png = entry.small.as_ref().and_then(Picture::to_png);
                    let is_inline = has(props, "inline");
                    answer.extend(png.and_then(|png| self.give("picture", &png, is_inline)));
                }
                answer
            }
            _ => vec![val("error", "unhandled")],
        }
    }

    fn message(&mut self, kind: &str, target: &str, props: &[Prop]) {
        if local(target) != HISTORY {
            return;
        }
        let id = get(props, "id").and_then(|id| id.parse().ok());
        match (kind, id) {
            ("copy", Some(id)) => {
                let seat = get(props, "seat").unwrap_or_default();
                self.take(id, has(props, "plain"), seat, false);
            }
            ("pin", Some(id)) => self.pin(id, !has(props, "off")),
            ("remove", Some(id)) => self.remove(id),
            ("clear", _) => self.clear(has(props, "all")),
            _ => {}
        }
    }

    // -- Commands -------------------------------------------------------------

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let id = local(id);
        let seat = get(props, "seat").unwrap_or_default();
        match (id, kind) {
            // Whether this still runs
            (_, "ping") => {}
            ("screen", "resize") => {
                let side = |name| number(props, name).unwrap_or(0.0);
                self.screen = (side("width"), side("height"));
                let mut page = Page::new(());
                for picker in self.pickers.iter().filter(|p| p.is_open) {
                    picker.move_to(self.screen, &mut page);
                }
                page.send(&self.out);
            }
            ("open", "activate") => self.open(seat, Anchor::Middle),
            ("tray", "activate") => self.open(seat, Anchor::Bar),
            ("tray", "open-menu") => self.open_menu(),
            ("tray", "close-menu") => self.close_menu(),
            _ => {
                if let Some(key) = id.strip_prefix("set-").filter(|_| kind == "change") {
                    self.set(key, get(props, "value").unwrap_or_default());
                    return true;
                }
                if let Some(name) = id.strip_prefix("menu-").filter(|_| kind == "activate") {
                    self.menu(name, seat);
                    return true;
                }
                let (start, part) = id.split_once('-').unwrap_or((id, ""));
                let number = start.strip_prefix('k').and_then(|n| n.parse().ok());
                let Some(number) = number.filter(|n| self.picker(*n).is_some()) else {
                    return false;
                };
                match (part, kind) {
                    ("", "keydown") => return self.key(number, props),
                    // Next to it
                    ("", "pointerdown") => self.close(number),
                    ("", _) => return false,
                    _ => return self.picker_event(number, part, kind, props),
                }
            }
        }
        true
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let is_handled = self.event(kind.as_str(), &id, &props);
                let answer = [val("handled", is_handled.to_string())];
                self.out.batch(|em| em.ack(kind.as_str(), seq, &answer));
            }
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let target = targets.first().map(|t| t.to_string()).unwrap_or_default();
                let answer = self.request(kind.as_str(), &target, &props);
                self.out
                    .batch(|em| em.response(kind.as_str(), seq, &answer));
            }
            Command::Response { seq, ref props, .. } if seq > REQUESTS => {
                if let Some(asked) = self.asked.remove(&seq) {
                    self.answer(asked, props);
                } else {
                    self.pasted(seq, props);
                }
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } => self.message(kind.as_str(), &target, &props),
            Command::Upsert { kind, props, .. } | Command::Patch { kind, props, .. }
                if kind == "key-bindings" =>
            {
                self.style = KeyStyle::from_props(&props);
                self.put_shortcut();
            }
            Command::Upsert {
                ref kind,
                ref id,
                ref props,
            } if *kind == "clipboard" => {
                self.copied(id, props);
                self.keeper.command(command);
            }
            _ => self.keeper.command(command),
        }
    }

    pub fn input(&mut self, input: Input) {
        match input {
            Input::Commands(commands) => {
                let is_ours = |c: &&Command| match c {
                    Command::Upsert { kind, .. }
                    | Command::Patch { kind, .. }
                    | Command::Destroy { kind, .. } => {
                        *kind == "application" || *kind == "window-info"
                    }
                    _ => false,
                };
                let objects: Vec<_> = commands.iter().filter(is_ours).cloned().collect();
                if !objects.is_empty() {
                    self.tree.apply(&objects, str::to_owned, |_, _| ());
                }
                commands.into_iter().for_each(|c| self.command(c));
            }
            Input::Gone => {}
            Input::Small(id, small, sides) => {
                if let Some(entry) = self.history.get_mut(id) {
                    (entry.small, entry.sides) = (small, sides);
                    self.changed();
                }
            }
        }
    }

    /// Do what it is time for. Returns how long to wait until there is more.
    pub fn wait(&mut self, now: Instant, clock: i64) -> Duration {
        self.set_time(now, clock);
        if !self.has_tray {
            self.draw_tray();
        }
        let is_due = |(at, _): &(Instant, String)| *at <= now;
        let (due, later) = std::mem::take(&mut self.pasting)
            .into_iter()
            .partition::<Vec<_>, _>(is_due);
        self.pasting = later;
        due.iter().for_each(|(_, seat)| self.paste(seat));
        // Nothing that has the focus says where it is.
        let late = self.pickers.iter().filter(|p| !p.is_open && p.until <= now);
        let late: Vec<_> = late.map(|p| p.number).collect();
        late.into_iter().for_each(|n| self.show(n));
        while let Some(at) = self.captures.iter().position(|c| c.until <= now) {
            self.finish(at);
        }
        self.lent.retain(|(until, _)| *until > now);
        let end = self.history.next_end(&self.settings);
        if end.is_some_and(|end| end < clock) {
            self.changed();
        }

        let times = self.pasting.iter().map(|(at, _)| *at);
        let times = times.chain(self.pickers.iter().filter(|p| !p.is_open).map(|p| p.until));
        let times = times.chain(self.captures.iter().map(|c| c.until));
        let times = times.chain(self.lent.iter().map(|(at, _)| *at));
        let known = self.started + UNKNOWN + Duration::from_millis(10);
        let times = times.chain((!self.knows()).then_some(known));
        let next = times.min().map(|at| at.saturating_duration_since(now));
        let end = self.history.next_end(&self.settings);
        let end = end.map(|e| Duration::from_secs((e - clock).max(0) as u64 + 1));
        let hour = Duration::from_secs(3600);
        next.unwrap_or(hour).min(end.unwrap_or(hour))
    }
}

fn number_of(props: &[Prop], name: &str) -> usize {
    number(props, name).unwrap_or(0.0).max(0.0) as usize
}
