//! What services on the system's D-Bus have, and hearing about it when that changes.

use std::collections::{BTreeMap, HashMap};

use futures_util::StreamExt;
use tokio::sync::mpsc::UnboundedSender;
use zbus::fdo::{DBusProxy, ObjectManagerProxy, PropertiesProxy};
use zbus::message::Type;
use zbus::names::InterfaceName;
use zbus::{Connection, MatchRule, Message, MessageStream, OwnedObjectPath, OwnedVariant, Variant};

use crate::Input;
use crate::network;

pub type Map = HashMap<String, OwnedVariant>;
type Interfaces = HashMap<String, Map>;

/// All objects of a service by their path, and what each has for its interfaces
#[derive(Default)]
pub struct Service(pub BTreeMap<String, Interfaces>);

pub enum Change {
    /// It is there anew, with all of this, or gone.
    All(BTreeMap<String, Interfaces>),
    Added(String, Interfaces),
    Removed(String, Vec<String>),
    Props(String, String, Map),
}

/// Something that can be asked about
#[derive(Debug, Clone, Copy)]
pub struct Source {
    pub name: &'static str,
    /// Where its `ObjectManager` is, if it has one
    pub manager: Option<&'static str>,
    /// Or the only objects and interfaces that matter
    pub objects: &'static [(&'static str, &'static str)],
    /// It ends when nobody wants anything, and is started again by the bus. What it has said still counts then.
    pub is_lazy: bool,
}

impl Service {
    pub fn apply(&mut self, change: Change) {
        match change {
            Change::All(all) => self.0 = all,
            Change::Added(path, new) => self.0.entry(path).or_default().extend(new),
            Change::Removed(path, gone) => {
                if let Some(object) = self.0.get_mut(&path) {
                    object.retain(|name, _| !gone.contains(name));
                    if object.is_empty() {
                        self.0.remove(&path);
                    }
                }
            }
            Change::Props(path, interface, new) => {
                if let Some(object) = self.0.get_mut(&path) {
                    object.entry(interface).or_default().extend(new);
                }
            }
        }
    }

    pub fn get(&self, path: &str, interface: &str, name: &str) -> Option<&Variant<'static>> {
        Some(self.0.get(path)?.get(interface)?.get(name)?)
    }

    /// All objects with an interface
    pub fn with<'a>(&'a self, interface: &'a str) -> impl Iterator<Item = (&'a str, &'a Map)> {
        let has = move |(path, all): (&'a String, &'a Interfaces)| {
            Some((path.as_str(), all.get(interface)?))
        };
        self.0.iter().filter_map(has)
    }
}

pub fn number(value: &Variant) -> Option<f64> {
    Some(match value {
        Variant::U8(n) => (*n).into(),
        Variant::I16(n) => (*n).into(),
        Variant::U16(n) => (*n).into(),
        Variant::I32(n) => (*n).into(),
        Variant::U32(n) => (*n).into(),
        Variant::I64(n) => *n as f64,
        Variant::U64(n) => *n as f64,
        Variant::F64(n) => *n,
        _ => return None,
    })
}

pub fn text<'a>(value: &'a Variant) -> Option<&'a str> {
    match value {
        Variant::Str(text) => Some(text.as_str()),
        Variant::ObjectPath(path) => Some(path.as_str()),
        _ => None,
    }
}

pub fn bytes(value: &Variant) -> Option<Vec<u8>> {
    let Variant::Array(all) = value else {
        return None;
    };
    let byte = |v: &Variant| match v {
        Variant::U8(byte) => Some(*byte),
        _ => None,
    };
    all.iter().map(byte).collect()
}

pub fn num(map: &Map, name: &str) -> Option<f64> {
    number(map.get(name)?)
}

pub fn txt<'a>(map: &'a Map, name: &str) -> &'a str {
    map.get(name).and_then(|v| text(v)).unwrap_or_default()
}

pub fn is(map: &Map, name: &str) -> bool {
    matches!(map.get(name).map(|v| &**v), Some(Variant::Bool(true)))
}

/// Set a property of an object.
pub async fn set(
    connection: &Connection,
    service: &str,
    path: &str,
    interface: &str,
    name: &str,
    value: impl Into<Variant<'_>>,
) -> zbus::Result<()> {
    let proxy = PropertiesProxy::builder(connection)
        .destination(service)
        .path(path)
        .build()
        .await?;
    let interface = InterfaceName::try_from(interface)?;
    Ok(proxy.set(interface, name, &value.into()).await?)
}

