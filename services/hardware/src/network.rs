//! Networks, from NetworkManager.

use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use byo::Prop;
use byo_kit::out::{clean, flag, val};
use byo_kit::props::get;
use zbus::{Connection, ObjectPath, OwnedObjectPath, OwnedVariant, Variant};

use crate::bus::{self, Map, Service, bytes, num, text, txt};
use crate::profile::{self, Profile};

pub const NAME: &str = "org.freedesktop.NetworkManager";
pub const ROOT: &str = "/org/freedesktop/NetworkManager";
const DEVICE: &str = "org.freedesktop.NetworkManager.Device";
const WIRELESS: &str = "org.freedesktop.NetworkManager.Device.Wireless";
const CABLE: &str = "org.freedesktop.NetworkManager.Device.Wired";
const IP4: &str = "org.freedesktop.NetworkManager.IP4Config";
const IP6: &str = "org.freedesktop.NetworkManager.IP6Config";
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
    /// It isn't connected to by itself.
    pub is_manual: bool,
    /// As `NMMetered`: 1 is yes, 2 is no.
    pub metered: u32,
}

/// Something that one can connect to
#[derive(Debug, Clone, PartialEq)]
pub struct Network {
    pub key: String,
    pub kind: &'static str,
    pub name: String,
    pub ssid: Vec<u8>,
    pub device: String,
    access_point: String,
    /// From 0 to 100
    strength: f64,
    /// The ways to ask for a password that there are
    security: u32,
    is_secure: bool,
    /// Where it is saved, if it is
    pub saved: Option<String>,
    /// Where its settings are. NetworkManager makes those of a cable by itself, so it isn't `saved`.
    pub profile: Option<String>,
    /// The connection to it, if there is one, and whether it is ready
    pub active: Option<(String, bool)>,
    /// Why one can't connect now: `away` or `unplugged`
    missing: Option<&'static str>,
    /// All else that is worth knowing
    facts: Vec<Prop>,
    /// Whether what goes over it may cost something
    is_metered: bool,
}

/// A Wi-Fi network that nobody can see
fn unseen(ssid: Vec<u8>, device: String) -> Network {
    Network {
        key: format!("wifi:{}", byo_kit::uri::encode(&ssid)),
        kind: "wifi",
        name: clean(&String::from_utf8_lossy(&ssid), 64),
        ssid,
        device,
        access_point: "/".to_owned(),
        strength: 0.0,
        security: 0,
        is_secure: false,
        saved: None,
        profile: None,
        active: None,
        missing: None,
        facts: Vec::new(),
        is_metered: false,
    }
}

pub fn has_wifi(service: &Service) -> bool {
    service
        .with(DEVICE)
        .any(|(_, d)| num(d, "DeviceType") == Some(WIFI))
}

