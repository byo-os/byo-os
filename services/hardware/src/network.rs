//! Networks, from NetworkManager.

use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use byo::Prop;
use byo_kit::out::{clean, flag, val};
use byo_kit::props::get;
use zbus::{Connection, ObjectPath, OwnedObjectPath, OwnedVariant, Variant};

use crate::bus::{self, Map, Service, bytes, num, text, txt};

pub const NAME: &str = "org.freedesktop.NetworkManager";
pub const ROOT: &str = "/org/freedesktop/NetworkManager";
const DEVICE: &str = "org.freedesktop.NetworkManager.Device";
const WIRELESS: &str = "org.freedesktop.NetworkManager.Device.Wireless";
const ACCESS_POINT: &str = "org.freedesktop.NetworkManager.AccessPoint";
const ACTIVE: &str = "org.freedesktop.NetworkManager.Connection.Active";
pub const SAVED: &str = "org.freedesktop.NetworkManager.Settings.Connection";

const WIRED: f64 = 1.0;
const WIFI: f64 = 2.0;

/// How an access point can ask who one is: with a password, as a company does, or in the newer way
const PSK: u32 = 0x100;
const ENTERPRISE: u32 = 0x200;
const SAE: u32 = 0x400;

/// One that is saved
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Saved {
    pub name: String,
    pub kind: String,
    pub ssid: Vec<u8>,
}

/// Something that one can connect to
#[derive(Debug, Clone, PartialEq)]
pub struct Network {
    pub key: String,
    pub kind: &'static str,
    pub name: String,
    pub ssid: Vec<u8>,
    device: String,
    access_point: String,
    /// From 0 to 100
    strength: f64,
    /// The ways to ask for a password that there are
    security: u32,
    is_secure: bool,
    /// Where it is saved, if it is
    pub saved: Option<String>,
    /// The connection to it, if there is one, and whether it is ready
    active: Option<(String, bool)>,
}

pub fn has_wifi(service: &Service) -> bool {
    service
        .with(DEVICE)
        .any(|(_, d)| num(d, "DeviceType") == Some(WIFI))
}

pub fn is_wifi_on(service: &Service) -> bool {
    matches!(
        service.get(ROOT, NAME, "WirelessEnabled"),
        Some(Variant::Bool(true))
    )
}

/// The connection of a device, and whether it is ready
fn active_of(service: &Service, path: &str) -> Option<(String, bool)> {
    match service.get(path, ACTIVE, "State").and_then(bus::number)? {
        1.0 => Some((path.to_owned(), false)),
        2.0 => Some((path.to_owned(), true)),
        _ => None,
    }
}

pub fn networks(service: &Service, saved: &HashMap<String, Saved>) -> Vec<Network> {
    let mut all: BTreeMap<String, Network> = BTreeMap::new();
    let saved_as = |f: &dyn Fn(&Saved) -> bool| {
        let mut fitting: Vec<_> = saved.iter().filter(|(_, s)| f(s)).map(|(p, _)| p).collect();
        fitting.sort();
        fitting.first().map(|p| (*p).clone())
    };
    for (path, device) in service.with(DEVICE) {
        let active = active_of(service, txt(device, "ActiveConnection"));
        let kind = num(device, "DeviceType");
        if kind == Some(WIRED) {
            // Without a cable, it is as if it wasn't there.
            if num(device, "State").is_some_and(|s| s >= 30.0) {
                let key = format!("wired:{path}");
                let network = Network {
                    key: key.clone(),
                    kind: "wired",
                    name: "Ethernet".to_owned(),
                    ssid: Vec::new(),
                    device: path.to_owned(),
                    access_point: "/".to_owned(),
                    strength: 100.0,
                    security: 0,
                    is_secure: false,
                    saved: None,
                    active,
                };
                all.insert(key, network);
            }
            continue;
        }
        if kind != Some(WIFI) || !is_wifi_on(service) {
            continue;
        }
        let used = service
            .get(path, WIRELESS, "ActiveAccessPoint")
            .and_then(text);
        let points = service.get(path, WIRELESS, "AccessPoints");
        let Some(Variant::Array(points)) = points else {
            continue;
        };
        for point in points.iter().filter_map(text) {
            let Some(props) = service.0.get(point).and_then(|o| o.get(ACCESS_POINT)) else {
                continue;
            };
            let ssid = props.get("Ssid").and_then(|s| bytes(s)).unwrap_or_default();
            if ssid.is_empty() {
                continue;
            }
            let of = |name| num(props, name).unwrap_or(0.0) as u32;
            let security = of("WpaFlags") | of("RsnFlags");
            let network = Network {
                key: format!("wifi:{}", byo_kit::uri::encode(&ssid)),
                kind: "wifi",
                name: clean(&String::from_utf8_lossy(&ssid), 64),
                device: path.to_owned(),
                access_point: point.to_owned(),
                strength: num(props, "Strength").unwrap_or(0.0),
                security,
                is_secure: security != 0 || of("Flags") & 1 != 0,
                saved: saved_as(&|s| s.kind == "802-11-wireless" && s.ssid == ssid),
                active: active.clone().filter(|_| used == Some(point)),
                ssid,
            };
            // One network has many of them. The one that is used counts, and then the best.
            let rank = |n: &Network| (n.active.is_some(), n.strength as u32);
            let old = all.get(&network.key);
            if old.is_none_or(|old| rank(&network) > rank(old)) {
                all.insert(network.key.clone(), network);
            }
        }
    }
    for (path, vpn) in saved {
        if !matches!(vpn.kind.as_str(), "vpn" | "wireguard") {
            continue;
        }
        let connections = service
            .with(ACTIVE)
            .filter(|(_, a)| txt(a, "Connection") == path);
        let active = connections
            .filter_map(|(a, _)| active_of(service, a))
            .next();
        let key = format!("vpn:{path}");
        let network = Network {
            key: key.clone(),
            kind: "vpn",
            name: clean(&vpn.name, 64),
            ssid: Vec::new(),
            device: "/".to_owned(),
            access_point: "/".to_owned(),
            strength: 100.0,
            security: 0,
            is_secure: true,
            saved: Some(path.clone()),
            active,
        };
        all.insert(key, network);
    }
    all.into_values().collect()
}

