//! Knows which apps are installed, and starts them. Each is an `application` object, for
//! launchers and anyone else who shows them. See `APPS.md`.

mod crashes;
mod defaults;
mod desktop;
mod exe;
mod running;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use byo::Prop;
use byo::protocol::Command;
use byo::tree::ObjectTree;
use byo_kit::icons::{self, Picture};
use byo_kit::out::{Image, SharedOut, flag, val};
use byo_kit::props::get;
use byo_kit::types::{self, FOLDER};
use byo_kit::watch::Watch;

use defaults::Defaults;
use desktop::App;
use running::{Handover, Leaving, Started, Told, Wish};

/// How large icons are, in pixels.
const ICON: u32 = 96;

/// Installing something changes many files.
const QUIET: Duration = Duration::from_millis(500);

/// What we are called in files of apps.
const DESKTOPS: [&str; 2] = ["BYO", "X-BYO"];

/// What `!share` can have
const SHARED: [&str; 5] = ["text", "url", "paths", "title", "to"];

/// The window class of ours
const OWN_TERMINAL: &str = "org.byo.Terminal";

/// Others that can run something else in them, the best first, with what comes before that.
const TERMINALS: [(&str, &[&str]); 7] = [
    ("xdg-terminal-exec", &[]),
    ("foot", &[]),
    ("alacritty", &["-e"]),
    ("kitty", &[]),
    ("konsole", &["-e"]),
    ("gnome-terminal", &["--"]),
    ("xterm", &["-e"]),
];

enum Input {
    Commands(Vec<Command>),
    /// Some files may have changed.
    Changed,
    Icon(String, String, Option<Picture>),
    End,
}

/// Who wants to know whether something has started.
struct Waiting {
    wish: Wish,
    /// How many programs have been asked for, and don't run yet.
    left: usize,
    /// What went wrong with one of them
    error: Option<String>,
}

struct Shown {
    app: App,
    icon: Option<Image>,
    told: Told,
}

struct Apps {
    out: SharedOut,
    inputs: Sender<Input>,
    /// By the IDs of their objects
    shown: BTreeMap<String, Shown>,
    defaults: Defaults,
    /// By the number of one of them, and ours for `?start`
    waiting: HashMap<u64, Waiting>,
    starts: HashMap<u64, u64>,
    next: u64,
    languages: Vec<String>,
    /// Windows, processes and `app` objects
    tree: ObjectTree,
    started: Vec<Started>,
    /// Crashes that we know of, by the IDs of their objects
    notices: HashMap<String, crashes::Notice>,
    /// The apps of windows that don't say it
    placed: HashMap<String, String>,
    handovers: Vec<Handover>,
    leaving: Vec<Leaving>,
    /// For apps that will take events, but don't yet
    queue: Vec<Wish>,
    /// Events that weren't acknowledged yet, and how many there were of each kind
    asked: HashMap<(&'static str, u64), Wish>,
    events: HashMap<&'static str, u64>,
    /// What `byo-dbus` is asked to do
    on_bus: HashMap<u64, Handover>,
}

/// An ID for an app. Theirs have dots in them.
fn object_id(app: &str) -> String {
    let is_fine = |c: char| c.is_ascii_alphanumeric() || c == '-';
    let id: String = app
        .chars()
        .map(|c| if is_fine(c) { c } else { '_' })
        .collect();
    match id.starts_with(|c: char| c.is_ascii_alphabetic()) {
        true => id,
        false => format!("a{id}"),
    }
}

fn props_of(app: &App) -> Vec<Prop> {
    let window = app.window_id().to_owned();
    let texts = [
        ("name", &app.name),
        ("generic-name", &app.generic_name),
        ("comment", &app.comment),
        ("keywords", &app.keywords),
        ("categories", &app.categories),
        ("types", &app.types.join(" ")),
        ("shares", &app.shares.join(" ")),
        ("app-id", &window),
    ];
    let texts = texts.into_iter().filter(|(_, text)| !text.is_empty());
    let mut props: Vec<Prop> = texts.map(|(key, text)| val(key, text.as_str())).collect();
    if app.is_hidden {
        props.push(flag("hidden"));
    }
    if app.is_native {
        props.push(flag("native"));
    }
    if app.is_web {
        props.push(flag("web"));
    }
    props
}

/// The words that start something in a terminal.
fn terminal() -> Option<Vec<String>> {
    let chosen = std::env::var("TERMINAL").ok().filter(|t| !t.is_empty());
    let known = |name: &str| TERMINALS.iter().find(|(n, _)| *n == name);
    let found = match &chosen {
        Some(name) => (name.as_str(), known(name).map_or(&["-e"][..], |t| t.1)),
        None => *TERMINALS.iter().find(|(name, _)| desktop::exists(name))?,
    };
    let more = found.1.iter().map(|w| (*w).to_owned());
    Some(std::iter::once(found.0.to_owned()).chain(more).collect())
}

fn default_files() -> Vec<PathBuf> {
    let own = byo_kit::folders::config();
    let shared = std::env::var("XDG_CONFIG_DIRS").unwrap_or_default();
    let shared = if shared.is_empty() {
        "/etc/xdg"
    } else {
        &shared
    };
    let mut folders = vec![own];
    folders.extend(shared.split(':').map(PathBuf::from));
    let data = types::data_folders().into_iter().rev();
    folders.extend(data.map(|f| f.join("applications")));
    let files = folders.iter();
    files
        .flat_map(|f| [f.join("byo-mimeapps.list"), f.join("mimeapps.list")])
        .collect()
}

impl Apps {
    fn new(out: SharedOut, inputs: Sender<Input>) -> Self {
        Self {
            out,
            inputs,
            shown: BTreeMap::new(),
            defaults: Defaults::default(),
            waiting: HashMap::new(),
            starts: HashMap::new(),
            next: 0,
            languages: desktop::languages(),
            tree: ObjectTree::new(),
            started: Vec::new(),
            notices: HashMap::new(),
            placed: HashMap::new(),
            handovers: Vec::new(),
            leaving: Vec::new(),
            queue: Vec::new(),
            asked: HashMap::new(),
            events: HashMap::new(),
            on_bus: HashMap::new(),
        }
    }

