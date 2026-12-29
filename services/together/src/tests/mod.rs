//! Several devices, with an orchestrator for each and streams between them, all in memory. What is on its way is
//! delivered in any order that is possible, and connections are cut anywhere.

mod clipboard;
mod continuing;
mod giving;
mod notifications;
mod players;
mod printers;
mod settings;

use std::collections::{BTreeMap, HashMap, VecDeque};

use byo::parser::parse;
use byo::{Command, Prop};
use byo_kit::out::val;
use byo_kit::page::Page;
use byo_kit::props::get;

use crate::cx::{Done, Feature, Link, Part, Work};
use crate::objects::{HERE, Object, Objects, difference, local, owner};
use crate::printers::PART;
use crate::registers::tests::Dice;
use crate::service::{Input, Saved, Service};
use crate::themes::Bundle;

/// What `byo-devices` never lets through, see `services/devices/src/filter.rs`
const LOCAL: [&str; 14] = [
    "path",
    "paths",
    "folder",
    "file",
    "files",
    "place",
    "places",
    "desktop-picture",
    "socket",
    "token",
    "password",
    "pid",
    "fd",
    "command",
];

/// What own devices may do without a question, as long as nobody has changed it
const GRANTED: &str = "clipboard media continue settings print";

const START: i64 = 1_800_000_000_000;

/// What `?paste` is answered with by programs of the test
type Data = HashMap<String, Vec<Prop>>;

/// What is on the disk of a device
#[derive(Default)]
pub struct Disk {
    pub files: BTreeMap<String, Vec<u8>>,
    pub themes: BTreeMap<String, Bundle>,
    pub saved: BTreeMap<&'static str, String>,
    pub backups: usize,
    pub cannot_back_up: bool,
    pub stashes: Vec<Vec<u8>>,
    documents: HashMap<u64, Vec<u8>>,
    halves: HashMap<String, Vec<u8>>,
    /// The printer, how many copies, and what was printed
    pub printed: Vec<(String, u32, Vec<u8>)>,
    pub cannot_print: bool,
}

fn name_of(path: &str, data: &[u8]) -> Option<String> {
    let ending = path.rsplit_once('.')?.1;
    let name = format!("{}.{ending}", blake3::hash(data).to_hex());
    crate::themes::is_file_name(&name).then_some(name)
}

fn part(data: &[u8], at: u64, size: usize) -> Option<Vec<u8>> {
    let rest = data.get(at as usize..)?;
    Some(rest[..rest.len().min(size)].to_vec())
}

impl Disk {
    fn work(&mut self, work: Work) -> Option<Done> {
        Some(match work {
            Work::Read(token, path, _) => {
                Done::Read(token, self.files.get(&path).cloned().ok_or("failed"))
            }
            Work::Stash(number, data) => {
                self.stashes.push(data);
                Done::Stash(number, Some(format!("/stash/{}", self.stashes.len() - 1)))
            }
            Work::Save(name, text) => {
                self.saved.insert(name, text);
                return None;
            }
            Work::Hash(path) => {
                let name = self.files.get(&path).and_then(|data| name_of(&path, data));
                Done::Hash(path, name)
            }
            Work::ReadFile { seq, name, at } => {
                let mut all = self.files.iter();
                let found = all.find(|(path, data)| name_of(path, data).as_ref() == Some(&name));
                let found = found.and_then(|(_, data)| {
                    Some((data.len() as u64, part(data, at, crate::themes::PART)?))
                });
                Done::ReadFile(seq, found)
            }
            Work::KeepPart(part) => {
                let result = self.keep(&part);
                Done::KeepPart(part.name, result)
            }
            Work::Themes => Done::Themes(self.themes.clone()),
            Work::Install(id, bundle) => {
                self.themes.insert(id.clone(), bundle);
                Done::Install(id, true)
            }
            Work::Tidy(kept) => {
                self.files.retain(|path, _| {
                    path.strip_prefix("/files/")
                        .is_none_or(|name| kept.contains(name))
                });
                return None;
            }
            Work::BackUp => {
                self.backups += usize::from(!self.cannot_back_up);
                Done::BackUp(!self.cannot_back_up)
            }
            Work::OpenPdf(number, path) => {
                let data = self.files.get(&path).cloned();
                let size = data.as_ref().map(|d| d.len() as u64).ok_or("file");
                self.documents.extend(data.map(|d| (number, d)));
                Done::OpenPdf(number, size)
            }
            Work::ReadPdf(number, at) => {
                let data = self.documents.get(&number);
                Done::ReadPdf(number, at, data.and_then(|d| part(d, at, PART as usize)))
            }
            Work::ClosePdf(number) => {
                self.documents.remove(&number);
                return None;
            }
            Work::KeepPdf { job, at, data } => {
                let half = self.halves.entry(job.clone()).or_default();
                if at == 0 {
                    half.clear();
                }
                let is_right = half.len() as u64 == at;
                if is_right {
                    half.extend(data);
                }
                Done::KeepPdf(job, is_right.then_some(half.len() as u64))
            }
            Work::DropPdf(job) => {
                self.halves.remove(&job);
                return None;
            }
            Work::PrintPdf(job) => {
                let data = self.halves.get(&job.id).cloned().unwrap_or_default();
                if self.cannot_print {
                    return Some(Done::PrintPdf(job.id, Err("failed")));
                }
                self.printed.push((job.queue, job.options.copies, data));
                Done::PrintPdf(job.id, Ok(()))
            }
            Work::Open(..) | Work::Close(..) | Work::MaySleep => return None,
        })
    }

