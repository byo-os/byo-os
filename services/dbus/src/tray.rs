//! `StatusNotifierItem`: each one is a `tray-item`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use byo::Prop;
use futures_util::StreamExt;
use tokio::sync::mpsc;
use zbus::message::Header;
use zbus::{Connection, MatchRule, MessageStream, OwnedVariant, Variant, fdo, interface};

use crate::markup::plain;
use crate::menu::Menu;
use crate::signals::signals;
use crate::{Event, prop};
use byo_kit::icons::{self, Picture};
use byo_kit::out::{Image, SharedOut, clean, flag, val};

pub const NAME: &str = "org.kde.StatusNotifierWatcher";
pub const PATH: &str = "/StatusNotifierWatcher";
const ITEM: &str = "org.kde.StatusNotifierItem";
const ITEM_PATH: &str = "/StatusNotifierItem";

/// Apps change several things at once, one after another.
const PAUSE: Duration = Duration::from_millis(30);

type Props = HashMap<String, OwnedVariant>;

#[derive(Default)]
struct All {
    last: u32,
    /// The name and path of each, the number of its object, and where to send events.
    items: Vec<(String, String, u32, mpsc::UnboundedSender<Event>)>,
}

#[derive(Clone)]
pub struct Tray {
    out: SharedOut,
    all: Arc<Mutex<All>>,
}

impl Tray {
    pub fn new(out: SharedOut) -> Self {
        let all = Arc::default();
        Self { out, all }
    }

    /// `t3`, `t3-menu` or `t3-m17`
    pub fn event(&self, target: &str, event: Event) {
        let number = target.strip_prefix('t').and_then(|t| t.split('-').next());
        let Some(number) = number.and_then(|n| n.parse::<u32>().ok()) else {
            return;
        };
        let all = self.all.lock().expect("nobody panics with it");
        if let Some((.., events)) = all.items.iter().find(|i| i.2 == number) {
            // It may just have ended.
            let _ = events.send(event);
        }
    }

    fn add(&self, connection: &Connection, name: &str, path: &str) -> bool {
        let mut all = self.all.lock().expect("nobody panics with it");
        if all.items.iter().any(|(n, p, ..)| n == name && p == path) {
            return false;
        }
        all.last += 1;
        let (events, received) = mpsc::unbounded_channel();
        let number = all.last;
        all.items
            .push((name.to_owned(), path.to_owned(), number, events));
        let item = Item {
            id: format!("t{number}"),
            name: name.to_owned(),
            path: path.to_owned(),
            connection: connection.clone(),
            out: self.out.clone(),
            icon: None,
            shown: Vec::new(),
            menu: None,
            is_open: false,
            has_items: false,
        };
        let tray = self.clone();
        tokio::spawn(async move {
            let service = format!("{}{}", item.name, item.path);
            if let Err(e) = item.run(received).await {
                tracing::debug!("there is something wrong with the tray icon {service}: {e}");
            }
            tray.remove(number).await;
        });
        true
    }

    async fn remove(&self, number: u32) {
        let mut all = self.all.lock().expect("nobody panics with it");
        all.items.retain(|i| i.2 != number);
    }

    fn services(&self) -> Vec<String> {
        let all = self.all.lock().expect("nobody panics with it");
        all.items
            .iter()
            .map(|(n, p, ..)| format!("{n}{p}"))
            .collect()
    }
}

#[interface(name = "org.kde.StatusNotifierWatcher")]
impl Tray {
    async fn register_status_notifier_item(
        &self,
        service: &str,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
    ) -> fdo::Result<()> {
        // Some say what they are called, others where their object is.
        let sender = header.sender().map(|s| s.to_string()).unwrap_or_default();
        let (name, path) = match service.find('/') {
            Some(0) => (sender.as_str(), service),
            Some(at) => service.split_at(at),
            None => (service, ITEM_PATH),
        };
        if self.add(connection, name, path) {
            let service = format!("{name}{path}");
            tell(connection, "StatusNotifierItemRegistered", &service).await;
        }
        Ok(())
    }

    fn register_status_notifier_host(&self, _service: &str) {}

    #[zbus(property)]
    fn registered_status_notifier_items(&self) -> Vec<String> {
        self.services()
    }

    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn protocol_version(&self) -> i32 {
        0
    }
}

async fn tell(connection: &Connection, signal: &str, service: &String) {
    let to = None::<&str>;
    let result = connection.emit_signal(to, PATH, NAME, signal, service);
    if let Err(e) = result.await {
        tracing::warn!("can't tell about a tray icon: {e}");
    }
}

struct Item {
    /// Of the object.
    id: String,
    name: String,
    path: String,
    connection: Connection,
    out: SharedOut,
    icon: Option<(Picture, Image)>,
    /// The props of the object, if there is one.
    shown: Vec<Prop>,
    menu: Option<(String, Menu)>,
    /// Whether the menu is.
    is_open: bool,
    /// Whether there is an object for it.
    has_items: bool,
}