/// Whether NetworkManager runs
pub fn is_there(service: &Service) -> bool {
    service.0.contains_key(ROOT)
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
        // Yes, or probably
        let is_metered = matches!(num(device, "Metered"), Some(1.0 | 3.0));
        if kind == Some(WIRED) {
            // Those below 20 are nobody's to change, such as the ones of virtual machines.
            if let Some(state) = num(device, "State").filter(|s| *s >= 20.0) {
                let key = format!("wired:{path}");
                let used = active.as_ref();
                let used = used.map(|(a, _)| txt(&service.0[a][ACTIVE], "Connection").to_owned());
                let mut cables = saved.iter().filter(|(_, s)| s.kind == "802-3-ethernet");
                let only = cables.next().filter(|_| cables.next().is_none());
                let mut facts = facts(service, path, device, &active);
                let speed = service.get(path, CABLE, "Speed").and_then(bus::number);
                let speed = speed.filter(|s| *s > 0.0 && active.is_some());
                facts.extend(speed.map(|s| val("speed", s.to_string())));
                let network = Network {
                    key: key.clone(),
                    kind: "wired",
                    name: byo_kit::tr!("Ethernet").to_owned(),
                    ssid: Vec::new(),
                    device: path.to_owned(),
                    access_point: "/".to_owned(),
                    strength: 100.0,
                    security: 0,
                    is_secure: false,
                    saved: None,
                    profile: used.or(only.map(|(p, _)| p.clone())),
                    active,
                    missing: (state < 30.0).then_some("unplugged"),
                    facts,
                    is_metered,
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
            let active = active.clone().filter(|_| used == Some(point));
            let mut facts = match active {
                Some(_) => facts(service, path, device, &active),
                None => Vec::new(),
            };
            facts.extend(channel(of("Frequency")));
            let saved = saved_as(&|s| s.kind == "802-11-wireless" && s.ssid == ssid);
            let network = Network {
                key: format!("wifi:{}", byo_kit::uri::encode(&ssid)),
                kind: "wifi",
                name: clean(&String::from_utf8_lossy(&ssid), 64),
                device: path.to_owned(),
                access_point: point.to_owned(),
                strength: num(props, "Strength").unwrap_or(0.0),
                security,
                is_secure: security != 0 || of("Flags") & 1 != 0,
                profile: saved.clone(),
                saved,
                active,
                missing: None,
                facts,
                is_metered: is_metered && used == Some(point),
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
    // Those that are known, but not near
    let device = wifi_devices(service).into_iter().next();
    if let Some(device) = device.filter(|_| is_wifi_on(service)) {
        for (path, one) in saved.iter().filter(|(_, s)| s.kind == "802-11-wireless") {
            let mut network = unseen(one.ssid.clone(), device.clone());
            network.saved = Some(path.clone());
            network.profile = Some(path.clone());
            network.missing = Some("away");
            if !one.ssid.is_empty() {
                all.entry(network.key.clone()).or_insert(network);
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
            profile: Some(path.clone()),
            facts: match active {
                Some(_) => facts(service, "/", &Map::new(), &active),
                None => Vec::new(),
            },
            active,
            missing: None,
            // The network below it says so.
            is_metered: false,
        };
        all.insert(key, network);
    }
    for network in all.values_mut() {
        let Some(saved) = network.profile.as_ref().and_then(|p| saved.get(p)) else {
            continue;
        };
        network.facts.push(flag("configurable"));
        let metered = match saved.metered {
            1 => "yes",
            2 => "no",
            _ => "auto",
        };
        network.facts.push(val("metered-setting", metered));
        network
            .facts
            .extend((!saved.is_manual).then(|| flag("auto")));
    }
    all.into_values().collect()
}

/// The channel of a frequency in MHz, and in which band it is
fn channel(frequency: u32) -> Vec<Prop> {
    let (channel, band) = match frequency {
        2484 => (14, "2.4"),
        2412..=2472 => ((frequency - 2407) / 5, "2.4"),
        5150..=5895 => ((frequency - 5000) / 5, "5"),
        5955..=7115 => ((frequency - 5950) / 5, "6"),
        _ => return Vec::new(),
    };
    vec![val("channel", channel.to_string()), val("band", band)]
}

/// Entries such as `{address: "192.168.1.5", prefix: 24}`
pub fn entries(value: Option<&Variant>) -> Vec<(String, Option<f64>)> {
    let Some(Variant::Array(all)) = value else {
        return Vec::new();
    };
    let one = |entry: &Variant| {
        let Variant::Dict(entry) = entry else {
            return None;
        };
        let (mut address, mut prefix) = (None, None);
        for (key, value) in entry.iter() {
            // Values in a dictionary can still be wrapped.
            let value: &Variant = match value {
                Variant::Variant(inner) => inner,
                value => value,
            };
            match text(key) {
                Some("address") => address = text(value).map(str::to_owned),
                Some("prefix") => prefix = bus::number(value),
                _ => {}
            }
        }
        Some((address?, prefix))
    };
    all.iter().filter_map(one).collect()
}

/// What a connection has got: addresses, the router, name servers, and which device it goes through
fn facts(
    service: &Service,
    path: &str,
    device: &Map,
    active: &Option<(String, bool)>,
) -> Vec<Prop> {
    let mut facts = Vec::new();
    let mut fact = |name: &str, value: String| {
        if !value.is_empty() {
            facts.push(val(name, clean(&value, 1000)));
        }
    };
    let of_kind = [WIRELESS, CABLE];
    let mut hardware = of_kind
        .iter()
        .filter_map(|i| service.get(path, i, "HwAddress"));
    let hardware = hardware
        .find_map(|h| text(h))
        .unwrap_or(txt(device, "HwAddress"));
    fact("hardware-address", hardware.to_owned());
    fact("interface", txt(device, "Interface").to_owned());
    let Some((active, _)) = active else {
        return facts;
    };
    let config = |name: &str, interface: &str| {
        let own = service.get(active, ACTIVE, name).and_then(text);
        let path = own.filter(|p| *p != "/").unwrap_or(txt(device, name));
        service.0.get(path)?.get(interface)
    };
    let written = |all: Vec<(String, Option<f64>)>| {
        let all = all.into_iter().map(|(address, prefix)| match prefix {
            Some(prefix) => format!("{address}/{prefix}"),
            None => address,
        });
        all.collect::<Vec<_>>()
    };
    let words = |value: Option<&OwnedVariant>| -> Vec<String> {
        match value.map(|v| &**v) {
            Some(Variant::Array(all)) => all.iter().filter_map(text).map(str::to_owned).collect(),
            _ => Vec::new(),
        }
    };
    let (mut servers, mut domains) = (Vec::new(), Vec::new());
    if let Some(config) = config("Ip4Config", IP4) {
        let addresses = written(entries(config.get("AddressData").map(|v| &**v)));
        fact("address", addresses.join("\n"));
        fact("router", txt(config, "Gateway").to_owned());
        servers.extend(written(entries(config.get("NameserverData").map(|v| &**v))));
        domains.extend(words(config.get("Searches")));
        domains.extend(words(config.get("Domains")));
    }
    if let Some(config) = config("Ip6Config", IP6) {
        let addresses = written(entries(config.get("AddressData").map(|v| &**v)));
        fact("address6", addresses.join("\n"));
        fact("router6", txt(config, "Gateway").to_owned());
        if let Some(Variant::Array(all)) = config.get("Nameservers").map(|v| &**v) {
            let all = all.iter().filter_map(bytes);
            let all = all.filter_map(|b| <[u8; 16]>::try_from(b).ok());
            servers.extend(all.map(|b| std::net::Ipv6Addr::from(b).to_string()));
        }
    }
    domains.dedup();
    fact("dns", servers.join("\n"));
    fact("search", domains.join("\n"));
    facts
}

impl Network {
    pub fn props(&self) -> Vec<Prop> {
        let state = match self.active {
            Some((_, true)) => "connected",
            Some((_, false)) => "connecting",
            None => self.missing.unwrap_or("available"),
        };
        let mut props = vec![
            val("kind", self.kind),
            val("name", self.name.as_str()),
            val("state", state),
        ];
        if self.kind == "wifi" && self.missing.is_none() {
            // Smaller steps are only noise.
            let strength = (self.strength / 10.0).round() * 10.0;
            props.push(val("strength", strength.to_string()));
            props.push(val("security", self.way()));
        }
        props.extend(self.facts.iter().cloned());
        props.extend(self.is_secure.then(|| flag("secure")));
        props.extend(self.saved.is_some().then(|| flag("saved")));
        props.extend(self.is_metered.then(|| flag("metered")));
        props
    }

    /// How it is protected
    fn way(&self) -> &'static str {
        match self.security {
            0 if self.is_secure => "wep",
            0 => "none",
            s if s & PSK != 0 && s & SAE != 0 => "wpa2-wpa3",
            s if s & PSK != 0 => "wpa2",
            s if s & SAE != 0 => "wpa3",
            s if s & ENTERPRISE != 0 => "enterprise",
            // Encrypted without a password
            _ => "open",
        }
    }

    /// It asks for a name as well.
    fn is_enterprise(&self) -> bool {
        self.security & ENTERPRISE != 0 && self.security & (PSK | SAE) == 0
    }
}

/// What a saved connection is about
pub async fn describe(connection: &Connection, path: &str) -> zbus::Result<Saved> {
    let settings = profile::load(connection, path).await?;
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
        is_manual: matches!(
            of("connection", "autoconnect").map(|v| &**v),
            Some(Variant::Bool(false))
        ),
        metered: of("connection", "metered")
            .and_then(|v| bus::number(v))
            .unwrap_or(0.0) as u32,
    })
}

pub fn path_of(path: &str) -> zbus::Result<ObjectPath<'_>> {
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
    // The old password was wrong then. It stays until the new one works, as it may be the signal that is bad.
    let (old, saved) = match (&network.saved, password) {
        (Some(saved), Some(_)) if network.kind == "wifi" => (Some(saved.clone()), None),
        (saved, _) => (None, saved.clone()),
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
            if network.is_enterprise() && get(&props, "user").is_none_or(str::is_empty) {
                return Err("login".to_owned());
            }
            if network.is_secure && password.is_none() {
                return Err("password".to_owned());
            }
            let mut new = settings_for(&network, &props, false)?;
            if let Some(old) = &old
                && let Ok(old) = profile::load(&connection, old).await
            {
                profile::keep(&mut new, old);
            }
            let (new, active) = add(&connection, &network, new).await.map_err(failed)?;
            (active, Some(new))
        }
    };
    let result = wait(&connection, &network.device, &active).await;
    // Otherwise what doesn't work would be tried again and again.
    let useless = if result.is_ok() { old } else { new };
    if let Some(path) = useless {
        let _ = delete(&connection, &path).await;
    }
    result
}