    fn keep(&mut self, part: &Part) -> Result<Option<String>, ()> {
        let half = self.halves.entry(part.name.clone()).or_default();
        if part.at == 0 {
            half.clear();
        }
        if half.len() as u64 != part.at {
            return Err(());
        }
        half.extend(&part.data);
        if !part.is_last {
            return Ok(None);
        }
        let data = self.halves.remove(&part.name).unwrap_or_default();
        let path = format!("/files/{}", part.name);
        if name_of(&path, &data).as_ref() != Some(&part.name) {
            return Err(());
        }
        self.files.insert(path.clone(), data);
        Ok(Some(path))
    }
}

pub struct Device {
    pub service: Service,
    pub disk: Disk,
    /// Everything that its orchestrator has
    pub all: Objects,
    pub settings: BTreeMap<String, (String, u64)>,
    pub data: Data,
    /// Events for programs, such as `activate mail:1`
    pub events: Vec<String>,
    /// Requests of the service to programs
    pub requests: Vec<(String, String, Vec<Prop>)>,
    /// What the service has answered programs here
    pub answers: BTreeMap<u64, Vec<Prop>>,
    pub may_sleep: bool,
    /// Which devices `byo-devices` says may always see the notifications of this one
    pub allowed: Vec<String>,
    /// How far its clock is ahead, in milliseconds
    pub clock: i64,
    wake: u64,
    /// Who has asked, for requests from other devices
    asked: HashMap<u64, (Link, String, u64, u64)>,
    is_offline: bool,
}

/// A stream from the first device to the one in the link
struct Stream {
    from: String,
    link: Link,
    number: u64,
    seen: BTreeMap<String, Object>,
}

enum Event {
    Input(Input),
    Disk(Work),
    /// To the orchestrator that a stream leads to
    Up(Link, u64, Vec<Command>),
}

pub struct World {
    pub devices: BTreeMap<String, Device>,
    pub now: u64,
    pub dice: Dice,
    /// Whether everything arrives in a random order
    pub is_random: bool,
    /// Each lane keeps its order. The first part is the device that hears it.
    lanes: BTreeMap<(String, String), VecDeque<Event>>,
    streams: Vec<Stream>,
    next: u64,
}

fn whole(id: &str, client: &str) -> String {
    match id.contains(':') {
        true => id.to_owned(),
        false => format!("{client}:{id}"),
    }
}

/// Only what is about objects, with whole IDs
fn objects(commands: &[Command], client: &str) -> Vec<Command> {
    let one = |command: &Command| {
        Some(match command.clone() {
            Command::Upsert { kind, id, props } => {
                let id = whole(&id, client).into();
                Command::Upsert { kind, id, props }
            }
            Command::Patch { kind, id, props } => {
                let id = whole(&id, client).into();
                Command::Patch { kind, id, props }
            }
            Command::Destroy { kind, id } => {
                let id = whole(&id, client).into();
                Command::Destroy { kind, id }
            }
            Command::Push { slot } => Command::Push { slot },
            Command::Pop => Command::Pop,
            _ => return None,
        })
    };
    commands.iter().filter_map(one).collect()
}