/// Tell what a service has, now and whenever it changes.
pub async fn follow(
    connection: Connection,
    source: Source,
    index: usize,
    out: UnboundedSender<Input>,
) -> zbus::Result<()> {
    let owners = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender("org.freedesktop.DBus")
        .member("NameOwnerChanged")
        .arg(0, source.name)
        .build()?;
    let signals = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender(source.name)
        .build()?;
    let mut owners = MessageStream::for_match_rule(owners, &connection, None).await?;
    let mut signals = MessageStream::for_match_rule(signals, &connection, None).await?;
    let tell = |change| out.send(Input::Bus(index, change)).is_ok();
    tell(Change::All(load(&connection, source).await));
    loop {
        let goes_on = tokio::select! {
            Some(Ok(owner)) = owners.next() => {
                let (_, _, new): (String, String, String) = owner.body().deserialize()?;
                match new.is_empty() {
                    true if source.is_lazy => true,
                    true => tell(Change::All(BTreeMap::new())),
                    false => tell(Change::All(load(&connection, source).await)),
                }
            }
            Some(Ok(signal)) = signals.next() => match read(&signal) {
                Some(change) => tell(change),
                None => true,
            },
            else => false,
        };
        if !goes_on {
            return Ok(());
        }
    }
}

fn read(signal: &Message) -> Option<Change> {
    let header = signal.header();
    let path = header.path()?.to_string();
    let body = signal.body();
    match (header.interface()?.as_str(), header.member()?.as_str()) {
        ("org.freedesktop.DBus.Properties", "PropertiesChanged") => {
            let (interface, new, _): (String, Map, Vec<String>) = body.deserialize().ok()?;
            Some(Change::Props(path, interface, new))
        }
        // It says that there is something new, but not what.
        (network::SAVED, "Updated") => {
            Some(Change::Props(path, network::SAVED.to_owned(), Map::new()))
        }
        ("org.freedesktop.DBus.ObjectManager", "InterfacesAdded") => {
            let (path, new): (OwnedObjectPath, Interfaces) = body.deserialize().ok()?;
            Some(Change::Added(path.to_string(), new))
        }
        ("org.freedesktop.DBus.ObjectManager", "InterfacesRemoved") => {
            let (path, gone): (OwnedObjectPath, Vec<String>) = body.deserialize().ok()?;
            Some(Change::Removed(path.to_string(), gone))
        }
        _ => None,
    }
}

async fn load(connection: &Connection, source: Source) -> BTreeMap<String, Interfaces> {
    match try_load(connection, source).await {
        Ok(all) => all,
        Err(e) => {
            // Not every computer has it.
            tracing::debug!("there is no {}: {e}", source.name);
            BTreeMap::new()
        }
    }
}

async fn try_load(
    connection: &Connection,
    source: Source,
) -> zbus::Result<BTreeMap<String, Interfaces>> {
    if let Some(path) = source.manager {
        let bus = DBusProxy::new(connection).await?;
        if !bus.name_has_owner(source.name.try_into()?).await? {
            return Ok(BTreeMap::new());
        }
        let manager = ObjectManagerProxy::builder(connection)
            .destination(source.name)
            .path(path)
            .build()
            .await?;
        let all = manager.get_managed_objects().await?.into_iter();
        let all = all.map(|(path, interfaces)| {
            let interfaces = interfaces.into_iter();
            let interfaces = interfaces.map(|(name, props)| (name.to_string(), props));
            (path.to_string(), interfaces.collect())
        });
        return Ok(all.collect());
    }
    let mut all: BTreeMap<String, Interfaces> = BTreeMap::new();
    for (path, interface) in source.objects {
        // The bus starts it if there is one.
        let proxy = PropertiesProxy::builder(connection)
            .destination(source.name)
            .path(*path)
            .build()
            .await?;
        let props = proxy.get_all(InterfaceName::try_from(*interface)?).await?;
        let object = all.entry((*path).to_owned()).or_default();
        object.insert((*interface).to_owned(), props);
    }
    Ok(all)
}
