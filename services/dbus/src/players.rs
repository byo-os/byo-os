//! MPRIS: each program that plays something is a `media-player`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use byo::Prop;
use futures_util::StreamExt;
use tokio::sync::mpsc;
use zbus::{Connection, MatchRule, MessageStream, OwnedVariant, Variant, fdo};

use crate::notifications::number;
use crate::{Event, prop};
use byo_icons::icons::{self, LARGE};
use byo_icons::out::{Image, SharedOut, clean, val};

const PREFIX: &str = "org.mpris.MediaPlayer2";
const PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

type Props = HashMap<String, OwnedVariant>;

/// What each can do, and what we call it.
const ABILITIES: [(&str, &str); 5] = [
    ("CanPlay", "play"),
    ("CanPause", "pause"),
    ("CanGoNext", "next"),
    ("CanGoPrevious", "previous"),
    ("CanSeek", "seek"),
];

#[derive(Default)]
struct All {
    last: u32,
    players: Vec<(String, u32, mpsc::UnboundedSender<Event>)>,
}

#[derive(Clone)]
pub struct Players {
    out: SharedOut,
    all: Arc<Mutex<All>>,
}

impl Players {
    pub fn new(out: SharedOut) -> Self {
        let all = Arc::default();
        Self { out, all }
    }

    /// Look for players, now and later.
    pub async fn watch(self, connection: Connection) -> zbus::Result<()> {
        let rule = MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .sender("org.freedesktop.DBus")
            .member("NameOwnerChanged")
            .arg0ns(PREFIX)
            .build()?;
        let mut owners = MessageStream::for_match_rule(rule, &connection, None).await?;
        let names = fdo::DBusProxy::new(&connection).await?.list_names().await?;
        for name in names {
            if name.starts_with(PREFIX) {
                self.add(&connection, &name);
            }
        }
        while let Some(owner) = owners.next().await {
            let owner = owner?;
            let (name, _, new): (String, String, String) = owner.body().deserialize()?;
            match new.is_empty() {
                true => self.remove(&name),
                false => self.add(&connection, &name),
            }
        }
        Ok(())
    }

    fn add(&self, connection: &Connection, name: &str) {
        self.remove(name);
        let mut all = self.all.lock().expect("nobody panics with it");
        all.last += 1;
        let (events, received) = mpsc::unbounded_channel();
        let number = all.last;
        all.players.push((name.to_owned(), number, events));
        let player = Player {
            id: format!("p{number}"),
            name: name.to_owned(),
            connection: connection.clone(),
            out: self.out.clone(),
            art: None,
            shown: Vec::new(),
        };
        tokio::spawn(async move {
            let name = player.name.clone();
            if let Err(e) = player.run(received).await {
                tracing::debug!("there is something wrong with {name}: {e}");
            }
        });
    }

    /// Its task ends when nobody can send it events any more.
    fn remove(&self, name: &str) {
        let mut all = self.all.lock().expect("nobody panics with it");
        all.players.retain(|p| p.0 != name);
    }

    pub fn event(&self, target: &str, event: Event) {
        let number = target.strip_prefix('p').and_then(|n| n.parse::<u32>().ok());
        let all = self.all.lock().expect("nobody panics with it");
        if let Some((.., events)) = all.players.iter().find(|p| Some(p.1) == number) {
            let _ = events.send(event);
        }
    }
}

struct Player {
    id: String,
    name: String,
    connection: Connection,
    out: SharedOut,
    /// Where the picture is from.
    art: Option<(String, Image)>,
    /// The props of the object, if there is one.
    shown: Vec<Prop>,
}

impl Player {
    async fn call(
        &self,
        interface: &str,
        method: &str,
        body: &(impl serde::Serialize + zbus::Type),
    ) {
        let name = Some(self.name.as_str());
        let connection = &self.connection;
        let result = connection.call_method(name, PATH, Some(interface), method, body);
        if let Err(e) = result.await {
            tracing::debug!("{} can't {method}: {e}", self.name);
        }
    }

