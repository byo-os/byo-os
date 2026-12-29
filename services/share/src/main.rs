//! Sharing: apps say what, people choose who gets it, and only then does anybody. See `SHARE.md`.

mod choices;
mod content;
mod give;
mod jobs;
mod sheet;
mod target;

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::time::{Duration, Instant};

use byo::protocol::RequestKind;
use byo::screens::{Screen, Screens};
use byo::tree::{ObjectState, ObjectTree};
use byo::{Command, Prop};
use byo_kit::device;
use byo_kit::find::simplify;
use byo_kit::objects::{Object, is, text};
use byo_kit::out::{SharedOut, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has};
use byo_kit::types::FOLDER;
use byo_kit::watch::Watch;

use crate::choices::{Choices, Person, Recent, read_list};
use crate::content::{Content, LINK};
use crate::give::{Clip, Job};
use crate::sheet::{Item, Offer, Sheet, Stage, key_of, step};
use crate::target::{Does, Target};

/// Of others. Who has copied something is only there to know when ours isn't what would be pasted any more.
const OBSERVED: [&str; 8] = [
    "application",
    "contacts",
    "clipboard",
    "screen",
    "linked-device",
    "linked-person",
    "nearby-device",
    "localsend-device",
];

/// The domain of the settings, and what is in it
const DOMAIN: &str = "share";
const SETTINGS: [(&str, &str); 4] = [
    ("order", ""),
    ("hidden", ""),
    ("shown", ""),
    ("recent-first", "true"),
];

/// It is of no use without anybody to write to.
const CHAT: &str = "byo-chat";

/// What an app that writes mail opens
const MAILTO: &str = "x-scheme-handler/mailto";

/// If something appears below the pointer right when someone clicks, they didn't mean it.
const CALM: Duration = Duration::from_millis(300);

/// Icons for those that have none
const APP_ICON: &str = "fd:application-x-executable sf:app";

enum Input {
    Commands(Vec<Command>),
    /// Files with targets are others now.
    Changed,
    Shortcuts(Vec<String>),
    /// How much of a job is done
    Progress(u64, u64),
    Saved(u64, Result<(), String>),
    Picture(Result<PathBuf, String>),
    End,
}

/// What we have asked others, to know what the answer is about
enum Ask {
    Anchor(u64),
    /// Which apps can open one of the kinds of files
    Openers(u64),
    People(u64, String),
    /// Whether somebody took what was shared, by the name that people know
    Taken(String),
}

struct Share {
    out: SharedOut,
    sender: Sender<Input>,
    /// What we are called, to know our own objects
    client: String,
    tree: ObjectTree,
    folders: Vec<PathBuf>,
    /// Those from files
    written: Vec<Target>,
    shortcuts: Vec<Target>,
    choices: Choices,
    recent: Recent,
    /// Where to put what has to stay
    data: PathBuf,
    /// Where files are that only exist to be shared
    cache: PathBuf,
    /// The main one
    screen: (f64, f64),
    screens: Screens,
    sheets: BTreeMap<u64, Sheet>,
    /// By the object that an app has made
    numbers: HashMap<String, u64>,
    /// For each kind of files that is shared, who can open it
    openers: HashMap<u64, Vec<Vec<String>>>,
    jobs: HashMap<u64, Job>,
    /// By seat
    clips: HashMap<String, Clip>,
    next: u64,
    asked: HashMap<u64, Ask>,
    sequences: HashMap<String, u64>,
    calm: Duration,
}

/// An ID that an app has written in a prop of an object. Without a client, it is one of its own.
fn whole(id: &str, object: &str) -> String {
    match (id.contains(':'), object.split_once(':')) {
        (false, Some((client, _))) => format!("{client}:{id}"),
        _ => id.to_owned(),
    }
}

fn local(id: &str) -> &str {
    id.split_once(':').map_or(id, |(_, local)| local)
}

fn is_address(text: &str) -> bool {
    let has_sides = |(name, host): (&str, &str)| !name.is_empty() && !host.is_empty();
    let is_odd = |c: char| c.is_whitespace() || c.is_control() || "<>,;".contains(c);
    text.split_once('@').is_some_and(has_sides) && !text.contains(is_odd)
}

fn words(object: &Object, name: &str) -> Vec<String> {
    let words = text(object, name).split_whitespace();
    words.map(str::to_owned).collect()
}

impl Share {
    fn new(out: SharedOut, sender: Sender<Input>, folders: Vec<PathBuf>, data: PathBuf) -> Self {
        Self {
            out,
            sender,
            client: std::env::var("BYO_CLIENT").unwrap_or_else(|_| "share".into()),
            tree: ObjectTree::new(),
            written: target::read(&folders),
            folders,
            shortcuts: Vec::new(),
            choices: Choices::default(),
            recent: Recent::load(data.join("recent.txt")),
            data,
            cache: content::folder(),
            screen: (1280.0, 800.0),
            screens: Screens::default(),
            sheets: BTreeMap::new(),
            numbers: HashMap::new(),
            openers: HashMap::new(),
            jobs: HashMap::new(),
            clips: HashMap::new(),
            next: 0,
            asked: HashMap::new(),
            sequences: HashMap::new(),
            calm: CALM,
        }
    }