/// Connect to one that doesn't say that it is there. `security` is what someone has chosen.
pub async fn join(connection: Connection, device: String, props: Vec<Prop>) -> Result<(), String> {
    let name = get(&props, "name").unwrap_or_default();
    if name.is_empty() || name.len() > 32 {
        return Err("name".to_owned());
    }
    let mut network = unseen(name.as_bytes().to_vec(), device);
    let has = |name: &str| get(&props, name).is_some_and(|v| !v.is_empty());
    network.security = match get(&props, "security").unwrap_or("none") {
        "none" => 0,
        "wpa2" => PSK,
        "wpa3" => SAE,
        "enterprise" => ENTERPRISE,
        _ => return Err("not-supported".to_owned()),
    };
    network.is_secure = network.security != 0;
    if network.is_enterprise() && !has("user") {
        return Err("login".to_owned());
    }
    if network.is_secure && !has("password") {
        return Err("password".to_owned());
    }
    let failed = |e: zbus::Error| {
        tracing::warn!("can't join: {e}");
        "failed".to_owned()
    };
    let new = settings_for(&network, &props, true)?;
    let (new, active) = add(&connection, &network, new).await.map_err(failed)?;
    let result = wait(&connection, &network.device, &active).await;
    if result.is_err() {
        let _ = delete(&connection, &new).await;
    }
    result
}