impl Item {
    async fn call(&self, method: &str, body: &(impl serde::Serialize + zbus::Type)) -> bool {
        let (name, path) = (self.name.as_str(), self.path.as_str());
        let result = self
            .connection
            .call_method(Some(name), path, Some(ITEM), method, body);
        // Some never answer.
        let result = tokio::time::timeout(Duration::from_secs(1), result).await;
        !matches!(result, Ok(Err(zbus::Error::MethodError(..))))
    }

    async fn props(&self) -> zbus::Result<Props> {
        let (name, path) = (self.name.as_str(), self.path.as_str());
        let all = Some("org.freedesktop.DBus.Properties");
        let connection = &self.connection;
        let answer = connection.call_method(Some(name), path, all, "GetAll", &ITEM);
        answer.await?.body().deserialize::<Props>()
    }

    async fn run(mut self, mut events: mpsc::UnboundedReceiver<Event>) -> zbus::Result<()> {
        let rule = MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .sender(self.name.as_str())
            .build()?;
        let mut signals = signals(rule, &self.connection).await?;
        let rule = MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .sender("org.freedesktop.DBus")
            .member("NameOwnerChanged")
            .add_arg(self.name.as_str())
            .build()?;
        let mut owners = MessageStream::for_match_rule(rule, &self.connection, None).await?;
        let result = self.refresh().await;
        while result.is_ok() {
            tokio::select! {
                event = events.recv() => match event {
                    Some(event) => self.event(event).await,
                    None => break,
                },
                signal = signals.recv() => {
                    let Some(signal) = signal else { break };
                    let is_menu = |signal: &zbus::Message| {
                        let header = signal.header();
                        header.interface().is_some_and(|i| i.as_str() == "com.canonical.dbusmenu")
                    };
                    let (mut has_menu, mut has_item) = (is_menu(&signal), !is_menu(&signal));
                    // What else comes in the meantime is about the same.
                    tokio::time::sleep(PAUSE).await;
                    while let Ok(next) = signals.try_recv() {
                        has_menu |= is_menu(&next);
                        has_item |= !is_menu(&next);
                    }
                    if has_item && let Err(e) = self.refresh().await {
                        tracing::debug!("{}: {e}", self.name);
                    }
                    if has_menu && self.is_open {
                        self.show_menu().await;
                    }
                }
                owner = owners.next() => {
                    let Some(Ok(owner)) = owner else { break };
                    let changed: (String, String, String) = owner.body().deserialize()?;
                    if changed.2.is_empty() {
                        break;
                    }
                    self.refresh().await?;
                }
            }
        }
        if !self.shown.is_empty() {
            self.out.batch(|em| em.destroy("tray-item", &self.id));
        }
        if let Some((_, image)) = self.icon.take() {
            self.out.lock().forget(image);
        }
        let service = format!("{}{}", self.name, self.path);
        tell(&self.connection, "StatusNotifierItemUnregistered", &service).await;
        result
    }

    /// Look at everything again.
    async fn refresh(&mut self) -> zbus::Result<()> {
        let all = self.props().await?;
        let (mut props, icon, menu) = describe(&all);
        match menu {
            Some(path) if self.menu.as_ref().is_some_and(|(p, _)| *p == path) => {}
            Some(path) => {
                let menu = Menu::new(&self.connection, &self.name, &path).await?;
                self.menu = Some((path, menu));
            }
            None => self.menu = None,
        }
        let mut old = None;
        if self.icon.as_ref().map(|(picture, _)| picture) != icon.as_ref() {
            old = self.icon.take();
            self.icon = icon.map(|picture| {
                let image = self.out.lock().upload(&picture);
                (picture, image)
            });
        }
        props.extend(self.icon.iter().map(|(_, image)| image.prop("icon")));
        if props != self.shown {
            self.out
                .batch(|em| em.upsert("tray-item", &self.id, &props));
            self.shown = props;
        }
        if let Some((_, image)) = old {
            self.out.lock().forget(image);
        }
        Ok(())
    }

    async fn event(&mut self, event: Event) {
        let item = event
            .target
            .split_once("-m")
            .and_then(|(_, i)| i.parse::<i32>().ok());
        if let Some(item) = item {
            let Some((_, menu)) = &self.menu else {
                return;
            };
            match event.kind.as_str() {
                "activate" => {
                    menu.send(item, "clicked").await;
                    self.close_menu().await;
                }
                "open-menu" => {
                    menu.open(item).await;
                    self.show_menu().await;
                }
                _ => {}
            }
            return;
        }
        match event.kind.as_str() {
            "activate" => {
                let is_known = self.call("Activate", &(0i32, 0i32)).await;
                if !is_known {
                    // There is only a menu.
                    self.open_menu().await;
                }
            }
            "activate-secondary" => {
                self.call("SecondaryActivate", &(0i32, 0i32)).await;
            }
            "scroll" => {
                for (name, orientation) in [("delta-y", "vertical"), ("delta-x", "horizontal")] {
                    let delta = prop(&event.props, name).and_then(|d| d.parse::<f64>().ok());
                    if let Some(delta) = delta.filter(|d| *d != 0.0) {
                        // Theirs is that of a wheel, where up is positive.
                        let steps = (delta * -120.0).clamp(-10_000.0, 10_000.0).round() as i32;
                        self.call("Scroll", &(steps, orientation)).await;
                    }
                }
            }
            "open-menu" => self.open_menu().await,
            "close-menu" => self.close_menu().await,
            _ => {}
        }
    }

