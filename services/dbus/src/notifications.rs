//! `org.freedesktop.Notifications`: each one is a `notification`.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use byo::Prop;
use zbus::message::Header;
use zbus::{Connection, OwnedVariant, Variant, interface};

use crate::markup::plain;
use crate::prop;
use byo_kit::icons::{self, LARGE, Picture};
use byo_kit::out::{Image, SharedOut, clean, flag, val};

pub const NAME: &str = "org.freedesktop.Notifications";
pub const PATH: &str = "/org/freedesktop/Notifications";

/// More than this, and the oldest ones go. Some programs never close theirs.
const MOST: usize = 200;

/// Why one was closed.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Reason {
    Expired = 1,
    Dismissed,
    Closed,
    Other,
}

struct Shown {
    /// Who has to know what happens to it.
    sender: String,
    /// What the program calls its actions.
    actions: Vec<String>,
    images: Vec<Image>,
    /// It stays when one of its actions was used.
    stays: bool,
}

#[derive(Default)]
struct All {
    last: u32,
    shown: BTreeMap<u32, Shown>,
}

#[derive(Clone)]
pub struct Notifications {
    out: SharedOut,
    all: Arc<Mutex<All>>,
}

/// What a program wants to say.
struct Content<'a> {
    app: &'a str,
    icon: &'a str,
    summary: &'a str,
    body: &'a str,
    /// Two for each: what it is called, and what to show.
    actions: &'a [String],
    hints: &'a HashMap<String, OwnedVariant>,
    timeout: i32,
}

impl Content<'_> {
    fn hint<'h, T: TryFrom<&'h Variant<'h>>>(&'h self, names: &[&str]) -> Option<T> {
        let mut hints = names.iter().filter_map(|n| self.hints.get(*n));
        hints.find_map(|value| {
            let value: &Variant<'static> = value;
            T::try_from(value).ok()
        })
    }

    fn number(&self, name: &str) -> Option<i64> {
        let value: &Variant<'static> = self.hints.get(name)?;
        number(value)
    }

    fn flag(&self, name: &str) -> bool {
        let is_set = self.hint::<&bool>(&[name]).copied();
        is_set.unwrap_or_else(|| self.number(name).is_some_and(|n| n != 0))
    }

    /// Pixels, as programs that have a picture only in memory send them.
    fn pixels(&self) -> Option<Picture> {
        let names = ["image-data", "image_data", "icon_data"];
        let value: &Variant<'static> = names.iter().find_map(|n| self.hints.get(*n))?;
        type Pixels = (i32, i32, i32, bool, i32, i32, Vec<u8>);
        let (width, height, stride, has_alpha, bits, _, data) =
            Pixels::try_from(value.try_clone().ok()?).ok()?;
        let size = [width, height, stride];
        (bits == 8).then(|| Picture::from_rows(size, has_alpha, &data))?
    }

    fn props(&self) -> Vec<Prop> {
        let mut props = vec![val("summary", clean(self.summary, 500).replace('\n', " "))];
        let mut text = |key: &str, value: &str, most| {
            let value = clean(value, most);
            if !value.trim().is_empty() {
                props.push(val(key, value.trim()));
            }
        };
        text("body", &plain(self.body), 5000);
        text("app", self.app, 200);
        text(
            "app-id",
            self.hint(&["desktop-entry"]).unwrap_or_default(),
            200,
        );
        text(
            "category",
            self.hint(&["category"]).unwrap_or_default(),
            200,
        );
        let urgency = match self.number("urgency") {
            Some(0) => "low",
            Some(2) => "critical",
            _ => "normal",
        };
        props.push(val("urgency", urgency));
        if self.timeout >= 0 {
            props.push(val("timeout", self.timeout.to_string()));
        }
        if let Some(progress) = self.number("value") {
            props.push(val("progress", progress.clamp(0, 100).to_string()));
        }
        if self.flag("transient") {
            props.push(flag("transient"));
        }
        if self.actions.iter().step_by(2).any(|name| name == "default") {
            props.push(flag("default"));
        }
        props
    }
}

/// Any kind of number, as programs don't agree on the right one.
pub fn number(value: &Variant) -> Option<i64> {
    Some(match value {
        Variant::U8(n) => (*n).into(),
        Variant::I16(n) => (*n).into(),
        Variant::U16(n) => (*n).into(),
        Variant::I32(n) => (*n).into(),
        Variant::U32(n) => (*n).into(),
        Variant::I64(n) => *n,
        Variant::U64(n) => i64::try_from(*n).ok()?,
        Variant::F64(n) => *n as i64,
        Variant::Variant(value) => return number(value),
        _ => return None,
    })
}

