//! What NetworkManager keeps about a network: addresses, name servers and so on. This reads it for people, checks what
//! they have entered, and changes it so that one can go back.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::props::get;
use tokio::sync::oneshot;
use zbus::{Connection, OwnedObjectPath, OwnedVariant, Variant};

use crate::bus::{self, Map, bytes, is, text, txt};
use crate::network::{self, NAME, Network, ROOT, SAVED};

/// All that is saved about a network, by sections such as `ipv4`
pub type Profile = HashMap<String, Map>;

/// How long people have to say that it works
pub const TRIAL: Duration = Duration::from_secs(30);

/// After this many seconds, NetworkManager goes back by itself, even if we are gone. Connecting takes time, too.
const RESCUE: u32 = 90;

pub fn put(section: &mut Map, name: &str, value: impl Into<Variant<'static>>) {
    let value: Variant<'static> = value.into();
    // Only files can't be kept, and there are none in these.
    if let Ok(value) = value.try_into_owned() {
        section.insert(name.to_owned(), value);
    }
}

/// Without passwords, which NetworkManager keeps for itself
pub async fn load(connection: &Connection, path: &str) -> zbus::Result<Profile> {
    let reply = connection
        .call_method(Some(NAME), path, Some(SAVED), "GetSettings", &())
        .await?;
    reply.body().deserialize()
}

/// Take over what people have chosen in an old profile of the same network, whose password is another one now.
pub fn keep(new: &mut Profile, mut old: Profile) {
    const KEPT: [&str; 5] = [
        "autoconnect",
        "autoconnect-priority",
        "metered",
        "zone",
        "permissions",
    ];
    for name in ["ipv4", "ipv6", "proxy"] {
        if let Some(section) = old.remove(name) {
            new.insert(name.to_owned(), section);
        }
    }
    let about = old.remove("connection").unwrap_or_default();
    let about = about.into_iter().filter(|(n, _)| KEPT.contains(&&**n));
    new.entry("connection".into()).or_default().extend(about);
}

/// It keeps the passwords that it has if there are none in `profile`.
async fn save(connection: &Connection, path: &str, profile: &Profile) -> zbus::Result<()> {
    connection
        .call_method(Some(NAME), path, Some(SAVED), "Update", &(profile,))
        .await?;
    Ok(())
}

// -- What people enter ------------------------------------------------------------------------

/// What someone wants to have
#[derive(Debug, Clone, PartialEq)]
pub struct Wanted {
    v4: V4,
    has_v6: Option<bool>,
    servers: Vec<IpAddr>,
    domains: Vec<String>,
    /// The address of a script that says which proxy to use
    proxy: String,
}

#[derive(Debug, Clone, PartialEq)]
enum V4 {
    Auto,
    Manual {
        address: Ipv4Addr,
        prefix: u32,
        router: Option<Ipv4Addr>,
    },
    Off,
}

/// `example.org`, as it can be in a certificate or after the name of a computer
pub fn is_domain(name: &str) -> bool {
    let is_part = |part: &str| {
        let is_good = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
        !part.is_empty() && part.len() <= 63 && !part.starts_with('-') && part.chars().all(is_good)
    };
    name.len() <= 253 && name.split('.').all(is_part)
}

/// `24`, `/24` or `255.255.255.0`
pub fn read_mask(text: &str) -> Option<u32> {
    let text = text.trim().trim_start_matches('/');
    if let Ok(prefix) = text.parse::<u32>() {
        return (1..=32).contains(&prefix).then_some(prefix);
    }
    let bits = u32::from(text.parse::<Ipv4Addr>().ok()?);
    // All ones have to be at the start.
    let prefix = bits.leading_ones();
    (prefix > 0 && prefix + bits.trailing_zeros().min(32) == 32).then_some(prefix)
}

fn write_mask(prefix: u32) -> String {
    let bits = u32::MAX.checked_shl(32 - prefix.min(32)).unwrap_or(0);
    Ipv4Addr::from(bits).to_string()
}

/// One that a computer can have
fn read_address(text: &str) -> Option<Ipv4Addr> {
    let address: Ipv4Addr = text.trim().parse().ok()?;
    let is_other = address.is_unspecified()
        || address.is_loopback()
        || address.is_multicast()
        || address.is_broadcast();
    (!is_other).then_some(address)
}