    fn read(&mut self) {
        self.defaults = Defaults::read(&default_files());
        let mut found: BTreeMap<String, App> = BTreeMap::new();
        let mut seen = HashSet::new();
        // Those of the user count more than those of the system, also to hide them.
        for folder in types::data_folders().iter().rev() {
            for (id, path) in desktop::files(&folder.join("applications")) {
                if !seen.insert(id.clone()) {
                    continue;
                }
                let Ok(content) = std::fs::read_to_string(&path) else {
                    continue;
                };
                if let Some(app) = App::parse(&id, &path, &content, &self.languages, &DESKTOPS) {
                    found.insert(object_id(&id), app);
                }
            }
        }
        self.show(found);
    }

    /// Change the objects to those for `found`.
    fn show(&mut self, found: BTreeMap<String, App>) {
        let mut icons = Vec::new();
        let mut old = std::mem::take(&mut self.shown);
        let mut unused = Vec::new();
        self.out.batch(|em| {
            for (id, app) in found {
                let shown = match old.remove(&id) {
                    Some(shown) if shown.app == app => shown,
                    shown => {
                        let name = |a: &desktop::Action| format!("{id}_{}", object_id(&a.id));
                        let is_there =
                            |a: &&desktop::Action| app.actions.iter().any(|n| n.id == a.id);
                        let old = shown.iter().flat_map(|s| &s.app.actions);
                        let gone: Vec<_> = old.filter(|a| !is_there(a)).map(name).collect();
                        let mut icon = shown.and_then(|s| {
                            if s.app.icon == app.icon && s.app.own_icon == app.own_icon {
                                return s.icon;
                            }
                            unused.extend(s.icon);
                            None
                        });
                        let mut props = props_of(&app);
                        match &icon {
                            Some(icon) => props.push(icon.prop("icon")),
                            None => {
                                icons.push((id.clone(), app.icon.clone(), app.own_icon.clone()))
                            }
                        }
                        em.upsert("application", &id, &props)?;
                        for action in &gone {
                            em.destroy("action", action)?;
                        }
                        let actions = app.actions.iter().map(|a| {
                            let props = [val("label", a.name.as_str()), val("name", a.id.as_str())];
                            let name = object_id(&a.id);
                            (format!("{id}_{name}"), props)
                        });
                        let actions: Vec<_> = actions.collect();
                        em.patch_with("application", &id, &[], |em| {
                            for (id, props) in &actions {
                                em.upsert("action", id, props)?;
                            }
                            Ok(())
                        })?;
                        Shown {
                            app,
                            icon: icon.take(),
                            // Those flags are gone now.
                            told: Told::default(),
                        }
                    }
                };
                self.shown.insert(id, shown);
            }
            for id in old.keys() {
                em.destroy("application", id)?;
            }
            Ok(())
        });
        unused.extend(old.into_values().filter_map(|s| s.icon));
        for icon in unused {
            self.out.lock().forget(icon);
        }
        self.load_icons(icons);
    }

