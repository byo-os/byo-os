//! The hub of Ladybird, which is the part of its browser without windows.
//!
//! It is a process of its own, started like by Ladybird's own user interface, with a [connection](crate::platform)
//! for [messages](crate::wire). It starts the others: those that draw pages, run scripts and use the network
//! are all in sandboxes. See `WEBVIEW.md`.

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use byo_kit::component::{Component, list};

use crate::extension::Extension;
use crate::platform;
use crate::record;
use crate::theme::Look;
use crate::wire::{Kind, Reader, Schema, Unreadable, Value, Writer};

/// The version that the schema is for. `engine/fetch.sh` downloads it.
pub const VERSION: &str = "2026.52.0";
const SCHEMA: &str = include_str!("../engine/2026.52.0.schema");

/// How long an answer may take
const PATIENCE: Duration = Duration::from_secs(8);

/// All messages, as the engine writes them on this system
pub fn schema() -> Schema {
    // What comes later replaces what was there.
    Schema::parse(&format!("{SCHEMA}\n{}\n", platform::SCHEMA))
}

/// Where the hub is, if it has the right version
pub fn find() -> Option<PathBuf> {
    let name = format!("ladybird-{VERSION}");
    let given = std::env::var_os("BYO_LADYBIRD").map(PathBuf::from);
    let home = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/share")));
    let places = given
        .into_iter()
        .chain(home.map(|data| data.join("byo").join(&name)))
        .chain([
            PathBuf::from("/usr/lib/byo").join(&name),
            PathBuf::from("/usr/local/lib/byo").join(&name),
        ])
        .chain([PathBuf::from(platform::INSTALLED)]);
    places
        .map(|place| place.join(platform::HUB))
        .find(|hub| version(hub).as_deref() == Some(VERSION))
}

fn version(hub: &Path) -> Option<String> {
    let output = Command::new(hub).arg("--version").output().ok()?;
    String::from_utf8_lossy(&output.stdout)
        .split_whitespace()
        .last()
        .map(str::to_owned)
}

/// What can go wrong
#[derive(Debug)]
pub enum Trouble {
    Io(io::Error),
    Unreadable(String),
    /// It has ended, for example as a browser with the same profile already runs.
    Ended,
}

impl From<io::Error> for Trouble {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<Unreadable> for Trouble {
    fn from(Unreadable(why): Unreadable) -> Self {
        Self::Unreadable(why)
    }
}

impl std::fmt::Display for Trouble {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(f, "{error}"),
            Self::Unreadable(why) => write!(f, "{why}"),
            Self::Ended => write!(f, "The web engine quit unexpectedly."),
        }
    }
}

/// What shows pages. Tests have one that does nothing.
pub trait Engine {
    fn send(&self, name: &str, values: Value);
    fn ask(&self, name: &str, values: Value) -> Option<Value>;

    /// Another [style sheet](crate::style) for pages. Returns whether they can have one. The engine has to be told with
    /// [`extension::SIGNAL`](crate::extension::SIGNAL) then.
    fn set_sheet(&self, _sheet: &str) -> bool {
        false
    }

    /// Something for a script of ours in a page, see [`bridge`](crate::bridge). `port` is from what it said.
    fn tell_page(&self, _port: u64, _message: &serde_json::Value) {}
}

impl Engine for Hub {
    fn send(&self, name: &str, values: Value) {
        Self::send(self, name, values);
    }

    fn ask(&self, name: &str, values: Value) -> Option<Value> {
        Self::ask(self, name, values)
            .map_err(|error| tracing::warn!("{name}: {error}"))
            .ok()
    }

    fn set_sheet(&self, sheet: &str) -> bool {
        let Some(extension) = &self.extension else {
            return false;
        };
        extension
            .set_sheet(sheet)
            .map_err(|error| tracing::warn!("can't write a style sheet: {error}"))
            .is_ok()
    }

    fn tell_page(&self, port: u64, message: &serde_json::Value) {
        let extension = self.extension.as_ref();
        if let Some(bridge) = extension.and_then(|e| e.bridge.as_ref()) {
            bridge.tell(port, message);
        }
    }
}

/// The connection to it. It ends when this is dropped.
pub struct Hub {
    schema: Arc<Schema>,
    link: platform::Sender,
    answers: Mutex<Receiver<(String, Value)>>,
    child: Child,
    /// Ours in the engine, if it was started with that
    extension: Option<Extension>,
}