impl Network {
    pub fn props(&self) -> Vec<Prop> {
        let state = match self.active {
            Some((_, true)) => "connected",
            Some((_, false)) => "connecting",
            None => "available",
        };
        let mut props = vec![
            val("kind", self.kind),
            val("name", self.name.as_str()),
            val("state", state),
        ];
        if self.kind == "wifi" {
            // Smaller steps are only noise.
            let strength = (self.strength / 10.0).round() * 10.0;
            props.push(val("strength", strength.to_string()));
        }
        props.extend(self.is_secure.then(|| flag("secure")));
        props.extend(self.saved.is_some().then(|| flag("saved")));
        props
    }
}

/// What a saved connection is about
pub async fn describe(connection: &Connection, path: &str) -> zbus::Result<Saved> {
    let reply = connection
        .call_method(Some(NAME), path, Some(SAVED), "GetSettings", &())
        .await?;
    let settings: HashMap<String, Map> = reply.body().deserialize()?;
    let of = |section: &str, name: &str| settings.get(section).and_then(|s| s.get(name));
    let words = |name: &str| {
        of("connection", name)
            .and_then(|v| text(v))
            .unwrap_or_default()
    };
    let ssid = of("802-11-wireless", "ssid").and_then(|v| bytes(v));
    Ok(Saved {
        name: words("id").to_owned(),
        kind: words("type").to_owned(),
        ssid: ssid.unwrap_or_default(),
    })
}

fn path_of(path: &str) -> zbus::Result<ObjectPath<'_>> {
    ObjectPath::try_from(path)
}

async fn delete(connection: &Connection, path: &str) -> zbus::Result<()> {
    connection
        .call_method(Some(NAME), path, Some(SAVED), "Delete", &())
        .await?;
    Ok(())
}

pub async fn forget(connection: Connection, network: Network) -> zbus::Result<()> {
    match &network.saved {
        Some(path) => delete(&connection, path).await,
        None => Ok(()),
    }
}

pub async fn disconnect(connection: Connection, network: Network) -> zbus::Result<()> {
    if let Some((active, _)) = &network.active {
        let active = path_of(active)?;
        connection
            .call_method(
                Some(NAME),
                ROOT,
                Some(NAME),
                "DeactivateConnection",
                &(active,),
            )
            .await?;
    }
    Ok(())
}

pub async fn scan(connection: Connection, devices: Vec<String>) -> zbus::Result<()> {
    for device in devices {
        let options = (HashMap::<String, OwnedVariant>::new(),);
        connection
            .call_method(
                Some(NAME),
                &*device,
                Some(WIRELESS),
                "RequestScan",
                &options,
            )
            .await?;
    }
    Ok(())
}

pub fn wifi_devices(service: &Service) -> Vec<String> {
    let devices = service
        .with(DEVICE)
        .filter(|(_, d)| num(d, "DeviceType") == Some(WIFI));
    devices.map(|(path, _)| path.to_owned()).collect()
}

