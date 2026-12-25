//! Settings for everyone, similar to `defaults` on a Mac: each has a domain and a key, and is in
//! a file that people can edit, too. See `SETTINGS.md`.

mod command;
mod store;

use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::mpsc::{self, Sender};
use std::time::Duration;

use byo::{Command, Prop};
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::props::get;

use store::{Setting, Store, kind_of};

/// Domains that everyone sees as an object: its type, and what it is called
const OBJECTS: [(&str, &str, &str); 2] = [
    ("appearance", "appearance", "look"),
    ("keys", "key-bindings", "keys"),
];

enum Input {
    Commands(Vec<Command>),
    /// Someone has written to a file.
    Changed,
}

/// A `setting` object of someone who wants to know a value
#[derive(Default)]
struct Wish {
    props: Vec<Prop>,
    /// What they were told, or `None` if that hasn't happened yet
    told: Option<Option<Setting>>,
}

struct Settings {
    out: SharedOut,
    store: Store,
    /// The props of each object, as they were sent
    shown: [Vec<Prop>; OBJECTS.len()],
    wishes: BTreeMap<String, Wish>,
    changes: u64,
}

impl Wish {
    fn of(&self, name: &str) -> &str {
        get(&self.props, name).unwrap_or_default()
    }

    /// The domain is that of whoever asks, if they don't say it.
    fn domain<'a>(&'a self, id: &'a str) -> &'a str {
        match self.of("domain") {
            "" => id.split_once(':').map_or(id, |(client, _)| client),
            domain => domain,
        }
    }
}

impl Settings {
    fn new(out: SharedOut, store: Store) -> Self {
        Self {
            out,
            store,
            shown: Default::default(),
            wishes: BTreeMap::new(),
            changes: 0,
        }
    }

    fn start(&self) {
        self.out.batch(|em| {
            em.observe("setting")?;
            em.handle("setting?set")?;
            em.handle("setting?unset")?;
            for (_, kind, _) in OBJECTS {
                em.handle(&format!("{kind}?set"))?;
            }
            Ok(())
        });
    }

    /// Tell everyone what is different.
    fn show(&mut self) {
        for (i, (domain, kind, id)) in OBJECTS.into_iter().enumerate() {
            let all = self.store.all(domain).into_iter();
            let props: Vec<_> = all
                .filter_map(|(key, setting)| {
                    let is_prop = key.starts_with(|c: char| c.is_ascii_alphabetic());
                    match (setting.kind, setting.value.as_str()) {
                        _ if !is_prop || key.contains('.') => None,
                        ("bool", "true") => Some(Prop::flag(key)),
                        ("bool", _) => None,
                        (_, value) => Some(val(&key, value)),
                    }
                })
                .collect();
            if props != self.shown[i] {
                self.out.batch(|em| em.upsert(kind, id, &props));
                self.shown[i] = props;
            }
        }
        for (id, wish) in &mut self.wishes {
            let found = self.store.get(wish.domain(id), wish.of("key"));
            if wish.told.as_ref() == Some(&found) {
                continue;
            }
            let mut props = Vec::new();
            match &found {
                Some(setting) => {
                    props.push(val("value", &*setting.value));
                    props.push(val("type", setting.kind));
                }
                None => {
                    props.extend(get(&wish.props, "default").map(|d| val("value", d)));
                    props.push(flag("unset"));
                }
            }
            let seq = self.changes;
            self.changes += 1;
            self.out.batch(|em| em.event("change", seq, id, &props));
            wish.told = Some(found);
        }
    }

    /// `.set theme value=light` for a `setting`
    fn set_wish(&mut self, id: &str, is_set: bool, props: &[Prop]) {
        let Some(wish) = self.wishes.get_mut(id) else {
            return;
        };
        let (domain, key) = (wish.domain(id).to_owned(), wish.of("key").to_owned());
        let old = self.store.get(&domain, &key);
        let new = is_set.then(|| {
            let value = get(props, "value").unwrap_or_default();
            let kind = get(props, "type").and_then(kind_of);
            // A text that looks like a number stays a text.
            let kind = kind.or(old.map(|o| o.kind));
            let default = || Setting::guess(get(&wish.props, "default").unwrap_or(value));
            Setting::new(kind.unwrap_or_else(default), value)
        });
        // They have shown it already.
        wish.told = Some(new.clone().or_else(|| wish.told.take().flatten()));
        if let Err(e) = self.store.set(&domain, &key, new) {
            tracing::warn!("{id}: {e}");
            wish.told = None;
        }
    }

    /// `.set settings:look color-scheme=light ~contrast` for one of our objects
    fn set_props(&mut self, id: &str, props: &[Prop]) {
        let id = id.rsplit(':').next().unwrap_or(id);
        let Some((domain, ..)) = OBJECTS.into_iter().find(|(.., i)| *i == id) else {
            return;
        };
        for prop in props {
            let (key, new) = match prop {
                // Of the message
                Prop::Value { key, .. } if key == "seat" => continue,
                Prop::Value { key, value } => {
                    (key, Some(Setting::new(Setting::guess(value), &**value)))
                }
                Prop::Boolean { key } => (key, Some(Setting::new("bool", "true"))),
                Prop::Remove { key } => (key, None),
            };
            if let Err(e) = self.store.set(domain, key, new) {
                tracing::warn!("{e}");
            }
        }
    }