    /// This takes longer than everything else.
    fn load_icons(&self, icons: Vec<(String, String, String)>) {
        let sender = self.inputs.clone();
        std::thread::spawn(move || {
            for (id, name, own) in icons {
                let names = [name.as_str(), "application-x-executable"];
                let names = names.iter().filter(|n| !n.is_empty());
                // An emoji of ours doesn't look like the icons of another theme that has one for it.
                let is_known = own.starts_with("emoji:") && icons::has_own(&name);
                let own = own.as_str();
                let picture = (!is_known)
                    .then(|| icons::by_name(own, ICON))
                    .flatten()
                    .or_else(|| names.filter_map(|n| icons::load(n, None, ICON)).next())
                    .map(|p| p.shrink(ICON));
                let _ = sender.send(Input::Icon(id, name, picture));
            }
        });
    }

    fn add_icon(&mut self, id: &str, name: &str, picture: Option<Picture>) {
        let picture = picture.unwrap_or_else(|| {
            icons::of_file(&["application-x-executable".to_owned()], ICON).shrink(ICON)
        });
        // It may have changed in the meantime.
        let Some(shown) = self.shown.get_mut(id).filter(|s| s.app.icon == name) else {
            return;
        };
        let icon = self.out.lock().upload(&picture);
        self.out
            .batch(|em| em.patch("application", id, &[icon.prop("icon")]));
        if let Some(old) = shown.icon.replace(icon) {
            self.out.lock().forget(old);
        }
    }

    fn commands(&mut self, commands: Vec<Command>, now: Instant) {
        let mut objects = Vec::new();
        for command in commands {
            match &command {
                Command::Upsert { kind, .. } | Command::Patch { kind, .. }
                    if kind == "appearance" =>
                {
                    self.command(command, now);
                }
                Command::Upsert { .. }
                | Command::Patch { .. }
                | Command::Destroy { .. }
                | Command::Push { .. }
                | Command::Pop => objects.push(command),
                _ => {
                    // In the order in which it happened
                    self.tree.apply(&objects, str::to_owned, |_, _| ());
                    objects.clear();
                    self.command(command, now);
                }
            }
        }
        self.tree.apply(&objects, str::to_owned, |_, _| ());
        self.refresh(now);
    }

    fn command(&mut self, command: Command, now: Instant) {
        match command {
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let kind = kind.as_str();
                let target = targets.first().map_or("", |t| t.as_ref());
                let target = target.rsplit(':').next().unwrap_or_default();
                match self.request(kind, seq, target, &props, now) {
                    Ok(Some(props)) => self.answer(kind, seq, &props),
                    Ok(None) => {}
                    Err(e) => self.answer(kind, seq, &[val("error", e)]),
                }
            }
            Command::Upsert { kind, props, .. } | Command::Patch { kind, props, .. }
                if kind == "appearance" =>
            {
                if let Some(theme) = get(&props, "icon-theme")
                    && icons::set_theme(Some(theme))
                {
                    let all = self.shown.iter();
                    let all =
                        all.map(|(id, s)| (id.clone(), s.app.icon.clone(), s.app.own_icon.clone()));
                    self.load_icons(all.collect());
                }
            }
            Command::Response {
                kind, seq, props, ..
            } => match kind.as_str() {
                // From the orchestrator, when something runs
                "start" => self.is_there(seq, &props, now),
                "tell-app" => self.told_bus(seq, get(&props, "error").is_some(), now),
                _ => {}
            },
            Command::Ack { kind, seq, props } => {
                let is_handled = get(&props, "handled") != Some("false");
                self.acknowledged(kind.as_str(), seq, is_handled);
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let kind = kind.as_str();
                let target = id.rsplit(':').next().unwrap_or_default();
                let is_handled = self.notice_event(kind, target, &props, now).to_string();
                self.out
                    .batch(|em| byo::byo_write!(em, !ack {kind} {seq} handled={is_handled}));
            }
            _ => {}
        }
    }

