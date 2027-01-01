//! Devices with Bluetooth, from BlueZ.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use byo::Prop;
use byo_kit::out::{SharedOut, clean, flag, val};
use byo_kit::props::get;
use byo_kit::tr;
use tokio::sync::oneshot;
use zbus::{Connection, OwnedObjectPath, Variant, interface};

use crate::bus::{self, Map, Service, is, txt};

pub const NAME: &str = "org.bluez";
const ADAPTER: &str = "org.bluez.Adapter1";
const DEVICE: &str = "org.bluez.Device1";
const BATTERY: &str = "org.bluez.Battery1";
const AGENT: &str = "/org/byo/BluetoothAgent";

/// How long to look for new devices
const SCAN: Duration = Duration::from_secs(30);

/// How long people have to look at the other device
const PATIENCE: Duration = Duration::from_secs(60);

pub fn adapter(service: &Service) -> Option<(&str, &Map)> {
    service.with(ADAPTER).next()
}

/// The devices that are worth showing: those that are paired, or have a name and are near.
pub fn devices(service: &Service) -> Vec<(String, Vec<Prop>)> {
    if !adapter(service).is_some_and(|(_, a)| is(a, "Powered")) {
        return Vec::new();
    }
    let devices = service.with(DEVICE).filter_map(|(path, device)| {
        let is_paired = is(device, "Paired");
        let is_near = device.contains_key("RSSI") && !txt(device, "Name").is_empty();
        if !is_paired && !is_near && !is(device, "Connected") {
            return None;
        }
        let name = ["Alias", "Name", "Address"].map(|n| txt(device, n));
        let name = name.into_iter().find(|n| !n.is_empty()).unwrap_or_default();
        let state = if is(device, "Connected") {
            "connected"
        } else {
            "available"
        };
        let mut props = vec![val("name", clean(name, 100)), val("state", state)];
        // As freedesktop.org calls its icon, such as `audio-headset`
        let icon = txt(device, "Icon");
        if !icon.is_empty() {
            props.push(val("looks", clean(icon, 60)));
        }
        props.extend(is_paired.then(|| flag("paired")));
        // It may connect by itself.
        props.extend((is_paired && is(device, "Trusted")).then(|| flag("auto")));
        let address = txt(device, "Address");
        if is_paired && !address.is_empty() {
            props.push(val("address", clean(address, 30)));
        }
        let battery = service
            .get(path, BATTERY, "Percentage")
            .and_then(bus::number);
        props.extend(battery.map(|b| val("battery", b.to_string())));
        Some((path.to_owned(), props))
    });
    devices.collect()
}

pub fn is_scanning(service: &Service) -> bool {
    adapter(service).is_some_and(|(_, a)| is(a, "Discovering"))
}

async fn call(
    connection: &Connection,
    path: &str,
    interface: &str,
    name: &str,
) -> zbus::Result<()> {
    connection
        .call_method(Some(NAME), path, Some(interface), name, &())
        .await?;
    Ok(())
}

pub async fn scan(connection: Connection, adapter: String) -> zbus::Result<()> {
    call(&connection, &adapter, ADAPTER, "StartDiscovery").await?;
    tokio::time::sleep(SCAN).await;
    call(&connection, &adapter, ADAPTER, "StopDiscovery").await
}

/// Pair if that is necessary, and connect.
pub async fn connect(connection: Connection, path: String, is_paired: bool) -> Result<(), String> {
    let failed = |e: zbus::Error| {
        tracing::warn!("can't connect: {e}");
        match e.to_string() {
            e if e.contains("Authentication") => "refused".to_owned(),
            e if e.contains("NotReady") || e.contains("Timeout") => "timeout".to_owned(),
            _ => "failed".to_owned(),
        }
    };
    if !is_paired {
        call(&connection, &path, DEVICE, "Pair")
            .await
            .map_err(failed)?;
        // So that it may connect by itself from now on
        let trusted = bus::set(&connection, NAME, &path, DEVICE, "Trusted", true);
        trusted.await.map_err(failed)?;
    }
    call(&connection, &path, DEVICE, "Connect")
        .await
        .map_err(failed)
}