fn read(commands: &[u8]) -> Vec<Command> {
    let text = std::str::from_utf8(commands).expect("it is text");
    parse(text).unwrap_or_else(|e| panic!("{e}: {text}"))
}

fn filtered(props: &[Prop]) -> Vec<Prop> {
    let all = props.iter().filter(|p| !LOCAL.contains(&p.key()));
    all.cloned().collect()
}

impl Device {
    fn new(id: &str, saved: Saved) -> Self {
        Self {
            service: Service::new("together", saved),
            disk: Disk::default(),
            all: Objects::new(HERE),
            settings: BTreeMap::new(),
            data: HashMap::new(),
            events: Vec::new(),
            requests: Vec::new(),
            answers: BTreeMap::new(),
            may_sleep: false,
            allowed: Vec::new(),
            clock: id.len() as i64 - 1,
            wake: 0,
            asked: HashMap::new(),
            is_offline: false,
        }
    }

    /// The objects of a type that our service has made
    pub fn shown(&self, kind: &str) -> Vec<(String, Object)> {
        let all = self.all.of(kind).into_iter();
        let ours = all.filter(|(id, _)| owner(id) == "together");
        ours.map(|(id, o)| (id.clone(), o.clone())).collect()
    }
}

impl World {
    /// Own devices that are all online. Each has a one-letter ID, and a name in capital letters.
    pub fn new(ids: &[&str]) -> Self {
        let mut world = Self {
            devices: BTreeMap::new(),
            now: 1000,
            dice: Dice(1),
            is_random: false,
            lanes: BTreeMap::new(),
            streams: Vec::new(),
            next: 1_000_000,
        };
        for (i, id) in ids.iter().enumerate() {
            let saved = Saved {
                secret: [i as u8 + 1; 32],
                ..Saved::default()
            };
            world
                .devices
                .insert((*id).to_owned(), Device::new(id, saved));
        }
        for id in ids {
            world.introduce(id);
        }
        world.run(100);
        world
    }

    fn introduce(&mut self, id: &str) {
        let ids: Vec<String> = self.devices.keys().cloned().collect();
        self.say(id, "+seat compositor:seat");
        for other in ids {
            let more = if other == id { "this" } else { "own" };
            let name = other.to_uppercase();
            let text = format!(
                "+linked-device devices:{other} name={name} kind=laptop state=online {more} granted=\"{GRANTED}\""
            );
            self.say(id, &text);
        }
        let domains: Vec<String> = self.devices[id].settings.keys().cloned().collect();
        for domain in domains {
            self.show_domain(id, &domain);
        }
    }

    /// Someone allows on a device that another one sees its notifications, or not any more.
    pub fn allow(&mut self, giver: &str, to: &str, is_allowed: bool) {
        let more = if is_allowed { " notifications" } else { "" };
        self.say(
            to,
            &format!("@linked-device devices:{giver} granted=\"{GRANTED}{more}\""),
        );
    }

    pub fn device(&mut self, id: &str) -> &mut Device {
        self.devices.get_mut(id).expect("there is such a device")
    }

    fn lane(&mut self, device: &str, lane: String) -> &mut VecDeque<Event> {
        self.lanes.entry((device.to_owned(), lane)).or_default()
    }

    fn hear(&mut self, device: &str, input: Input) {
        self.lane(device, "here".into())
            .push_back(Event::Input(input));
    }

    /// Programs on a device say this, with whole IDs.
    pub fn say(&mut self, device: &str, text: &str) {
        let commands = parse(text).unwrap_or_else(|e| panic!("{e}: {text}"));
        self.spread(device, &commands);
        self.hear(device, Input::Here(commands));
    }

    /// The orchestrator of a device tells the streams to it what is new.
    fn spread(&mut self, device: &str, commands: &[Command]) {
        let Some(to) = self.devices.get_mut(device) else {
            return;
        };
        to.all.apply(&objects(commands, ""));
        for at in 0..self.streams.len() {
            if self.streams[at].link.0 == device {
                self.show(at);
            }
        }
    }

