//! The menu bars of windows, and what apps with GTK can do. Windows say in `window-bus` objects
//! where that is, or X11 apps tell `com.canonical.AppMenu.Registrar`.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use byo::Prop;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use zbus::message::Header;
use zbus::{Connection, MatchRule, ObjectPath, OwnedObjectPath, OwnedVariant, interface};

use crate::gtk::{Actions, Parts};
use crate::menu::{Item, Menu};
use crate::signals::signals;
use crate::{Event, prop};
use byo_kit::out::{SharedOut, val};

pub const NAME: &str = "com.canonical.AppMenu.Registrar";
pub const PATH: &str = "/com/canonical/AppMenu/Registrar";

/// Apps change several things at once, one after another.
const PAUSE: Duration = Duration::from_millis(40);

#[derive(Default)]
struct All {
    last: u32,
    windows: HashMap<String, Window>,
    registered: Vec<Registered>,
}

/// What an app has told the registrar
struct Registered {
    /// What X11 calls it. On Wayland, that is only a number of the app itself.
    window: u32,
    service: String,
    path: String,
    pid: Option<u32>,
}

impl All {
    /// Where the menus of a window are, with what the registrar knows if the window doesn't know
    /// it itself.
    fn whole(&self, window: &Window) -> Place {
        let mut place = window.place.clone();
        if place.menu_bar.is_some() || place.gtk_menu_bar.is_some() || place.is_dialog {
            return place;
        }
        let mut same: Vec<&Registered> = match (place.x11, place.pid) {
            (Some(x11), _) => self.registered.iter().filter(|r| r.window == x11).collect(),
            (None, Some(pid)) => {
                let is_it = |r: &&Registered| r.pid == Some(pid);
                self.registered.iter().filter(is_it).collect()
            }
            _ => Vec::new(),
        };
        same.sort_by_key(|r| r.window);
        // Apps with several windows make them in the same order as their menus.
        let before = self
            .windows
            .values()
            .filter(|w| w.place.pid == place.pid && !w.place.is_dialog && w.number < window.number);
        let at = match place.x11 {
            // The newest one, as X11 gives numbers again to others, such as the same app after a crash.
            Some(_) => same.len().saturating_sub(1),
            None => before.count(),
        };
        if let Some(found) = same.get(at).or(same.last()) {
            place.service.clone_from(&found.service);
            place.menu_bar = Some(found.path.clone());
        }
        place
    }
}

type Task = (JoinHandle<()>, mpsc::UnboundedSender<Event>);

struct Window {
    number: u32,
    /// What the app calls it if it asks for a dialog
    handles: Vec<String>,
    place: Place,
    /// Where the menus are that are shown
    used: Place,
    task: Option<Task>,
}

/// Where everything about a window is
#[derive(Debug, Clone, Default, PartialEq)]
struct Place {
    window: String,
    x11: Option<u32>,
    pid: Option<u32>,
    is_dialog: bool,
    service: String,
    menu_bar: Option<String>,
    gtk_menu_bar: Option<String>,
    /// `app` and `win`, with their paths
    gtk_actions: Vec<(&'static str, String)>,
}

impl Place {
    /// `id` is that of the object with the props.
    fn new(id: &str, props: &[Prop]) -> Self {
        let of = |name| prop(props, name).map(str::to_owned);
        let paths = [("app", of("gtk-app")), ("win", of("gtk-window"))];
        Self {
            window: match (of("window"), id.split_once(':')) {
                (Some(w), Some((client, _))) if !w.contains(':') => format!("{client}:{w}"),
                (window, _) => window.unwrap_or_default(),
            },
            pid: of("pid").and_then(|p| p.parse().ok()),
            is_dialog: props
                .iter()
                .any(|p| matches!(p, Prop::Boolean { key } if key == "dialog")),
            x11: of("x11").and_then(|x| x.parse().ok()),
            service: of("service").unwrap_or_default(),
            menu_bar: of("menu-bar"),
            gtk_menu_bar: of("gtk-menu-bar"),
            gtk_actions: paths
                .into_iter()
                .filter_map(|(g, p)| Some((g, p?)))
                .collect(),
        }
    }