impl Wanted {
    /// The error is the name of what makes no sense.
    pub fn read(props: &[Prop]) -> Result<Self, &'static str> {
        let of = |name| get(props, name).unwrap_or_default().trim();
        let v4 = match of("method") {
            "auto" | "" => V4::Auto,
            "off" => V4::Off,
            "manual" => V4::Manual {
                address: read_address(of("address")).ok_or("address")?,
                prefix: read_mask(of("mask")).ok_or("mask")?,
                router: match of("router") {
                    "" => None,
                    router => Some(read_address(router).ok_or("router")?),
                },
            },
            _ => return Err("method"),
        };
        let words = |text: &'_ str| -> Vec<String> {
            let words = text.split(|c: char| c.is_whitespace() || c == ',' || c == ';');
            words.filter(|w| !w.is_empty()).map(str::to_owned).collect()
        };
        let servers = words(of("dns")).into_iter().map(|s| s.parse::<IpAddr>());
        let servers = servers.collect::<Result<Vec<_>, _>>().map_err(|_| "dns")?;
        let domains = words(of("search"));
        if servers.len() > 8
            || servers
                .iter()
                .any(|s| s.is_unspecified() || s.is_multicast())
        {
            return Err("dns");
        }
        if domains.len() > 16 || !domains.iter().all(|d| is_domain(d)) {
            return Err("search");
        }
        let proxy = of("proxy");
        let is_link = ["http://", "https://"].iter().any(|s| {
            let rest = proxy.strip_prefix(s);
            rest.is_some_and(|r| {
                !r.is_empty() && !r.contains(|c: char| c.is_whitespace() || c.is_control())
            })
        });
        if !proxy.is_empty() && !is_link {
            return Err("proxy");
        }
        Ok(Self {
            v4,
            has_v6: match of("method6") {
                "auto" => Some(true),
                "off" => Some(false),
                // It stays as it is.
                _ => None,
            },
            servers,
            domains,
            proxy: proxy.to_owned(),
        })
    }

    /// Change what is saved. All else in it stays.
    pub fn apply(&self, profile: &mut Profile) {
        let has_own = !self.servers.is_empty();
        let v4 = profile.entry("ipv4".into()).or_default();
        for old in [
            "addresses",
            "address-data",
            "gateway",
            "dns",
            "dns-data",
            "dns-search",
        ] {
            v4.remove(old);
        }
        match &self.v4 {
            V4::Auto => put(v4, "method", "auto".to_owned()),
            V4::Off => put(v4, "method", "disabled".to_owned()),
            V4::Manual {
                address,
                prefix,
                router,
            } => {
                put(v4, "method", "manual".to_owned());
                let address: HashMap<&'static str, Variant<'static>> = HashMap::from([
                    ("address", Variant::from(address.to_string())),
                    ("prefix", Variant::from(*prefix)),
                ]);
                put(v4, "address-data", vec![address]);
                if let Some(router) = router {
                    put(v4, "gateway", router.to_string());
                }
            }
        }
        let is_on = self.v4 != V4::Off;
        put(v4, "ignore-auto-dns", has_own && is_on);
        // As they are in memory, whatever that means for the number.
        let servers = self.servers.iter().filter_map(|s| match s {
            IpAddr::V4(s) => Some(u32::from_ne_bytes(s.octets())),
            IpAddr::V6(_) => None,
        });
        let servers: Vec<u32> = servers.collect();
        if is_on && !servers.is_empty() {
            put(v4, "dns", servers);
        }
        if is_on && !self.domains.is_empty() {
            put(v4, "dns-search", self.domains.clone());
        }

        let v6 = profile.entry("ipv6".into()).or_default();
        for old in ["dns", "dns-data", "dns-search"] {
            v6.remove(old);
        }
        match self.has_v6 {
            Some(true) => put(v6, "method", "auto".to_owned()),
            Some(false) => {
                put(v6, "method", "disabled".to_owned());
                for old in ["addresses", "address-data", "gateway"] {
                    v6.remove(old);
                }
            }
            None => {}
        }
        let is_on = !matches!(txt(v6, "method"), "disabled" | "ignore");
        put(v6, "ignore-auto-dns", has_own && is_on);
        let servers = self.servers.iter().filter_map(|s| match s {
            IpAddr::V6(s) => Some(s.octets().to_vec()),
            IpAddr::V4(_) => None,
        });
        let servers: Vec<Vec<u8>> = servers.collect();
        if is_on && !servers.is_empty() {
            put(v6, "dns", servers);
        }

        let proxy = profile.entry("proxy".into()).or_default();
        proxy.remove("pac-url");
        put(proxy, "method", i32::from(!self.proxy.is_empty()));
        if !self.proxy.is_empty() {
            put(proxy, "pac-url", self.proxy.clone());
        }
    }
}