    fn start(&self) {
        self.out.batch(|em| {
            em.claim_many(&["share"])?;
            em.observe_many(&OBSERVED)
        });
        self.page(|page| {
            // Only there to know how large the screen is
            let class = "absolute left-0 top-0 w-full h-full pointer-events-none";
            let screen = [
                val("order", "-1000"),
                val("class", class),
                val("events", "resize"),
            ];
            page.put("view", "screen", &screen);
            for (key, default) in SETTINGS {
                let props = [
                    val("domain", DOMAIN),
                    val("key", key),
                    val("default", default),
                ];
                page.put("setting", &format!("set-{key}"), &props);
            }
        });
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    /// Tell the app something about its object.
    fn emit(&mut self, kind: &str, object: &str) {
        let next = self.sequences.entry(kind.to_owned()).or_default();
        let seq = *next;
        *next += 1;
        self.out.batch(|em| em.event(kind, seq, object, &[]));
    }

    fn ask(&mut self, kind: &str, to: &str, props: &[Prop], ask: Ask) {
        self.next += 1;
        let seq = self.next;
        self.asked.insert(seq, ask);
        self.out.batch(|em| em.request(kind, seq, to, props));
    }

    // -- What there is to choose from ---------------------------------------

    /// All targets except for our own actions, in no order
    fn targets(&self) -> Vec<Target> {
        let apps = self.tree.objects_of_type("application");
        let icon_of = |id: &str| {
            let icon = self.tree.get(&id.to_owned()).map(|app| text(app, "icon"));
            icon.filter(|i| !i.is_empty())
                .unwrap_or(APP_ICON)
                .to_owned()
        };
        let has_people = !self.tree.objects_of_type("linked-person").is_empty();
        let ours = apps
            .iter()
            .filter(|a| !text(a, "shares").is_empty() && !is(a, "hidden"))
            .filter(|a| has_people || !local(&a.id).starts_with(CHAT));
        let ours = ours.map(|app| Target {
            id: format!("app:{}", local(&app.id)),
            name: text(app, "name").to_owned(),
            icon: icon_of(&app.id),
            types: words(app, "shares"),
            is_off: false,
            does: Does::Share(app.id.clone()),
        });
        let mut all: Vec<Target> = ours.collect();
        let has_mailer = self.mailer().is_some();
        let can_mail = cfg!(target_os = "macos")
            || apps
                .iter()
                .any(|a| words(a, "types").iter().any(|t| t == MAILTO));
        let written = self.written.iter().filter(|t| match &t.does {
            Does::Mail => !has_mailer && can_mail,
            Does::Open(app) => self.tree.get(app).is_some(),
            _ => true,
        });
        all.extend(written.map(|target| {
            let icon = match &target.does {
                _ if !target.icon.is_empty() => target.icon.clone(),
                Does::Open(app) => icon_of(app),
                _ => "sf:square.and.arrow.up fd:document-send".to_owned(),
            };
            Target {
                icon,
                ..target.clone()
            }
        }));
        all.extend(self.shortcuts.iter().cloned());
        all.extend(self.linked());
        all
    }

    /// Connected devices of one's own, and other people with one, as long as they can be reached
    fn linked(&self) -> Vec<Target> {
        let mut all = Vec::new();
        let mut people = Vec::new();
        for device in self.tree.objects_of_type("linked-device") {
            let mut services = text(device, "services").split([',', ' ', '\n']);
            let can_send = services.any(|s| s == "send");
            if is(device, "this") || text(device, "state") != "online" || !can_send {
                continue;
            }
            let (id, name, icon) = match text(device, "person") {
                // Guests and devices that one manages for others are nobody's own.
                "" if !is(device, "own") => continue,
                "" => {
                    let icon = match text(device, "kind") {
                        "phone" => "sf:iphone fd:phone",
                        "tablet" => "sf:ipad fd:tablet",
                        "laptop" => "sf:laptopcomputer fd:computer-laptop",
                        _ => "sf:desktopcomputer fd:computer",
                    };
                    (
                        format!("device:{}", local(&device.id)),
                        text(device, "name"),
                        icon,
                    )
                }
                person => {
                    let known = self.tree.objects_of_type("linked-person").into_iter();
                    let mut known = known.filter(|p| local(&p.id) == local(person));
                    let Some(known) = known.next().filter(|p| !people.contains(&p.id)) else {
                        continue;
                    };
                    people.push(known.id.clone());
                    let id = format!("person:{}", local(person));
                    (
                        id,
                        text(known, "name"),
                        "sf:person.crop.circle fd:avatar-default",
                    )
                }
            };
            all.push(Target {
                id: format!("send:{id}"),
                name: byo_kit::out::clean(name, 60),
                icon: icon.to_owned(),
                types: ["*/*", FOLDER, byo_kit::types::TEXT, LINK]
                    .map(str::to_owned)
                    .to_vec(),
                is_off: false,
                does: Does::Send(id),
            });
        }
        all.extend(self.nearby());
        all
    }

    /// Those in the same network that aren't contacts: with BYO/OS while they receive from anyone, or with LocalSend
    fn nearby(&self) -> Vec<Target> {
        let ours = self.tree.objects_of_type("nearby-device").into_iter();
        let ours = ours.filter(|d| is(d, "receiving"));
        let others = self.tree.objects_of_type("localsend-device");
        let all = ours
            .map(|d| (d, ""))
            .chain(others.into_iter().map(|d| (d, "LocalSend")));
        let target = |(device, more): (&ObjectState, &str)| {
            let icon = match text(device, "kind") {
                "phone" => "sf:iphone fd:phone",
                "tablet" => "sf:ipad fd:tablet",
                _ => "sf:desktopcomputer fd:computer",
            };
            let name = byo_kit::out::clean(text(device, "name"), 60);
            let more = match more {
                "" => "Nearby",
                _ if is(device, "unencrypted") => "LocalSend, Not Encrypted",
                more => more,
            };
            Target {
                id: format!("send:{}", device.id),
                name: format!("{name} ({more})"),
                icon: icon.to_owned(),
                types: ["*/*", FOLDER, byo_kit::types::TEXT, LINK]
                    .map(str::to_owned)
                    .to_vec(),
                is_off: false,
                does: Does::Send(device.id.clone()),
            }
        };
        all.map(target).collect()
    }

    /// The app of ours that writes mail, which gets files and all else as it is
    fn mailer(&self) -> Option<String> {
        let apps = self.tree.objects_of_type("application");
        let mailers = apps.into_iter().filter(|a| {
            !text(a, "shares").is_empty() && words(a, "types").iter().any(|t| t == MAILTO)
        });
        // One that was made from a website only if there is no other
        let best = mailers.min_by_key(|a| a.props.contains_key("web"));
        best.map(|a| a.id.clone())
    }

    /// What sends something to a person
    fn mail_target(&self, targets: &[Target]) -> Option<Target> {
        let mailer = self.mailer();
        let is_mail = |t: &&Target| match &t.does {
            Does::Share(app) => mailer.as_ref() == Some(app),
            Does::Mail => true,
            _ => false,
        };
        targets.iter().find(is_mail).cloned()
    }

    /// Those that can open all of it, and don't get it in a better way
    fn openers(&self, sheet: &Sheet, apps: &[Target]) -> Vec<Target> {
        let mut answers = self.openers.get(&sheet.number).into_iter().flatten();
        let Some(first) = answers.next() else {
            return Vec::new();
        };
        let rest: Vec<_> = answers.collect();
        let is_there = |id: &&String| {
            let is_offered =
                |t: &Target| matches!(&t.does, Does::Share(a) | Does::Open(a) if a == *id);
            rest.iter().all(|r| r.contains(id)) && !apps.iter().any(is_offered)
        };
        let openers = first.iter().filter(is_there);
        let openers = openers.filter_map(|id| {
            let app = self.tree.get(id)?;
            let icon = Some(text(app, "icon")).filter(|i| !i.is_empty());
            Some(Target {
                id: format!("open:{}", local(id)),
                name: text(app, "name").to_owned(),
                icon: icon.unwrap_or(APP_ICON).to_owned(),
                types: ["*/*", FOLDER, LINK].map(str::to_owned).to_vec(),
                is_off: false,
                does: Does::Open(id.clone()),
            })
        });
        openers.filter(|t| !is_from(sheet, t)).collect()
    }

    fn offer(&self, sheet: &Sheet) -> Offer {
        let content = &sheet.content;
        let mut targets = self.targets();
        let mut actions = target::actions();
        // Without another device, there is nobody to share a folder with.
        let mut devices = self.tree.objects_of_type("linked-device").into_iter();
        if !devices.any(|d| !is(d, "this")) {
            actions.retain(|t| t.does != Does::ShareFolder);
        }
        // An app has no use for what is its own.
        let others: Vec<_> = targets
            .iter()
            .filter(|t| !is_from(sheet, t))
            .cloned()
            .collect();
        let mut apps = self.choices.offer(&others, content, &self.recent);
        // Links can't have files with them, so another program has to do that.
        let has_files = !content.files.is_empty();
        if has_files && !give::can_attach() {
            apps.retain(|t| t.does != Does::Mail);
        }
        let mail = self.mail_target(&others).filter(|t| t.takes(content));
        let mail = mail.filter(|t| !has_files || t.does != Does::Mail || give::can_attach());
        let knows_people =
            !self.recent.people.is_empty() || !self.tree.objects_of_type("contacts").is_empty();
        // Actions stay where they are, however often someone uses them.
        let offered = self.choices.offer(&actions, content, &Recent::default());
        self.choices.sort(&mut targets);
        self.choices.sort(&mut actions);
        targets.extend(actions);
        Offer {
            people: self.recent.people.clone(),
            has_people: mail.is_some() && knows_people,
            openers: self.openers(sheet, &apps),
            apps,
            actions: offered,
            every: targets,
        }
    }

    // -- Sheets -------------------------------------------------------------

    fn expand(&mut self, seq: u64, object: &str, mut props: Vec<Prop>) {
        // On another device, someone still shares the same.
        let is_phone = device::says_phone(&props);
        props.retain(|p| p.key() != "device");
        let number = self.numbers.get(object).copied();
        let number = number.unwrap_or_else(|| {
            self.next += 1;
            self.next
        });
        self.numbers.insert(object.to_owned(), number);
        let old = self.sheets.remove(&number);
        let is_new = old.is_none();
        let mut sheet = old.unwrap_or_else(|| Sheet::new(number, object, Instant::now()));
        let is_other = sheet.props != props;
        if is_other {
            sheet.content = Content::read(&props, &self.cache);
            sheet.parent = get(&props, "parent").map(|p| whole(p, object));
            sheet.seat = get(&props, "seat").unwrap_or_default().to_owned();
            sheet.props = props;
            sheet.stage = Stage::Choose;
            sheet.current = None;
            self.openers.remove(&number);
        }
        if sheet.on.is_none() {
            sheet.screen = self.screen;
            sheet.is_phone = is_phone;
        }
        if is_new {
            sheet.guess_limit();
        }
        if sheet.content.is_empty() {
            // The app would wait for something that nobody can see.
            self.out.batch(|em| em.expanded_with(seq, |_| Ok(())));
            sheet.is_over = true;
            self.sheets.insert(number, sheet);
            return self.emit("close", object);
        }
        sheet.choices = self.choices.clone();
        sheet.offer = self.offer(&sheet);
        let commands = sheet.whole();
        self.out
            .batch(|em| em.expanded_with(seq, |em| em.raw(&commands)));
        let anchor = get(&sheet.props, "anchor").map(|a| whole(a, object));
        let is_panel = sheet.parent.is_none();
        let kinds = is_other.then(|| kinds(&sheet.content));
        if is_new {
            // `byo-transfer` only looks for others in the network while someone wants to send something.
            self.out
                .batch(|em| em.message("find-nearby", "transfer:files", &[] as &[Prop]));
        }
        self.sheets.insert(number, sheet);
        for props in kinds.unwrap_or_default() {
            self.ask("apps", "apps:opener", &[props], Ask::Openers(number));
        }
        match anchor {
            Some(anchor) if is_new && is_panel => {
                self.ask("measure", &anchor, &[], Ask::Anchor(number));
            }
            None if is_new && is_panel => self.put_next_to(number, &[]),
            _ => {}
        }
    }

    /// The screen that something is on. That only matters if there is a phone next to others.
    fn screen_at(&self, [x, y, width, height]: [f64; 4]) -> Option<Screen> {
        let has_phone = self.screens.len() > 1 && self.screens.iter().any(Screen::is_phone);
        let screen = self.screens.at(x + width / 2.0, y + height / 2.0);
        screen.filter(|_| has_phone).cloned()
    }

    /// Show the panel, now that we know where.
    fn put_next_to(&mut self, number: u64, props: &[Prop]) {
        let of = |name| byo_kit::props::number(props, name);
        let anchor = of("x").zip(of("y")).map(|(x, y)| {
            let side = |name| of(name).unwrap_or(0.0);
            [x, y, side("width"), side("height")]
        });
        let on = anchor.and_then(|a| self.screen_at(a));
        let Some(sheet) = self.sheets.get_mut(&number) else {
            return;
        };
        let mut anchor = anchor;
        if let Some(screen) = on {
            let place = screen.place;
            // What is on another screen counts from the corner of that one.
            anchor = anchor.map(|[x, y, w, h]| [x - place.x, y - place.y, w, h]);
            sheet.screen = (place.width, place.height);
            sheet.is_phone = screen.is_phone();
            sheet.on = Some(screen.id);
        }
        let screen = sheet.screen;
        let middle = (screen.1 - sheet.size().1) / 2.0;
        sheet.anchor = anchor.or(Some([screen.0 / 2.0, middle, 0.0, 0.0]));
        sheet.limit = screen.1 - 16.0;
        sheet.since = Instant::now();
        let (body, seat) = (sheet.id("body"), sheet.seat.clone());
        self.update(number);
        self.page(|page| page.focus(&body, &seat));
    }

    /// Send what is different in a sheet.
    fn update(&mut self, number: u64) {
        let Some(sheet) = self.sheets.get_mut(&number).filter(|s| !s.is_over) else {
            return;
        };
        let mut page = Page::new(());
        sheet.update(&mut page);
        page.send(&self.out);
    }

    /// There is something else to choose from.
    fn refresh(&mut self) {
        let numbers: Vec<u64> = self.sheets.keys().copied().collect();
        for number in numbers {
            let sheet = &self.sheets[&number];
            if sheet.is_over {
                continue;
            }
            let offer = self.offer(sheet);
            let choices = self.choices.clone();
            if let Some(sheet) = self.sheets.get_mut(&number) {
                (sheet.offer, sheet.choices) = (offer, choices);
            }
            self.update(number);
        }
    }

    fn finish(&mut self, number: u64, kind: &str) {
        let Some(sheet) = self.sheets.get_mut(&number).filter(|s| !s.is_over) else {
            return;
        };
        sheet.is_over = true;
        let object = sheet.object.clone();
        self.emit(kind, &object);
    }

    fn remove(&mut self, object: &str) {
        if let Some(number) = self.numbers.remove(object) {
            self.sheets.remove(&number);
            self.openers.remove(&number);
        }
    }

    /// Show another page of a sheet.
    fn go(&mut self, number: u64, stage: Stage) {
        let Some(sheet) = self.sheets.get_mut(&number) else {
            return;
        };
        let found = match stage {
            Stage::People => self.recent.people.clone(),
            _ => Vec::new(),
        };
        sheet.go(stage, found);
        let part = if stage == Stage::People {
            "field"
        } else {
            "body"
        };
        let (focused, seat) = (sheet.id(part), sheet.seat.clone());
        self.update(number);
        self.page(|page| page.focus(&focused, &seat));
    }

    fn choose(&mut self, number: u64, key: &str) {
        let calm = self.calm;
        let Some(sheet) = self.sheets.get_mut(&number) else {
            return;
        };
        if sheet.since.elapsed() < calm {
            return;
        }
        let Some(item) = sheet.item(key) else {
            return;
        };
        match item {
            Item::Target(target) if sheet.stage == Stage::Edit => {
                let is_on = self.choices.is_on(&target);
                self.turn(&target, !is_on);
            }
            Item::Target(target) => self.give(number, &target, None),
            Item::Person(person) => {
                if let Some(target) = self.mail_target(&self.targets()) {
                    self.give(number, &target, Some(person));
                }
            }
            Item::Someone => self.go(number, Stage::People),
            Item::More => {
                sheet.shows_all = true;
                self.update(number);
            }
        }
    }

    // -- What people have chosen --------------------------------------------

    fn save_choice(&self, key: &str) {
        let (value, kind) = match key {
            "order" => (self.choices.order.join("\n"), "list"),
            "hidden" => (self.choices.hidden.join("\n"), "list"),
            "shown" => (self.choices.shown.join("\n"), "list"),
            _ => ((!self.choices.keeps_order).to_string(), "bool"),
        };
        let props = [val("value", value), val("type", kind)];
        self.page(|page| page.message("set", &format!("set-{key}"), &props));
    }

    fn turn(&mut self, target: &Target, is_on: bool) {
        self.choices.turn(target, is_on);
        self.save_choice("hidden");
        self.save_choice("shown");
        self.refresh();
    }

    fn setting(&mut self, key: &str, value: &str) {
        match key {
            "order" => self.choices.order = read_list(value),
            "hidden" => self.choices.hidden = read_list(value),
            "shown" => self.choices.shown = read_list(value),
            "recent-first" => self.choices.keeps_order = value == "false",
            _ => return,
        }
        self.refresh();
    }

    /// Put a target at another place among those of its kind, counted from the first of them.
    fn put_at(&mut self, number: u64, key: &str, to: impl Fn(usize, usize) -> usize) {
        let Some(sheet) = self.sheets.get_mut(&number) else {
            return;
        };
        let every = &mut sheet.offer.every;
        let Some(at) = every.iter().position(|t| key_of(&t.id) == key) else {
            return;
        };
        let is_action = every[at].is_action();
        let first = every.iter().position(|t| t.is_action() == is_action);
        let first = first.unwrap_or(at);
        let count = every.iter().filter(|t| t.is_action() == is_action).count();
        let to = to(at - first, count).min(count - 1);
        if first + to != at {
            let target = every.remove(at);
            every.insert(first + to, target);
        }
        self.update(number);
    }

    fn keep_order(&mut self, number: u64) {
        let Some(sheet) = self.sheets.get(&number) else {
            return;
        };
        let every = sheet.offer.every.iter().map(|t| t.id.clone());
        let mut order: Vec<String> = every.collect();
        // Those that aren't there now may come back.
        let gone = self.choices.order.iter().filter(|id| !order.contains(id));
        let gone: Vec<String> = gone.cloned().collect();
        order.extend(gone);
        self.choices.order = order;
        self.save_choice("order");
        self.refresh();
    }

    /// Someone has put something at another place. The others of that kind are in this order, too.
    fn reorder(&mut self, number: u64, props: &[Prop]) {
        let Some(sheet) = self.sheets.get_mut(&number) else {
            return;
        };
        let order = get(props, "order").unwrap_or_default();
        let ids: Vec<String> = order.lines().map(str::to_owned).collect();
        let place = |sheet: &Sheet, t: &Target| {
            let id = sheet.id(&format!("i-{}", key_of(&t.id)));
            ids.iter().position(|i| *i == id)
        };
        let mut every = std::mem::take(&mut sheet.offer.every);
        // Those of the other kind have no place here, and stay as they are.
        every.sort_by_cached_key(|t| (t.is_action(), place(sheet, t)));
        sheet.offer.every = every;
        self.keep_order(number);
    }

    // -- Input --------------------------------------------------------------

    fn key(&mut self, number: u64, props: &[Prop]) -> bool {
        let Some(sheet) = self.sheets.get_mut(&number) else {
            return false;
        };
        let key = get(props, "key").unwrap_or_default();
        let is_held = |name| has(props, name);
        if is_held("mod-ctrl") || is_held("mod-meta") {
            return false;
        }
        if is_held("mod-alt") {
            let Some(current) = sheet.current.clone().filter(|_| sheet.stage == Stage::Edit) else {
                return false;
            };
            match key {
                "ArrowUp" => self.put_at(number, &current, |at, _| at.saturating_sub(1)),
                "ArrowDown" => self.put_at(number, &current, |at, _| at + 1),
                _ => return false,
            }
            self.keep_order(number);
            return true;
        }
        match key {
            "Escape" if sheet.stage == Stage::Choose => self.finish(number, "close"),
            "Escape" => self.go(number, Stage::Choose),
            "Enter" | " " => {
                let Some(current) = sheet.current.clone() else {
                    return false;
                };
                self.choose(number, &current);
            }
            _ => {
                let lines = sheet.lines();
                let to = match key.chars().count() {
                    1 => with_letter(&lines, sheet.current.as_deref(), key),
                    _ => {
                        let keys = |line: &Vec<(String, Item)>| -> Vec<String> {
                            line.iter().map(|(key, _)| key.clone()).collect()
                        };
                        let lines: Vec<Vec<String>> = lines.iter().map(keys).collect();
                        step(&lines, sheet.current.as_deref(), key)
                    }
                };
                let Some(to) = to else {
                    return false;
                };
                let id = sheet.id(&format!("i-{to}"));
                sheet.current = Some(to);
                self.update(number);
                self.page(|page| page.message("reveal", &id, &[]));
            }
        }
        true
    }

    /// Someone writes who should get it.
    fn look_for(&mut self, number: u64, query: &str) {
        let contacts = self.tree.objects_of_type("contacts");
        let contacts = contacts.first().map(|c| c.id.clone());
        let recent = &self.recent.people;
        let Some(sheet) = self.sheets.get_mut(&number) else {
            return;
        };
        if sheet.query == query {
            return;
        }
        query.clone_into(&mut sheet.query);
        let wanted = simplify(query.trim());
        let fits = |p: &&Person| {
            simplify(&p.name).contains(&wanted) || simplify(&p.address).contains(&wanted)
        };
        let known = recent.iter().filter(fits).cloned().collect();
        sheet.find(known);
        self.update(number);
        if let Some(contacts) = contacts.filter(|_| !wanted.is_empty()) {
            let props = [val("text", query.trim()), val("limit", "8")];
            let ask = Ask::People(number, query.to_owned());
            self.ask("complete", &contacts, &props, ask);
        }
    }

    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> Answer {
        let id = local(id);
        match (id, kind) {
            // Whether this still runs
            (_, "ping") => return Answer::Yes,
            ("screen", "resize") => {
                let side = |name| byo_kit::props::number(props, name).unwrap_or(0.0);
                self.screen = (side("width"), side("height"));
                return Answer::No;
            }
            _ => {}
        }
        if let Some(key) = id.strip_prefix("set-") {
            if kind == "change" {
                self.setting(key, get(props, "value").unwrap_or_default());
            }
            return Answer::Yes;
        }
        if id.starts_with(['j', 'n']) {
            return self.job_event(kind, id, props);
        }
        let part = id.strip_prefix('s').and_then(|id| id.split_once('-'));
        let part = part.and_then(|(number, part)| Some((number.parse().ok()?, part)));
        let Some((number, part)) = part else {
            return Answer::No;
        };
        let is_there = self.sheets.get(&number).is_some_and(|s| !s.is_over);
        match is_there {
            true => self.sheet_event(number, kind, part, props),
            false => Answer::No,
        }
    }

    fn sheet_event(&mut self, number: u64, kind: &str, part: &str, props: &[Prop]) -> Answer {
        if let Some(seat) = get(props, "seat")
            && let Some(sheet) = self.sheets.get_mut(&number)
        {
            seat.clone_into(&mut sheet.seat);
        }
        let is_checked = get(props, "checked") == Some("true");
        match (part, kind) {
            ("window", "configure") => {
                let of = |name| byo_kit::props::number(props, name).filter(|m| *m > 0.0);
                if let Some(sheet) = self.sheets.get_mut(&number) {
                    sheet.is_phone = device::says_phone(props);
                    // It is as wide as the screen there.
                    if let Some(width) = of("width").filter(|_| sheet.is_phone) {
                        sheet.screen.0 = width;
                    }
                    sheet.limit = of("max-height").unwrap_or(sheet.limit);
                    self.update(number);
                }
            }
            ("window", "activate") => {
                let Some(sheet) = self.sheets.get(&number) else {
                    return Answer::No;
                };
                let part = if sheet.stage == Stage::People {
                    "field"
                } else {
                    "body"
                };
                let (id, seat) = (sheet.id(part), sheet.seat.clone());
                self.page(|page| page.focus(&id, &seat));
            }
            ("window", "close") | ("close", "press") | ("over", "pointerdown") => {
                self.finish(number, "close");
            }
            ("panel", "pointerdown") => {}
            ("change", "press") => self.go(number, Stage::Edit),
            ("back", "press") => self.go(number, Stage::Choose),
            ("body", "keydown") => match self.key(number, props) {
                true => {}
                false => return Answer::No,
            },
            ("field", "input") => {
                self.look_for(number, get(props, "value").unwrap_or_default());
            }
            ("field", "change") if has(props, "entered") => {
                self.look_for(number, get(props, "value").unwrap_or_default());
                let current = self.sheets.get(&number).and_then(|s| s.current.clone());
                if let Some(current) = current {
                    self.choose(number, &current);
                }
            }
            ("all-apps" | "all-actions", "reorder") => self.reorder(number, props),
            ("recent-switch", "change") => {
                self.choices.keeps_order = !is_checked;
                self.save_choice("recent-first");
                self.refresh();
            }
            _ => {
                if let Some(key) = part.strip_prefix("i-").filter(|_| kind == "click") {
                    self.choose(number, key);
                } else if let Some(key) = part.strip_prefix("on-").filter(|_| kind == "change") {
                    let item = self.sheets.get(&number).and_then(|s| s.item(key));
                    if let Some(Item::Target(target)) = item {
                        self.turn(&target, is_checked);
                    }
                } else {
                    return Answer::No;
                }
            }
        }
        Answer::Yes
    }

    fn answered(&mut self, ask: Ask, props: &[Prop]) {
        match ask {
            Ask::Anchor(number) => self.put_next_to(number, props),
            Ask::Openers(number) if self.sheets.contains_key(&number) => {
                let apps = get(props, "apps").unwrap_or_default().split_whitespace();
                let apps = apps.map(str::to_owned).collect();
                self.openers.entry(number).or_default().push(apps);
                self.refresh();
            }
            Ask::Openers(_) => {}
            Ask::People(number, query) => {
                let Some(sheet) = self.sheets.get_mut(&number) else {
                    return;
                };
                // They have written something else since.
                if sheet.query != query || sheet.stage != Stage::People {
                    return;
                }
                let lines = |name| get(props, name).unwrap_or_default().lines();
                let people = lines("names").zip(lines("values"));
                let people = people.filter(|(_, address)| is_address(address));
                let people = people.map(|(name, address)| Person {
                    name: name.to_owned(),
                    address: address.to_owned(),
                });
                let mut found: Vec<Person> = sheet.found.clone();
                for person in people {
                    if !found.iter().any(|f| f.address == person.address) {
                        found.push(person);
                    }
                }
                sheet.find(found);
                self.update(number);
            }
            Ask::Taken(title) => {
                if let Some(error) = get(props, "error") {
                    let why = get(props, "text").unwrap_or(error);
                    self.failed(&title, why);
                }
            }
        }
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let target = targets.first().map(|t| t.to_string()).unwrap_or_default();
                if kind == RequestKind::Expand {
                    return self.expand(seq, &target, props);
                }
                let answer = match kind.as_str() {
                    "paste" => self.paste(&target, get(&props, "type").unwrap_or("*/*")),
                    _ => vec![val("error", "unhandled")],
                };
                self.out
                    .batch(|em| em.response(kind.as_str(), seq, &answer));
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let answer = self.event(kind.as_str(), &id, &props);
                let mut said = vec![val("handled", (answer != Answer::No).to_string())];
                if answer == Answer::Capture {
                    said.push(val("capture", "true"));
                }
                self.out.batch(|em| em.ack(kind.as_str(), seq, &said));
            }
            Command::Response { seq, props, .. } => {
                if let Some(ask) = self.asked.remove(&seq) {
                    self.answered(ask, &props);
                }
            }
            Command::Upsert { kind, id, props } if kind == "clipboard" => {
                self.someone_copied(&id, &props);
            }
            Command::Destroy { kind, id } if kind == "share" => self.remove(&id),
            _ => {}
        }
    }

    fn input(&mut self, input: Input) {
        match input {
            Input::Commands(commands) => {
                let is_ours = |c: &Command| {
                    let kind = match c {
                        Command::Upsert { kind, .. }
                        | Command::Patch { kind, .. }
                        | Command::Destroy { kind, .. } => kind,
                        _ => return false,
                    };
                    matches!(
                        &**kind,
                        "application"
                            | "contacts"
                            | "linked-device"
                            | "linked-person"
                            | "nearby-device"
                            | "localsend-device"
                    )
                };
                let has_changed = commands.iter().any(is_ours);
                self.tree.apply(&commands, str::to_owned, |_, _| ());
                for command in &commands {
                    self.screens.apply(command);
                }
                commands.into_iter().for_each(|c| self.command(c));
                if has_changed {
                    self.refresh();
                }
            }
            Input::Changed => {
                self.written = target::read(&self.folders);
                self.refresh();
            }
            Input::Shortcuts(names) => {
                self.shortcuts = target::shortcuts(&names).collect();
                self.refresh();
            }
            Input::Progress(number, done) => self.progress(number, done),
            Input::Saved(number, result) => self.saved(number, result),
            Input::Picture(result) => self.set_wallpaper(result),
            Input::End => {}
        }
    }
}