    fn update(&mut self, input: Input) {
        let commands = match input {
            Input::Commands(commands) => commands,
            Input::Changed => return self.store.read(),
        };
        for command in commands {
            match command {
                Command::Message {
                    kind,
                    target,
                    props,
                    ..
                } => match kind.as_str() {
                    "set" if self.wishes.contains_key(&*target) => {
                        self.set_wish(&target, true, &props);
                    }
                    "unset" => self.set_wish(&target, false, &props),
                    "set" => self.set_props(&target, &props),
                    _ => {}
                },
                Command::Upsert { kind, id, props } if kind == "setting" => {
                    let old = self.wishes.remove(&*id);
                    let is_same = old.as_ref().is_some_and(|o| o.props == props);
                    let told = old.filter(|_| is_same).and_then(|o| o.told);
                    self.wishes.insert(id.to_string(), Wish { props, told });
                }
                Command::Patch { kind, id, props } if kind == "setting" => {
                    if let Some(wish) = self.wishes.get_mut(&*id) {
                        for prop in props {
                            wish.props.retain(|p| p.key() != prop.key());
                            if !matches!(prop, Prop::Remove { .. }) {
                                wish.props.push(prop);
                            }
                        }
                        wish.told = None;
                    }
                }
                Command::Destroy { kind, id } if kind == "setting" => {
                    self.wishes.remove(&*id);
                }
                Command::Event { kind, seq, .. } => {
                    self.out.batch(|em| em.ack(kind.as_str(), seq, &[]));
                }
                _ => {}
            }
        }
    }
}

fn watch(folders: &[PathBuf], sender: Sender<Input>) -> Option<notify::RecommendedWatcher> {
    use notify::Watcher;
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        if event.is_ok_and(|e| !e.kind.is_access()) {
            let _ = sender.send(Input::Changed);
        }
    })
    .ok()?;
    for (i, folder) in folders.iter().enumerate() {
        if i == 0 {
            let _ = std::fs::create_dir_all(folder);
        }
        if folder.is_dir()
            && let Err(e) = watcher.watch(folder, notify::RecursiveMode::NonRecursive)
        {
            tracing::warn!("can't watch {}: {e}", folder.display());
        }
    }
    Some(watcher)
}

fn run(store: Store) {
    let (sender, inputs) = mpsc::channel();
    let _watcher = watch(store.folders(), sender.clone());
    let mut settings = Settings::new(SharedOut::new(io::stdout()), store);
    settings.start();
    settings.show();
    std::thread::spawn(move || {
        // Nobody listens any more if everything ends.
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
        std::process::exit(0);
    });
    while let Ok(input) = inputs.recv() {
        if matches!(input, Input::Changed) {
            // Writing a file takes several steps.
            std::thread::sleep(Duration::from_millis(30));
        }
        settings.update(input);
        while let Ok(more) = inputs.try_recv() {
            settings.update(more);
        }
        settings.show();
    }
}

fn main() -> ExitCode {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let store = Store::new(Store::usual_folders());
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if arguments.is_empty() {
        run(store);
        return ExitCode::SUCCESS;
    }
    // The daemon notices when a file changes, so there is no need to talk to it.
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match command::run(store, &arguments) {
        Ok(text) => {
            print!("{text}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("byo-settings: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo::parser::parse;

    #[test]
    fn everyone_hears_about_what_they_asked_for() {
        let folder = std::env::temp_dir().join(format!("byo-settings-{}", std::process::id()));
        let (out, take) = byo_kit::out::test_out();
        let mut settings = Settings::new(out, Store::new(vec![folder.clone()]));
        let mut send = |text: &str| {
            settings.update(Input::Commands(parse(text).unwrap()));
            settings.show();
            take()
        };
        let out = send("");
        assert!(out.contains("+appearance look accent="), "{out}");
        assert!(out.contains("+key-bindings keys style=mac"), "{out}");
        let out = send(".set settings:look color-scheme=light reduced-motion seat=c:s");
        assert!(out.contains("color-scheme=light"), "{out}");
        assert!(
            out.contains(" reduced-motion ") && !out.contains("seat"),
            "{out}"
        );

        let out = send(
            "+setting dock:s key=size default=48 +setting a:x domain=dock key=size
             +setting a:look domain=appearance key=color-scheme",
        );
        assert!(out.contains("dock:s value=48 unset"), "{out}");
        assert!(out.contains("a:look value=light type=string"), "{out}");
        // Whoever changes it knows it.
        let out = send(".set dock:s value=64");
        assert!(out.contains("a:x value=64 type=number"), "{out}");
        assert!(!out.contains("dock:s"), "{out}");
        assert_eq!(send(".set dock:s value=64"), "");
        let out = send(".set look ~color-scheme");
        assert!(out.contains("a:look value=dark"), "{out}");
        assert!(!out.contains("dock"), "{out}");
        let out = send(".set dock:s value=many");
        assert!(
            out.contains("dock:s value=64"),
            "that isn't a number: {out}"
        );
        let out = send("-setting a:x .unset dock:s");
        assert!(!out.contains("a:x"), "{out}");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