/// What is saved, for people to change it. It is what [`Wanted::read`] takes.
pub fn show(profile: &Profile) -> Vec<Prop> {
    let nothing = Map::new();
    let of = |name: &str| profile.get(name).unwrap_or(&nothing);
    let (v4, v6) = (of("ipv4"), of("ipv6"));
    let mut props = vec![val(
        "method",
        match txt(v4, "method") {
            "manual" => "manual",
            "disabled" => "off",
            _ => "auto",
        },
    )];
    let addresses = v4.get("address-data").map(|v| &**v);
    if let Some((address, prefix)) = network::entries(addresses).into_iter().next() {
        props.push(val("address", address));
        props.push(val("mask", write_mask(prefix.unwrap_or(24.0) as u32)));
    }
    props.push(val("router", txt(v4, "gateway")));
    props.push(val(
        "method6",
        match txt(v6, "method") {
            "auto" | "" => "auto",
            "disabled" | "ignore" => "off",
            _ => "other",
        },
    ));
    let array = |section: &Map, name: &str| -> Vec<OwnedVariant> {
        match section.get(name).map(|v| &**v) {
            Some(Variant::Array(all)) => all.iter().filter_map(|v| v.try_to_owned().ok()).collect(),
            _ => Vec::new(),
        }
    };
    let mut servers = Vec::new();
    for server in array(v4, "dns") {
        if let Variant::U32(server) = *server {
            servers.push(Ipv4Addr::from(server.to_ne_bytes()).to_string());
        }
    }
    for server in array(v6, "dns") {
        let server = bytes(&server).and_then(|b| <[u8; 16]>::try_from(b).ok());
        servers.extend(server.map(|s| std::net::Ipv6Addr::from(s).to_string()));
    }
    props.push(val("dns", servers.join("\n")));
    let domains = array(v4, "dns-search");
    let domains: Vec<&str> = domains.iter().filter_map(|d| text(d)).collect();
    props.push(val("search", domains.join("\n")));
    let proxy = of("proxy");
    let has_proxy = proxy.get("method").and_then(|m| bus::number(m)) == Some(1.0);
    props.push(val(
        "proxy",
        if has_proxy { txt(proxy, "pac-url") } else { "" },
    ));
    let about = of("connection");
    let is_auto = !about.contains_key("autoconnect") || is(about, "autoconnect");
    props.extend(is_auto.then(|| flag("auto")));
    props
}

// -- Changing it ------------------------------------------------------------------------------

/// What an `error` of ours is for one of theirs. The text of it goes into the log.
pub fn explain(e: &zbus::Error) -> String {
    tracing::warn!("NetworkManager says: {e}");
    let text = e.to_string();
    let is_denied = [
        "PermissionDenied",
        "NotAuthorized",
        "AccessDenied",
        "not authorized",
    ];
    match is_denied.iter().any(|d| text.contains(d)) {
        true => "not-allowed".to_owned(),
        false => "failed".to_owned(),
    }
}

/// `auto` is whether to connect by itself, and `metered` one of `yes`, `no` and `auto`.
pub async fn set_options(
    connection: Connection,
    path: String,
    props: Vec<Prop>,
) -> zbus::Result<()> {
    let mut profile = load(&connection, &path).await?;
    change_options(&mut profile, &props);
    save(&connection, &path, &profile).await
}