    async fn open_menu(&mut self) {
        let Some((_, menu)) = &self.menu else {
            // It shows its own, wherever that will be.
            self.call("ContextMenu", &(0i32, 0i32)).await;
            return;
        };
        menu.open(0).await;
        self.is_open = true;
        self.show_menu().await;
    }

    async fn show_menu(&mut self) {
        let Some((_, menu)) = &self.menu else {
            return;
        };
        match menu.read().await {
            Ok(item) => {
                let is_shown = std::mem::replace(&mut self.has_items, true);
                self.out.batch(|em| {
                    if is_shown {
                        // Items may be gone.
                        em.destroy("menu", &format!("{}-menu", self.id))?;
                    }
                    item.write(em, &self.id)
                });
            }
            Err(e) => tracing::warn!("{} has a menu that can't be read: {e}", self.name),
        }
    }

    async fn close_menu(&mut self) {
        if std::mem::take(&mut self.is_open) {
            let id = format!("{}-menu", self.id);
            if std::mem::take(&mut self.has_items) {
                self.out.batch(|em| em.destroy("menu", &id));
            }
            if let Some((_, menu)) = &self.menu {
                menu.send(0, "closed").await;
            }
        }
    }
}

/// The props of the object, its icon, and where its menu is.
fn describe(all: &Props) -> (Vec<Prop>, Option<Picture>, Option<String>) {
    let get = |name: &str| all.get(name).map(|v| -> &Variant<'static> { v });
    let text = |name: &str| {
        get(name)
            .and_then(|v| <&str>::try_from(v).ok())
            .unwrap_or_default()
    };
    let status = match text("Status") {
        "Passive" => "passive",
        "NeedsAttention" => "attention",
        _ => "active",
    };
    let mut props = vec![val("status", status)];
    let mut add = |key: &str, value: String| {
        if !value.trim().is_empty() {
            props.push(val(key, value.trim()));
        }
    };
    add("app-id", clean(text("Id"), 200));
    add("title", clean(text("Title"), 200));

    type Pixels = Vec<(i32, i32, Vec<u8>)>;
    type ToolTip = (String, Pixels, String, String);
    let tip = get("ToolTip").and_then(|v| ToolTip::try_from(v.try_clone().ok()?).ok());
    if let Some((_, _, title, more)) = tip {
        let both = format!("{title}\n{}", plain(&more));
        add("tooltip", clean(&both, 1000));
    }

    let menu = match get("Menu") {
        Some(Variant::ObjectPath(path)) => Some(path.to_string()),
        _ => None,
    };
    // Some have this if there is none.
    let menu = menu.filter(|m| m != "/" && m != "/NO_DBUSMENU");
    if menu.is_some() {
        props.push(flag("has-menu"));
        if get("ItemIsMenu").and_then(|v| bool::try_from(v).ok()) == Some(true) {
            props.push(flag("menu-only"));
        }
    }

    let own = Some(text("IconThemePath")).filter(|p| !p.is_empty());
    let own = own.map(PathBuf::from);
    let icon = |kind: &str| {
        let name = text(&format!("{kind}Name"));
        icons::load(name, own.as_deref(), icons::SIZE).or_else(|| {
            let pixels = get(&format!("{kind}Pixmap"))?.try_clone().ok()?;
            let pixels = Pixels::try_from(pixels).ok()?;
            // The largest is made smaller if it has to be.
            let (width, height, data) = pixels.into_iter().max_by_key(|p| p.0)?;
            Picture::from_argb(width, height, &data)
        })
    };
    let attention = (status == "attention")
        .then(|| icon("AttentionIcon"))
        .flatten();
    (props, attention.or_else(|| icon("Icon")), menu)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_there_is_to_show() {
        let mut all = Props::new();
        let mut add = |name: &str, value: Variant<'static>| {
            all.insert(name.into(), value.try_into_owned().unwrap());
        };
        add("Id", "cloud".into());
        add("Title", "".into());
        add("Status", "NeedsAttention".into());
        add("Menu", zbus::ObjectPath::try_from("/Menu").unwrap().into());
        add("ItemIsMenu", true.into());
        let pixels = vec![(1i32, 1i32, vec![255u8, 1, 2, 3])];
        add("IconPixmap", pixels.clone().into());
        let tip = ("", pixels, "Cloud", "<b>Up</b> to date");
        add("ToolTip", Variant::from(tip));
        let (props, icon, menu) = describe(&all);
        assert_eq!(icon.unwrap().rgba, [1, 2, 3, 255]);
        assert_eq!(menu.as_deref(), Some("/Menu"));
        assert_eq!(
            props,
            [
                val("status", "attention"),
                val("app-id", "cloud"),
                val("tooltip", "Cloud\nUp to date"),
                flag("has-menu"),
                flag("menu-only"),
            ]
        );
    }
}