/// What people change about a device that is paired. An empty name is that which it has by itself.
pub async fn change(connection: Connection, path: String, props: Vec<Prop>) -> zbus::Result<()> {
    if let Some(name) = get(&props, "name") {
        let name = clean(&name.replace('\n', " "), 100).trim().to_owned();
        bus::set(&connection, NAME, &path, DEVICE, "Alias", name).await?;
    }
    if let Some(auto) = get(&props, "auto") {
        bus::set(&connection, NAME, &path, DEVICE, "Trusted", auto == "true").await?;
    }
    Ok(())
}

pub async fn disconnect(connection: Connection, path: String) -> zbus::Result<()> {
    call(&connection, &path, DEVICE, "Disconnect").await
}

pub async fn forget(connection: Connection, adapter: String, path: String) -> zbus::Result<()> {
    let path = OwnedObjectPath::try_from(path)?;
    connection
        .call_method(
            Some(NAME),
            &*adapter,
            Some(ADAPTER),
            "RemoveDevice",
            &(path,),
        )
        .await?;
    Ok(())
}

pub async fn power(connection: Connection, adapter: String, is_on: bool) -> zbus::Result<()> {
    bus::set(&connection, NAME, &adapter, ADAPTER, "Powered", is_on).await
}

/// Asks people whether a device is the right one, with notifications.
#[derive(Clone)]
pub struct Agent {
    out: SharedOut,
    asked: Arc<Mutex<HashMap<String, oneshot::Sender<bool>>>>,
    last: Arc<Mutex<u32>>,
}

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.bluez.Error")]
enum Refusal {
    #[zbus(error)]
    ZBus(zbus::Error),
    Rejected(String),
}

impl Agent {
    pub fn new(out: SharedOut) -> Self {
        Self {
            out,
            asked: Arc::default(),
            last: Arc::default(),
        }
    }

    /// Have BlueZ ask us, now that it is there.
    pub async fn register(self, connection: Connection) -> zbus::Result<()> {
        connection.object_server().at(AGENT, self).await?;
        let path = OwnedObjectPath::try_from(AGENT)?;
        let manager = Some("org.bluez.AgentManager1");
        let body = (&path, "DisplayYesNo");
        connection
            .call_method(Some(NAME), "/org/bluez", manager, "RegisterAgent", &body)
            .await?;
        connection
            .call_method(
                Some(NAME),
                "/org/bluez",
                manager,
                "RequestDefaultAgent",
                &(&path,),
            )
            .await?;
        Ok(())
    }

    /// Someone did something with a notification of ours.
    pub fn event(&self, kind: &str, target: &str) {
        let (id, action) = target.split_once('-').unwrap_or((target, ""));
        if !matches!(kind, "activate" | "close") {
            return;
        }
        let asked = self.asked.lock().expect("nobody panics with it").remove(id);
        if let Some(asked) = asked {
            let _ = asked.send(kind == "activate" && action == "yes");
        }
        self.out.batch(|em| em.destroy("notification", id));
    }

    async fn name_of(&self, connection: &Connection, device: &OwnedObjectPath) -> String {
        let of_props = Some("org.freedesktop.DBus.Properties");
        let body = (DEVICE, "Alias");
        let reply = connection.call_method(Some(NAME), device, of_props, "Get", &body);
        let reply = reply.await.ok().and_then(|r| {
            r.body()
                .deserialize::<Variant>()
                .ok()
                .and_then(|v| bus::text(&v).map(|t| clean(t, 100)))
        });
        reply.unwrap_or_else(|| tr!("Unknown device").to_owned())
    }