    /// Tell a stream what is different from the last time.
    fn show(&mut self, at: usize) {
        let stream = &mut self.streams[at];
        let all = &self.devices[&stream.link.0].all;
        let mut new = BTreeMap::new();
        let mut page = Page::new(());
        for kind in stream.link.1.types() {
            for (id, object) in all.of(kind) {
                let mut object = object.clone();
                if object.has("secret") {
                    continue;
                }
                object.props = filtered(&object.props);
                new.insert(id.clone(), object);
            }
        }
        for (id, old) in &stream.seen {
            // With what they are in, they go by themselves.
            let is_alone = old.parent.as_ref().is_none_or(|p| new.contains_key(p));
            if !new.contains_key(id) && is_alone {
                page.remove(&old.kind, id);
            }
        }
        let mut sorted: Vec<_> = new.iter().collect();
        sorted.sort_by_key(|(_, o)| (o.parent.is_some(), o.order));
        for (id, object) in sorted {
            let old = stream.seen.get(id);
            if old.is_some_and(|o| o.shown == object.shown) {
                let changed = old.map(|o| difference(&o.props, &object.props));
                if let Some(changed) = changed.filter(|c| !c.is_empty()) {
                    page.patch(&object.kind, id, &changed);
                }
                continue;
            }
            let parent = object.parent.as_ref().and_then(|p| Some((p, new.get(p)?)));
            match parent {
                Some((parent, of)) => page.patch_with(&of.kind, parent, |page| {
                    page.put(&object.kind, id, &object.props);
                }),
                None => page.put(&object.kind, id, &object.props),
            }
        }
        stream.seen = new;
        let commands = read(&page.commands);
        if !commands.is_empty() {
            let (from, link, number) = (stream.from.clone(), stream.link.clone(), stream.number);
            self.down(&from, &link, number, commands);
        }
    }

    /// What a device hears over a stream
    fn down(&mut self, from: &str, link: &Link, number: u64, commands: Vec<Command>) {
        let lane = format!("down {link:?} {number}");
        let input = Input::There(link.clone(), number, commands);
        self.lane(from, lane).push_back(Event::Input(input));
    }

    fn is_linked(&self, a: &str, b: &str) -> bool {
        !self.devices[a].is_offline && !self.devices[b].is_offline
    }

    // -- What a service says ----------------------------------------------------------

    fn collect(&mut self, id: &str) {
        let device = self.device(id);
        let here = device.service.cx.take_here();
        let there = device.service.cx.take_there();
        let work = std::mem::take(&mut device.service.cx.work);
        let commands = read(&here);
        let made = objects(&commands, "together");
        if !made.is_empty() {
            self.spread(id, &made);
            self.hear(id, Input::Here(made));
        }
        for command in commands {
            self.said(id, command);
        }
        for (link, data) in there {
            let number = self.devices[id].service.stream(&link).expect("it is open");
            let is_it = |s: &Stream| s.from == id && s.link == link && s.number == number;
            if !self.streams.iter().any(is_it) {
                // It was cut, and the service will hear that soon.
                continue;
            }
            let lane = format!("up from {id} {:?} {number}", link.1);
            let to = link.0.clone();
            let mut commands = read(&data);
            for command in &mut commands {
                if let Command::Request { props, .. } | Command::Event { props, .. } = command {
                    *props = filtered(props);
                }
            }
            // The device that it is from is in the link then.
            let event = Event::Up((id.to_owned(), link.1), number, commands);
            self.lane(&to, lane).push_back(event);
        }
        for work in work {
            match work {
                Work::Open(link, number, _) => self.open(id, link, number),
                Work::Close(link, number) => {
                    self.streams
                        .retain(|s| s.from != id || s.link != link || s.number != number);
                }
                Work::MaySleep => self.device(id).may_sleep = true,
                work => self.lane(id, "disk".into()).push_back(Event::Disk(work)),
            }
        }
    }

    fn open(&mut self, from: &str, link: Link, number: u64) {
        if !self.is_linked(from, &link.0) {
            let error = Some(byo_peers::Error::of("offline"));
            return self.hear(from, Input::Closed(link, number, error));
        }
        let lane = format!("down {link:?} {number}");
        let opened = Event::Input(Input::Opened(link.clone(), number));
        self.lane(from, lane).push_back(opened);
        self.streams.push(Stream {
            from: from.to_owned(),
            link,
            number,
            seen: BTreeMap::new(),
        });
        self.show(self.streams.len() - 1);
    }

