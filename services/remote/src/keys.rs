//! Keys for SSH between linked devices. Nobody has to compare or copy any: both sides tell each other the public ones over a
//! stream of `byo-devices`, which already knows who is at the other end. After that, `ssh` and `sshd` check them as usual.

use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use byo_kit::{component, folders, programs};
use byo_peers::{Error, Stream, read_message, write_message};
use serde::{Deserialize, Serialize};

use crate::peers::Peers;
use crate::ssh::Why;

/// What `byo-devices` knows the services as. The first one is SSH itself, and the second one has the messages below.
pub const FEATURE: &str = "shell";
pub const SHELL: &str = "shell";
pub const KEYS: &str = "shell-keys";

const LONGEST: usize = 4096;
const PATIENCE: Duration = Duration::from_secs(20);

/// What the one that connects says
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Hello {
    pub v: u32,
    /// Its public key
    pub key: String,
}

/// What the other one answers
#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Welcome {
    pub ok: bool,
    /// The public key of its `sshd`
    pub host: String,
    /// The name to sign in with
    pub user: String,
    /// `no-sshd`, `broken` or `full`
    #[serde(skip_serializing_if = "String::is_empty")]
    pub error: String,
}

/// A public key of the only kind that we make. It goes into files where anything else could mean something.
pub fn is_key(text: &str) -> bool {
    const START: &[u8] = b"\0\0\0\x0bssh-ed25519\0\0\0\x20";
    let Some(data) = text.strip_prefix("ssh-ed25519 ") else {
        return false;
    };
    let is_plain = |b: u8| b.is_ascii_alphanumeric() || b"+/=".contains(&b);
    data.len() < 100
        && data.bytes().all(is_plain)
        && BASE64
            .decode(data)
            .is_ok_and(|d| d.len() == START.len() + 32 && d.starts_with(START))
}

/// The name of a person on a computer. `ssh` gets it as a word of its own.
pub fn is_user(name: &str) -> bool {
    let is_fine = |c: char| c.is_alphanumeric() || "._-".contains(c);
    (1..=64).contains(&name.len()) && !name.starts_with('-') && name.chars().all(is_fine)
}