    fn answer(&self, kind: &str, seq: u64, props: &[Prop]) {
        // Some of what we do was our own idea, see `Wish::ours`.
        if kind.is_empty() {
            return;
        }
        self.out.batch(|em| em.response(kind, seq, props));
    }

    /// `None` means that the answer comes later.
    fn request(
        &mut self,
        kind: &str,
        seq: u64,
        target: &str,
        props: &[Prop],
        now: Instant,
    ) -> Result<Option<Vec<Prop>>, String> {
        let wish = |app: String, action: Option<&str>, items: Vec<String>| Wish {
            kind: kind.to_owned(),
            seq,
            app,
            action: action.map(str::to_owned),
            items,
            share: Vec::new(),
            is_new: props.iter().any(|p| p.key() == "new"),
            seat: get(props, "seat").map(str::to_owned),
            from: get(props, "from").map(str::to_owned),
            screen: get(props, "screen").map(str::to_owned),
            token: None,
        };
        let paths = get(props, "paths").unwrap_or_default().lines();
        let items = paths.chain(get(props, "url")).filter(|i| !i.is_empty());
        let items: Vec<String> = items.map(str::to_owned).collect();
        match kind {
            "launch" => {
                self.wish(wish(target.to_owned(), get(props, "action"), items), now)?;
                Ok(None)
            }
            // Only `byo-share` may ask for that, once someone has chosen the app.
            "share" => {
                let mut wish = wish(target.to_owned(), None, Vec::new());
                let shared = props.iter().filter(|p| SHARED.contains(&p.key()));
                wish.share = shared.cloned().collect();
                if wish.share.is_empty() {
                    return Err("invalid".into());
                }
                self.wish(wish, now)?;
                Ok(None)
            }
            "quit" => {
                let force = props.iter().any(|p| p.key() == "force");
                self.quit(target, get(props, "window"), force, now)?;
                Ok(Some(Vec::new()))
            }
            "console" => {
                let wish = wish(target.to_owned(), None, Vec::new());
                self.toggle_console(target, get(props, "window"), wish)?;
                Ok(None)
            }
            "open" => {
                self.defaults = Defaults::read(&default_files());
                let first = items.first().ok_or("invalid")?;
                let kinds = match get(props, "type") {
                    Some(kind) => types::with_parents(kind),
                    None => kinds_of(first),
                };
                let app = self.apps_for(&kinds).into_iter().next().ok_or("no-app")?;
                self.wish(wish(app, None, items), now)?;
                Ok(None)
            }
            "apps" => {
                // Other desktops and programs change them, too.
                self.defaults = Defaults::read(&default_files());
                let kinds = match (get(props, "type"), items.first()) {
                    (Some(kind), _) => types::with_parents(kind),
                    (None, Some(item)) => kinds_of(item),
                    (None, None) => return Err("invalid".into()),
                };
                let apps = self.apps_for(&kinds).into_iter();
                let apps: Vec<_> = apps.map(|a| format!("apps:{a}")).collect();
                let kind = kinds.into_iter().next().unwrap_or_default();
                Ok(Some(vec![val("type", kind), val("apps", apps.join(" "))]))
            }
            "set-default" => {
                let (Some(kind), Some(app)) = (get(props, "type"), get(props, "app")) else {
                    return Err("invalid".into());
                };
                let app = app.rsplit(':').next().unwrap_or_default();
                let app = &self.shown.get(app).ok_or("not-found")?.app.id;
                if kind.contains(['=', '\n', '[']) {
                    return Err("invalid".into());
                }
                let file = byo_kit::folders::config().join("mimeapps.list");
                let content = match std::fs::read_to_string(&file) {
                    Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
                    content => content.map_err(|e| e.to_string())?,
                };
                let content = defaults::with_default(&content, kind, app);
                if let Some(folder) = file.parent() {
                    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
                }
                byo_kit::files::write(&file, &content).map_err(|e| e.to_string())?;
                self.defaults = Defaults::read(&default_files());
                Ok(Some(Vec::new()))
            }
            _ => Err("unhandled".into()),
        }
    }