    /// A request, answer or so of the service on a device to its own orchestrator
    fn said(&mut self, id: &str, command: Command) {
        match command {
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let target = targets.first().map(|t| t.to_string()).unwrap_or_default();
                let answer = self.asked(id, kind.as_str(), &target, &props);
                if let Some(answer) = answer {
                    let mut page = Page::new(());
                    page.write(|em| em.response(kind.as_str(), seq, &answer));
                    self.hear(id, Input::Here(read(&page.commands)));
                }
            }
            Command::Response {
                kind, seq, props, ..
            } => {
                let Some((link, asked, theirs, number)) = self.device(id).asked.remove(&seq) else {
                    self.device(id).answers.insert(seq, props);
                    return;
                };
                assert_eq!(asked, kind.as_str());
                let is_it = |s: &&Stream| s.from == link.0 && s.number == number;
                let Some(stream) = self.streams.iter().find(is_it) else {
                    return;
                };
                let to = stream.link.clone();
                let mut page = Page::new(());
                page.write(|em| em.response(kind.as_str(), theirs, &filtered(&props)));
                self.down(&link.0, &to, number, read(&page.commands));
            }
            _ => {}
        }
    }

    fn asked(&mut self, id: &str, kind: &str, target: &str, props: &[Prop]) -> Option<Vec<Prop>> {
        let device = self.device(id);
        let value = |name| get(props, name).unwrap_or_default().to_owned();
        match (kind, target) {
            ("pass", _) => return Some(vec![val("socket", "/x")]),
            ("grants", "devices:link") => {
                let to = value("to");
                let is_allowed = device.allowed.iter().any(|d| to == format!("device:{d}"));
                let answer = if is_allowed { "always" } else { "once" };
                let grants = format!(r#"[{{"feature":"notifications","answer":"{answer}"}}]"#);
                return Some(vec![val("grants", grants)]);
            }
            // Nobody touches anything, and nobody goes away.
            ("idle" | "active", _) => return None,
            ("read", "settings:all") => {
                let text = device.settings.get(&value("domain")).map(|s| s.0.clone());
                return Some(vec![val("own", text.unwrap_or_default())]);
            }
            ("edit", "settings:all") => {
                let domain = value("domain");
                let old = device.settings.get(&domain).map(|s| s.0.clone());
                if old.unwrap_or_default() != value("was") {
                    return Some(vec![val("error", "changed")]);
                }
                self.write(id, &domain, &value("text"));
                return Some(vec![val("after", value("text"))]);
            }
            _ => {}
        }
        let request = (kind.to_owned(), target.to_owned(), props.to_vec());
        device.requests.push(request);
        Some(match kind {
            "paste" => device
                .data
                .get(target)
                .cloned()
                .unwrap_or_else(|| vec![val("error", "failed")]),
            _ => Vec::new(),
        })
    }

    /// Someone changes a file with settings.
    pub fn write(&mut self, id: &str, domain: &str, text: &str) {
        self.next += 1;
        let next = self.next;
        let settings = &mut self.device(id).settings;
        settings.insert(domain.to_owned(), (text.to_owned(), next));
        self.show_domain(id, domain);
    }

    fn show_domain(&mut self, id: &str, domain: &str) {
        let (text, version) = &self.devices[id].settings[domain];
        let own = if text.is_empty() { "" } else { "own" };
        let text = format!(
            "+settings-domain settings:domain-{domain} name={domain} version={version} {own}"
        );
        self.say(id, &text);
    }

    pub fn text(&self, id: &str, domain: &str) -> String {
        let text = self.devices[id].settings.get(domain);
        text.map(|t| t.0.clone()).unwrap_or_default()
    }

    /// Someone turns something in the domain `together` on or off.
    pub fn choose(&mut self, id: &str, key: &str, value: &str) {
        self.event(id, "change", &format!("set-{key}"), &[val("value", value)]);
    }

    // -- What people and programs do -------------------------------------------------------

    /// An event for an object of the service
    pub fn event(&mut self, id: &str, kind: &str, target: &str, props: &[Prop]) {
        self.next += 1;
        let next = self.next;
        let mut page = Page::new(());
        page.write(|em| em.event(kind, next, target, props));
        self.hear(id, Input::Here(read(&page.commands)));
    }

    /// Ask the service something. The number is what to look for in `answers`.
    pub fn ask(&mut self, id: &str, kind: &str, target: &str, props: &[Prop]) -> u64 {
        self.next += 1;
        let next = self.next;
        let mut page = Page::new(());
        page.write(|em| em.request(kind, next, target, props));
        self.hear(id, Input::Here(read(&page.commands)));
        next
    }

    // -- Connections -------------------------------------------------------------------------

    /// All streams between two devices end. What was on its way is lost.
    pub fn cut(&mut self, a: &str, b: &str) {
        let is_it = |s: &Stream| (s.from == a && s.link.0 == b) || (s.from == b && s.link.0 == a);
        let ended: Vec<Stream> = self.streams.extract_if(.., |s| is_it(s)).collect();
        for stream in ended {
            let (from, link, number) = (stream.from, stream.link, stream.number);
            let up = format!("up from {from} {:?} {number}", link.1);
            self.lanes.remove(&(link.0.clone(), up));
            let down = format!("down {link:?} {number}");
            self.lanes.remove(&(from.clone(), down));
            self.hear(&from, Input::Closed(link, number, None));
        }
    }

    pub fn set_online(&mut self, id: &str, is_online: bool) {
        if self.devices[id].is_offline != is_online {
            return;
        }
        self.device(id).is_offline = !is_online;
        let ids: Vec<String> = self.devices.keys().filter(|d| *d != id).cloned().collect();
        for other in ids {
            if !is_online {
                self.cut(id, &other);
            }
            let is_there = self.is_linked(id, &other);
            let state = if is_there { "online" } else { "offline" };
            self.say(
                &other,
                &format!("@linked-device devices:{id} state={state}"),
            );
            self.say(id, &format!("@linked-device devices:{other} state={state}"));
        }
    }

    /// The service on a device ends, and starts again with what it has saved.
    pub fn restart(&mut self, id: &str) {
        let others: Vec<String> = self.devices.keys().filter(|d| *d != id).cloned().collect();
        for other in others {
            self.cut(id, &other);
        }
        self.lanes.retain(|(device, _), _| device != id);
        self.next += 1;
        let old = self.devices.remove(id).expect("there is such a device");
        fn load<T: serde::de::DeserializeOwned + Default>(disk: &Disk, name: &str) -> T {
            let text = disk.saved.get(name);
            text.map(|t| serde_json::from_str(t).expect("it can be read"))
                .unwrap_or_default()
        }
        let files = old.disk.files.keys();
        let files = files.filter_map(|p| Some((p.strip_prefix("/files/")?.to_owned(), p.clone())));
        let saved = Saved {
            notifications: load(&old.disk, "notifications.json"),
            giving: load(&old.disk, "giving.json"),
            settings: load(&old.disk, "settings.json"),
            printed: load(&old.disk, "printed.json"),
            files: files.collect(),
            secret: *blake3::hash(&self.next.to_le_bytes()).as_bytes(),
        };
        let mut new = Device::new(id, saved);
        // Objects of others are still there.
        let mut page = Page::new(());
        for kind in crate::service::TYPES {
            for (id, object) in old.all.of(kind) {
                if owner(id) != "together" && object.parent.is_none() {
                    page.put(kind, id, &object.props);
                }
            }
        }
        new.disk = old.disk;
        new.disk.halves.clear();
        new.disk.documents.clear();
        (new.settings, new.data) = (old.settings, old.data);
        (new.clock, new.is_offline) = (old.clock, old.is_offline);
        new.events = old.events;
        self.devices.insert(id.to_owned(), new);
        let commands = read(&page.commands);
        self.spread(id, &commands);
        self.hear(id, Input::Here(commands));
        self.collect(id);
    }

    // -- Time -----------------------------------------------------------------------------------

    fn tell(&mut self, id: &str, input: Option<Input>) {
        let now = self.now;
        let device = self.device(id);
        let clock = START + now as i64 + device.clock;
        device.service.hear(input, now, clock);
        device.wake = now + device.service.rest();
        self.collect(id);
    }

    /// Deliver one thing. Returns whether there was any.
    pub fn step(&mut self) -> bool {
        self.lanes.retain(|_, lane| !lane.is_empty());
        if self.lanes.is_empty() {
            return false;
        }
        let at = match self.is_random {
            true => self.dice.roll(self.lanes.len() as u64) as usize,
            false => 0,
        };
        let (id, _) = self
            .lanes
            .keys()
            .nth(at)
            .expect("there are that many")
            .clone();
        let lane = self
            .lanes
            .values_mut()
            .nth(at)
            .expect("there are that many");
        match lane.pop_front() {
            Some(Event::Input(input)) => self.tell(&id, Some(input)),
            Some(Event::Disk(work)) => {
                if let Some(done) = self.device(&id).disk.work(work) {
                    self.hear(&id, Input::Done(done));
                }
            }
            Some(Event::Up(from, number, commands)) => self.arrived(&id, &from, number, commands),
            None => {}
        }
        true
    }

    /// Something from another device has reached the orchestrator of this one.
    fn arrived(&mut self, id: &str, from: &Link, number: u64, commands: Vec<Command>) {
        for command in commands {
            self.next += 1;
            let next = self.next;
            let mut page = Page::new(());
            match command {
                Command::Request {
                    kind,
                    seq,
                    targets,
                    props,
                } => {
                    let target = targets.first().map(|t| t.to_string()).unwrap_or_default();
                    assert_eq!(owner(&target), "together", "nothing else can be asked");
                    let asked = (from.clone(), kind.as_str().to_owned(), seq, number);
                    self.device(id).asked.insert(next, asked);
                    page.write(|em| em.request(kind.as_str(), next, &target, &props));
                }
                Command::Event {
                    kind,
                    id: target,
                    props,
                    ..
                } => {
                    if owner(&target) != "together" {
                        let more = get(&props, "position").or(get(&props, "volume"));
                        let more = more.map(|m| format!(" {m}")).unwrap_or_default();
                        let event = format!("{} {target}{more}", kind.as_str());
                        self.device(id).events.push(event);
                        continue;
                    }
                    page.write(|em| em.event(kind.as_str(), next, &target, &props));
                }
                _ => continue,
            }
            self.hear(id, Input::Here(read(&page.commands)));
        }
    }

    /// Let time pass, and everything arrive.
    pub fn run(&mut self, time: u64) {
        let end = self.now + time;
        let mut count = 0;
        loop {
            while self.step() {
                count += 1;
                assert!(count < 200_000, "they never stop talking");
            }
            let next = self.devices.values().map(|d| d.wake).min().unwrap_or(end);
            if next > end {
                self.now = end;
                return;
            }
            self.now = self.now.max(next);
            let due = self.devices.iter().filter(|(_, d)| d.wake <= self.now);
            let due: Vec<String> = due.map(|(id, _)| id.clone()).collect();
            for id in due {
                self.tell(&id, None);
            }
        }
    }
}

