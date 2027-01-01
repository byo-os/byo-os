//! The firewall of macOS. Everyone can read how it is set, but only System Settings and administrators can change it.

use std::process::Command;
use std::time::Duration;

use byo_kit::programs;
use byo_kit::tr;
use byo_network_firewall::{Incoming, Kind, Rule, Zone, file_name};

const PROGRAM: &str = "/usr/libexec/ApplicationFirewall/socketfilterfw";
const SETTINGS: &str = "x-apple.systempreferences:com.apple.Network-Settings.extension?Firewall";

fn ask(what: &str) -> Result<String, String> {
    let done = programs::run(Command::new(PROGRAM).arg(what), Duration::from_secs(10));
    done.map(|d| d.text()).map_err(|e| e.to_string())
}

/// It says `Firewall is enabled. (State = 1)`, `Firewall has block all state set to disabled.` or `Firewall stealth mode is on`,
/// and other words in other versions.
fn is_on(text: &str) -> bool {
    let text = text.to_lowercase();
    let mut words = text.split(|c: char| !c.is_alphanumeric());
    words.any(|w| matches!(w, "enabled" | "on"))
}

/// Pairs of lines such as `1 : /usr/libexec/rapportd` and `( Allow incoming connections )`
fn programs(text: &str) -> Vec<Rule> {
    let mut all: Vec<Rule> = Vec::new();
    for line in text.lines().map(str::trim) {
        let path = line.split_once(':').filter(|(number, _)| {
            let number = number.trim();
            !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit())
        });
        if let Some((_, path)) = path {
            let path = path.trim();
            let name = file_name(path);
            all.push(Rule {
                what: path.to_owned(),
                label: name.strip_suffix(".app").unwrap_or(name).to_owned(),
                allows: true,
            });
        } else if line.starts_with('(')
            && let Some(last) = all.last_mut()
        {
            last.allows = !line.to_lowercase().contains("block");
        }
    }
    all
}

pub fn look() -> Incoming {
    let new = Incoming {
        kind: Kind::Mac,
        ..Incoming::default()
    };
    let state = match ask("--getglobalstate") {
        Ok(state) => state,
        Err(trouble) => return Incoming { trouble, ..new },
    };
    let ask = |what| ask(what).unwrap_or_default();
    Incoming {
        is_on: is_on(&state),
        blocks_all: is_on(&ask("--getblockall")),
        is_stealthy: is_on(&ask("--getstealthmode")),
        zones: vec![Zone {
            rules: programs(&ask("--listapps")),
            ..Zone::default()
        }],
        ..new
    }
}

pub fn open_settings() -> Result<(), String> {
    let status = Command::new("/usr/bin/open").arg(SETTINGS).status();
    match status {
        Ok(status) if status.success() => Ok(()),
        _ => Err(tr!("System Settings couldn’t be opened.").to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn states() {
        for on in [
            "Firewall is enabled. (State = 1) \n",
            "Firewall has block all state set to enabled.",
            "Stealth mode enabled ",
            "Firewall stealth mode is on",
        ] {
            assert!(is_on(on), "{on}");
        }
        for off in [
            "Firewall is disabled. (State = 0) \n",
            "Block all DISABLED! ",
            "Firewall stealth mode is off",
            "",
        ] {
            assert!(!is_on(off), "{off}");
        }
    }

    #[test]
    fn a_list_of_programs() {
        let text = "Total number of apps = 2 \n
1 : /Applications/Zoo App.app 
             (Allow incoming connections)

2 : /usr/libexec/rapportd 
             ( Block incoming connections )
";
        let all = programs(text);
        let all: Vec<_> = all.iter().map(|r| (&*r.label, r.allows)).collect();
        assert_eq!(all, [("Zoo App", true), ("rapportd", false)]);
        assert!(programs("ALF: total number of apps = 0").is_empty());
    }
}