fn change_options(profile: &mut Profile, props: &[Prop]) {
    let about = profile.entry("connection".into()).or_default();
    if let Some(auto) = get(props, "auto") {
        put(about, "autoconnect", auto == "true");
    }
    match get(props, "metered") {
        Some("yes") => put(about, "metered", 1i32),
        Some("no") => put(about, "metered", 2i32),
        Some(_) => put(about, "metered", 0i32),
        None => {}
    }
}

/// A point that NetworkManager can go back to, for one device. It may not let us have one.
async fn checkpoint(connection: &Connection, device: &str) -> zbus::Result<OwnedObjectPath> {
    let body = (vec![network::path_of(device)?], RESCUE, 0u32);
    let reply = connection
        .call_method(Some(NAME), ROOT, Some(NAME), "CheckpointCreate", &body)
        .await?;
    reply.body().deserialize()
}

struct Way {
    connection: Connection,
    network: Network,
    path: String,
    old: Profile,
    point: Option<OwnedObjectPath>,
}

impl Way {
    async fn of_point(&self, method: &str) -> zbus::Result<()> {
        if let Some(point) = &self.point {
            self.connection
                .call_method(Some(NAME), ROOT, Some(NAME), method, &(point,))
                .await?;
        }
        Ok(())
    }

    /// Everything as it was
    async fn back(&self) {
        if self.point.is_some() && self.of_point("CheckpointRollback").await.is_ok() {
            return;
        }
        let result = async {
            save(&self.connection, &self.path, &self.old).await?;
            network::activate(&self.connection, &self.path, &self.network).await
        };
        if let Err(e) = result.await {
            tracing::warn!("can't go back to the old settings of a network: {e}");
        }
    }
}

/// Change how a network is set up. If it is in use, it is connected to anew, and all is as before if that doesn't work, or
/// if nobody says in time that it does. `answer` is told what happened, with whether that is still open.
pub async fn configure(
    connection: Connection,
    network: Network,
    wanted: Wanted,
    decision: oneshot::Receiver<bool>,
    answer: impl FnOnce(Result<bool, String>),
) {
    let Some(path) = network.profile.clone().filter(|_| network.kind != "vpn") else {
        return answer(Err("not-supported".to_owned()));
    };
    let old = match load(&connection, &path).await {
        Ok(old) => old,
        Err(e) => return answer(Err(explain(&e))),
    };
    let is_used = network.active.is_some();
    let point = match is_used {
        true => checkpoint(&connection, &network.device).await,
        false => Err(zbus::Error::Unsupported),
    };
    let mut new = old.clone_profile();
    wanted.apply(&mut new);
    let way = Way {
        connection,
        network,
        path,
        old,
        point: point.ok(),
    };
    if let Err(e) = save(&way.connection, &way.path, &new).await {
        let _ = way.of_point("CheckpointDestroy").await;
        return answer(Err(explain(&e)));
    }
    if !is_used {
        return answer(Ok(false));
    }
    let active = network::activate(&way.connection, &way.path, &way.network).await;
    let result = match active {
        Ok(active) => network::wait(&way.connection, &way.network.device, &active).await,
        Err(e) => Err(explain(&e)),
    };
    if result.is_err() {
        way.back().await;
        return answer(Err("reverted".to_owned()));
    }
    answer(Ok(true));
    match tokio::time::timeout(TRIAL, decision).await {
        Ok(Ok(true)) => {
            if let Err(e) = way.of_point("CheckpointDestroy").await {
                tracing::warn!("can't keep the new settings of a network: {e}");
            }
        }
        _ => way.back().await,
    }
}

/// Values of D-Bus can't just be cloned, as files could be among them.
trait CloneProfile {
    fn clone_profile(&self) -> Profile;
}

impl CloneProfile for Profile {
    fn clone_profile(&self) -> Profile {
        let section = |section: &Map| -> Map {
            let all = section.iter();
            let all = all.filter_map(|(name, value)| Some((name.clone(), value.try_clone().ok()?)));
            all.collect()
        };
        self.iter()
            .map(|(name, all)| (name.clone(), section(all)))
            .collect()
    }
}

// -- Files for VPNs ---------------------------------------------------------------------------

