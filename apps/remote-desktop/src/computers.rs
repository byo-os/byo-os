//! The computers that people have saved. They are in a file that can also be changed by hand.

use std::io;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    /// A desktop of its own there, which goes on without us
    #[default]
    Session,
    /// The one that people there have on their screen
    Share,
    /// Any computer with a VNC server, such as a Mac
    Vnc,
}

impl Kind {
    pub const ALL: [(Self, &'static str, &'static str); 3] = [
        (Self::Session, "session", "Separate session"),
        (Self::Share, "share", "Shared screen"),
        (Self::Vnc, "vnc", "VNC"),
    ];

    pub fn name(self) -> &'static str {
        Self::ALL.iter().find(|k| k.0 == self).map_or("", |k| k.1)
    }

    pub fn label(self) -> &'static str {
        Self::ALL.iter().find(|k| k.0 == self).map_or("", |k| k.2)
    }

    pub fn from_name(name: &str) -> Self {
        let found = Self::ALL.iter().find(|k| k.1 == name);
        found.map_or(Self::Session, |k| k.0)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Computer {
    /// For the picture of it
    pub id: String,
    pub name: String,
    /// `ana@office`, or only the host
    pub address: String,
    pub kind: Kind,
    /// Of SSH, or of the VNC server
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// VNC goes through SSH, to the same computer.
    pub ssh: bool,
    pub view_only: bool,
    /// What to run there, if `byo-remote-host` can't be found by itself
    #[serde(skip_serializing_if = "String::is_empty")]
    pub command: String,
}

impl Default for Computer {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            address: String::new(),
            kind: Kind::Session,
            port: None,
            // Everything could be read on the way otherwise.
            ssh: true,
            view_only: false,
            command: String::new(),
        }
    }
}

impl Computer {
    /// What it is called
    pub fn title(&self) -> &str {
        match self.name.as_str() {
            "" => &self.address,
            name => name,
        }
    }

    /// Without the name of the person
    pub fn host(&self) -> &str {
        self.address
            .rsplit_once('@')
            .map_or(&*self.address, |(_, host)| host)
    }
}

/// Whether `ssh` can have it as the name of a computer. It must not be taken for an option.
pub fn is_address(text: &str) -> bool {
    let (person, host) = text.rsplit_once('@').unwrap_or(("me", text));
    let is_fine = |c: char| c.is_alphanumeric() || "._-:%".contains(c);
    let fits = |part: &str| !part.is_empty() && !part.starts_with('-') && part.chars().all(is_fine);
    text.len() < 256 && fits(person) && fits(host)
}

/// What someone has typed, or what is wrong with that
pub fn port(text: &str) -> Result<Option<u16>, &'static str> {
    match text.trim() {
        "" => Ok(None),
        text => match text.parse() {
            Ok(port) if port > 0 => Ok(Some(port)),
            _ => Err("The port must be a number from 1 to 65535"),
        },
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    computer: Vec<Computer>,
}

pub struct Computers {
    path: PathBuf,
    pub all: Vec<Computer>,
    /// There is something in the file that can't be read, so it must not be written, either.
    is_broken: bool,
}

/// Where everything of this app is
pub fn folder() -> PathBuf {
    let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let data = data.filter(|d| d.is_absolute());
    let data = data.unwrap_or_else(|| byo_kit::folders::home().join(".local/share"));
    data.join("byo-os/remote-desktop")
}

impl Computers {
    pub fn load(path: PathBuf) -> Self {
        let read = match std::fs::read_to_string(&path) {
            Ok(text) => toml::from_str::<Saved>(&text).map_err(|e| e.to_string()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Saved::default()),
            Err(e) => Err(e.to_string()),
        };
        let is_broken = read.is_err();
        let mut saved = read.unwrap_or_else(|e| {
            tracing::error!("can't read {}: {e}", path.display());
            Saved::default()
        });
        saved.computer.retain(|c| is_address(&c.address));
        let mut all: Vec<Computer> = Vec::new();
        for mut computer in saved.computer {
            if !is_id(&computer.id) || all.iter().any(|c| c.id == computer.id) {
                computer.id = new_id(&all);
            }
            all.push(computer);
        }
        Self {
            path,
            all,
            is_broken,
        }
    }