    /// The IDs of the objects of apps for something, the best first
    fn apps_for(&self, kinds: &[String]) -> Vec<String> {
        let apps: Vec<App> = self.shown.values().map(|s| s.app.clone()).collect();
        let found = self.defaults.apps(kinds, &apps);
        found.iter().map(|a| object_id(&a.id)).collect()
    }

    /// The object of `byo-terminal`, unless someone wants another
    pub fn own_terminal(&self) -> Option<String> {
        if std::env::var("TERMINAL").is_ok_and(|t| !t.is_empty()) {
            return None;
        }
        let mut shown = self.shown.iter();
        let found = shown.find(|(_, s)| s.app.window_id() == OWN_TERMINAL)?;
        Some(found.0.clone())
    }

    /// Run these in windows of our terminal, which only runs once.
    fn start_in(
        &mut self,
        terminal: String,
        commands: Vec<Vec<String>>,
        wish: Wish,
    ) -> Result<(), String> {
        let folder = self.shown[&wish.app].app.folder();
        let folder = folder.map(|f| val("folder", f));
        let mut left = Vec::new();
        for command in commands {
            let words = shlex::try_join(command.iter().map(String::as_str));
            left.push(words.map_err(|e| e.to_string())?);
        }
        if let Some(object) = self.native(&terminal) {
            let mut last = None;
            for command in left {
                let mut props = vec![val("command", command)];
                props.extend(folder.clone());
                props.extend(wish.token());
                last = Some(self.event("run", &object, &props));
            }
            if let Some(seq) = last {
                self.asked.insert(("run", seq), wish);
            }
            return Ok(());
        }
        let words: Vec<String> = left.iter().map(|c| format!("-e {c}")).collect();
        self.start_terminal(terminal, &words, folder, wish)
    }

    /// Start our terminal, which doesn't run yet, once for each of `words`.
    pub fn start_terminal(
        &mut self,
        terminal: String,
        words: &[String],
        folder: Option<Prop>,
        mut wish: Wish,
    ) -> Result<(), String> {
        let command = self.shown[&terminal].app.commands(None, &[]);
        let command = command
            .and_then(|w| w.into_iter().next())
            .ok_or("invalid")?;
        let command =
            shlex::try_join(command.iter().map(String::as_str)).map_err(|e| e.to_string())?;
        wish.app = terminal;
        let first = self.next;
        self.next += words.len() as u64;
        self.out.batch(|em| {
            for (seq, words) in (first..).zip(words) {
                self.starts.insert(seq, first);
                let command = format!("{command} {words}");
                let mut props = vec![val("name", wish.app.as_str()), val("command", command)];
                props.extend(folder.clone());
                props.extend(wish.environment(true));
                em.request("start", seq, "orchestrator:session", &props)?;
            }
            Ok(())
        });
        let left = words.len();
        self.waiting.insert(
            first,
            Waiting {
                wish,
                left,
                error: None,
            },
        );
        Ok(())
    }

    /// Start another process of an app.
    fn start(&mut self, wish: Wish) -> Result<(), String> {
        let app = &self.shown.get(&wish.app).ok_or("not-found")?.app;
        let action = wish.action.as_deref();
        let mut commands = app.commands(action, &wish.items).ok_or("invalid")?;
        let mut needs_terminal = app.needs_terminal;
        for command in &mut commands {
            if let Some(better) = exe::in_console(command) {
                *command = better;
                needs_terminal = true;
            }
            exe::wait(command);
        }
        if needs_terminal && let Some(own) = self.own_terminal() {
            return self.start_in(own, commands, wish);
        }
        let app = &self.shown[&wish.app].app;
        if needs_terminal {
            let terminal = terminal().ok_or("no-terminal")?;
            for command in &mut commands {
                command.splice(0..0, terminal.iter().cloned());
            }
        }
        let first = self.next;
        self.next += commands.len() as u64;
        self.out.batch(|em| {
            for (seq, command) in (first..).zip(&commands) {
                self.starts.insert(seq, first);
                let words = shlex::try_join(command.iter().map(String::as_str));
                let mut props = vec![
                    val("name", wish.app.as_str()),
                    val("command", words.map_err(io::Error::other)?),
                ];
                props.extend(app.folder().map(|f| val("folder", f)));
                if !app.is_native {
                    props.push(flag("foreign"));
                }
                if !app.sandbox.is_empty() {
                    props.push(val("sandbox", app.sandbox.as_str()));
                }
                props.extend(wish.environment(app.is_native));
                em.request("start", seq, "orchestrator:session", &props)?;
            }
            Ok(())
        });
        let left = commands.len();
        self.waiting.insert(
            first,
            Waiting {
                wish,
                left,
                error: None,
            },
        );
        Ok(())
    }