    fn has_any(&self) -> bool {
        let has_any = self.menu_bar.is_some() || self.gtk_menu_bar.is_some();
        !self.service.is_empty() && (has_any || !self.gtk_actions.is_empty())
    }
}

#[derive(Clone)]
pub struct Windows {
    out: SharedOut,
    connection: Connection,
    all: Arc<Mutex<All>>,
}

impl Windows {
    pub fn new(out: SharedOut, connection: Connection) -> Self {
        let all = Arc::default();
        Self {
            out,
            connection,
            all,
        }
    }

    /// `b3`, `b3-m17` or `b3-actions`
    pub fn event(&self, target: &str, event: Event) {
        let number = target.strip_prefix('b').and_then(|t| t.split('-').next());
        let Some(number) = number.and_then(|n| n.parse::<u32>().ok()) else {
            return;
        };
        let all = self.all.lock().expect("nobody panics with it");
        let window = all.windows.values().find(|w| w.number == number);
        if let Some((_, events)) = window.and_then(|w| w.task.as_ref()) {
            // It may just have ended.
            let _ = events.send(event);
        }
    }

    /// There is a `window-bus`, or not any more.
    pub fn change(&self, id: &str, props: Option<&[Prop]>) {
        let mut all = self.all.lock().expect("nobody panics with it");
        match props {
            Some(props) => {
                let place = Place::new(id, props);
                let handles = prop(props, "handles").unwrap_or_default();
                let handles = handles.split(' ').map(str::to_owned).collect();
                if let Some(window) = all.windows.get_mut(id) {
                    window.place = place;
                    window.handles = handles;
                } else {
                    all.last += 1;
                    let window = Window {
                        number: all.last,
                        handles,
                        place,
                        used: Place::default(),
                        task: None,
                    };
                    all.windows.insert(id.to_owned(), window);
                }
            }
            None => {
                if let Some(mut window) = all.windows.remove(id) {
                    self.end(&mut window);
                }
            }
        }
        self.settle(&mut all);
    }