impl Notifications {
    pub fn new(out: SharedOut) -> Self {
        let all = Arc::default();
        Self { out, all }
    }

    /// Returns its number.
    fn show(&self, replaces: u32, sender: &str, content: &Content) -> u32 {
        let mut all = self.all.lock().expect("nobody panics with it");
        let old = all.shown.remove(&replaces);
        let id = match old {
            Some(_) => replaces,
            None => {
                all.last = all.last.wrapping_add(1).max(1);
                all.last
            }
        };
        let own_image: Option<&str> = content.hint(&["image-path", "image_path"]);
        let image = content.pixels();
        let image = image.or_else(|| icons::load(own_image?, None, LARGE));
        let mut icon = icons::load(content.icon, None, LARGE);
        if icon.is_none() {
            let app: Option<&str> = content.hint(&["desktop-entry"]);
            icon = app.and_then(|app| icons::load(app, None, LARGE));
        }

        let mut props = content.props();
        let mut images = Vec::new();
        let mut out = self.out.lock();
        for (key, picture) in [("icon", icon), ("image", image)] {
            if let Some(picture) = picture {
                let image = out.upload(&picture);
                props.push(image.prop(key));
                images.push(image);
            }
        }
        drop(out);
        let actions = content.actions.as_chunks::<2>().0;
        self.out.batch(|em| {
            if old.is_some() {
                // Its old actions shouldn't stay.
                em.destroy("notification", &format!("n{id}"))?;
            }
            em.upsert_with("notification", &format!("n{id}"), &props, |em| {
                for (i, [name, label]) in actions.iter().enumerate() {
                    if name != "default" {
                        let props = [val("label", clean(label, 100))];
                        em.upsert("action", &format!("n{id}-a{i}"), &props)?;
                    }
                }
                Ok(())
            })
        });
        let new = Shown {
            sender: sender.to_owned(),
            actions: actions.iter().map(|[name, _]| name.clone()).collect(),
            images,
            stays: content.flag("resident"),
        };
        all.shown.insert(id, new);
        for image in old.into_iter().flat_map(|o| o.images) {
            self.out.lock().forget(image);
        }
        id
    }

    /// Take it away. Returns who wants to know.
    fn hide(&self, id: u32) -> Option<String> {
        let mut all = self.all.lock().expect("nobody panics with it");
        let shown = all.shown.remove(&id)?;
        self.out
            .batch(|em| em.destroy("notification", &format!("n{id}")));
        for image in shown.images {
            self.out.lock().forget(image);
        }
        Some(shown.sender)
    }

    async fn close(&self, connection: &Connection, id: u32, reason: Reason) {
        if let Some(sender) = self.hide(id) {
            let body = (id, reason as u32);
            tell(connection, &sender, "NotificationClosed", &body).await;
        }
    }

    /// Someone has done something with one.
    pub async fn event(&self, connection: &Connection, kind: &str, target: &str, props: &[Prop]) {
        let Some((id, action)) = parse(target) else {
            return;
        };
        if kind == "close" {
            let reason = match prop(props, "reason") {
                Some("expired") => Reason::Expired,
                _ => Reason::Dismissed,
            };
            return self.close(connection, id, reason).await;
        }
        let known = {
            let all = self.all.lock().expect("nobody panics with it");
            all.shown.get(&id).and_then(|shown| {
                let name = match action {
                    Some(action) => shown.actions.get(action)?.clone(),
                    None => "default".to_owned(),
                };
                Some((shown.sender.clone(), name, shown.stays))
            })
        };
        let Some((sender, name, stays)) = known.filter(|_| kind == "activate") else {
            return;
        };
        // What the app opens now comes out of the notification.
        if let Some(token) = prop(props, "token") {
            tell(connection, &sender, "ActivationToken", &(id, token)).await;
        }
        tell(connection, &sender, "ActionInvoked", &(id, name)).await;
        if !stays {
            self.close(connection, id, Reason::Dismissed).await;
        }
    }
}

/// `n3` or `n3-a1`
fn parse(target: &str) -> Option<(u32, Option<usize>)> {
    let target = target.strip_prefix('n')?;
    match target.split_once("-a") {
        Some((id, action)) => Some((id.parse().ok()?, Some(action.parse().ok()?))),
        None => Some((target.parse().ok()?, None)),
    }
}