    /// A process runs, or couldn't be started.
    fn is_there(&mut self, seq: u64, props: &[Prop], now: Instant) {
        let Some(first) = self.starts.remove(&seq) else {
            return;
        };
        let Some(waiting) = self.waiting.get_mut(&first) else {
            return;
        };
        waiting.left -= 1;
        let process = get(props, "process");
        if process.is_none() {
            let error = get(props, "error").unwrap_or("failed");
            tracing::warn!("can't start '{}': {error}", waiting.wish.app);
            waiting.error.get_or_insert_with(|| error.to_owned());
        }
        let is_last = waiting.left == 0;
        let (wish, error) = (waiting.wish.clone(), waiting.error.clone());
        if let Some(process) = process {
            self.has_started(process, &wish, now);
        }
        if is_last {
            self.waiting.remove(&first);
            match error {
                Some(error) => self.failed(&wish, &error),
                None => self.done(&wish, process),
            }
        }
    }
}

/// What something is: a path or a URL.
fn kinds_of(item: &str) -> Vec<String> {
    if let Some((scheme, _)) = item.split_once(':')
        && !item.starts_with('/')
        && scheme != "file"
    {
        return vec![format!("x-scheme-handler/{}", scheme.to_lowercase())];
    }
    let path = match item.strip_prefix("file://") {
        Some(uri) => byo_kit::uri::decode(&uri[uri.find('/').unwrap_or(0)..]),
        None => item.to_owned(),
    };
    let path = Path::new(&path);
    if path.is_dir() {
        return vec![FOLDER.to_owned()];
    }
    let name = path.file_name().and_then(|n| n.to_str());
    let kind = name.and_then(types::by_name).unwrap_or_else(|| {
        // Opening a pipe would wait for whoever writes to it.
        if !path.is_file() {
            return types::UNKNOWN;
        }
        let mut start = Vec::new();
        let file = std::fs::File::open(path);
        let read = file.and_then(|f| f.take(4096).read_to_end(&mut start));
        read.map_or(types::UNKNOWN, |_| types::by_content(&start))
    });
    types::with_parents(kind)
}

fn watch(sender: Sender<Input>) -> Option<Watch> {
    let mut watch = Watch::new(move |_| drop(sender.send(Input::Changed)))?;
    // That of the user has to be there, or else we wouldn't see the first app that is put there.
    let own = types::data_folders().pop();
    if let Some(own) = own {
        let _ = std::fs::create_dir_all(own.join("applications"));
    }
    for folder in types::data_folders() {
        watch.tree(&folder.join("applications"));
    }
    Some(watch)
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = mpsc::channel();
    let _watcher = watch(sender.clone());
    let mut apps = Apps::new(SharedOut::new(io::stdout()), sender.clone());
    apps.out.batch(|em| {
        em.observe_many(&[
            "appearance",
            "window-info",
            "window-manager",
            "screen",
            "process",
            "crash",
            "app",
            "app-bus",
        ])?;
        em.upsert("opener", "opener", &[])
    });
    apps.read();
    std::thread::spawn(move || {
        // Nobody listens any more if everything ends.
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
        let _ = sender.send(Input::End);
    });
    let mut read_at: Option<Instant> = None;
    loop {
        let now = Instant::now();
        let next = apps.next_refresh(now).into_iter().chain(read_at).min();
        let wait = next.map_or(Duration::from_secs(3600), |at| {
            at.saturating_duration_since(now)
        });
        match inputs.recv_timeout(wait) {
            Ok(Input::Commands(commands)) => apps.commands(commands, Instant::now()),
            Ok(Input::Changed) => read_at = Some(Instant::now() + QUIET),
            Ok(Input::Icon(id, name, picture)) => apps.add_icon(&id, &name, picture),
            Ok(Input::End) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {
                let now = Instant::now();
                if read_at.take_if(|at| *at <= now).is_some() {
                    apps.read();
                }
                apps.refresh(now);
            }
        }
    }
}

#[cfg(test)]
mod tests;
