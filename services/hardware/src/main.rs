//! Sound, networks, Bluetooth, the battery and the screen's light, as objects for others to show
//! and change. See `HARDWARE.md`.

mod bluetooth;
mod bus;
mod clock;
#[cfg(target_os = "macos")]
mod core_audio;
mod feel;
#[cfg(any(test, target_os = "macos"))]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod host;
#[cfg(not(target_os = "macos"))]
mod meter;
mod network;
mod power;
mod printers;
mod profile;
mod run;
#[cfg(not(target_os = "macos"))]
mod sound;
#[cfg(target_os = "macos")]
#[path = "mac.rs"]
mod sound;
mod storage;
mod tilt;
mod users;

/// What it does with what CoreAudio says is tested everywhere.
#[cfg(all(test, not(target_os = "macos")))]
#[allow(dead_code)]
mod mac;

use std::collections::{HashMap, HashSet};
use std::io;
use std::time::Duration;

use byo::protocol::Command;
use byo::screens::{Screen, Screens};
use byo::{Prop, byo_write};
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::props::{get, has};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tokio::sync::oneshot;
use zbus::Connection;

use bluetooth::Agent;
use bus::{Change, Service, Source};
use feel::Feel;
use network::{Network, Saved};
use power::Backlight;
use sound::Sound;