    pub fn is_broken(&self) -> bool {
        self.is_broken
    }

    pub fn get(&self, id: &str) -> Option<&Computer> {
        self.all.iter().find(|c| c.id == id)
    }

    /// Put it where the one with the same ID is, or at the end. Returns its ID.
    pub fn put(&mut self, mut computer: Computer) -> String {
        match self.all.iter_mut().find(|c| c.id == computer.id) {
            Some(old) => *old = computer.clone(),
            None => {
                computer.id = new_id(&self.all);
                self.all.push(computer.clone());
            }
        }
        computer.id
    }

    pub fn save(&self) -> io::Result<()> {
        if self.is_broken {
            return Err(io::Error::other("the list has a mistake"));
        }
        let saved = Saved {
            computer: self.all.clone(),
        };
        let text = toml::to_string(&saved).map_err(io::Error::other)?;
        write(&self.path, text.as_bytes())
    }
}

/// Nobody ever sees half of it, and nobody else sees any of it.
pub fn write(path: &Path, data: &[u8]) -> io::Result<()> {
    let folder = path.parent().unwrap_or(Path::new("/"));
    std::fs::create_dir_all(folder)?;
    let new = path.with_extension("new");
    match std::fs::remove_file(&new) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let mut file = std::fs::File::options()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&new)?;
    io::Write::write_all(&mut file, data)?;
    file.sync_all()?;
    std::fs::rename(new, path)
}

/// It is also the name of a file.
fn is_id(text: &str) -> bool {
    let is_fine = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    (1..=20).contains(&text.len()) && text.bytes().all(is_fine)
}

fn new_id(all: &[Computer]) -> String {
    let mut ids = (1..).map(|n| format!("c{n}"));
    let is_free = |id: &String| all.iter().all(|c| c.id != *id);
    ids.find(is_free).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(name: &str) -> PathBuf {
        let name = format!("byo-remote-desktop-{}-{name}", std::process::id());
        std::env::temp_dir().join(name).join("computers.toml")
    }

    #[test]
    fn addresses_are_no_options() {
        for good in ["office", "ana@office.local", "10.0.0.2", "ana@fe80::1%en0"] {
            assert!(is_address(good), "{good}");
        }
        for bad in [
            "",
            "-oProxyCommand=x",
            "a@-x",
            "@x",
            "a b",
            "a;b",
            "$(x)",
            "a\nb",
        ] {
            assert!(!is_address(bad), "{bad}");
        }
        assert_eq!(port(" 22 "), Ok(Some(22)));
        assert_eq!(port(""), Ok(None));
        assert!(port("0").is_err() && port("70000").is_err() && port("x").is_err());
    }

    #[test]
    fn saved_and_read_again() {
        let path = at("saved");
        let mut computers = Computers::load(path.clone());
        assert!(computers.all.is_empty() && !computers.is_broken());
        let one = Computer {
            address: "ana@office".into(),
            kind: Kind::Vnc,
            port: Some(5901),
            ..Computer::default()
        };
        let id = computers.put(one.clone());
        computers.put(one);
        computers.save().unwrap();
        let mut again = Computers::load(path.clone());
        assert_eq!(again.all, computers.all);
        assert_eq!(again.all[1].id, "c2");
        let mut one = again.get(&id).unwrap().clone();
        assert_eq!((one.title(), one.host()), ("ana@office", "office"));
        one.name = "Office".into();
        again.put(one);
        assert_eq!(again.all.len(), 2);
        assert_eq!(again.all[0].title(), "Office");
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn mistakes_stay_as_they_are() {
        let path = at("broken");
        write(&path, b"computer = 3").unwrap();
        let computers = Computers::load(path.clone());
        assert!(computers.is_broken() && computers.save().is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"computer = 3");
        // One by hand has no ID, and one can't be used.
        let text = b"[[computer]]\naddress = 'a'\n[[computer]]\naddress = '-x'\n[[computer]]\naddress = 'b'\nid = '../b'";
        write(&path, text).unwrap();
        let ids: Vec<_> = Computers::load(path.clone()).all;
        let ids: Vec<_> = ids.iter().map(|c| &*c.id).collect();
        assert_eq!(ids, ["c1", "c2"]);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
