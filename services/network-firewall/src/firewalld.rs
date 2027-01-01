//! `firewalld`, over D-Bus. It asks for the password of an administrator itself, through polkit, if something is changed.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use byo_network_firewall::{Incoming, Kind, Rule, Zone, is_port};
use futures_util::StreamExt;
use tokio::runtime::{Builder, Runtime};
use zbus::fdo::DBusProxy;
use zbus::message::Type;
use zbus::{Connection, MatchRule, Message, MessageStream, OwnedObjectPath, OwnedVariant, Variant};

use crate::incoming::Change;
use byo_kit::tr;

const NAME: &str = "org.fedoraproject.FirewallD1";
const PATH: &str = "/org/fedoraproject/FirewallD1";
const MAIN: &str = "org.fedoraproject.FirewallD1";
const ZONE: &str = "org.fedoraproject.FirewallD1.zone";
/// What is kept for the next start
const CONFIG_PATH: &str = "/org/fedoraproject/FirewallD1/config";
const CONFIG: &str = "org.fedoraproject.FirewallD1.config";
const CONFIG_ZONE: &str = "org.fedoraproject.FirewallD1.config.zone";

/// The networks and addresses of each zone that has any
type Active = HashMap<String, HashMap<String, Vec<String>>>;

pub struct Firewalld {
    runtime: Runtime,
    connection: Connection,
    /// What services are called for people. It takes a call for each of them.
    labels: Mutex<HashMap<String, String>>,
}

/// An error, as something for people
fn explain(error: &zbus::Error) -> String {
    let zbus::Error::MethodError(name, text, _) = error else {
        return tr!("firewalld isn’t responding.").to_owned();
    };
    let text = text.as_deref().unwrap_or_default().trim();
    if name.as_str().contains("NotAuthorized") || text.contains("NotAuthorized") {
        return tr!("An administrator password is required.").to_owned();
    }
    // Such as `INVALID_SERVICE: 'x' not among existing services`
    match text.split_once(": ") {
        Some(("INVALID_SERVICE", _)) => tr!("firewalld doesn’t know this service.").to_owned(),
        Some(("INVALID_PORT", _)) => tr!("This port isn’t valid.").to_owned(),
        Some((code, rest)) if code.chars().all(|c| c.is_ascii_uppercase() || c == '_') => {
            rest.to_owned()
        }
        _ if text.is_empty() => name.as_str().to_owned(),
        _ => text.to_owned(),
    }
}

/// Whether it is as someone wanted it already
fn is_done(error: &zbus::Error) -> bool {
    let zbus::Error::MethodError(_, text, _) = error else {
        return false;
    };
    let text = text.as_deref().unwrap_or_default();
    [
        "ALREADY_ENABLED",
        "NOT_ENABLED",
        "ZONE_ALREADY_SET",
        "ALREADY_SET",
    ]
    .iter()
    .any(|code| text.starts_with(code))
}

fn settle(result: zbus::Result<Message>) -> Result<(), String> {
    match result {
        Ok(_) => Ok(()),
        Err(e) if is_done(&e) => Ok(()),
        Err(e) => {
            tracing::warn!("firewalld: {e}");
            Err(explain(&e))
        }
    }
}

/// `8080` alone means TCP, which is what most services have.
fn port(text: &str) -> (&str, &str) {
    text.split_once('/').unwrap_or((text, "tcp"))
}

impl Firewalld {
    /// It is there if D-Bus is. `tell` is called if there are other rules now.
    pub fn new(tell: impl Fn() + Send + Sync + 'static) -> Option<Self> {
        let runtime = Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .ok()?;
        let connection = match runtime.block_on(Connection::system()) {
            Ok(connection) => connection,
            Err(e) => {
                tracing::info!("there is no system bus: {e}");
                return None;
            }
        };
        let tell = Arc::new(tell);
        let changes = MatchRule::builder()
            .msg_type(Type::Signal)
            .sender(NAME)
            .build();
        let owners = MatchRule::builder()
            .msg_type(Type::Signal)
            .sender("org.freedesktop.DBus")
            .member("NameOwnerChanged")
            .arg(0, NAME)
            .build();
        for rule in [changes, owners] {
            let rule = rule.ok()?;
            let (connection, tell) = (connection.clone(), Arc::clone(&tell));
            runtime.spawn(async move {
                let signals = MessageStream::for_match_rule(rule, &connection, None).await;
                let mut signals = match signals {
                    Ok(signals) => signals,
                    Err(e) => return tracing::warn!("can't hear of changes: {e}"),
                };
                while let Some(Ok(_)) = signals.next().await {
                    tell();
                }
            });
        }
        Some(Self {
            runtime,
            connection,
            labels: Mutex::new(HashMap::new()),
        })
    }

    /// Whether it runs. Asking it something could start it, so the bus is asked instead.
    pub fn is_on(&self) -> bool {
        let is_there = async {
            let bus = DBusProxy::new(&self.connection).await?;
            Ok::<_, zbus::Error>(bus.name_has_owner(NAME.try_into()?).await?)
        };
        self.runtime.block_on(is_there).unwrap_or(false)
    }

    /// Call something, and wait for as long as it takes.
    fn call<B>(&self, path: &str, interface: &str, method: &str, body: &B) -> zbus::Result<Message>
    where
        B: serde::Serialize + zbus::DynamicType,
    {
        let call = self
            .connection
            .call_method(Some(NAME), path, Some(interface), method, body);
        self.runtime.block_on(call)
    }