/// What to say about an event
#[derive(Debug, Clone, Copy, PartialEq)]
enum Answer {
    No,
    Yes,
    /// The pointer belongs to it until its button is released.
    Capture,
}

/// Whether an app is the one that shares. The orchestrator calls it after its `application`.
fn is_from(sheet: &Sheet, target: &Target) -> bool {
    let (Does::Share(app) | Does::Open(app)) = &target.does else {
        return false;
    };
    let client = sheet.object.split(':').next().unwrap_or_default();
    client.strip_prefix("app-") == Some(local(app))
}

/// What to ask to know who can open it: something of each kind
fn kinds(content: &Content) -> Vec<Prop> {
    let mut kinds: Vec<&str> = content.files.iter().map(|f| f.kind()).collect();
    kinds.sort_unstable();
    kinds.dedup();
    match (&kinds[..], &content.url) {
        ([], Some(url)) => vec![val("url", url.as_str())],
        ([], None) => Vec::new(),
        (kinds, _) => kinds.iter().map(|k| val("type", *k)).collect(),
    }
}

/// The next one after the current one with a name that begins like that
fn with_letter(
    lines: &[Vec<(String, Item)>],
    current: Option<&str>,
    letter: &str,
) -> Option<String> {
    let all: Vec<_> = lines.iter().flatten().collect();
    let at = all.iter().position(|(key, _)| Some(&**key) == current);
    let (before, after) = all.split_at(at.map_or(0, |at| at + 1));
    let letter = letter.to_lowercase();
    let mut next = after.iter().chain(before);
    let found = next.find(|(_, item)| match item {
        Item::Target(target) => target.name.to_lowercase().starts_with(&letter),
        Item::Person(person) => person.name.to_lowercase().starts_with(&letter),
        _ => false,
    });
    found.map(|(key, _)| key.clone())
}

