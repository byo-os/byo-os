//! What someone wants, as the window tells it to the program that does it. Both check it, as the latter runs as root.

use std::path::PathBuf;

use byo_kit::tr;
use serde::{Deserialize, Serialize};

use crate::disks::{Disk, Gap};

/// Where on the disk it goes
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", tag = "way")]
pub enum Place {
    /// All of it, and nothing that was there stays
    Whole,
    /// Into space that no partition has, next to other systems
    Free(Gap),
}

/// The file system for everything but what the computer starts with
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Files {
    /// With checksums, compression, and room for snapshots
    #[default]
    Btrfs,
    Ext4,
}

impl Files {
    pub fn name(self) -> &'static str {
        match self {
            Self::Btrfs => "btrfs",
            Self::Ext4 => "ext4",
        }
    }

    /// The one with this name, or else the usual one
    pub fn parse(name: &str) -> Self {
        match name {
            "ext4" => Self::Ext4,
            _ => Self::Btrfs,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Plan {
    /// As it was when someone agreed to it. If anything is different by then, nothing happens.
    pub disk: Disk,
    pub place: Place,
    #[serde(default)]
    pub files: Files,
    /// The password that the disk is encrypted with, or nothing
    pub encryption: String,
    /// Such as `pt_PT`
    pub language: String,
    /// The layout and variant, such as `de` or `de(nodeadkeys)`
    pub keyboard: String,
    pub time_zone: String,
    pub computer: String,
    pub full_name: String,
    pub user: String,
    pub password: String,
    pub logs_in: bool,
    /// What comes along from the live system
    #[serde(default)]
    pub taken: Vec<Taken>,
}

/// A file or folder of whoever installs, and where it is then, in their new home folder
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Taken {
    pub from: PathBuf,
    pub to: String,
}

/// The keys and the account of `byo-devices`, and what other devices may do here. Nothing else comes along.
pub const DEVICES: &str = ".local/state/byo-os/devices";
pub const GRANTS: &str = ".config/byo-os/devices.toml";

/// Names that a system has for itself, or that would be confusing
const TAKEN: [&str; 14] = [
    "root", "daemon", "bin", "sys", "adm", "sudo", "wheel", "users", "nobody", "live", "greeter",
    "admin", "games", "mail",
];

/// Why a user can't have this name, as a sentence for people
pub fn wrong_user(name: &str) -> Option<&'static str> {
    let is_fine = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_';
    if name.is_empty() {
        return Some(tr!("Enter an account name"));
    }
    if !name.starts_with(|c: char| c.is_ascii_lowercase()) || !name.chars().all(is_fine) {
        return Some(tr!(
            "Use only lowercase letters, digits, - and _, beginning with a letter"
        ));
    }
    if name.len() > 31 {
        return Some(tr!("The account name is too long"));
    }
    let is_taken = TAKEN.contains(&name) || name.starts_with("systemd-");
    is_taken.then_some(tr!("The system uses this account name"))
}

pub fn wrong_computer(name: &str) -> Option<&'static str> {
    let is_fine = |c: char| c.is_ascii_alphanumeric() || c == '-';
    let is_right = (1..=63).contains(&name.len())
        && name.chars().all(is_fine)
        && !name.starts_with('-')
        && !name.ends_with('-');
    (!is_right).then_some(tr!("Use only letters, digits and - in the computer name"))
}

/// The name of an account for someone, such as `ana` for `Ana Silva`
pub fn user_for(full_name: &str) -> String {
    let first = full_name.split_whitespace().next().unwrap_or_default();
    let name = byo_kit::find::simplify(first);
    let name: String = name.chars().filter(char::is_ascii_alphanumeric).collect();
    name.trim_start_matches(|c: char| c.is_ascii_digit())
        .chars()
        .take(31)
        .collect()
}

/// It becomes a part of files and arguments, so it can't have anything in it that means something else there.
fn is_word(text: &str, others: &str) -> bool {
    let is_fine = |c: char| c.is_ascii_alphanumeric() || others.contains(c);
    !text.is_empty() && !text.starts_with('-') && text.len() < 80 && text.chars().all(is_fine)
}

impl Plan {
    /// Whether it makes sense, apart from the disk
    pub fn check(&self) -> Result<(), String> {
        let wrong = wrong_user(&self.user).or_else(|| wrong_computer(&self.computer));
        if let Some(why) = wrong {
            return Err(why.to_owned());
        }
        if !is_word(&self.language, "_@") {
            return Err("This isn’t a language".to_owned());
        }
        let (layout, variant) = self.layout();
        if !is_word(layout, "_-") || !(variant.is_empty() || is_word(variant, "_-.")) {
            return Err("This isn’t a keyboard layout".to_owned());
        }
        if !is_word(&self.time_zone, "/_+-") {
            return Err("This isn’t a time zone".to_owned());
        }
        let is_odd = |text: &str| text.chars().any(char::is_control);
        // A colon would be the next field in `/etc/passwd`, and a comma another one of the same.
        if is_odd(&self.full_name) || self.full_name.contains([':', ',', '=']) {
            return Err(tr!("The name can’t contain “:”, “,” or “=”").to_owned());
        }
        if self.password.is_empty() || is_odd(&self.password) || is_odd(&self.encryption) {
            return Err(tr!("Enter a password").to_owned());
        }
        let is_known = |t: &Taken| [DEVICES, GRANTS].contains(&&*t.to) && t.from.is_absolute();
        if !self.taken.iter().all(is_known) {
            return Err(tr!("This can’t be taken to the new system").to_owned());
        }
        Ok(())
    }

