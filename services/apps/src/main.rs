//! Knows which apps are installed, and starts them. Each is an `application` object, for
//! launchers and anyone else who shows them. See `APPS.md`.

mod defaults;
mod desktop;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use byo::{Command, Prop};
use byo_kit::icons::{self, Picture};
use byo_kit::out::{Image, SharedOut, flag, val};
use byo_kit::props::get;
use byo_kit::types::{self, FOLDER};
use notify::{RecursiveMode, Watcher};

use defaults::Defaults;
use desktop::App;

/// How large icons are, in pixels.
const ICON: u32 = 96;

/// Installing something changes many files.
const QUIET: Duration = Duration::from_millis(500);

/// What we are called in files of apps.
const DESKTOPS: [&str; 2] = ["BYO", "X-BYO"];

/// Those that can run something else in them, the best first, with what comes before that.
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
    kind: String,
    seq: u64,
    app: String,
    /// How many programs have been asked for, and don't run yet.
    left: usize,
}

struct Shown {
    app: App,
    icon: Option<Image>,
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
    let window = match app.window_class.is_empty() {
        true => &app.id,
        false => &app.window_class,
    };
    let texts = [
        ("name", &app.name),
        ("generic-name", &app.generic_name),
        ("comment", &app.comment),
        ("keywords", &app.keywords),
        ("categories", &app.categories),
        ("types", &app.types.join(" ")),
        ("app-id", window),
    ];
    let texts = texts.into_iter().filter(|(_, text)| !text.is_empty());
    let mut props: Vec<Prop> = texts.map(|(key, text)| val(key, text.as_str())).collect();
    if app.is_hidden {
        props.push(flag("hidden"));
    }
    if app.is_native {
        props.push(flag("native"));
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

/// Where settings are, with ours as the first.
fn settings() -> PathBuf {
    let folder = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    folder.filter(|f| f.is_absolute()).unwrap_or_else(|| {
        PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config")
    })
}

fn default_files() -> Vec<PathBuf> {
    let own = settings();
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
                        let mut icon = shown.and_then(|s| {
                            if s.app.icon == app.icon {
                                return s.icon;
                            }
                            unused.extend(s.icon);
                            None
                        });
                        let mut props = props_of(&app);
                        match &icon {
                            Some(icon) => props.push(icon.prop("icon")),
                            None => icons.push((id.clone(), app.icon.clone())),
                        }
                        em.upsert("application", &id, &props)?;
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
    fn load_icons(&self, icons: Vec<(String, String)>) {
        let sender = self.inputs.clone();
        std::thread::spawn(move || {
            for (id, name) in icons {
                let names = [name.as_str(), "application-x-executable"];
                let names = names.iter().filter(|n| !n.is_empty());
                let picture = names
                    .filter_map(|n| icons::load(n, None, ICON))
                    .map(|p| p.shrink(ICON))
                    .next();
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

    fn command(&mut self, command: Command) {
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
                match self.request(kind, seq, target, &props) {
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
                    let all = all.map(|(id, s)| (id.clone(), s.app.icon.clone()));
                    self.load_icons(all.collect());
                }
            }
            // From the orchestrator, when something runs
            Command::Response { seq, props, .. } => self.started(seq, &props),
            Command::Event { kind, seq, .. } => self.out.batch(|em| {
                let kind = kind.as_str();
                byo::byo_write!(em, !ack {kind} {seq} handled=false)
            }),
            _ => {}
        }
    }

    fn answer(&self, kind: &str, seq: u64, props: &[Prop]) {
        self.out.batch(|em| em.response(kind, seq, props));
    }

    /// `None` means that the answer comes later.
    fn request(
        &mut self,
        kind: &str,
        seq: u64,
        target: &str,
        props: &[Prop],
    ) -> Result<Option<Vec<Prop>>, String> {
        let paths = get(props, "paths").unwrap_or_default().lines();
        let items = paths.chain(get(props, "url")).filter(|i| !i.is_empty());
        let items: Vec<String> = items.map(str::to_owned).collect();
        match kind {
            "launch" => {
                let start = Start {
                    kind,
                    seq,
                    action: get(props, "action"),
                    items: &items,
                };
                self.launch(target, &start)?;
                Ok(None)
            }
            "open" => {
                let first = items.first().ok_or("invalid")?;
                let kinds = match get(props, "type") {
                    Some(kind) => types::with_parents(kind),
                    None => kinds_of(first),
                };
                let app = self.apps_for(&kinds).into_iter().next().ok_or("no-app")?;
                let start = Start {
                    kind,
                    seq,
                    action: None,
                    items: &items,
                };
                self.launch(&app, &start)?;
                Ok(None)
            }
            "apps" => {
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
                let file = settings().join("mimeapps.list");
                let content = match std::fs::read_to_string(&file) {
                    Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
                    content => content.map_err(|e| e.to_string())?,
                };
                let content = defaults::with_default(&content, kind, app);
                write(&file, &content).map_err(|e| e.to_string())?;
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

    fn launch(&mut self, id: &str, start: &Start) -> Result<(), String> {
        let app = &self.shown.get(id).ok_or("not-found")?.app;
        let mut commands = (app.commands(start.action, start.items)).ok_or("invalid")?;
        if app.needs_terminal {
            let terminal = terminal().ok_or("no-terminal")?;
            for command in &mut commands {
                command.splice(0..0, terminal.iter().cloned());
            }
        }
        let first = self.next;
        self.next += commands.len() as u64;
        let waiting = Waiting {
            kind: start.kind.to_owned(),
            seq: start.seq,
            app: id.to_owned(),
            left: commands.len(),
        };
        self.waiting.insert(first, waiting);
        self.out.batch(|em| {
            for (seq, command) in (first..).zip(&commands) {
                self.starts.insert(seq, first);
                let words = shlex::try_join(command.iter().map(String::as_str));
                let mut props = vec![
                    val("name", id),
                    val("command", words.map_err(io::Error::other)?),
                ];
                props.extend(app.folder().map(|f| val("folder", f)));
                if !app.is_native {
                    props.push(flag("foreign"));
                }
                em.request("start", seq, "orchestrator:session", &props)?;
            }
            Ok(())
        });
        Ok(())
    }

    fn started(&mut self, seq: u64, props: &[Prop]) {
        let Some(first) = self.starts.remove(&seq) else {
            return;
        };
        let Some(waiting) = self.waiting.get_mut(&first) else {
            return;
        };
        waiting.left -= 1;
        let error = get(props, "error");
        if let Some(error) = error {
            tracing::warn!("can't start '{}': {error}", waiting.app);
        }
        if waiting.left > 0 && error.is_none() {
            return;
        }
        let waiting = self.waiting.remove(&first).expect("it was there");
        let mut props = props.to_vec();
        props.push(val("app", format!("apps:{}", waiting.app)));
        self.answer(&waiting.kind, waiting.seq, &props);
    }
}

/// What to start for whom.
struct Start<'a> {
    kind: &'a str,
    seq: u64,
    action: Option<&'a str>,
    items: &'a [String],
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
        let mut start = Vec::new();
        let file = std::fs::File::open(path);
        let read = file.and_then(|f| f.take(4096).read_to_end(&mut start));
        read.map_or(types::UNKNOWN, |_| types::by_content(&start))
    });
    types::with_parents(kind)
}

/// Replace a file, so that others never see half of it.
fn write(file: &Path, content: &str) -> io::Result<()> {
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    // It may be a link, as some keep their settings elsewhere.
    let file = file.canonicalize().unwrap_or_else(|_| file.to_owned());
    let new = file.with_extension("list.new");
    let mut out = std::fs::File::create(&new)?;
    out.write_all(content.as_bytes())?;
    out.sync_all()?;
    std::fs::rename(new, file)
}

fn watch(sender: Sender<Input>) -> Option<notify::RecommendedWatcher> {
    let watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        if event.is_ok_and(|e| !e.kind.is_access()) {
            let _ = sender.send(Input::Changed);
        }
    });
    let mut watcher = watcher
        .inspect_err(|e| tracing::warn!("can't see changes: {e}"))
        .ok()?;
    for folder in types::data_folders() {
        // Many of these don't exist.
        let _ = watcher.watch(&folder.join("applications"), RecursiveMode::Recursive);
    }
    Some(watcher)
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = mpsc::channel();
    let _watcher = watch(sender.clone());
    let mut apps = Apps {
        out: SharedOut::new(io::stdout()),
        inputs: sender.clone(),
        shown: BTreeMap::new(),
        defaults: Defaults::default(),
        waiting: HashMap::new(),
        starts: HashMap::new(),
        next: 0,
        languages: desktop::languages(),
    };
    apps.out.batch(|em| {
        em.observe("appearance")?;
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
        let wait = read_at.map_or(Duration::from_secs(3600), |at| {
            at.saturating_duration_since(Instant::now())
        });
        match inputs.recv_timeout(wait) {
            Ok(Input::Commands(commands)) => commands.into_iter().for_each(|c| apps.command(c)),
            Ok(Input::Changed) => read_at = Some(Instant::now() + QUIET),
            Ok(Input::Icon(id, name, picture)) => apps.add_icon(&id, &name, picture),
            Ok(Input::End) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {
                if read_at.take().is_some() {
                    apps.read();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
