//! The password of the backups of this device. It is made here, so nobody has to think of one or remember it. With an account, it
//! is also sealed for the devices of that account, see `BACKUP.md`.

use std::path::{Path, PathBuf};
use std::{fmt, fs, io};

use byo_kit::folders;
use byo_kit::tr;

/// How the text in a QR code begins
const START: &str = "byo1:backup:";

/// Without letters that look like others. 32 of them are 160 bits, which nobody can find out by trying.
const LETTERS: &[u8; 32] = b"0123456789abcdefghjkmnpqrstvwxyz";
const COUNT: usize = 32;

/// Whoever stores a backup can try passwords for as long as they want, so one that someone has chosen can't be short.
pub const SHORTEST: usize = 12;
const LONGEST: usize = 256;

#[derive(Clone, PartialEq, Eq)]
pub struct Password(String);

/// It must not get into a log.
impl fmt::Debug for Password {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("Password")
    }
}

/// One of ours, in groups that are easy to read
fn grouped(letters: &str) -> String {
    let groups = letters.as_bytes().chunks(4);
    let groups: Vec<_> = groups.map(String::from_utf8_lossy).collect();
    groups.join("-")
}

impl Password {
    pub fn new() -> io::Result<Self> {
        let mut random = [0; COUNT];
        getrandom::fill(&mut random).map_err(io::Error::other)?;
        let letters = random.iter().map(|b| LETTERS[usize::from(b % 32)] as char);
        Ok(Self(grouped(&letters.collect::<String>())))
    }

    pub fn text(&self) -> &str {
        &self.0
    }

    /// For a QR code
    pub fn code(&self) -> String {
        format!("{START}{}", self.0)
    }

    /// From what someone has typed, scanned or pasted. One of ours can be written in any way.
    pub fn read(text: &str) -> Option<Self> {
        let text = text.trim();
        let text = text.strip_prefix(START).unwrap_or(text);
        if text.is_empty() || text.len() > LONGEST || text.contains(char::is_control) {
            return None;
        }
        let plain = text.chars().filter(|c| !c.is_whitespace() && *c != '-');
        let plain: String = plain
            .map(|c| match c.to_ascii_lowercase() {
                'o' => '0',
                'i' | 'l' => '1',
                c => c,
            })
            .collect();
        let is_ours = plain.len() == COUNT && plain.bytes().all(|b| LETTERS.contains(&b));
        Some(Self(match is_ours {
            true => grouped(&plain),
            false => text.to_owned(),
        }))
    }

    /// One that someone wants to have for new backups
    pub fn choose(text: &str) -> Option<Self> {
        Self::read(text).filter(|p| p.0.chars().count() >= SHORTEST)
    }
}

/// Where passwords are: that of this device, and those of other backups that are read here. Backups also run while nobody is
/// there to unlock anything, so these are files that only this user can read, like all that is in the backup.
pub struct Passwords(PathBuf);

impl Passwords {
    pub fn new(folder: &Path) -> Self {
        Self(folder.to_owned())
    }

    /// `name` is empty for the one of this device.
    fn path(&self, name: &str) -> PathBuf {
        match name {
            "" => self.0.join("password"),
            name => self.0.join(format!("password-{name}")),
        }
    }

    pub fn load(&self, name: &str) -> Option<Password> {
        Password::read(&fs::read_to_string(self.path(name)).ok()?)
    }

    /// The one of this device, which is made if there is none. If there is one that can't be read, that is an error, as
    /// another one couldn't open the backups that there are.
    pub fn own(&self) -> io::Result<Password> {
        if let Some(password) = self.load("") {
            return Ok(password);
        }
        if fs::symlink_metadata(self.path("")).is_ok() {
            return Err(io::Error::other(tr!("the password can’t be read")));
        }
        let password = Password::new()?;
        self.save("", &password)?;
        Ok(password)
    }

    pub fn save(&self, name: &str, password: &Password) -> io::Result<()> {
        folders::keep_private(&self.0)?;
        byo_kit::files::store(&self.path(name), password.text())
    }

    pub fn remove(&self, name: &str) {
        if !name.is_empty() {
            let _ = fs::remove_file(self.path(name));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;
    use crate::testing::Folder;

    #[test]
    fn there_and_back() {
        let password = Password::new().unwrap();
        assert_ne!(password, Password::new().unwrap());
        assert_eq!(password.text().len(), 39);
        let read = |text: &str| Password::read(text);
        assert_eq!(read(password.text()), Some(password.clone()));
        assert_eq!(read(&password.code()), Some(password.clone()));
        let other = password
            .text()
            .to_uppercase()
            .replace('-', " ")
            .replace('0', "O");
        assert_eq!(read(&format!(" {other}\n")), Some(password.clone()));
        assert_eq!(format!("{password:?}"), "Password");
    }

    #[test]
    fn chosen_by_people() {
        let text = "Correct horse, battery";
        assert_eq!(Password::choose(text).unwrap().text(), text);
        assert_eq!(Password::choose("short"), None);
        assert_eq!(Password::read("short").unwrap().text(), "short");
        assert_eq!(Password::read(""), None);
        assert_eq!(Password::read("a\nb"), None);
        assert_eq!(Password::read(&"a".repeat(300)), None);
    }

    #[test]
    fn files() {
        let folder = Folder::new("passwords");
        let all = Passwords::new(&folder.path().join("own"));
        assert!(all.load("").is_none());
        let password = all.own().unwrap();
        assert_eq!(all.own().unwrap(), password);
        let file = folder.path().join("own/password");
        let mode = fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        // A broken one is never replaced.
        fs::write(&file, "").unwrap();
        assert!(all.own().is_err());
    }
}