    async fn props(&self, interface: &str) -> zbus::Result<Props> {
        let name = Some(self.name.as_str());
        let connection = &self.connection;
        let answer = connection.call_method(name, PATH, Some(PROPERTIES), "GetAll", &interface);
        answer.await?.body().deserialize::<Props>()
    }

    async fn run(mut self, mut events: mpsc::UnboundedReceiver<Event>) -> zbus::Result<()> {
        let rule = MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .sender(self.name.as_str())
            .path(PATH)
            .build()?;
        let mut signals = MessageStream::for_match_rule(rule, &self.connection, None).await?;
        let result = self.refresh().await;
        while result.is_ok() {
            tokio::select! {
                event = events.recv() => match event {
                    Some(event) => self.event(event).await,
                    None => break,
                },
                signal = signals.next() => {
                    let Some(Ok(_)) = signal else { break };
                    while let Some(Some(_)) = futures_util::FutureExt::now_or_never(signals.next()) {}
                    if let Err(e) = self.refresh().await {
                        tracing::debug!("{}: {e}", self.name);
                    }
                }
            }
        }
        if !self.shown.is_empty() {
            self.out.batch(|em| em.destroy("media-player", &self.id));
        }
        if let Some((_, image)) = self.art.take() {
            self.out.lock().forget(image);
        }
        result
    }

    async fn refresh(&mut self) -> zbus::Result<()> {
        let (app, player) = (self.props(PREFIX).await?, self.props(PLAYER).await?);
        let (mut props, art) = describe(&app, &player);
        let mut old = None;
        if art.as_deref() != self.art.as_ref().map(|(from, _)| from.as_str()) {
            old = self.art.take();
            // What is on the web isn't loaded.
            self.art = art.and_then(|from| {
                let picture = icons::load(&from, None, LARGE)?;
                let image = self.out.lock().upload(&picture);
                Some((from, image))
            });
        }
        props.extend(self.art.iter().map(|(_, image)| image.prop("image")));
        if props != self.shown {
            self.out
                .batch(|em| em.upsert("media-player", &self.id, &props));
            self.shown = props;
        }
        if let Some((_, image)) = old {
            self.out.lock().forget(image);
        }
        Ok(())
    }

    async fn event(&mut self, event: Event) {
        let number = |name| prop(&event.props, name).and_then(|n| n.parse::<f64>().ok());
        let method = match event.kind.as_str() {
            "play" => "Play",
            "pause" => "Pause",
            "play-pause" => "PlayPause",
            "stop" => "Stop",
            "next" => "Next",
            "previous" => "Previous",
            "activate" => return self.call(PREFIX, "Raise", &()).await,
            "seek" => {
                let Some(position) = number("position") else {
                    return;
                };
                return self.seek((position * 1000.0) as i64).await;
            }
            "set-volume" => {
                let volume = Variant::from(number("volume").unwrap_or(1.0).clamp(0.0, 1.0));
                let body = (PLAYER, "Volume", volume);
                return self.call(PROPERTIES, "Set", &body).await;
            }
            _ => return,
        };
        self.call(PLAYER, method, &()).await;
    }

    /// Only relative to where it is, as not all tell what the track is called.
    async fn seek(&self, to: i64) {
        let Ok(props) = self.props(PLAYER).await else {
            return;
        };
        let now = props.get("Position").and_then(|v| number(v)).unwrap_or(0);
        self.call(PLAYER, "Seek", &(to - now)).await;
    }
}