/// Read files with targets again when someone changes them.
fn watch(folders: &[PathBuf], sender: Sender<Input>) -> Option<Watch> {
    let mut watch = Watch::new(move |paths| {
        // Others write into some of these folders, such as we ourselves.
        let is_target = |p: &PathBuf| p.extension().is_some_and(|e| e == "toml");
        if paths.iter().any(is_target) {
            drop(sender.send(Input::Changed));
        }
    })?;
    // So that one can start to write some without starting anything again.
    if let Some(own) = folders.first() {
        let _ = std::fs::create_dir_all(own);
    }
    folders.iter().for_each(|f| watch.folder(f));
    Some(watch)
}

fn data_folder() -> PathBuf {
    let folders = byo_kit::types::data_folders();
    let folder = folders.into_iter().next_back().unwrap_or_default();
    folder.join("byo-os/share")
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if let Some(("--feed", rest)) = arguments.split_first().map(|(a, rest)| (a.as_str(), rest)) {
        tracing::error!("can't start the program: {}", jobs::feed(rest));
        std::process::exit(1);
    }
    let folders = target::folders();
    let (sender, inputs) = mpsc::channel();
    let _watcher = watch(&folders, sender.clone());
    let mut share = Share::new(
        SharedOut::new(io::stdout()),
        sender.clone(),
        folders,
        data_folder(),
    );
    share.start();
    let cache = share.cache.clone();
    std::thread::spawn(move || content::tidy(&cache));
    let names = sender.clone();
    std::thread::spawn(move || {
        let found = jobs::shortcuts();
        if !found.is_empty() {
            // Nobody listens any more if everything ends.
            drop(names.send(Input::Shortcuts(found)));
        }
    });
    std::thread::spawn(move || {
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
        drop(sender.send(Input::End));
    });
    for input in inputs {
        if matches!(input, Input::End) {
            break;
        }
        share.input(input);
    }
}

#[cfg(test)]
mod tests;