    /// The window that a portal is told about, such as `wayland:0123abc` or `x11:1a2b`. An app may
    /// have asked for that only just now, so this waits for a moment.
    pub async fn find(&self, parent: &str) -> Option<String> {
        let (kind, handle) = parent.split_once(':').filter(|(_, h)| !h.is_empty())?;
        let x11 = u32::from_str_radix(handle.trim_start_matches("0x"), 16).ok();
        for _ in 0..10 {
            {
                let all = self.all.lock().expect("nobody panics with it");
                let found = all.windows.values().find(|w| match kind {
                    "wayland" => w.handles.iter().any(|h| h == handle),
                    "x11" => x11.is_some() && w.place.x11 == x11,
                    _ => false,
                });
                if let Some(window) = found {
                    return Some(window.place.window.clone());
                }
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
        None
    }

    /// Begin again with all windows whose menus are elsewhere now.
    fn settle(&self, all: &mut All) {
        let used: Vec<(String, Place)> = (all.windows.iter())
            .map(|(id, window)| (id.clone(), all.whole(window)))
            .collect();
        for (id, place) in used {
            let window = all.windows.get_mut(&id).expect("it is there");
            if window.used != place {
                self.end(window);
                if place.has_any() {
                    window.task = Some(self.start(window.number, place.clone()));
                }
                window.used = place;
            }
        }
    }

    fn start(&self, number: u32, place: Place) -> Task {
        let (events, received) = mpsc::unbounded_channel();
        let bar = Bar {
            id: format!("b{number}"),
            place,
            connection: self.connection.clone(),
            out: self.out.clone(),
            ids: HashSet::new(),
            menu: None,
            actions: Actions::default(),
            parts: None,
            names: None,
            does: HashMap::new(),
        };
        let task = tokio::spawn(async move {
            let service = bar.place.service.clone();
            if let Err(e) = bar.run(received).await {
                tracing::debug!("there is something wrong with the menus of {service}: {e}");
            }
        });
        (task, events)
    }

    fn end(&self, window: &mut Window) {
        if let Some((task, _)) = window.task.take() {
            task.abort();
            let id = format!("b{}", window.number);
            // Nothing happens if they aren't there.
            self.out.batch(|em| {
                em.destroy("menu", &id)?;
                em.destroy("app-actions", &format!("{id}-actions"))
            });
        }
    }
}

#[interface(name = "com.canonical.AppMenu.Registrar")]
impl Windows {
    async fn register_window(
        &self,
        window: u32,
        path: ObjectPath<'_>,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
    ) {
        let service = header.sender().map(|s| s.to_string()).unwrap_or_default();
        let bus = Some("org.freedesktop.DBus");
        let method = "GetConnectionUnixProcessID";
        let pid = connection
            .call_method(bus, "/org/freedesktop/DBus", bus, method, &service)
            .await;
        let pid = pid.ok().and_then(|p| p.body().deserialize::<u32>().ok());
        let new = Registered {
            window,
            service,
            path: path.to_string(),
            pid,
        };
        let mut all = self.all.lock().expect("nobody panics with it");
        // Many programs can call theirs 1.
        all.registered
            .retain(|r| r.window != window || r.service != new.service);
        all.registered.push(new);
        self.settle(&mut all);
    }

    fn unregister_window(&self, window: u32, #[zbus(header)] header: Header<'_>) {
        let service = header.sender().map(|s| s.to_string()).unwrap_or_default();
        let mut all = self.all.lock().expect("nobody panics with it");
        all.registered
            .retain(|r| r.window != window || r.service != service);
        self.settle(&mut all);
    }

    fn get_menu_for_window(&self, window: u32) -> (String, OwnedObjectPath) {
        let all = self.all.lock().expect("nobody panics with it");
        let found = all.registered.iter().rfind(|r| r.window == window);
        let (service, path) = found
            .map(|r| (r.service.clone(), r.path.clone()))
            .unwrap_or_default();
        (service, OwnedObjectPath::try_from(path).unwrap_or_default())
    }
}

/// The menus of one window
struct Bar {
    /// Of the `menu`.
    id: String,
    place: Place,
    connection: Connection,
    out: SharedOut,
    /// Items that there are now
    ids: HashSet<i32>,
    /// What was sent last
    menu: Option<Item>,
    actions: Actions,
    parts: Option<Parts>,
    names: Option<[String; 3]>,
    /// What items of GTK do
    does: HashMap<i32, (String, Option<OwnedVariant>)>,
}

impl Bar {
    async fn run(mut self, mut events: mpsc::UnboundedReceiver<Event>) -> zbus::Result<()> {
        let rule = MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .sender(self.place.service.as_str())
            .build()?;
        let mut signals = signals(rule, &self.connection).await?;
        let menu = match self.place.menu_bar.clone() {
            Some(path) => Some(Menu::new(&self.connection, &self.place.service, &path).await?),
            None => None,
        };
        self.read(menu.as_ref()).await;
        loop {
            tokio::select! {
                event = events.recv() => {
                    let Some(event) = event else { return Ok(()) };
                    self.event(menu.as_ref(), event).await;
                }
                signal = signals.recv() => {
                    let Some(signal) = signal else { return Ok(()) };
                    if !self.is_ours(&signal.header()) {
                        continue;
                    }
                    // What else comes in the meantime is about the same.
                    tokio::time::sleep(PAUSE).await;
                    while signals.try_recv().is_ok() {}
                    self.read(menu.as_ref()).await;
                }
            }
        }
    }

    /// The same program has other windows.
    fn is_ours(&self, header: &Header<'_>) -> bool {
        let path = header.path().map(|p| p.as_str()).unwrap_or_default();
        let of = |name: &str| header.interface().is_some_and(|i| i.as_str() == name);
        let is_menu = |menu: &Option<String>| menu.as_deref() == Some(path);
        (of("com.canonical.dbusmenu") && is_menu(&self.place.menu_bar))
            || (of("org.gtk.Menus") && is_menu(&self.place.gtk_menu_bar))
            || (of("org.gtk.Actions") && self.place.gtk_actions.iter().any(|(_, p)| p == path))
    }

    async fn read(&mut self, menu: Option<&Menu>) {
        let service = self.place.service.clone();
        if !self.place.gtk_actions.is_empty() {
            let paths = self.place.gtk_actions.iter();
            let paths: Vec<_> = paths.map(|(g, p)| (*g, p.as_str())).collect();
            self.actions = Actions::read(&self.connection, &service, &paths).await;
            self.write_actions();
        }
        if let Some(menu) = menu {
            match menu.read().await {
                Ok(item) => self.write(item),
                Err(e) => tracing::debug!("{service} has no menu bar: {e}"),
            }
        } else if let Some(path) = self.place.gtk_menu_bar.clone() {
            match Parts::read(&self.connection, &service, &path).await {
                Ok(parts) => {
                    let (item, does) = parts.menu(&self.actions);
                    self.does = does;
                    self.write(item);
                    if let Some(old) = self.parts.replace(parts) {
                        old.stop(&self.connection, &service, &path).await;
                    }
                }
                Err(e) => tracing::debug!("{service} has no menu bar: {e}"),
            }
        }
    }

    fn write_actions(&mut self) {
        let names = self.actions.names();
        if self.names.as_ref() == Some(&names) {
            return;
        }
        let mut props = vec![val("window", &*self.place.window)];
        for (name, value) in ["names", "disabled", "checked"].into_iter().zip(&names) {
            if !value.is_empty() {
                props.push(val(name, &**value));
            }
        }
        let id = format!("{}-actions", self.id);
        self.out.batch(|em| em.upsert("app-actions", &id, &props));
        self.names = Some(names);
    }

    fn write(&mut self, item: Item) {
        if self.menu.as_ref() == Some(&item) {
            return;
        }
        let ids = item.ids();
        let window = [val("window", &*self.place.window)];
        let id = &self.id;
        self.out.batch(|em| {
            for gone in self.ids.difference(&ids) {
                em.destroy("menu-item", &format!("{id}-m{gone}"))?;
            }
            if ids.is_empty() {
                // It would hide what someone has defined.
                return em.destroy("menu", id);
            }
            em.upsert_with("menu", id, &window, |em| item.write_items(em, id))
        });
        self.ids = ids;
        self.menu = Some(item);
    }

    async fn event(&mut self, menu: Option<&Menu>, event: Event) {
        let service = &self.place.service;
        if event.kind == "activate-action" {
            let name = prop(&event.props, "name").unwrap_or_default();
            let target = prop(&event.props, "target");
            let target = target.and_then(|t| self.actions.target(name, t));
            let actions = &self.actions;
            actions
                .activate(&self.connection, service, name, target)
                .await;
            return;
        }
        let item = event.target.split_once("-m");
        let Some(item) = item.and_then(|(_, i)| i.parse::<i32>().ok()) else {
            return;
        };
        match (event.kind.as_str(), menu) {
            ("activate", Some(menu)) => menu.send(item, "clicked").await,
            ("activate", None) => {
                if let Some((name, target)) = self.does.get(&item) {
                    let target = target.as_ref().and_then(|t| t.try_clone().ok());
                    let target = target.map(|t| t.into());
                    let actions = &self.actions;
                    actions
                        .activate(&self.connection, service, name, target)
                        .await;
                }
            }
            ("open-menu", Some(menu)) => {
                menu.open(item).await;
                self.read(Some(menu)).await;
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whose_menu_it_is() {
        let mut all = All::default();
        let mut add = |number: u32, props: &[Prop]| {
            let window = Window {
                number,
                handles: Vec::new(),
                place: Place::new("w:x", props),
                used: Place::default(),
                task: None,
            };
            all.windows.insert(number.to_string(), window);
        };
        add(1, &[val("window", "a"), val("pid", "7")]);
        add(
            2,
            &[
                val("window", "d"),
                val("pid", "7"),
                byo_kit::out::flag("dialog"),
            ],
        );
        add(3, &[val("window", "b"), val("pid", "7")]);
        add(4, &[val("window", "c"), val("x11", "9")]);
        let mut register = |window: u32, path: &str, pid: u32| {
            all.registered.push(Registered {
                window,
                service: ":1.5".into(),
                path: path.into(),
                pid: Some(pid),
            });
        };
        register(5, "/two", 7);
        register(2, "/one", 7);
        register(9, "/x11", 8);
        let of = |id: &str| all.whole(&all.windows[id]).menu_bar;
        assert_eq!(of("1").as_deref(), Some("/one"));
        assert_eq!(of("2"), None);
        assert_eq!(of("3").as_deref(), Some("/two"));
        assert_eq!(of("4").as_deref(), Some("/x11"));
        assert_eq!(all.windows["1"].place.window, "w:a");
    }
}