/// The props of the object, and where the picture is.
fn describe(app: &Props, player: &Props) -> (Vec<Prop>, Option<String>) {
    fn text<'a>(props: &'a Props, name: &str) -> &'a str {
        let value: Option<&'a Variant<'static>> = props.get(name).map(|v| &**v);
        value
            .and_then(|v| <&str>::try_from(v).ok())
            .unwrap_or_default()
    }
    let is = |props: &Props, name| {
        let value: Option<&Variant<'static>> = props.get(name).map(|v| &**v);
        value.and_then(|v| bool::try_from(v).ok()) == Some(true)
    };
    let about = player.get("Metadata").and_then(|v| v.try_clone().ok());
    let about = about
        .and_then(|v| Props::try_from(v).ok())
        .unwrap_or_default();

    let status = match text(player, "PlaybackStatus") {
        "Playing" => "playing",
        "Paused" => "paused",
        _ => "stopped",
    };
    let mut props = vec![val("status", status)];
    let mut add = |key: &str, value: &str| {
        let value = clean(value, 300).replace('\n', " ");
        if !value.trim().is_empty() {
            props.push(val(key, value.trim()));
        }
    };
    add("app", text(app, "Identity"));
    add("app-id", text(app, "DesktopEntry"));
    add("title", text(&about, "xesam:title"));
    let artists = about.get("xesam:artist").and_then(|v| v.try_clone().ok());
    let artists = artists.and_then(|v| Vec::<String>::try_from(v).ok());
    add("artist", &artists.unwrap_or_default().join(", "));
    add("album", text(&about, "xesam:album"));
    // They are in microseconds.
    let position = player.get("Position").and_then(|v| number(v));
    add(
        "position",
        &(position.unwrap_or(0).max(0) / 1000).to_string(),
    );
    if let Some(length) = about.get("mpris:length").and_then(|v| number(v)) {
        add("duration", &(length.max(0) / 1000).to_string());
    }
    for (name, key) in [("Rate", "rate"), ("Volume", "volume")] {
        let value: Option<&Variant<'static>> = player.get(name).map(|v| &**v);
        let value = value.and_then(|v| f64::try_from(v).ok());
        if let Some(value) = value.filter(|v| key != "rate" || *v != 1.0) {
            add(key, &format!("{}", (value * 1000.0).round() / 1000.0));
        }
    }
    let mut can: Vec<_> = match is(player, "CanControl") {
        true => ABILITIES
            .iter()
            .filter(|(name, _)| is(player, name))
            .map(|a| a.1)
            .collect(),
        false => Vec::new(),
    };
    if is(app, "CanRaise") {
        can.push("raise");
    }
    add("can", &can.join(" "));
    let art = text(&about, "mpris:artUrl");
    (props, art.starts_with("file://").then(|| art.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_playing() {
        let props = |all: Vec<(&str, Variant<'static>)>| -> Props {
            let all = all.into_iter();
            all.map(|(n, v)| (n.to_owned(), v.try_into_owned().unwrap()))
                .collect()
        };
        let app = props(vec![
            ("Identity", "Music".into()),
            ("CanRaise", true.into()),
        ]);
        let about = props(vec![
            ("xesam:title", "Song".into()),
            ("xesam:artist", vec!["Ana", "Bo"].into()),
            ("mpris:length", 215_000_000u64.into()),
            ("mpris:artUrl", "file:///a.png".into()),
        ]);
        let player = props(vec![
            ("PlaybackStatus", "Playing".into()),
            ("Metadata", about.into()),
            ("Position", 1_200_000i64.into()),
            ("Volume", 0.5.into()),
            ("Rate", 1.0.into()),
            ("CanControl", true.into()),
            ("CanPause", true.into()),
            ("CanSeek", true.into()),
        ]);
        let (props, art) = describe(&app, &player);
        assert_eq!(art.as_deref(), Some("file:///a.png"));
        let expected = [
            ("status", "playing"),
            ("app", "Music"),
            ("title", "Song"),
            ("artist", "Ana, Bo"),
            ("position", "1200"),
            ("duration", "215000"),
            ("volume", "0.5"),
            ("can", "pause seek raise"),
        ];
        assert_eq!(props, expected.map(|(key, value)| val(key, value)));
    }
}