    pub fn look(&self) -> Incoming {
        let new = Incoming {
            kind: Kind::Firewalld,
            ..Incoming::default()
        };
        if !self.is_on() {
            return new;
        }
        self.read().unwrap_or_else(|e| {
            tracing::warn!("firewalld: {e}");
            Incoming {
                is_on: true,
                trouble: explain(&e),
                ..new
            }
        })
    }

    fn read(&self) -> zbus::Result<Incoming> {
        let default_zone = self.call(PATH, MAIN, "getDefaultZone", &())?;
        let default_zone: String = default_zone.body().deserialize()?;
        let active = self.call(PATH, ZONE, "getActiveZones", &())?;
        let active: Active = active.body().deserialize()?;
        let zone_names = self.call(PATH, ZONE, "getZones", &())?;
        let zone_names: Vec<String> = zone_names.body().deserialize()?;
        let services = self.call(PATH, MAIN, "listServices", &())?;
        let services: Vec<String> = services.body().deserialize()?;
        // The one for all others comes first.
        let mut names: Vec<&String> = active.keys().filter(|n| **n != default_zone).collect();
        names.sort();
        names.insert(0, &default_zone);
        let mut zones = Vec::new();
        for name in names {
            let of = active.get(name);
            let mut interfaces: Vec<String> = ["interfaces", "sources"]
                .iter()
                .filter_map(|kind| of?.get(*kind))
                .flatten()
                .cloned()
                .collect();
            interfaces.sort();
            zones.push(Zone {
                rules: self.rules(name)?,
                name: name.clone(),
                interfaces,
            });
        }
        Ok(Incoming {
            kind: Kind::Firewalld,
            is_on: true,
            zones,
            zone_names,
            default_zone,
            otherwise: "deny".to_owned(),
            services,
            ..Incoming::default()
        })
    }

    fn rules(&self, zone: &str) -> zbus::Result<Vec<Rule>> {
        let services = self.call(PATH, ZONE, "getServices", &(zone,))?;
        let services: Vec<String> = services.body().deserialize()?;
        let ports = self.call(PATH, ZONE, "getPorts", &(zone,))?;
        let ports: Vec<Vec<String>> = ports.body().deserialize()?;
        let services = services.into_iter().map(|what| Rule {
            label: self.label(&what),
            what,
            allows: true,
        });
        let ports = ports.into_iter().filter_map(|port| {
            let [port, protocol] = port.as_slice() else {
                return None;
            };
            let what = format!("{port}/{protocol}");
            Some(Rule {
                label: what.clone(),
                what,
                allows: true,
            })
        });
        // Something can be there twice, for some time only and for ever.
        let mut seen = HashSet::new();
        Ok(services
            .chain(ports)
            .filter(|r| seen.insert(r.what.clone()))
            .collect())
    }

    /// What a service is called, such as “SSH” for `ssh`
    fn label(&self, service: &str) -> String {
        let mut labels = self.labels.lock().expect("nobody panics with it");
        if let Some(label) = labels.get(service) {
            return label.clone();
        }
        let answer = self.call(PATH, MAIN, "getServiceSettings2", &(service,));
        let settings = answer.and_then(|a| a.body().deserialize::<HashMap<String, OwnedVariant>>());
        let settings = settings.unwrap_or_default();
        let label = match settings.get("short").map(|v| &**v) {
            Some(Variant::Str(label)) if !label.as_str().is_empty() => label.as_str(),
            _ => service,
        };
        labels.insert(service.to_owned(), label.to_owned());
        label.to_owned()
    }

    pub fn change(&self, change: &Change) -> Result<(), String> {
        match change {
            Change::Zone(zone) => {
                settle(self.call(PATH, MAIN, "setDefaultZone", &(zone.as_str(),)))
            }
            Change::Allow { zone, what } => self.set(zone, what, true),
            Change::Remove { zone, what } => self.set(zone, what, false),
            _ => Err(tr!("firewalld can’t do this.").to_owned()),
        }
    }

    /// Both for now and for the next start. If someone doesn't agree to it, nothing has changed.
    fn set(&self, zone: &str, what: &str, is_allowed: bool) -> Result<(), String> {
        let found = self.call(CONFIG_PATH, CONFIG, "getZoneByName", &(zone,));
        let found = found.and_then(|m| m.body().deserialize::<OwnedObjectPath>());
        let config = found.map_err(|e| explain(&e))?.to_string();
        if is_port(what) {
            let (port, protocol) = port(what);
            let method = if is_allowed { "addPort" } else { "removePort" };
            settle(self.call(&config, CONFIG_ZONE, method, &(port, protocol)))?;
            return settle(match is_allowed {
                true => self.call(PATH, ZONE, method, &(zone, port, protocol, 0i32)),
                false => self.call(PATH, ZONE, method, &(zone, port, protocol)),
            });
        }
        let method = if is_allowed {
            "addService"
        } else {
            "removeService"
        };
        settle(self.call(&config, CONFIG_ZONE, method, &(what,)))?;
        settle(match is_allowed {
            true => self.call(PATH, ZONE, method, &(zone, what, 0i32)),
            false => self.call(PATH, ZONE, method, &(zone, what)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ports() {
        assert_eq!(port("8080"), ("8080", "tcp"));
        assert_eq!(port("1-2/udp"), ("1-2", "udp"));
    }
}