/// What the main loop waits for
pub enum Input {
    Commands(Vec<Command>),
    End,
    /// Of a service, by its place in [`SERVICES`]
    Bus(usize, Change),
    Saved(String, Saved),
    /// `None` if there is no PipeWire (any more)
    Sound(Option<sound::News>),
    /// What a thread with this name has found, instead of what it had before
    Others(&'static str, Vec<Shown>),
    /// Who has the motor of a phone vibrate
    Motor(Connection),
    /// The languages that are installed
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    Languages(Vec<String>),
}

impl Input {
    /// Whether something can be different after it. Meters ask how loud it is many times a second.
    fn may_change(&self) -> bool {
        let is_level =
            |c: &Command| matches!(c, Command::Request { kind, .. } if kind.as_str() == "level");
        !matches!(self, Self::Commands(all) if all.iter().all(is_level))
    }
}

const NETWORKS: usize = 0;
const BLUETOOTH: usize = 1;
const BATTERY: usize = 2;
const PROFILES: usize = 3;
const CLOCK: usize = 4;
const LANGUAGE: usize = 5;
const TILT: usize = 6;

const SERVICES: [Source; 7] = [
    Source {
        name: network::NAME,
        manager: Some("/org/freedesktop"),
        objects: &[],
        is_lazy: false,
    },
    Source {
        name: bluetooth::NAME,
        manager: Some("/"),
        objects: &[],
        is_lazy: false,
    },
    power::BATTERY,
    power::PROFILES,
    clock::CLOCK,
    clock::LANGUAGE,
    tilt::TILT,
];

/// An object that others see: its type, ID and props
pub type Shown = (&'static str, String, Vec<Prop>);

type Watcher = std::sync::mpsc::Sender<()>;

/// Have a thread look again, unless it is gone.
fn wake(watcher: Option<Watcher>) {
    if let Some(watcher) = watcher {
        let _ = watcher.send(());
    }
}

struct Hardware {
    out: SharedOut,
    sender: UnboundedSender<Input>,
    /// The system's D-Bus
    connection: Option<Connection>,
    services: [Service; 7],
    /// To know whether one of them is that of a phone
    screens: Screens,
    /// Whether the sensor runs because of us
    has_tilt: bool,
    saved: HashMap<String, Saved>,
    asked: HashSet<String>,
    sound: Sound,
    feel: Feel,
    backlight: Option<Backlight>,
    agent: Agent,
    /// Numbers for what has an ID that isn't one for us
    numbers: HashMap<String, u32>,
    networks: Vec<Network>,
    shown: Vec<Shown>,
    /// What threads have found, and how to make them look again
    others: HashMap<&'static str, Vec<Shown>>,
    watchers: HashMap<&'static str, Watcher>,
    languages: Vec<String>,
    /// Who waits for people to say that a network works with its new settings, by its ID
    trials: HashMap<String, oneshot::Sender<bool>>,
}

impl Hardware {
    fn new(out: SharedOut, sender: UnboundedSender<Input>, connection: Option<Connection>) -> Self {
        Self {
            agent: Agent::new(out.clone()),
            out,
            sender,
            connection,
            services: Default::default(),
            screens: Screens::default(),
            has_tilt: false,
            saved: HashMap::new(),
            asked: HashSet::new(),
            sound: Sound::default(),
            feel: Feel::default(),
            backlight: Backlight::find(),
            numbers: HashMap::new(),
            networks: Vec::new(),
            shown: Vec::new(),
            others: HashMap::new(),
            watchers: HashMap::new(),
            languages: Vec::new(),
            trials: HashMap::new(),
        }
    }

    fn id(&mut self, kind: &str, key: &str) -> String {
        let next = self.numbers.len() as u32 + 1;
        let number = self.numbers.entry(format!("{kind}:{key}"));
        format!("{kind}{}", number.or_insert(next))
    }

    fn key(&self, kind: &str, id: &str) -> Option<String> {
        let number: u32 = id.strip_prefix(kind)?.parse().ok()?;
        let mut numbers = self.numbers.iter();
        let (key, _) = numbers.find(|(key, n)| **n == number && key.starts_with(kind))?;
        Some(key[kind.len() + 1..].to_owned())
    }

    /// All there is now
    fn objects(&mut self) -> Vec<Shown> {
        let mut all = self.sound.objects();
        all.extend(self.feel.show());
        let on = |is_on: bool| is_on.then(|| flag("on"));
        let wifi = &self.services[NETWORKS];
        if network::has_wifi(wifi) {
            let mut props = vec![val("kind", "wifi"), val("name", byo_kit::tr!("Wi-Fi"))];
            props.extend(on(network::is_wifi_on(wifi)));
            all.push(("radio", "wifi".to_owned(), props));
        }
        if network::is_there(wifi) {
            let mut props = vec![val("name", "NetworkManager")];
            props.extend(["join", "configure", "import"].map(flag));
            all.push(("network-system", "networks".to_owned(), props));
        }
        self.networks = network::networks(wifi, &self.saved);
        for network in self.networks.clone() {
            let id = self.id("net", &network.key);
            all.push(("network", id, network.props()));
        }
        let service = &self.services[BLUETOOTH];
        if let Some((_, adapter)) = bluetooth::adapter(service) {
            let mut props = vec![val("kind", "bluetooth"), val("name", "Bluetooth")];
            props.extend(on(bus::is(adapter, "Powered")));
            props.extend(bluetooth::is_scanning(service).then(|| flag("scanning")));
            all.push(("radio", "bluetooth".to_owned(), props));
        }
        for (path, props) in bluetooth::devices(&self.services[BLUETOOTH]) {
            let id = self.id("blue", &path);
            all.push(("bluetooth-device", id, props));
        }
        let battery = power::battery(&self.services[BATTERY]);
        all.extend(battery.map(|props| ("battery", "battery".to_owned(), props)));
        let profile = power::profile(&self.services[PROFILES]);
        all.extend(profile.map(|props| ("power-profile", "profile".to_owned(), props)));
        all.extend(self.backlight.as_ref().map(|light| {
            let props = vec![val("level", light.level.to_string())];
            ("backlight", "backlight".to_owned(), props)
        }));
        let time = clock::clock(&self.services[CLOCK]);
        all.extend(time.map(|props| ("system-clock", "clock".to_owned(), props)));
        let language = clock::language(&self.services[LANGUAGE], &self.languages);
        all.extend(language.map(|props| ("system-language", "language".to_owned(), props)));
        let tilt = tilt::tilt(&self.services[TILT]).filter(|_| self.has_tilt);
        all.extend(tilt.map(|props| ("orientation-sensor", "orientation".to_owned(), props)));
        let mut others: Vec<_> = self.others.iter().collect();
        others.sort_by_key(|(name, _)| **name);
        all.extend(
            others
                .into_iter()
                .flat_map(|(_, found)| found.iter().cloned()),
        );
        all
    }

    /// Tell others what is new.
    fn show(&mut self) {
        let new = self.objects();
        if new == self.shown {
            return;
        }
        self.out.batch(|em| {
            for (kind, id, _) in &self.shown {
                if !new.iter().any(|(_, i, _)| i == id) {
                    em.destroy(kind, id)?;
                }
            }
            for one in new.iter().filter(|one| !self.shown.contains(one)) {
                em.upsert(one.0, &one.1, &one.2)?;
            }
            Ok(())
        });
        self.shown = new;
    }

    /// Returns whether to go on.
    fn input(&mut self, input: Input) -> bool {
        match input {
            Input::End => return false,
            Input::Commands(commands) => {
                // Some names are ours, and have to be in the new language.
                if byo_kit::formats::is_new(&commands) {
                    self.watchers.values().cloned().map(Some).for_each(wake);
                }
                commands.into_iter().for_each(|c| self.command(c));
            }
            Input::Sound(objects) => self.sound.change(objects),
            Input::Others(name, found) => drop(self.others.insert(name, found)),
            Input::Motor(connection) => self.feel.set_motor(connection),
            Input::Languages(all) => self.languages = all,
            Input::Saved(path, saved) => drop(self.saved.insert(path, saved)),
            Input::Bus(index, change) => {
                if index == NETWORKS
                    && let Change::Props(path, interface, _) = &change
                    && interface == network::SAVED
                {
                    self.asked.remove(path);
                }
                let had_adapter = bluetooth::adapter(&self.services[BLUETOOTH]).is_some();
                let is_anew = matches!(change, Change::All(_));
                self.services[index].apply(change);
                match index {
                    NETWORKS => self.ask_about_saved(),
                    BLUETOOTH if !had_adapter => self.register(),
                    TILT => {
                        // It doesn't know what was before.
                        self.has_tilt &= !is_anew;
                        self.follow_tilt();
                    }
                    _ => {}
                }
            }
        }
        true
    }

    /// What is saved doesn't say what it is for by itself.
    fn ask_about_saved(&mut self) {
        let service = &self.services[NETWORKS];
        let paths: HashSet<String> = (service.with(network::SAVED))
            .map(|(path, _)| path.to_owned())
            .collect();
        self.saved.retain(|path, _| paths.contains(path));
        self.asked.retain(|path| paths.contains(path));
        let Some(connection) = &self.connection else {
            return;
        };
        for path in paths {
            if self.asked.insert(path.clone()) {
                let (connection, sender) = (connection.clone(), self.sender.clone());
                tokio::spawn(async move {
                    match network::describe(&connection, &path).await {
                        Ok(saved) => drop(sender.send(Input::Saved(path, saved))),
                        Err(e) => tracing::warn!("can't read {path}: {e}"),
                    }
                });
            }
        }
    }

    fn register(&self) {
        let has_adapter = bluetooth::adapter(&self.services[BLUETOOTH]).is_some();
        if let Some(connection) = self.connection.clone().filter(|_| has_adapter) {
            self.go(self.agent.clone().register(connection));
        }
    }

    /// Have the sensor run while there is a phone.
    fn follow_tilt(&mut self) {
        let has_phone = self.screens.iter().any(Screen::is_phone);
        let wants = has_phone && tilt::is_there(&self.services[TILT]);
        if wants != std::mem::replace(&mut self.has_tilt, wants)
            && let Some(connection) = self.connection.clone()
        {
            self.go(tilt::claim(connection, wants));
        }
    }

    /// Do something that only matters if it goes wrong.
    fn go(&self, task: impl Future<Output = zbus::Result<()>> + Send + 'static) {
        tokio::spawn(async move {
            if let Err(e) = task.await {
                tracing::warn!("{e}");
            }
        });
    }

    fn command(&mut self, command: Command) {
        if self.screens.apply(&command) {
            return self.follow_tilt();
        }
        match command {
            Command::Event { kind, seq, id, .. } => {
                let kind = kind.as_str();
                self.out
                    .batch(|em| byo_write!(em, !ack {kind} {seq} handled=true));
                let id = id.to_string();
                self.agent.event(kind, id.rsplit(':').next().unwrap_or(&id));
            }
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let target = targets.first().map(|t| t.to_string()).unwrap_or_default();
                let target = target.rsplit(':').next().unwrap_or(&target);
                self.request(kind.as_str(), seq, target, props);
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } => {
                let target = target.to_string();
                let target = target.rsplit(':').next().unwrap_or(&target);
                self.message(kind.as_str(), target, &props);
            }
            _ => {}
        }
    }

    fn network(&self, id: &str) -> Option<Network> {
        let key = self.key("net", id)?;
        self.networks.iter().find(|n| n.key == key).cloned()
    }

    /// `?connect` is answered once it is known whether that works.
    fn request(&mut self, kind: &str, seq: u64, target: &str, props: Vec<Prop>) {
        let out = self.out.clone();
        if kind == "level" {
            let answer = match self.sound.level(target) {
                Some(level) => val("peak", format!("{level:.4}")),
                None => val("error", "not-supported"),
            };
            return out.batch(|em| em.response(kind, seq, &[answer]));
        }
        #[cfg(target_os = "macos")]
        if kind == "connect" && target.starts_with("mac-") {
            return self.ask_host(seq, target);
        }
        if matches!(kind, "settings" | "configure" | "join" | "import") {
            return self.set_up(kind, seq, target, props);
        }
        let kind = kind.to_owned();
        let answer = move |result: Result<(), String>| {
            let error = result.err().map(|e| val("error", e));
            out.batch(|em| em.response(&kind, seq, error.as_slice()));
        };
        let is_connect = matches!(
            self.shown.iter().find(|(_, id, _)| id == target),
            Some(("network" | "bluetooth-device", ..))
        );
        let connection = self.connection.clone().filter(|_| is_connect);
        let Some(connection) = connection else {
            return answer(Err("unhandled".to_owned()));
        };
        if let Some(network) = self.network(target) {
            tokio::spawn(async move {
                answer(network::connect(connection, network, props).await);
            });
        } else if let Some(path) = self.key("blue", target) {
            let paired = self.services[BLUETOOTH].0.get(&path);
            let paired = paired.and_then(|o| o.get("org.bluez.Device1"));
            let is_paired = paired.is_some_and(|d| bus::is(d, "Paired"));
            tokio::spawn(async move {
                answer(bluetooth::connect(connection, path, is_paired).await);
            });
        } else {
            answer(Err("unhandled".to_owned()));
        }
    }

    /// Requests about how networks are set up
    fn set_up(&mut self, kind: &str, seq: u64, target: &str, props: Vec<Prop>) {
        let (out, name) = (self.out.clone(), kind.to_owned());
        let answer = move |props: &[Prop]| out.batch(|em| em.response(&name, seq, props));
        let error = |e: &str| [val("error", e)];
        let Some(connection) = self.connection.clone() else {
            return answer(&error("not-supported"));
        };
        if target == "networks" {
            return match kind {
                "join" => {
                    let devices = network::wifi_devices(&self.services[NETWORKS]);
                    let Some(device) = devices.into_iter().next() else {
                        return answer(&error("not-supported"));
                    };
                    tokio::spawn(async move {
                        let result = network::join(connection, device, props).await;
                        answer(result.err().map(|e| val("error", e)).as_slice());
                    });
                }
                "import" => {
                    let path = get(&props, "path").unwrap_or_default().to_owned();
                    tokio::task::spawn_blocking(move || {
                        let result = profile::import(&path);
                        answer(result.err().map(|e| val("error", e)).as_slice());
                    });
                }
                _ => answer(&error("unhandled")),
            };
        }
        let Some(network) = self.network(target) else {
            return answer(&error("unhandled"));
        };
        match kind {
            "settings" => {
                let Some(path) = network.profile else {
                    return answer(&error("not-supported"));
                };
                tokio::spawn(async move {
                    match profile::load(&connection, &path).await {
                        Ok(profile) => answer(&profile::show(&profile)),
                        Err(e) => answer(&[val("error", profile::explain(&e))]),
                    }
                });
            }
            "configure" => {
                let wanted = match profile::Wanted::read(&props) {
                    Ok(wanted) => wanted,
                    Err(field) => return answer(&[val("error", "invalid"), val("field", field)]),
                };
                // One at a time, as going back is for all that has happened since.
                self.trials.retain(|_, trial| !trial.is_closed());
                if !self.trials.is_empty() {
                    return answer(&error("busy"));
                }
                let (decide, decision) = oneshot::channel();
                self.trials.insert(target.to_owned(), decide);
                let tell = move |result: Result<bool, String>| match result {
                    Ok(true) => answer(&[val("trial", profile::TRIAL.as_secs().to_string())]),
                    Ok(false) => answer(&[]),
                    Err(e) => answer(&[val("error", e)]),
                };
                tokio::spawn(profile::configure(
                    connection, network, wanted, decision, tell,
                ));
            }
            _ => answer(&error("unhandled")),
        }
    }

    /// What macOS can do about something, on a thread, as its programs can take a while
    #[cfg(target_os = "macos")]
    fn tell_host(&self, kind: &str, target: &str, props: &[Prop]) {
        match (kind, target) {
            ("scan", "wifi") => return self.wake("host"),
            ("scan", "bluetooth") => return self.wake("host-bluetooth"),
            _ => {}
        }
        let radio = self.shown.iter().find(|(_, id, _)| id == "wifi");
        let wifi = radio.and_then(|(.., props)| get(props, "interface"));
        if let Some(plan) = host::plan(kind, target, props, wifi) {
            let watcher = self.watchers.get("host").cloned();
            std::thread::spawn(move || {
                plan.run();
                wake(watcher);
            });
        }
    }

    #[cfg(target_os = "macos")]
    fn ask_host(&self, seq: u64, target: &str) {
        let (out, watcher) = (self.out.clone(), self.watchers.get("host").cloned());
        let plan = host::plan("connect", target, &[], None);
        std::thread::spawn(move || {
            let error = match plan {
                Some(plan) if plan.run() => None,
                Some(_) => Some(val("error", "failed")),
                None => Some(val("error", "not-supported")),
            };
            wake(watcher);
            out.batch(|em| em.response("connect", seq, error.as_slice()));
        });
    }

    /// Have a thread look again.
    fn wake(&self, name: &str) {
        wake(self.watchers.get(name).cloned());
    }

    /// What needs no D-Bus. Returns whether it was something like that.
    fn message_to_others(&self, kind: &str, target: &str, props: &[Prop]) -> bool {
        let shown = self.shown.iter().find(|(_, id, _)| id == target);
        let Some((of, _, about)) = shown else {
            return false;
        };
        let name = |name: &str| get(about, name).unwrap_or_default().to_owned();
        let what: Box<dyn FnOnce() + Send> = match (kind, *of) {
            ("scan", "print-system") => Box::new(|| ()),
            ("set", "printer") if get(props, "default") == Some("true") => {
                let printer = name("printer");
                Box::new(move || printers::choose(&printer))
            }
            ("cancel", "print-job") => {
                let job = name("job");
                Box::new(move || printers::cancel(&job))
            }
            ("scan", "storage") => {
                self.wake("storage");
                return true;
            }
            ("scan", "user-account") => {
                self.wake("users");
                return true;
            }
            _ => return false,
        };
        let watcher = self.watchers.get("printers").cloned();
        std::thread::spawn(move || {
            what();
            wake(watcher);
        });
        true
    }

    fn message(&mut self, kind: &str, target: &str, props: &[Prop]) {
        let level = get(props, "level").and_then(|l| l.parse::<f64>().ok());
        let on = get(props, "on").map(|on| on == "true");
        if (kind, target) == ("tap", feel::KIND) {
            return self.feel.tap(props);
        }
        if self.sound.message(kind, target, props) {
            return;
        }
        if let ("set", "backlight", Some(level), Some(light)) =
            (kind, target, level, &mut self.backlight)
        {
            light.set(level, self.connection.clone());
            return;
        }
        if self.message_to_others(kind, target, props) {
            return;
        }
        #[cfg(target_os = "macos")]
        self.tell_host(kind, target, props);
        let Some(connection) = self.connection.clone() else {
            return;
        };
        let adapter = bluetooth::adapter(&self.services[BLUETOOTH]);
        let adapter = adapter.map(|(path, _)| path.to_owned());
        match (kind, target) {
            ("set", "wifi") => {
                if let Some(on) = on {
                    self.go(async move {
                        let name = network::NAME;
                        bus::set(
                            &connection,
                            name,
                            network::ROOT,
                            name,
                            "WirelessEnabled",
                            on,
                        )
                        .await
                    });
                }
            }
            ("set", "bluetooth") => {
                if let (Some(on), Some(adapter)) = (on, adapter) {
                    self.go(bluetooth::power(connection, adapter, on));
                }
            }
            ("set", "profile") => {
                if let Some(chosen) = get(props, "chosen").map(str::to_owned) {
                    self.go(async move {
                        let (name, path) = (power::PROFILES_NAME, power::PROFILES_PATH);
                        bus::set(&connection, name, path, name, "ActiveProfile", chosen).await
                    });
                }
            }
            ("scan", "wifi") => {
                let devices = network::wifi_devices(&self.services[NETWORKS]);
                self.go(network::scan(connection, devices));
            }
            ("scan", "bluetooth") if !bluetooth::is_scanning(&self.services[BLUETOOTH]) => {
                if let Some(adapter) = adapter {
                    self.go(bluetooth::scan(connection, adapter));
                }
            }
            ("set", "clock") => {
                let changes = clock::changes(props);
                if !changes.is_empty() {
                    self.go(clock::change(connection, changes));
                }
            }
            ("set", "language") => {
                let language = get(props, "language").map(str::to_owned);
                if let Some(language) = language.filter(|l| self.languages.contains(l)) {
                    self.go(clock::set_language(connection, language));
                }
            }
            ("set", target) if target.starts_with("user-") => {
                let mut shown = self.shown.iter();
                let is_own = shown.any(|(_, id, about)| id == target && has(about, "changeable"));
                let number = target["user-".len()..].parse::<u32>().ok();
                if let Some(number) = number.filter(|_| is_own) {
                    let (props, watcher) = (props.to_vec(), self.watchers.get("users").cloned());
                    self.go(async move {
                        let result = users::change(connection, number, props).await;
                        wake(watcher);
                        result
                    });
                }
            }
            ("set", target) => {
                if let Some(network) = self.network(target) {
                    if let Some(path) = network.profile {
                        self.go(profile::set_options(connection, path, props.to_vec()));
                    }
                } else if let Some(path) = self.key("blue", target) {
                    self.go(bluetooth::change(connection, path, props.to_vec()));
                }
            }
            ("keep" | "revert", target) => {
                if let Some(trial) = self.trials.remove(target) {
                    let _ = trial.send(kind == "keep");
                }
            }
            ("disconnect" | "forget", target) => {
                let is_over = kind == "forget";
                if let Some(network) = self.network(target) {
                    match is_over {
                        true => self.go(network::forget(connection, network)),
                        false => self.go(network::disconnect(connection, network)),
                    }
                } else if let Some(path) = self.key("blue", target) {
                    match (is_over, adapter) {
                        (true, Some(adapter)) => {
                            self.go(bluetooth::forget(connection, adapter, path));
                        }
                        _ => self.go(bluetooth::disconnect(connection, path)),
                    }
                }
            }
            _ => {}
        }
    }
}

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, mut inputs) = unbounded_channel();
    let commands = sender.clone();
    std::thread::spawn(move || {
        byo_kit::input::read(|all| drop(commands.send(Input::Commands(all))));
        let _ = commands.send(Input::End);
    });
    let sounds = sender.clone();
    std::thread::spawn(move || sound::listen(&sounds));

    let connection = match Connection::system().await {
        Ok(connection) => Some(connection),
        Err(e) => {
            tracing::info!("there is no D-Bus of the system: {e}");
            None
        }
    };
    if let Some(connection) = &connection {
        for (index, source) in SERVICES.into_iter().enumerate() {
            let following = bus::follow(connection.clone(), source, index, sender.clone());
            tokio::spawn(async move {
                if let Err(e) = following.await {
                    tracing::warn!("can't listen to {}: {e}", source.name);
                }
            });
        }
    }

    let mut hardware = Hardware::new(SharedOut::new(io::stdout()), sender, connection);
    hardware.feel = Feel::start(hardware.sender.clone());
    let (sender, minutes) = (hardware.sender.clone(), |n: u64| {
        Duration::from_secs(n * 60)
    });
    let watch = |name, every, look: fn() -> Vec<Shown>| {
        (name, run::watch(name, every, sender.clone(), look))
    };
    // Whoever shows them has them look again.
    hardware.watchers.extend([
        watch("printers", minutes(10), printers::look),
        watch("users", minutes(10), users::look),
        watch("storage", minutes(5), storage::look),
    ]);
    #[cfg(target_os = "macos")]
    hardware.watchers.extend([
        watch("host", Duration::from_secs(20), host::look),
        watch("host-bluetooth", minutes(1), host::look_for_bluetooth),
    ]);
    #[cfg(not(target_os = "macos"))]
    std::thread::spawn(move || {
        let all = run::ask("locale", &["-a"]).unwrap_or_default();
        let _ = sender.send(Input::Languages(clock::locales(&all)));
    });
    hardware.out.batch(|em| em.observe("screen"));
    byo_kit::formats::observe(&hardware.out);
    hardware.show();
    let mut often = tokio::time::interval(Duration::from_secs(5));
    loop {
        tokio::select! {
            input = inputs.recv() => {
                let Some(input) = input else {
                    return;
                };
                let mut is_new = input.may_change();
                if !hardware.input(input) {
                    return;
                }
                while let Ok(input) = inputs.try_recv() {
                    is_new |= input.may_change();
                    if !hardware.input(input) {
                        return;
                    }
                }
                if !is_new {
                    continue;
                }
            }
            // The firmware changes it by itself, too, and doesn't tell anyone.
            _ = often.tick() => {
                let level = |h: &Hardware| h.backlight.as_ref().map(|l| l.level);
                let old = level(&hardware);
                if let Some(light) = &mut hardware.backlight {
                    light.update();
                }
                hardware.sound.tidy();
                if level(&hardware) == old {
                    continue;
                }
            }
        }
        hardware.show();
    }
}