/// Make a key if there is none, and return its public part.
pub fn own(path: &Path) -> io::Result<String> {
    let public = path.with_extension("pub");
    if let Ok(key) = read_public(&public)
        && path.is_file()
    {
        return Ok(key);
    }
    let folder = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    folders::keep_private(folder)?;
    // Half of one is worth nothing, and `ssh-keygen` would ask.
    for old in [path, &public] {
        match std::fs::remove_file(old) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    let program = component::program("ssh-keygen").ok_or(io::ErrorKind::NotFound)?;
    let mut command = Command::new(program);
    command.args(["-q", "-t", "ed25519", "-N", "", "-C", "", "-f"]);
    let done = programs::run(command.arg(path), PATIENCE)?;
    if !done.is_right() {
        let why = done.problem().unwrap_or("ssh-keygen failed").to_owned();
        return Err(io::Error::other(why));
    }
    read_public(&public)
}

fn read_public(path: &Path) -> io::Result<String> {
    let text = std::fs::read_to_string(path)?;
    // There can be a comment behind it.
    let words: Vec<&str> = text.split_whitespace().take(2).collect();
    let key = words.join(" ");
    match is_key(&key) {
        true => Ok(key),
        false => Err(io::ErrorKind::InvalidData.into()),
    }
}

/// Tell the other device our key, and hear its own.
pub fn exchange(mut stream: Stream, key: &str) -> Result<Welcome, Error> {
    stream.set_read_timeout(Some(PATIENCE))?;
    stream.set_write_timeout(Some(PATIENCE))?;
    let hello = Hello {
        v: 1,
        key: key.to_owned(),
    };
    write_message(&mut stream, &hello)?;
    let answer: Welcome = read_message(&mut stream, LONGEST)?.ok_or(Error::Lost)?;
    let is_fine = !answer.ok || (is_key(&answer.host) && is_user(&answer.user));
    match is_fine {
        true => Ok(answer),
        false => Err(Error::Failed("it sent an invalid key".into())),
    }
}

/// The other side of [`exchange`]. `f` gets the key.
pub fn answer(mut stream: Stream, f: impl FnOnce(&str) -> Welcome) -> io::Result<()> {
    stream.set_read_timeout(Some(PATIENCE))?;
    stream.set_write_timeout(Some(PATIENCE))?;
    let hello: Hello = read_message(&mut stream, LONGEST)?.ok_or(io::ErrorKind::UnexpectedEof)?;
    if !is_key(&hello.key) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    write_message(&mut stream, &f(&hello.key))
}

/// What we need to connect to our devices with `ssh`
#[derive(Debug, Clone)]
pub struct Files {
    folder: PathBuf,
}

impl Files {
    /// `folder` is one that only we can look into, such as `~/.local/state/byo-os/remote`.
    pub fn new(folder: PathBuf) -> Self {
        Self { folder }
    }

    pub fn key(&self) -> PathBuf {
        self.folder.join("id_ed25519")
    }

    pub fn known_hosts(&self, device: &str) -> PathBuf {
        self.folder.join(format!("known-{device}"))
    }

    /// The key that a device has told us, and no other one
    pub fn trust(&self, device: &str, host: &str) -> io::Result<()> {
        if !is_key(host) || !crate::peers::is_device(device) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        folders::keep_private(&self.folder)?;
        let line = format!("{} {host}\n", host_of(device));
        byo_kit::files::store(&self.known_hosts(device), line)
    }

    pub fn is_known(&self, device: &str) -> bool {
        self.known_hosts(device).is_file()
    }

    pub fn forget(&self, device: &str) {
        let _ = std::fs::remove_file(self.known_hosts(device));
    }
}

/// Ask a device for its key, and give it ours, before each connection: either of them may have a new one. Returns who we are
/// there. `asking` is called if people are asked for that, here or there, and it takes as long as they do. Before they have
/// agreed, the other device doesn't get our key.
pub fn meet(peers: &Peers, files: &Files, device: &str, asking: &dyn Fn()) -> Result<String, Why> {
    let key = own(&files.key()).map_err(|e| {
        tracing::error!("there is no key for linked devices: {e}");
        match e.kind() {
            io::ErrorKind::NotFound => Why::NoSsh,
            _ => Why::Other,
        }
    })?;
    let stream = peers.pass(device, FEATURE, KEYS, asking);
    let stream = stream.and_then(|pass| pass.open_asking(asking));
    let welcome = stream.and_then(|stream| exchange(stream, &key));
    let welcome = welcome.map_err(|e| {
        tracing::info!("no key from {device}: {e}");
        Why::from(&e)
    })?;
    if !welcome.ok {
        return Err(match &*welcome.error {
            "no-sshd" => Why::NoServer,
            "broken" => Why::Broken,
            _ => Why::Other,
        });
    }
    files.trust(device, &welcome.host).map_err(|e| {
        tracing::error!("can't save the key of {device}: {e}");
        Why::Other
    })?;
    Ok(welcome.user)
}

/// What `ssh` calls a device. No other computer has such a name.
pub fn host_of(device: &str) -> String {
    format!("byo-{device}")
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use byo_peers::testing::{Way, pair};

    /// A key that nobody has the other half of
    pub fn key(first: u8) -> String {
        let mut data = b"\0\0\0\x0bssh-ed25519\0\0\0\x20".to_vec();
        data.extend([first; 32]);
        format!("ssh-ed25519 {}", BASE64.encode(data))
    }

    #[test]
    fn only_plain_keys() {
        assert!(is_key(&key(1)));
        let good = key(1);
        for wrong in [
            "",
            "ssh-ed25519 ",
            "ssh-ed25519 AAAA",
            "ssh-rsa AAAAB3NzaC1yc2EAAAA",
            &format!("{good}\nevil"),
            &format!("{good} comment"),
            &format!("command=\"x\" {good}"),
        ] {
            assert!(!is_key(wrong), "{wrong}");
        }
        assert!(is_user("ana") && is_user("ana.b") && is_user("büro"));
        assert!(!is_user("-oX") && !is_user("a b") && !is_user("") && !is_user("a%b"));
    }

    #[test]
    fn both_hear_the_key_of_the_other() {
        let (here, there, _cable) = pair(&Way::default());
        let answered = std::thread::spawn(move || {
            answer(there, |theirs| {
                assert_eq!(theirs, key(1));
                Welcome {
                    ok: true,
                    host: key(2),
                    user: "ana".into(),
                    error: String::new(),
                }
            })
        });
        let welcome = exchange(here, &key(1)).unwrap();
        assert_eq!((welcome.host, &*welcome.user), (key(2), "ana"));
        answered.join().unwrap().unwrap();
    }

    #[test]
    fn a_device_that_lies() {
        for (host, user) in [("ssh-rsa x", "ana"), (&*key(2), "-oProxyCommand=x")] {
            let (here, mut there, _cable) = pair(&Way::default());
            let bad = Welcome {
                ok: true,
                host: host.into(),
                user: user.into(),
                error: String::new(),
            };
            write_message(&mut there, &bad).unwrap();
            assert!(exchange(here, &key(1)).is_err());
        }
        let (here, there, cable) = pair(&Way::default());
        cable.cut();
        assert!(exchange(here, &key(1)).is_err());
        drop(there);
    }

    #[test]
    fn a_key_of_our_own() {
        if component::program("ssh-keygen").is_none() {
            return eprintln!("skipped: there is no ssh-keygen");
        }
        let folder = std::env::temp_dir().join(format!("byo-remote-keys-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let files = Files::new(folder.clone());
        let first = own(&files.key()).unwrap();
        assert_eq!(own(&files.key()).unwrap(), first);
        // Without one half, there is a new pair.
        std::fs::remove_file(files.key()).unwrap();
        assert_ne!(own(&files.key()).unwrap(), first);
        files.trust("abc", &key(3)).unwrap();
        let known = std::fs::read_to_string(files.known_hosts("abc")).unwrap();
        assert_eq!(known, format!("byo-abc {}\n", key(3)));
        assert!(files.trust("../abc", &key(3)).is_err());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