/// Connect to a network, and wait until it is known whether that works. The error is one of those
/// in `HARDWARE.md`.
pub async fn connect(
    connection: Connection,
    network: Network,
    props: Vec<Prop>,
) -> Result<(), String> {
    let password = get(&props, "password").filter(|p| !p.is_empty());
    let failed = |e: zbus::Error| {
        tracing::warn!("can't connect: {e}");
        "failed".to_owned()
    };
    // The old password was wrong then.
    let saved = match (&network.saved, password) {
        (Some(saved), Some(_)) if network.kind == "wifi" => {
            delete(&connection, saved).await.map_err(failed)?;
            None
        }
        (saved, _) => saved.clone(),
    };
    let (active, new) = match (&saved, network.kind) {
        (Some(_), _) | (_, "wired") => {
            let saved = saved.as_deref().unwrap_or("/");
            let active = activate(&connection, saved, &network)
                .await
                .map_err(failed)?;
            (active, None)
        }
        _ => {
            let is_enterprise = network.security & ENTERPRISE != 0 && network.security & PSK == 0;
            if is_enterprise {
                return Err("not-supported".to_owned());
            }
            if network.is_secure && password.is_none() {
                return Err("password".to_owned());
            }
            let (new, active) = add(&connection, &network, password).await.map_err(failed)?;
            (active, Some(new))
        }
    };
    let result = wait(&connection, &network.device, &active).await;
    if let (Err(_), Some(new)) = (&result, new) {
        // Otherwise it would be tried again and again.
        let _ = delete(&connection, &new).await;
    }
    result
}

async fn activate(connection: &Connection, saved: &str, network: &Network) -> zbus::Result<String> {
    let body = (
        path_of(saved)?,
        path_of(&network.device)?,
        path_of(&network.access_point)?,
    );
    let reply = connection
        .call_method(Some(NAME), ROOT, Some(NAME), "ActivateConnection", &body)
        .await?;
    let active: OwnedObjectPath = reply.body().deserialize()?;
    Ok(active.to_string())
}

async fn add(
    connection: &Connection,
    network: &Network,
    password: Option<&str>,
) -> zbus::Result<(String, String)> {
    let mut settings: HashMap<&str, HashMap<&str, Variant>> = HashMap::new();
    let about = settings.entry("connection").or_default();
    about.insert("id", network.name.as_str().into());
    about.insert("type", "802-11-wireless".into());
    let wireless = settings.entry("802-11-wireless").or_default();
    wireless.insert("ssid", network.ssid.clone().into());
    if let Some(password) = password.filter(|_| network.is_secure) {
        let is_new = network.security & SAE != 0 && network.security & PSK == 0;
        let (how, name) = match (network.security, is_new) {
            (0, _) => ("none", "wep-key0"),
            (_, true) => ("sae", "psk"),
            (_, false) => ("wpa-psk", "psk"),
        };
        let security = settings.entry("802-11-wireless-security").or_default();
        security.insert("key-mgmt", how.into());
        security.insert(name, password.into());
    }
    let body = (
        settings,
        path_of(&network.device)?,
        path_of(&network.access_point)?,
    );
    let reply = connection
        .call_method(
            Some(NAME),
            ROOT,
            Some(NAME),
            "AddAndActivateConnection",
            &body,
        )
        .await?;
    let (new, active): (OwnedObjectPath, OwnedObjectPath) = reply.body().deserialize()?;
    Ok((new.to_string(), active.to_string()))
}

/// Until it is connected, or isn't going to be
async fn wait(connection: &Connection, device: &str, active: &str) -> Result<(), String> {
    let ask = async |path: &str, interface: &str, name: &str| -> zbus::Result<OwnedVariant> {
        let interface_of_props = Some("org.freedesktop.DBus.Properties");
        let body = (interface, name);
        let reply = connection
            .call_method(Some(NAME), path, interface_of_props, "Get", &body)
            .await?;
        reply.body().deserialize()
    };
    // The reasons that have to do with who one is, as in `NMDeviceStateReason`
    const WHO: std::ops::RangeInclusive<u32> = 7..=11;
    for _ in 0..180 {
        let state = ask(active, ACTIVE, "State").await;
        // It is gone if it doesn't work.
        match state.ok().and_then(|s| bus::number(&s)) {
            Some(2.0) => return Ok(()),
            Some(0.0 | 1.0) => {}
            _ => {
                let reason = ask(device, DEVICE, "StateReason").await.ok();
                let reason = reason.and_then(|r| <(u32, u32)>::try_from(r).ok());
                let is_who = reason.is_some_and(|(_, reason)| WHO.contains(&reason));
                return Err(if is_who { "password" } else { "failed" }.to_owned());
            }
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    Err("timeout".to_owned())
}