async fn tell<B: serde::Serialize + zbus::Type>(
    connection: &Connection,
    to: &str,
    signal: &str,
    body: &B,
) {
    let result = connection.emit_signal(Some(to), PATH, NAME, signal, body);
    if let Err(e) = result.await {
        // It has probably ended.
        tracing::debug!("can't tell {to} about a notification: {e}");
    }
}

#[interface(name = "org.freedesktop.Notifications")]
impl Notifications {
    fn get_capabilities(&self) -> Vec<&'static str> {
        vec!["actions", "body", "icon-static", "persistence"]
    }

    fn get_server_information(&self) -> (&'static str, &'static str, &'static str, &'static str) {
        ("byo-dbus", "BYO/OS", env!("CARGO_PKG_VERSION"), "1.2")
    }

    #[allow(clippy::too_many_arguments)]
    async fn notify(
        &self,
        app_name: &str,
        replaces_id: u32,
        app_icon: &str,
        summary: &str,
        body: &str,
        actions: Vec<String>,
        hints: HashMap<String, OwnedVariant>,
        expire_timeout: i32,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
    ) -> u32 {
        let sender = header.sender().map(|s| s.to_string()).unwrap_or_default();
        let content = Content {
            app: app_name,
            icon: app_icon,
            summary,
            body,
            actions: &actions,
            hints: &hints,
            timeout: expire_timeout,
        };
        let id = self.show(replaces_id, &sender, &content);
        let oldest = {
            let all = self.all.lock().expect("nobody panics with it");
            let oldest = all.shown.keys().next().copied();
            oldest.filter(|_| all.shown.len() > MOST)
        };
        if let Some(oldest) = oldest {
            self.close(connection, oldest, Reason::Other).await;
        }
        id
    }

    async fn close_notification(&self, id: u32, #[zbus(connection)] connection: &Connection) {
        self.close(connection, id, Reason::Closed).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo_kit::out::test_out;

    #[test]
    fn notifications_become_objects() {
        let (out, sent) = test_out();
        let notifications = Notifications::new(out);
        let mut hints: HashMap<String, OwnedVariant> = HashMap::new();
        hints.insert("urgency".into(), 2u8.into());
        hints.insert("value".into(), 130i32.into());
        hints.insert("desktop-entry".into(), zbus::Str::from("org.x").into());
        let pixels = (1i32, 1i32, 3i32, false, 8i32, 3i32, vec![1u8, 2, 3]);
        let pixels = Variant::from(pixels).try_into_owned().unwrap();
        hints.insert("image-data".into(), pixels);
        let actions = ["default", "", "reply", "Reply\nnow"].map(str::to_owned);
        let mut content = Content {
            app: "Mail",
            icon: "",
            summary: "Hi\u{7}",
            body: "<b>a</b>\nb",
            actions: &actions,
            hints: &hints,
            timeout: -1,
        };
        assert_eq!(notifications.show(9, ":1.5", &content), 1);
        let text = sent();
        for part in [
            "a=t,i=1,f=32,s=1,v=1,q=1,m=0;AQID/w==",
            "+notification n1 summary=Hi body=\"a\\nb\" app=Mail app-id=org.x urgency=critical \
             progress=100 default image=$img(1)",
            "+action n1-a1 label=\"Reply\\nnow\"",
        ] {
            assert!(text.contains(part), "{part} in {text}");
        }
        assert!(!text.contains("n1-a0") && !text.contains("timeout"));

        // Another one instead of it
        content.timeout = 0;
        content.actions = &[];
        assert_eq!(notifications.show(1, ":1.5", &content), 1);
        let text = sent();
        assert!(text.contains("-notification n1"), "{text}");
        assert!(text.contains("timeout=0") && !text.contains("default"));
        assert!(text.contains("a=d,d=I,i=1,"), "{text}");
        assert_eq!(notifications.hide(1).as_deref(), Some(":1.5"));
        assert!(sent().contains("a=d,d=I,i=2,"));
        assert_eq!(notifications.hide(1), None);
        assert_eq!(notifications.show(0, "", &content), 2);
    }

    #[test]
    fn names_of_objects() {
        assert_eq!(parse("n3"), Some((3, None)));
        assert_eq!(parse("n3-a1"), Some((3, Some(1))));
        assert_eq!(parse("t3"), None);
        assert_eq!(parse("n3-b"), None);
    }
}