    /// The disk as it is now, if it is still the same one, and nothing has changed on it. `now` are all that there are.
    pub fn check_disk(&self, now: &[Disk]) -> Result<Disk, String> {
        let found = now.iter().find(|d| d.path == self.disk.path);
        let found = found.ok_or(tr!("The disk is no longer connected"))?;
        if let Some(why) = found.problem() {
            return Err(tr!(
                "“{name}” can’t be used: {why}",
                name = found.name(),
                why
            ));
        }
        // Someone may have opened or closed a folder on it since.
        let mut before = self.disk.clone();
        for (part, now) in before.parts.iter_mut().zip(&found.parts) {
            part.is_open = now.is_open;
        }
        if *found != before {
            return Err(tr!(
                "“{name}” has changed since you chose it. Nothing was written to it.",
                name = found.name()
            ));
        }
        match self.place {
            Place::Free(gap) if found.gap() != Some(gap) => {
                Err(tr!("There is no longer enough free space on the disk").to_owned())
            }
            _ => Ok(found.clone()),
        }
    }

    /// The keyboard layout, and its variant, which can be empty
    pub fn layout(&self) -> (&str, &str) {
        split_layout(&self.keyboard)
    }
}

/// `de(nodeadkeys)` in two parts
pub fn split_layout(keyboard: &str) -> (&str, &str) {
    match keyboard.split_once('(') {
        Some((layout, variant)) => (layout, variant.trim_end_matches(')')),
        None => (keyboard, ""),
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::disks::{self, tests::LSBLK};

    pub fn plan() -> Plan {
        let disks = disks::read(LSBLK).unwrap();
        Plan {
            disk: disks.into_iter().find(|d| d.model == "Fast SSD").unwrap(),
            place: Place::Whole,
            files: Files::Btrfs,
            encryption: String::new(),
            language: "pt_PT".into(),
            keyboard: "pt(nodeadkeys)".into(),
            time_zone: "Europe/Lisbon".into(),
            computer: "ana-laptop".into(),
            full_name: "Ana Silva".into(),
            user: "ana".into(),
            password: "a'b\"$c".into(),
            logs_in: false,
            taken: Vec::new(),
        }
    }

    #[test]
    fn what_makes_sense() {
        plan().check().unwrap();
        let wrong: [fn(&mut Plan); 10] = [
            |p| p.user = "root".into(),
            |p| p.user = "Ana".into(),
            |p| p.user = "ana x".into(),
            |p| p.computer = "-a".into(),
            |p| p.language = "pt_PT; x".into(),
            |p| p.keyboard = "de\nX=1".into(),
            |p| p.time_zone = "$(x)".into(),
            |p| p.full_name = "a:b".into(),
            |p| p.password = "a\nroot:x".into(),
            |p| {
                let (from, to) = ("/home/live".into(), "../../etc".into());
                p.taken.push(Taken { from, to });
            },
        ];
        for change in wrong {
            let mut plan = plan();
            change(&mut plan);
            assert!(plan.check().is_err(), "{plan:?}");
        }
    }

    #[test]
    fn only_the_disk_that_was_chosen() {
        let now = || disks::read(LSBLK).unwrap();
        plan().check_disk(&now()).unwrap();
        let change = |f: fn(&mut Disk)| {
            let mut now = now();
            now.iter_mut().filter(|d| d.model == "Fast SSD").for_each(f);
            plan().check_disk(&now)
        };
        // That doesn't matter, but has to be known.
        let opened = change(|d| d.parts[1].is_open = true).unwrap();
        assert!(opened.parts[1].is_open);
        // Another one got its name.
        assert!(change(|d| d.serial = "other".into()).is_err());
        assert!(change(|d| d.parts[1].size += 1).is_err());
        assert!(change(|d| d.is_used = true).is_err());
        assert!(change(|d| d.path = "/dev/sdz".into()).is_err());
        let mut free = plan();
        free.place = Place::Free(free.disk.gap().unwrap());
        free.check_disk(&now()).unwrap();
        free.place = Place::Free(Gap { start: 0, size: 1 });
        assert!(free.check_disk(&now()).is_err());
    }

    #[test]
    fn names() {
        assert_eq!(user_for("Ána Silva"), "ana");
        assert_eq!(user_for("3Jane X"), "jane");
        assert_eq!(user_for("李"), "");
        assert_eq!(split_layout("de(nodeadkeys)"), ("de", "nodeadkeys"));
        assert_eq!(split_layout("us"), ("us", ""));
    }
}
