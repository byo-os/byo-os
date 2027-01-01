//! What this device says about itself when it is new. People can change the name later.

use byo_kit::tr;
use byo_link::account::Info;
use byo_link::plain_name;

/// The name of the computer in the network, without what comes after it
fn name() -> String {
    // `./try-devices.sh` has several on one computer.
    let given = std::env::var("BYO_DEVICE_NAME").map(|n| plain_name(&n));
    if let Some(name) = given.ok().filter(|n| !n.is_empty()) {
        return name;
    }
    let name = rustix::system::uname()
        .nodename()
        .to_string_lossy()
        .into_owned();
    let name = name.split('.').next().unwrap_or_default().replace('-', " ");
    match plain_name(&name) {
        name if name.is_empty() || name == "localhost" => tr!("Computer").into(),
        name => name,
    }
}

/// Numbers of the SMBIOS standard for computers with a lid
fn is_laptop(chassis: &str) -> bool {
    matches!(chassis.trim(), "8" | "9" | "10" | "11" | "14" | "31" | "32")
}

fn kind() -> &'static str {
    if cfg!(target_os = "macos") {
        let model = std::process::Command::new("/usr/sbin/sysctl")
            .args(["-n", "hw.model"])
            .output();
        let is_book = model.is_ok_and(|m| m.stdout.starts_with(b"MacBook"));
        return if is_book { "laptop" } else { "desktop" };
    }
    let chassis = std::fs::read_to_string("/sys/class/dmi/id/chassis_type");
    let has_battery = || std::path::Path::new("/sys/class/power_supply/BAT0").exists();
    match chassis {
        Ok(chassis) if is_laptop(&chassis) => "laptop",
        Ok(_) => "desktop",
        // Such as computers with ARM
        Err(_) if has_battery() => "laptop",
        Err(_) => "desktop",
    }
}

/// `PRETTY_NAME="…"` in the file about the system
fn pretty(about: &str) -> Option<String> {
    let line = about.lines().find_map(|l| l.strip_prefix("PRETTY_NAME="))?;
    let name = plain_name(line.trim_matches(['"', '\'']));
    (!name.is_empty()).then_some(name)
}

pub fn info() -> Info {
    let system = match cfg!(target_os = "macos") {
        true => "macOS".into(),
        false => std::fs::read_to_string("/etc/os-release")
            .ok()
            .and_then(|a| pretty(&a))
            .unwrap_or_else(|| "Linux".into()),
    };
    Info {
        name: name(),
        kind: kind().into(),
        system,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_computer_is() {
        assert!(is_laptop("10\n"));
        assert!(!is_laptop("3\n"));
        let about = "ID=debian\nPRETTY_NAME=\"Debian GNU/Linux 13\"\n";
        assert_eq!(pretty(about).as_deref(), Some("Debian GNU/Linux 13"));
        assert_eq!(pretty("ID=x"), None);
        assert!(!info().name.is_empty());
    }
}