    fn show(&self, summary: &str, body: &str, answers: Option<[&str; 2]>) -> String {
        let id = {
            let mut last = self.last.lock().expect("nobody panics with it");
            *last += 1;
            format!("ask{last}")
        };
        let props = [
            val("app", "Bluetooth"),
            val("summary", summary),
            val("body", body),
            val("timeout", "0"),
        ];
        self.out.batch(|em| {
            em.upsert_with("notification", &id, &props, |em| {
                if let Some([yes, no]) = answers {
                    em.upsert("action", &format!("{id}-yes"), &[val("label", yes)])?;
                    em.upsert("action", &format!("{id}-no"), &[val("label", no)])?;
                }
                Ok(())
            })
        });
        id
    }

    async fn ask(&self, summary: &str, body: &str, answers: [&str; 2]) -> Result<(), Refusal> {
        let id = self.show(summary, body, Some(answers));
        let (sender, answer) = oneshot::channel();
        {
            let mut asked = self.asked.lock().expect("nobody panics with it");
            asked.insert(id.clone(), sender);
        }
        match tokio::time::timeout(PATIENCE, answer).await {
            Ok(Ok(true)) => Ok(()),
            _ => {
                self.event("close", &id);
                Err(Refusal::Rejected("nobody wants it".to_owned()))
            }
        }
    }
}

#[interface(name = "org.bluez.Agent1")]
impl Agent {
    async fn release(&self) {}

    /// Whatever was asked isn't of interest any more.
    async fn cancel(&self) {
        let ids: Vec<String> = {
            let asked = self.asked.lock().expect("nobody panics with it");
            asked.keys().cloned().collect()
        };
        for id in ids {
            self.event("close", &id);
        }
    }

    async fn request_confirmation(
        &self,
        #[zbus(connection)] connection: &Connection,
        device: OwnedObjectPath,
        passkey: u32,
    ) -> Result<(), Refusal> {
        let name = self.name_of(connection, &device).await;
        let code = format!("{:03} {:03}", passkey / 1000, passkey % 1000);
        let body = tr!("Make sure that the device shows the code {code}.", code);
        // Translators: The verb: connects a Bluetooth device for the first time
        let answers = [tr!("Pair"), tr!("Cancel")];
        let title = tr!("Pair with “{name}”?", name);
        self.ask(&title, &body, answers).await
    }

    async fn request_authorization(
        &self,
        #[zbus(connection)] connection: &Connection,
        device: OwnedObjectPath,
    ) -> Result<(), Refusal> {
        let name = self.name_of(connection, &device).await;
        // Translators: The verb: connects a Bluetooth device for the first time
        let answers = [tr!("Pair"), tr!("Cancel")];
        let title = tr!("Pair with “{name}”?", name);
        self.ask(&title, "", answers).await
    }

    async fn authorize_service(
        &self,
        #[zbus(connection)] connection: &Connection,
        device: OwnedObjectPath,
        _uuid: String,
    ) -> Result<(), Refusal> {
        let name = self.name_of(connection, &device).await;
        let title = tr!("Allow “{name}” to connect?", name);
        self.ask(&title, "", [tr!("Allow"), tr!("Don’t Allow")])
            .await
    }

    async fn display_passkey(
        &self,
        #[zbus(connection)] connection: &Connection,
        device: OwnedObjectPath,
        passkey: u32,
        entered: u16,
    ) {
        // It comes again for every key.
        if entered == 0 {
            let name = self.name_of(connection, &device).await;
            let code = format!("{passkey:06}");
            let body = tr!("Type {code} on the device, then press Enter.", code);
            self.show(&tr!("Pair with “{name}”", name), &body, None);
        }
    }

    async fn display_pin_code(
        &self,
        #[zbus(connection)] connection: &Connection,
        device: OwnedObjectPath,
        code: String,
    ) {
        let name = self.name_of(connection, &device).await;
        let code = clean(&code, 20);
        let body = tr!("Type {code} on the device, then press Enter.", code);
        self.show(&tr!("Pair with “{name}”", name), &body, None);
    }

    /// Old devices without a display have this one.
    async fn request_pin_code(&self, _device: OwnedObjectPath) -> String {
        "0000".to_owned()
    }

    async fn request_passkey(&self, _device: OwnedObjectPath) -> u32 {
        0
    }
}