/// What a file is for, by what is in it
pub fn kind_of_file(name: &str, text: &str) -> Option<&'static str> {
    let lines = || text.lines().map(str::trim);
    let has_section = lines().any(|l| l.eq_ignore_ascii_case("[interface]"));
    let has_key = lines().any(|l| l.to_ascii_lowercase().starts_with("privatekey"));
    if has_section && has_key {
        return Some("wireguard");
    }
    let is_open = lines().any(|l| l == "client" || l.starts_with("remote "));
    let is_named = [".ovpn", ".conf"]
        .iter()
        .any(|e| name.to_lowercase().ends_with(e));
    (is_open && is_named).then_some("openvpn")
}

/// The interface is called like the file, so it can't be just anything.
pub fn is_interface(name: &str) -> bool {
    let is_good = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '=' | '+');
    (1..=15).contains(&name.len()) && name.chars().all(is_good) && !name.starts_with(['-', '.'])
}

/// Have `nmcli` take a file. This waits, and is for a thread of its own.
pub fn import(path: &str) -> Result<(), String> {
    let file = std::path::Path::new(path);
    if !file.is_absolute() {
        return Err("failed".to_owned());
    }
    let is_small = std::fs::metadata(file).is_ok_and(|m| m.is_file() && m.len() < 1 << 20);
    let text = is_small
        .then(|| std::fs::read_to_string(file).ok())
        .flatten();
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let kind = text.and_then(|t| kind_of_file(&name, &t)).ok_or("file")?;
    let stem = file.file_stem().unwrap_or_default().to_string_lossy();
    if kind == "wireguard" && !is_interface(&stem) {
        return Err("file-name".to_owned());
    }
    let mut program = std::process::Command::new("nmcli");
    program.args(["connection", "import", "type", kind, "file", path]);
    program
        .env("LC_ALL", "C")
        .stdin(std::process::Stdio::null());
    let output = program.output().map_err(|_| "not-supported".to_owned())?;
    if output.status.success() {
        return Ok(());
    }
    // It doesn't say anything of what is in the file.
    let error = String::from_utf8_lossy(&output.stderr).into_owned();
    tracing::warn!("nmcli can't import a file: {}", error.trim());
    Err(match error.contains("plugin") {
        true => "plugin".to_owned(),
        false => "failed".to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wanted(props: &[(&str, &str)]) -> Result<Wanted, &'static str> {
        let props: Vec<_> = props.iter().map(|(k, v)| val(k, *v)).collect();
        Wanted::read(&props)
    }

    const MANUAL: [(&str, &str); 6] = [
        ("method", "manual"),
        ("address", "192.168.1.20"),
        ("mask", "255.255.255.0"),
        ("router", "192.168.1.1"),
        ("dns", "9.9.9.9, 2620:fe::fe"),
        ("search", "home.arpa example.org"),
    ];

    #[test]
    fn a_new_password_keeps_the_rest() {
        let section = |all: &[(&str, &str)]| {
            let mut map = Map::new();
            all.iter()
                .for_each(|(n, v)| put(&mut map, n, (*v).to_owned()));
            map
        };
        let mut new = Profile::from([
            ("connection".to_owned(), section(&[("id", "new")])),
            (
                "802-11-wireless-security".to_owned(),
                section(&[("psk", "new")]),
            ),
        ]);
        let old = Profile::from([
            (
                "connection".to_owned(),
                section(&[("id", "old"), ("uuid", "x"), ("zone", "home")]),
            ),
            (
                "802-11-wireless-security".to_owned(),
                section(&[("psk", "old")]),
            ),
            ("ipv4".to_owned(), section(&[("method", "manual")])),
        ]);
        keep(&mut new, old);
        assert_eq!(new["ipv4"], section(&[("method", "manual")]));
        assert_eq!(
            new["connection"],
            section(&[("id", "new"), ("zone", "home")])
        );
        assert_eq!(new["802-11-wireless-security"], section(&[("psk", "new")]));
    }

    #[test]
    fn what_makes_no_sense() {
        assert!(wanted(&MANUAL).is_ok());
        assert!(wanted(&[]).is_ok());
        let with = |name: &str, value: &'static str| {
            let props = MANUAL.map(|(n, v)| if n == name { (n, value) } else { (n, v) });
            wanted(&props).err()
        };
        assert_eq!(with("address", "192.168.1"), Some("address"));
        assert_eq!(with("address", "0.0.0.0"), Some("address"));
        assert_eq!(with("address", ""), Some("address"));
        assert_eq!(with("mask", "255.0.255.0"), Some("mask"));
        assert_eq!(with("mask", "33"), Some("mask"));
        assert_eq!(with("mask", "/16"), None);
        assert_eq!(with("router", "router"), Some("router"));
        assert_eq!(with("router", ""), None);
        assert_eq!(with("dns", "dns.example.org"), Some("dns"));
        assert_eq!(with("search", "-x.org"), Some("search"));
        assert_eq!(with("search", "a..b"), Some("search"));
        assert_eq!(wanted(&[("proxy", "ftp://a")]), Err("proxy"));
        assert!(wanted(&[("proxy", "http://a/proxy.pac")]).is_ok());
    }

    #[test]
    fn masks() {
        assert_eq!(read_mask("255.255.255.255"), Some(32));
        assert_eq!(read_mask("0.0.0.0"), None);
        for prefix in 1..=32 {
            assert_eq!(read_mask(&write_mask(prefix)), Some(prefix));
        }
    }

    #[test]
    fn there_and_back() {
        let mut profile = Profile::new();
        let v4 = profile.entry("ipv4".into()).or_default();
        put(v4, "route-metric", 100i64);
        put(v4, "addresses", vec![vec![1u32, 2, 3]]);
        wanted(&MANUAL).unwrap().apply(&mut profile);
        assert!(profile["ipv4"].contains_key("route-metric"));
        assert!(!profile["ipv4"].contains_key("addresses"));
        let shown = show(&profile);
        assert_eq!(get(&shown, "dns"), Some("9.9.9.9\n2620:fe::fe"));
        assert_eq!(get(&shown, "mask"), Some("255.255.255.0"));
        assert_eq!(get(&shown, "search"), Some("home.arpa\nexample.org"));
        assert_eq!(
            Wanted::read(&shown),
            wanted(&[&MANUAL[..], &[("method6", "auto")]].concat())
        );

        // Nothing of it is left.
        let auto = [
            ("method", "auto"),
            ("method6", "off"),
            ("proxy", "https://a/b.pac"),
        ];
        wanted(&auto).unwrap().apply(&mut profile);
        let shown = show(&profile);
        assert_eq!(get(&shown, "method"), Some("auto"));
        assert_eq!(get(&shown, "address"), None);
        assert_eq!(get(&shown, "dns"), Some(""));
        assert_eq!(get(&shown, "method6"), Some("off"));
        assert_eq!(get(&shown, "proxy"), Some("https://a/b.pac"));
        assert!(!is(&profile["ipv4"], "ignore-auto-dns"));
        assert!(profile.clone_profile() == profile);
    }

    #[test]
    fn options() {
        let mut profile = Profile::new();
        assert!(byo_kit::props::has(&show(&profile), "auto"));
        change_options(&mut profile, &[val("auto", "false"), val("metered", "yes")]);
        assert!(!byo_kit::props::has(&show(&profile), "auto"));
        assert_eq!(bus::num(&profile["connection"], "metered"), Some(1.0));
    }

    #[test]
    fn files_for_vpns() {
        let wireguard = "[Interface]\nPrivateKey = x\n[Peer]\nEndpoint = a:1\n";
        assert_eq!(kind_of_file("home.conf", wireguard), Some("wireguard"));
        assert_eq!(
            kind_of_file("a.ovpn", "client\nremote a.org 1194\n"),
            Some("openvpn")
        );
        assert_eq!(kind_of_file("a.txt", "client\n"), None);
        assert_eq!(kind_of_file("a.conf", "x = 1"), None);
        assert!(is_interface("home") && !is_interface("my home") && !is_interface(""));
        assert!(!is_interface("a-very-long-name") && !is_interface("-x"));
        assert_eq!(import("relative.conf"), Err("failed".to_owned()));
    }
}
