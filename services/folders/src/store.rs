//! Encrypted copies of folders on devices of others, who can neither read them nor see what is in them. This is what both
//! sides agree on. Syncthing does the rest.

use std::fs;
use std::io;
use std::path::PathBuf;

use byo_kit::formats;
use byo_kit::tr;
use byo_transfer::door::key_of;
use byo_transfer::names::line;
use serde::{Deserialize, Serialize};

/// Someone would like to keep an encrypted copy here.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Wish {
    pub folder: String,
    /// The ID of their Syncthing
    pub syncthing: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Answer {
    /// Someone has to agree to it. It is asked again later.
    Waiting,
    Refused,
    /// There is no room for it.
    Full,
    Accepted {
        syncthing: String,
        quota: u64,
    },
}

const GB: u64 = 1_000_000_000;

/// How much space to offer for a folder: twice as much as it needs now, as folders grow
pub fn quota_for(bytes: u64) -> u64 {
    let double = bytes.saturating_mul(2).div_ceil(10 * GB);
    double.max(1).saturating_mul(10 * GB)
}

/// How much may still come from the owner. Whoever only counts what is on the disk can be sent the same files again and
/// again, so this counts what goes through the connection. A bit more than what is free is fine, as not all of it are files.
pub fn budget(quota: u64, used: u64) -> u64 {
    quota.saturating_sub(used) + quota / 20
}

/// The passwords of our own folders at others. Each folder has another one for each device.
pub struct Keys(pub PathBuf);

impl Keys {
    fn path(&self, folder: &str, device: &str) -> PathBuf {
        self.0.join(key_of(&[folder, device]))
    }

    pub fn find(&self, folder: &str, device: &str) -> Option<String> {
        let key = fs::read_to_string(self.path(folder, device)).ok()?;
        (key.len() == 64).then_some(key)
    }

    /// The one that there is, or a new one
    pub fn get(&self, folder: &str, device: &str) -> io::Result<String> {
        if let Some(key) = self.find(folder, device) {
            return Ok(key);
        }
        let path = self.path(folder, device);
        // Another key would make the copy worthless, so a damaged one is never replaced.
        if path.exists() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut bytes = [0; 32];
        getrandom::fill(&mut bytes).map_err(io::Error::other)?;
        let key: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        byo_kit::folders::make_private(&self.0)?;
        byo_kit::files::store(&path, &key)?;
        Ok(key)
    }
}

/// What someone needs to get their files back if all of their devices are gone. It is for printing.
pub fn sheet(folder: &str, at: &str, id: &str, password: &str) -> String {
    let parts: Vec<String> = password
        .as_bytes()
        .chunks(8)
        .map(|c| String::from_utf8_lossy(c).into_owned())
        .collect();
    // Translators: Keep the lines, and the command, which starts with FOLDER_PASSWORD and only has words in < > to translate.
    tr!(
        "Recovery sheet for “{folder}”\n\
         \n\
         An encrypted copy of this folder is on “{device}”. This sheet is the only way to read it if all of your devices are lost. \
         Keep it where nobody else finds it, and not on the same device.\n\
         \n\
         Folder ID:  {id}\n\
         Password:   {password}\n\
         \n\
         To get your files back, copy the encrypted folder to a computer with Syncthing, and run this in a terminal. It asks \
         for nothing else. Write the password without spaces:\n\
         \n\
         FOLDER_PASSWORD=<password> syncthing decrypt --folder-id={id} --to=<new folder> <encrypted folder>\n",
        folder = line(folder, 100),
        device = line(at, 100),
        id,
        password = parts.join(" ")
    )
}

/// The question to whoever gets a [`Wish`]
pub fn question(who: &str, wish: &Wish) -> (String, String) {
    let name = line(who, 60);
    let title = tr!("Keep an encrypted copy for {name}?", name);
    let text = tr!(
        "It needs {size} now, and gets at most {largest}. You can’t read it, and {name} can’t see anything of yours.",
        size = formats::bytes(wish.bytes),
        largest = formats::bytes(quota_for(wish.bytes)),
        name
    );
    (title, text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::Folder;

    #[test]
    fn space() {
        assert_eq!(quota_for(0), 10 * GB);
        assert_eq!(quota_for(6 * GB), 20 * GB);
        assert_eq!(quota_for(u64::MAX), u64::MAX);
        assert_eq!(budget(100, 40), 65);
        assert_eq!(budget(100, 400), 5);
    }

    #[test]
    fn keys() {
        let folder = Folder::new("keys");
        let keys = Keys(folder.at("keys"));
        let one = keys.get("a", "ana").unwrap();
        assert_eq!(keys.get("a", "ana").unwrap(), one);
        assert_ne!(keys.get("a", "ben").unwrap(), one);
        assert_ne!(keys.get("b", "ana").unwrap(), one);
        let sheet = sheet("Photos", "Ana’s computer", "k1", &one);
        assert!(sheet.replace(' ', "").contains(&one));
        // Never another one for the same copy
        let path = keys.path("a", "ana");
        fs::write(&path, "damaged").unwrap();
        assert!(keys.get("a", "ana").is_err());
    }
}
