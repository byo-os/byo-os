//! The file with the settings, `server.toml`.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use byo_link::account::{TRIAL, TRIAL_HOST};
use serde::Deserialize;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Accounts {
    /// Everyone can have one here.
    Open,
    /// Only with a word that `byo-devices-server invite` makes
    #[default]
    Invited,
    /// Nobody new
    Closed,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Mail {
    /// Such as `smtps://smtp.example.org:465`, or `smtp://…:587` for STARTTLS. It is always encrypted.
    pub server: String,
    pub from: String,
    #[serde(default)]
    pub user: String,
    /// A file that only has the password, and that nobody else can read
    #[serde(default)]
    pub password_file: Option<PathBuf>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Settings {
    /// Its name in the internet, such as `devices.example.org`
    pub host: String,
    /// The part of addresses after the `@`, if it is another one
    #[serde(default)]
    pub domain: String,
    /// Where everything is kept
    #[serde(default = "folder")]
    pub folder: PathBuf,
    /// Where to listen for HTTP, with TLS if there is a certificate
    #[serde(default = "http")]
    pub http: SocketAddr,
    /// Both are files with PEM. They are read again when they change.
    #[serde(default)]
    pub certificate: Option<PathBuf>,
    #[serde(default)]
    pub key: Option<PathBuf>,
    /// Get a certificate from Let's Encrypt by itself, for this email address. They write there if something is wrong with it.
    #[serde(default)]
    pub acme: Option<String>,
    /// Where devices ask the mailbox directly, with UDP
    #[serde(default = "udp")]
    pub udp: SocketAddr,
    /// Where they ask under which address others see them, with UDP. This needs a certificate.
    #[serde(default = "finding")]
    pub finding: SocketAddr,
    #[serde(default)]
    pub accounts: Accounts,
    /// Anyone can use the relay, not only those with an account and whom they know.
    #[serde(default)]
    pub open_relay: bool,
    /// How many devices that nobody knows can use the relay at once, such as new ones. They are thrown out after 15 minutes.
    #[serde(default = "guests")]
    pub guests: usize,
    /// Bytes for each second that a device can send over the relay. 0 is without a limit.
    #[serde(default = "speed")]
    pub speed: u32,
    /// How many bytes of files each account can have there for people with a link, and all of them together. With 0, there
    /// are no links.
    #[serde(default = "links")]
    pub links: u64,
    #[serde(default = "all_links")]
    pub all_links: u64,
    /// How emails with codes are sent. Without it, nobody can get back in with a password.
    #[serde(default)]
    pub mail: Option<Mail>,
    /// Whether the address can be written with `http`, for tests on one computer
    #[serde(skip)]
    pub is_plain: bool,
}

fn folder() -> PathBuf {
    "/var/lib/byo-devices-server".into()
}

fn http() -> SocketAddr {
    ([0, 0, 0, 0], 443).into()
}

fn udp() -> SocketAddr {
    ([0, 0, 0, 0], 7843).into()
}

fn finding() -> SocketAddr {
    ([0, 0, 0, 0], 7842).into()
}

fn guests() -> usize {
    50
}

fn speed() -> u32 {
    4_000_000
}

fn links() -> u64 {
    5_000_000_000
}

fn all_links() -> u64 {
    50_000_000_000
}

fn is_host(host: &str) -> bool {
    let is_fine = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-');
    !host.is_empty() && host.len() <= 253 && host.chars().all(is_fine)
}

impl Settings {
    pub fn parse(text: &str) -> Result<Self, String> {
        let new: Self = toml::from_str(text).map_err(|e| e.to_string())?;
        if !is_host(&new.host) {
            return Err("`host` has to be a name such as devices.example.org.".into());
        }
        if !new.domain.is_empty() && !is_host(&new.domain) {
            return Err("`domain` has to be a name such as example.org.".into());
        }
        if let Some(mail) = &new.mail {
            let is_encrypted = ["smtps://", "smtp://"]
                .iter()
                .any(|s| mail.server.starts_with(s));
            if !is_encrypted || !crate::email::is_address(&mail.from) {
                return Err("`mail` needs a `server` such as smtps://smtp.example.org and a `from` address.".into());
            }
        }
        match (&new.certificate, &new.key) {
            (None, None) if new.acme.is_some() => {}
            (Some(_), Some(_)) if new.acme.is_some() => {
                return Err("With `acme`, there can’t be a `certificate`.".into());
            }
            (Some(_), Some(_)) => {}
            // Keys are only safe in front of others with TLS, so whatever does that has to be on this computer.
            (None, None) if new.http.ip().is_loopback() => {}
            (None, None) => {
                return Err("Without `acme` or a certificate, `http` has to be an address of this computer, such as \
                            127.0.0.1:8080, with a web server in front of it."
                    .into());
            }
            _ => return Err("`certificate` and `key` belong together.".into()),
        }
        Ok(new)
    }

    /// A server for trying things out on this computer. Everyone on it can have accounts, and nobody else can reach it.
    pub fn trial(folder: PathBuf) -> Self {
        let http = TRIAL.trim_start_matches("http://");
        let text = format!(
            "host = \"localhost\"\nhttp = \"{http}\"\nudp = \"127.0.0.1:0\"\naccounts = \"open\""
        );
        let mut new = Self::parse(&text).expect("it can be read");
        (new.host, new.domain) = (http.to_owned(), TRIAL_HOST.to_owned());
        (new.folder, new.is_plain) = (folder, true);
        new
    }

    pub fn read(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path);
        let text = text.map_err(|e| format!("{} can’t be read: {e}.", path.display()))?;
        Self::parse(&text).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// What is after the `@`
    pub fn domain(&self) -> &str {
        match &*self.domain {
            "" => &self.host,
            domain => domain,
        }
    }

    pub fn url(&self) -> String {
        match self.is_plain {
            true => format!("http://{}", self.host),
            false => format!("https://{}", self.host),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trial() {
        let trial = Settings::trial("/x".into());
        assert_eq!((&*trial.url(), trial.domain()), (TRIAL, TRIAL_HOST));
        assert!(trial.http.ip().is_loopback() && trial.udp.ip().is_loopback());
    }

    #[test]
    fn what_is_needed() {
        let few = "host = \"a.example\"\nhttp = \"127.0.0.1:8080\"\n";
        let settings = Settings::parse(few).unwrap();
        assert_eq!(settings.accounts, Accounts::Invited);
        assert_eq!(
            (settings.domain(), &*settings.url()),
            ("a.example", "https://a.example")
        );
        assert!(Settings::parse("host = \"a.example\"").is_err());
        assert!(Settings::parse("host = \"a/b\"\nhttp = \"127.0.0.1:1\"").is_err());
        assert!(Settings::parse(&format!("{few}key = \"/k\"")).is_err());
        assert!(Settings::parse(&format!("{few}typo = 1")).is_err());
        let both = "host = \"a.example\"\ncertificate = \"/c\"\nkey = \"/k\"\naccounts = \"open\"";
        assert_eq!(Settings::parse(both).unwrap().accounts, Accounts::Open);
        assert!(Settings::parse(&format!("acme = \"a@b.example\"\n{both}")).is_err());
        assert!(Settings::parse("host = \"a.example\"\nacme = \"a@b.example\"").is_ok());
    }
}