impl Hub {
    /// Starts it. What it says goes to `tell`, and nothing once it has ended. One that is `cut_off` has no network, for
    /// which the system has to help, see [`platform::can_cut_off`].
    pub fn start(
        hub: &Path,
        arguments: &[String],
        info: &Value,
        cut_off: bool,
        extension: Option<Extension>,
        tell: impl FnMut(Option<(String, Value)>) + Send + 'static,
    ) -> Result<Self, Trouble> {
        let schema = Arc::new(schema());
        let mut encoded = Writer::default();
        encoded.value(&schema, &Kind::Named("Hub::UIInfo".into()), info)?;
        let encoded: String = encoded
            .bytes
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();

        let mut command = Command::new(hub);
        command
            .args(arguments)
            .arg(format!("--ui-info={encoded}"))
            .arg(format!("--ui-pid={}", std::process::id()))
            .stdin(std::process::Stdio::null())
            // Ours is for commands.
            .stdout(std::process::Stdio::from(io::stderr()));
        if let Some(extension) = &extension {
            command.arg(extension.argument());
            command.envs(extension.bridge.as_ref().map(|b| b.environment()));
        }
        if cut_off {
            platform::cut_off(&mut command);
        }
        let (child, link, receiver) = platform::start(&mut command)?;

        let (sender, answers) = mpsc::channel();
        let for_reading = schema.clone();
        std::thread::spawn(move || read(receiver, &for_reading, &sender, tell));
        Ok(Self {
            schema,
            link,
            answers: Mutex::new(answers),
            child,
            extension,
        })
    }

    /// Sends a message that has no answer. If it has ended, that is known from the other direction.
    pub fn send(&self, name: &str, values: Value) {
        if let Err(trouble) = self.try_send(name, &values) {
            tracing::warn!("could not send {name}: {trouble}");
        }
    }

    fn try_send(&self, name: &str, values: &Value) -> Result<(), Trouble> {
        let Some(message) = self.schema.server.message(name) else {
            return Err(Trouble::Unreadable("there is no such message".into()));
        };
        let written = Writer::message(&self.schema, &self.schema.server, message, values)?;
        self.link.send(written.bytes, written.files)?;
        Ok(())
    }

    /// Asks something, and waits for the answer. Not for use where messages arrive.
    pub fn ask(&self, name: &str, values: Value) -> Result<Value, Trouble> {
        let answers = self.answers.lock().unwrap_or_else(|e| e.into_inner());
        while answers.try_recv().is_ok() {}
        self.try_send(name, &values)?;
        let wanted = format!("{name}.answer");
        loop {
            match answers.recv_timeout(PATIENCE) {
                Ok((name, value)) if name == wanted => return Ok(value),
                Ok(_) => {}
                Err(_) => return Err(Trouble::Ended),
            }
        }
    }
}

impl Drop for Hub {
    fn drop(&mut self) {
        self.link.close();
        // It saves cookies and so on first.
        for _ in 0..40 {
            match self.child.try_wait() {
                Ok(None) => std::thread::sleep(Duration::from_millis(50)),
                _ => return,
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn read(
    receiver: platform::Receiver,
    schema: &Schema,
    answers: &Sender<(String, Value)>,
    mut tell: impl FnMut(Option<(String, Value)>),
) {
    let endpoints = [&schema.client, &schema.server];
    receiver.run(
        |payload, files| match Reader::new(payload, files).message(schema, &endpoints) {
            Ok((name, value)) if name.ends_with(".answer") => {
                let _ = answers.send((name.to_owned(), value));
            }
            Ok((name, value)) => tell(Some((name.to_owned(), value))),
            Err(Unreadable(why)) => tracing::warn!("the hub sent what can't be read: {why}"),
        },
    );
    tell(None);
}

/// What the engine is, and where it is from: `services/components/list/ladybird.toml`
pub static COMPONENT: LazyLock<&Component> = LazyLock::new(|| list::component("ladybird"));

/// What the hub has to know from the start
pub fn info(look: &Look, shortcuts: &[&str]) -> Value {
    let languages = std::env::var("LANG").unwrap_or_default();
    let language = languages
        .split('.')
        .next()
        .unwrap_or_default()
        .replace('_', "-");
    let languages: Vec<Value> = match language.as_str() {
        "" | "C" | "POSIX" => vec!["en-US".into()],
        language => vec![language.into()],
    };
    record! {
        browser_shortcuts: shortcuts.iter().map(|&s| s.into()).collect::<Vec<Value>>(),
        interface_color_scheme: if look.is_dark { "Dark" } else { "Light" },
        scrollbars_always_shown: look.theme.has_bars(),
        supports_selection_clipboard: true,
        supports_private_browsing_windows: true,
        supports_client_side_window_decorations: true,
        preferred_languages: languages,
        // `words.rs` answers.
        has_spell_checker: true,
        spell_checker_learns_for_every_tag: true,
        // As the compositor says in `phase` of `!scroll`. Otherwise, the engine does it by itself after the fingers.
        reports_scroll_momentum: cfg!(target_os = "macos"),
        // It never asks again, so `keys::wheel` sees to it that it isn't if the setting is off.
        scrolls_elastically: true,
    }
}
