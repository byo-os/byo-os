//! The battery, how much power everything may take, and how bright the screen is.

use std::fs;
use std::path::PathBuf;

use byo::Prop;
use byo_kit::out::val;
use zbus::Connection;

use crate::bus::{Service, Source, is, num, txt};

const UPOWER: &str = "org.freedesktop.UPower";
const DEVICE: &str = "org.freedesktop.UPower.Device";
const DISPLAY: &str = "/org/freedesktop/UPower/devices/DisplayDevice";
pub const BATTERY: Source = Source {
    name: UPOWER,
    manager: None,
    objects: &[(DISPLAY, DEVICE)],
    is_lazy: false,
};

pub const PROFILES_NAME: &str = "org.freedesktop.UPower.PowerProfiles";
pub const PROFILES_PATH: &str = "/org/freedesktop/UPower/PowerProfiles";
pub const PROFILES: Source = Source {
    name: PROFILES_NAME,
    manager: None,
    objects: &[(PROFILES_PATH, PROFILES_NAME)],
    is_lazy: false,
};

/// All batteries of the computer together
pub fn battery(service: &Service) -> Option<Vec<Prop>> {
    let (_, all) = service.with(DEVICE).next()?;
    if num(all, "Type") != Some(2.0) || !is(all, "IsPresent") {
        return None;
    }
    let (state, left) = match num(all, "State") {
        Some(1.0) => ("charging", "TimeToFull"),
        Some(4.0) => ("full", ""),
        // It waits, plugged in, for the sake of the battery.
        Some(5.0) => ("holding", ""),
        _ => ("discharging", "TimeToEmpty"),
    };
    let level = num(all, "Percentage")?.round();
    let mut props = vec![val("level", level.to_string()), val("state", state)];
    let left = num(all, left).filter(|l| *l > 0.0);
    // Others only want to hear about it if it is something else for people, too.
    props.extend(left.map(|l| val("left", ((l / 60.0).round() * 60.0).to_string())));
    Some(props)
}

pub fn profile(service: &Service) -> Option<Vec<Prop>> {
    let (_, all) = service.with(PROFILES_NAME).next()?;
    let chosen = txt(all, "ActiveProfile");
    let zbus::Variant::Array(profiles) = &**all.get("Profiles")? else {
        return None;
    };
    let names = profiles.iter().filter_map(|p| match p {
        zbus::Variant::Dict(dict) => dict.get::<&str, &str>(&"Profile").ok().flatten(),
        _ => None,
    });
    let names: Vec<_> = names.collect();
    (!chosen.is_empty()).then(|| vec![val("chosen", chosen), val("all", names.join(" "))])
}

/// The light behind the screen of a laptop
#[derive(Debug, PartialEq)]
pub struct Backlight {
    folder: PathBuf,
    most: f64,
    pub level: f64,
}

impl Backlight {
    /// The first one in `/sys/class/backlight`, or in another folder for tests
    pub fn find() -> Option<Self> {
        let folder = std::env::var_os("BYO_BACKLIGHT").map(PathBuf::from);
        let folder = folder.unwrap_or_else(|| "/sys/class/backlight".into());
        let mut all: Vec<_> = fs::read_dir(folder)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .collect();
        // Those that know the graphics card are better than those of the firmware.
        all.sort_by_key(|p| p.to_string_lossy().contains("acpi"));
        all.into_iter().find_map(|folder| {
            let most = read(&folder.join("max_brightness")).filter(|m| *m > 0.0)?;
            let level = 0.0;
            let mut light = Self {
                folder,
                most,
                level,
            };
            light.update();
            Some(light)
        })
    }

    pub fn update(&mut self) {
        if let Some(now) = read(&self.folder.join("brightness")) {
            self.level = (now / self.most * 100.0).round() / 100.0;
        }
    }

    pub fn set(&mut self, level: f64, connection: Option<Connection>) {
        // At 0, some are off, and one couldn't see how to change that.
        let level = level.clamp(0.02, 1.0);
        self.level = level;
        let value = (level * self.most).round().max(1.0) as u32;
        let file = self.folder.join("brightness");
        if fs::write(&file, value.to_string()).is_ok() {
            return;
        }
        // Whoever sits in front of it can ask logind.
        let name = self.folder.file_name().unwrap_or_default();
        let name = name.to_string_lossy().into_owned();
        let Some(connection) = connection else {
            return;
        };
        tokio::spawn(async move {
            let body = ("backlight", name, value);
            let result = connection.call_method(
                Some("org.freedesktop.login1"),
                "/org/freedesktop/login1/session/auto",
                Some("org.freedesktop.login1.Session"),
                "SetBrightness",
                &body,
            );
            if let Err(e) = result.await {
                tracing::warn!("can't change how bright the screen is: {e}");
            }
        });
    }
}

fn read(file: &std::path::Path) -> Option<f64> {
    fs::read_to_string(file).ok()?.trim().parse().ok()
}
