//! Loudspeakers, microphones and what plays, from CoreAudio.
//!
//! macOS only lets others see which apps play or record something. Their volume and where they play to can only be
//! changed by taking away their sound with a process tap (macOS 14.2 and later), playing it again in a device of
//! our own, and asking people for the permission to record audio for that. That isn't done yet, so these
//! have the flag `fixed`. It would go into this file and `core_audio.rs`; nobody else has to know about it.
//!
//! This has what doesn't need CoreAudio itself, so that it can be tested everywhere.

use std::sync::OnceLock;
use std::sync::mpsc::{Sender, channel};
use std::thread::Thread;

use byo::Prop;
use byo_kit::out::{clean, flag, val};
use byo_kit::props::get;

/// All there is now
pub type News = Snapshot;

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Snapshot {
    pub devices: Vec<Device>,
    pub apps: Vec<App>,
}

/// One direction of a device, as some have both
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Device {
    pub id: u32,
    pub is_output: bool,
    pub name: String,
    pub is_chosen: bool,
    /// Some have none that a program can change, such as many displays.
    pub volume: Option<f32>,
    /// The same
    pub is_muted: Option<bool>,
}

/// A process that plays or records something
#[derive(Debug, Default, Clone, PartialEq)]
pub struct App {
    pub id: u32,
    pub is_output: bool,
    /// Its program, and what it says it is
    pub path: String,
    pub bundle: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Order {
    Volume(u32, bool, f32),
    Mute(u32, bool, bool),
    Choose(u32, bool),
}

/// The thread that looks for what is new, to wake it
pub static LISTENER: OnceLock<Thread> = OnceLock::new();

#[derive(Default)]
pub struct Sound {
    now: Option<Snapshot>,
    orders: Option<Sender<Order>>,
}

/// The number that both directions of something have in their ID
fn number(id: u32, is_output: bool) -> u64 {
    u64::from(id) * 2 + u64::from(!is_output)
}

/// What an app is called, from where its program is. `None` for parts of the system that nobody knows
fn name(path: &str, bundle: &str) -> Option<String> {
    // Those of Safari and of all others that show websites have the same program for that.
    if bundle.starts_with("com.apple.WebKit") {
        return Some(byo_kit::tr!("Web Content").to_owned());
    }
    // Helpers are in the app that they are for.
    let mut parts = path.split('/');
    let name = parts.find_map(|part| part.strip_suffix(".app"))?;
    (!name.is_empty()).then(|| clean(name, 200))
}

impl Sound {
    pub fn change(&mut self, news: Option<News>) {
        self.now = news;
    }

    pub fn objects(&self) -> Vec<(&'static str, String, Vec<Prop>)> {
        let Some(now) = &self.now else {
            return Vec::new();
        };
        let system = vec![val("name", "CoreAudio"), flag("streams")];
        let mut all = vec![("audio-system", "audio".to_owned(), system)];
        for device in &now.devices {
            let mut props = vec![
                val("name", clean(&device.name, 200)),
                val(
                    "direction",
                    if device.is_output { "output" } else { "input" },
                ),
            ];
            props.extend(device.is_chosen.then(|| flag("chosen")));
            let volume = device.volume.unwrap_or(1.0);
            let volume = (f64::from(volume) * 100.0).round() / 100.0;
            props.push(val("volume", volume.to_string()));
            props.extend(device.volume.is_none().then(|| flag("fixed")));
            props.extend((device.is_muted == Some(true)).then(|| flag("muted")));
            let id = format!("sound{}", number(device.id, device.is_output));
            all.push(("audio-device", id, props));
        }
        let mut names = Vec::new();
        for app in &now.apps {
            let Some(name) = name(&app.path, &app.bundle) else {
                continue;
            };
            // Nothing can be done with each of them, so once is enough.
            let key = (name.clone(), app.is_output);
            if names.contains(&key) {
                continue;
            }
            names.push(key);
            let props = vec![
                val("name", name),
                val("app-id", clean(&app.bundle, 200)),
                val("direction", if app.is_output { "output" } else { "input" }),
                flag("fixed"),
            ];
            let id = format!("sound{}", number(app.id, app.is_output));
            all.push(("audio-stream", id, props));
        }
        all
    }