/// The value of a prop, or nothing
fn of<'a>(props: &'a [Prop], name: &str) -> &'a str {
    get(props, name).unwrap_or_default()
}

/// The part of an ID after the name of the client
fn short(id: &str) -> &str {
    local(id)
}

#[test]
fn streams_come_back() {
    let mut world = World::new(&["a", "b"]);
    let count = |world: &World| world.streams.len();
    // All but notifications, as someone would be asked about these
    assert_eq!(count(&world), 2 * (Feature::ALL.len() - 1));
    assert!(
        world
            .streams
            .iter()
            .all(|s| s.link.1 != Feature::Notifications)
    );
    world.cut("a", "b");
    assert_eq!(count(&world), 0);
    world.run(5000);
    assert_eq!(count(&world), 10);
    world.set_online("b", false);
    world.run(60_000);
    assert_eq!(count(&world), 0);
    world.set_online("b", true);
    world.run(100);
    assert_eq!(count(&world), 10);
    world.choose("a", "players", "false");
    world.run(100);
    assert_eq!(count(&world), 9);
    // Someone has lost the other one, which may be with somebody else now.
    world.say("a", "@linked-device devices:b lost=waiting");
    world.run(100_000);
    assert!(world.streams.iter().all(|s| s.from != "a"));
    world.say("a", "@linked-device devices:b ~lost");
    world.run(100);
    assert_eq!(count(&world), 9);
}