pub async fn activate(
    connection: &Connection,
    saved: &str,
    network: &Network,
) -> zbus::Result<String> {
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

/// What NetworkManager has to know about a new network. Nobody else gets to see it.
fn settings_for(network: &Network, props: &[Prop], is_hidden: bool) -> Result<Profile, String> {
    let of = |name| get(props, name).filter(|v| !v.is_empty());
    let mut settings = Profile::new();
    let about = settings.entry("connection".into()).or_default();
    profile::put(about, "id", network.name.clone());
    profile::put(about, "type", "802-11-wireless".to_owned());
    let wireless = settings.entry("802-11-wireless".into()).or_default();
    profile::put(wireless, "ssid", network.ssid.clone());
    if is_hidden {
        profile::put(wireless, "hidden", true);
    }
    let Some(password) = of("password").filter(|_| network.is_secure) else {
        return Ok(settings);
    };
    let password = password.to_owned();
    let mut way = Map::new();
    if network.is_enterprise() {
        profile::put(&mut way, "key-mgmt", "wpa-eap".to_owned());
        let (outer, inner) = match of("method").unwrap_or("peap") {
            "peap" => ("peap", "mschapv2"),
            "ttls" => ("ttls", "pap"),
            _ => return Err("not-supported".to_owned()),
        };
        let mut login = Map::new();
        profile::put(&mut login, "eap", vec![outer.to_owned()]);
        profile::put(&mut login, "phase2-auth", inner.to_owned());
        profile::put(
            &mut login,
            "identity",
            of("user").unwrap_or_default().to_owned(),
        );
        profile::put(&mut login, "password", password);
        if let Some(anonymous) = of("anonymous") {
            profile::put(&mut login, "anonymous-identity", anonymous.to_owned());
        }
        // Any network of that name would get the password if nobody checks which server it is. So that has to be said.
        match of("domain") {
            Some(domain) if profile::is_domain(domain) => {
                profile::put(&mut login, "system-ca-certs", true);
                profile::put(&mut login, "domain-suffix-match", domain.to_owned());
            }
            None if of("unverified") == Some("true") => {}
            _ => return Err("domain".to_owned()),
        }
        settings.insert("802-1x".into(), login);
    } else {
        let is_new = network.security & SAE != 0 && network.security & PSK == 0;
        let (how, name) = match (network.security, is_new) {
            (0, _) => ("none", "wep-key0"),
            (_, true) => ("sae", "psk"),
            (_, false) => ("wpa-psk", "psk"),
        };
        profile::put(&mut way, "key-mgmt", how.to_owned());
        profile::put(&mut way, name, password);
    }
    settings.insert("802-11-wireless-security".into(), way);
    Ok(settings)
}

async fn add(
    connection: &Connection,
    network: &Network,
    settings: Profile,
) -> zbus::Result<(String, String)> {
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
pub async fn wait(connection: &Connection, device: &str, active: &str) -> Result<(), String> {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn owned(value: impl Into<Variant<'static>>) -> OwnedVariant {
        let value: Variant<'static> = value.into();
        value.try_into_owned().unwrap()
    }

    fn map<const N: usize>(props: [(&str, OwnedVariant); N]) -> Map {
        props
            .into_iter()
            .map(|(name, value)| (name.to_owned(), value))
            .collect()
    }

    fn path(path: &'static str) -> OwnedVariant {
        owned(ObjectPath::try_from(path).unwrap())
    }

    fn data(address: &'static str, prefix: u32) -> OwnedVariant {
        let one = HashMap::from([
            ("address", Variant::from(address)),
            ("prefix", prefix.into()),
        ]);
        owned(vec![one])
    }

    fn service() -> Service {
        let mut service = Service::default();
        let mut put = |at: &str, interface: &str, props: Map| {
            let object = service.0.entry(at.to_owned()).or_default();
            object.insert(interface.to_owned(), props);
        };
        put(ROOT, NAME, map([("WirelessEnabled", owned(true))]));
        put(
            "/d/1",
            DEVICE,
            map([
                ("DeviceType", owned(2u32)),
                ("State", owned(100u32)),
                ("Interface", owned("wlan0")),
                ("HwAddress", owned("AA:BB:CC:DD:EE:FF")),
                ("ActiveConnection", path("/a/1")),
                ("Ip4Config", path("/i/1")),
            ]),
        );
        let points = vec![
            ObjectPath::try_from("/p/1").unwrap(),
            ObjectPath::try_from("/p/2").unwrap(),
        ];
        put(
            "/d/1",
            WIRELESS,
            map([
                ("ActiveAccessPoint", path("/p/1")),
                ("AccessPoints", owned(points)),
            ]),
        );
        put(
            "/a/1",
            ACTIVE,
            map([("State", owned(2u32)), ("Connection", path("/s/1"))]),
        );
        put(
            "/i/1",
            IP4,
            map([
                ("AddressData", data("192.168.1.5", 24)),
                ("Gateway", owned("192.168.1.1")),
                ("NameserverData", data("9.9.9.9", 0)),
                ("Domains", owned(vec!["home.arpa".to_owned()])),
            ]),
        );
        for (at, name, flags) in [("/p/1", "Home", PSK), ("/p/2", "Office", ENTERPRISE)] {
            put(
                at,
                ACCESS_POINT,
                map([
                    ("Ssid", owned(name.as_bytes().to_vec())),
                    ("RsnFlags", owned(flags)),
                    ("Strength", owned(71u8)),
                    ("Frequency", owned(5180u32)),
                ]),
            );
        }
        put(
            "/d/2",
            DEVICE,
            map([
                ("DeviceType", owned(1u32)),
                ("State", owned(20u32)),
                ("Interface", owned("eth0")),
            ]),
        );
        service
    }

    fn saved() -> HashMap<String, Saved> {
        let wifi = |name: &str| Saved {
            name: name.into(),
            kind: "802-11-wireless".into(),
            ssid: name.into(),
            ..Saved::default()
        };
        let train = Saved {
            is_manual: true,
            metered: 1,
            ..wifi("Train")
        };
        [("/s/1", wifi("Home")), ("/s/2", train)]
            .map(|(p, s)| (p.to_owned(), s))
            .into()
    }

    #[test]
    fn what_there_is() {
        let all = networks(&service(), &saved());
        let shown: Vec<_> = all.iter().map(|n| format!("{:?}", n.props())).collect();
        let one = |name: &str| all.iter().position(|n| n.name == name).unwrap();
        let has = |name: &str, parts: &[&str]| {
            let shown = &shown[one(name)];
            parts
                .iter()
                .for_each(|p| assert!(shown.contains(p), "no {p} in {shown}"));
        };
        assert_eq!(all.len(), 4);
        has(
            "Home",
            &[
                "connected",
                "192.168.1.5/24",
                "192.168.1.1",
                "9.9.9.9",
                "home.arpa",
            ],
        );
        has(
            "Home",
            &[
                "AA:BB:CC:DD:EE:FF",
                "wlan0",
                "wpa2",
                "36",
                "configurable",
                "auto",
            ],
        );
        has("Office", &["available", "enterprise", "secure"]);
        has("Train", &["away", "yes", "saved"]);
        has("Ethernet", &["unplugged", "eth0"]);
        assert!(!shown[one("Office")].contains("192.168"));
        assert!(!shown[one("Train")].contains("strength"));
    }

    #[test]
    fn channels() {
        let all = [2412, 2472, 2484, 5180, 5955, 900].map(channel);
        let all = all.map(|c| get(&c, "channel").unwrap_or_default().to_owned());
        assert_eq!(all, ["1", "13", "14", "36", "1", ""]);
    }

    #[test]
    fn what_networks_of_companies_need() {
        let all = networks(&service(), &saved());
        let office = all.iter().find(|n| n.name == "Office").unwrap();
        assert!(office.is_enterprise());
        let mut props = vec![
            val("user", "ana"),
            val("password", "secret"),
            val("domain", "x.org"),
        ];
        let settings = settings_for(office, &props, false).unwrap();
        assert_eq!(txt(&settings["802-1x"], "identity"), "ana");
        assert_eq!(txt(&settings["802-1x"], "domain-suffix-match"), "x.org");
        assert_eq!(
            txt(&settings["802-11-wireless-security"], "key-mgmt"),
            "wpa-eap"
        );
        assert!(!settings["802-11-wireless"].contains_key("hidden"));
        let without = |more: &[Prop]| {
            let mut props = props[..2].to_vec();
            props.extend_from_slice(more);
            settings_for(office, &props, false)
        };
        assert_eq!(without(&[]), Err("domain".into()));
        assert_eq!(without(&[val("domain", "x y")]), Err("domain".into()));
        assert!(without(&[val("unverified", "true")]).is_ok());
        props.push(val("method", "tls"));
        assert_eq!(
            settings_for(office, &props, false),
            Err("not-supported".into())
        );

        let home = all.iter().find(|n| n.name == "Home").unwrap();
        let settings = settings_for(home, &props, true).unwrap();
        assert_eq!(txt(&settings["802-11-wireless-security"], "psk"), "secret");
        assert!(bus::is(&settings["802-11-wireless"], "hidden"));
    }
}