    fn plan(&self, target: &str, props: &[Prop]) -> Vec<Order> {
        let id = target.strip_prefix("sound").and_then(|id| id.parse().ok());
        let mut devices = self.now.iter().flat_map(|n| &n.devices);
        let found = devices.find(|d| Some(number(d.id, d.is_output)) == id);
        let Some(Device { id, is_output, .. }) = found else {
            return Vec::new();
        };
        let volume = get(props, "volume").and_then(|v| v.parse::<f32>().ok());
        let volume = volume.filter(|v| v.is_finite()).map(|v| v.clamp(0.0, 1.0));
        let muted = get(props, "muted").map(|m| m == "true");
        let is_chosen = get(props, "chosen") == Some("true");
        let orders = [
            volume.map(|v| Order::Volume(*id, *is_output, v)),
            muted.map(|m| Order::Mute(*id, *is_output, m)),
            is_chosen.then_some(Order::Choose(*id, *is_output)),
        ];
        orders.into_iter().flatten().collect()
    }

    /// Something for one of them. Returns whether it was for us.
    pub fn message(&mut self, kind: &str, target: &str, props: &[Prop]) -> bool {
        let is_ours = ["sound", "port"].iter().any(|start| {
            let number = target.strip_prefix(start);
            number.is_some_and(|n| n.parse::<u64>().is_ok())
        });
        if kind == "set" && is_ours {
            let orders = self.plan(target, props);
            let sender = self.orders.get_or_insert_with(|| {
                let (sender, orders) = channel::<Order>();
                std::thread::spawn(move || {
                    for order in orders {
                        apply(order);
                        // It should be seen at once.
                        if let Some(listener) = LISTENER.get() {
                            listener.unpark();
                        }
                    }
                });
                sender
            });
            for order in orders {
                let _ = sender.send(order);
            }
        }
        is_ours
    }

    /// Listening to a microphone needs a permission here, and to apps, a tap. So there are no levels.
    pub fn level(&mut self, _: &str) -> Option<f64> {
        None
    }

    pub fn tidy(&mut self) {}
}

#[cfg(target_os = "macos")]
pub use crate::core_audio::listen;

#[cfg(target_os = "macos")]
use crate::core_audio::apply;

/// Tests don't change what the computer does.
#[cfg(not(target_os = "macos"))]
fn apply(_: Order) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_apps() {
        let name = |path| name(path, "org.example.App");
        assert_eq!(
            name("/Applications/Music Box.app/Contents/MacOS/x").as_deref(),
            Some("Music Box")
        );
        let helper = "/Applications/Web.app/Contents/Frameworks/Web Helper.app/Contents/MacOS/h";
        assert_eq!(name(helper).as_deref(), Some("Web"));
        assert_eq!(name("/usr/sbin/coreaudiod"), None);
        assert_eq!(name("/.app/x"), None);
        assert!(super::name("/System/x.xpc/y", "com.apple.WebKit.GPU").is_some());
    }

    #[test]
    fn devices_and_apps() {
        let device = |is_output, volume| Device {
            id: 40,
            is_output,
            name: "Headset".into(),
            is_chosen: is_output,
            volume,
            is_muted: Some(!is_output),
        };
        let app = |id| App {
            id,
            is_output: true,
            path: "/Applications/Web.app/Contents/MacOS/Web".into(),
            bundle: "org.example.Web".into(),
        };
        let mut sound = Sound::default();
        assert!(sound.objects().is_empty());
        sound.change(Some(Snapshot {
            devices: vec![device(true, Some(0.504)), device(false, None)],
            apps: vec![app(7), app(8)],
        }));
        let shown: Vec<_> = sound.objects().iter().map(|o| format!("{o:?}")).collect();
        assert_eq!(shown.len(), 4, "{shown:?}");
        assert!(shown[1].contains("sound80") && shown[1].contains("0.5"));
        assert!(shown[1].contains("chosen") && !shown[1].contains("fixed"));
        assert!(shown[2].contains("sound81") && shown[2].contains("muted"));
        assert!(shown[2].contains("fixed") && shown[3].contains("fixed"));

        let props = [
            val("volume", "2"),
            val("muted", "false"),
            val("chosen", "true"),
        ];
        assert_eq!(
            sound.plan("sound81", &props),
            [
                Order::Volume(40, false, 1.0),
                Order::Mute(40, false, false),
                Order::Choose(40, false)
            ]
        );
        // Apps can't be changed, and neither can what isn't there.
        assert!(sound.plan("sound14", &props).is_empty());
        assert!(sound.plan("sound1", &props).is_empty());
        assert!(!sound.message("set", "backlight", &props));
        assert!(sound.message("link", "sound80", &[]));
    }
}
