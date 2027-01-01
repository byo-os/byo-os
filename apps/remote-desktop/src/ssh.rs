//! How `ssh` is started, and what it says. It is the one of the system, so keys, agents and `~/.ssh/config` work as in a terminal.

use std::io::Read;
use std::os::unix::process::CommandExt as _;
use std::path::Path;
use std::process::{ChildStderr, Command, Stdio};
use std::sync::{Arc, Mutex};

use byo_peers::Error;

use crate::ask;
use crate::computers::Computer;
use byo_kit::tr;

/// Where people often put programs that a shell without a terminal doesn't find
const PATHS: &str = "$PATH:$HOME/.local/bin:$HOME/.cargo/bin:/usr/local/bin:/opt/byo-os/bin";

/// What the script writes if there is no BYO/OS
pub const NO_HOST: &str = "byo-remote-host-is-missing";

/// A linked device: the file of `byo-remote` that says how to get there, and its name in that
#[derive(Debug, Clone, PartialEq)]
pub struct Linked {
    pub config: String,
    pub host: String,
}

fn ssh(port: Option<u16>, linked: Option<&Linked>) -> Command {
    let mut command = Command::new("ssh");
    if let Some(linked) = linked {
        // Its key came over the connection of the two devices, so there is nothing to ask. Any other one is wrong.
        command.args(["-F", &linked.config, "-o", "StrictHostKeyChecking=yes"]);
    }
    for option in [
        // It ends with us. Others that are in the background would keep its pipes open.
        "ControlMaster=no",
        "ControlPath=none",
        // Whoever has turned this off for a computer also has to look at its key here.
        "StrictHostKeyChecking=ask",
        "NumberOfPasswordPrompts=3",
        "ConnectTimeout=20",
        "ServerAliveInterval=5",
        "ServerAliveCountMax=3",
        "ClearAllForwardings=yes",
        "PermitLocalCommand=no",
        "RemoteCommand=none",
        "EscapeChar=none",
    ] {
        command.args(["-o", option]);
    }
    // No terminal, and nothing of this computer for the other one
    command.args(["-T", "-a", "-x"]);
    if let Some(port) = port {
        command.args(["-p", &port.to_string()]);
    }
    command
}

/// Run the host side there.
pub fn host(computer: &Computer, linked: Option<&Linked>) -> Command {
    let script = match computer.command.as_str() {
        "" => format!(
            "exec sh -c 'PATH=\"{PATHS}\"; export PATH; \
             command -v byo-remote-host >/dev/null 2>&1 || {{ echo {NO_HOST}; exit 127; }}; \
             exec byo-remote-host'"
        ),
        own => own.to_owned(),
    };
    let mut command = ssh(computer.port, linked);
    let address = linked.map_or(&computer.address, |l| &l.host);
    command.args(["--", address, &script]);
    command
}

/// The VNC server there, as if it was at this computer
pub fn tunnel(computer: &Computer) -> Command {
    let to = format!("localhost:{}", computer.port.unwrap_or(crate::vnc::PORT));
    let mut command = ssh(None, None);
    command.args(["-W", &to, "--", &computer.address]);
    command
}

/// All of its pipes come to us, and it asks at `door` instead of in a terminal.
pub fn prepare(command: &mut Command, door: &Path) {
    command
        .env(ask::DOOR, door)
        .env("SSH_ASKPASS_REQUIRE", "force")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        // ⌃C in our terminal isn't meant for it.
        .process_group(0);
    if let Ok(own) = std::env::current_exe() {
        command.env("SSH_ASKPASS", own);
    }
    // Old versions only ask if there is a screen.
    if std::env::var_os("DISPLAY").is_none() {
        command.env("DISPLAY", ":0");
    }
}

/// What it writes to stderr, in the end or until now
#[derive(Clone, Default)]
pub struct Errors(Arc<Mutex<String>>);

impl Errors {
    pub fn collect(&self, mut from: ChildStderr) {
        let own = self.clone();
        std::thread::spawn(move || {
            let mut buffer = [0; 4096];
            while let Ok(count @ 1..) = from.read(&mut buffer) {
                let mut text = own.0.lock().expect("nobody panics with it");
                // It must not wait for us, so the rest is read as well.
                if text.len() < 64 * 1024 {
                    text.push_str(&String::from_utf8_lossy(&buffer[..count]));
                }
            }
        });
    }

    pub fn text(&self) -> String {
        self.0.lock().expect("nobody panics with it").clone()
    }
}

/// What `ssh` wants to know
#[derive(Debug, Clone, PartialEq)]
pub enum Prompt {
    /// Whether this is the right computer: the kind of its key, and the fingerprint
    NewKey {
        kind: String,
        fingerprint: String,
    },
    Password,
    /// For a key on this computer, in this file
    Passphrase(String),
    /// Something that the other computer asks, such as a code
    Other(String),
    /// Whether to go on
    Confirm(String),
    /// It only says something, such as that a security key has to be touched.
    Say(String),
}

/// `hint` is `SSH_ASKPASS_PROMPT`.
pub fn prompt(text: &str, hint: &str) -> Prompt {
    let is_shown = |c: &char| !c.is_control() || *c == '\n';
    let text: String = text.chars().filter(is_shown).take(2000).collect();
    let text = text.trim();
    if let Some((before, rest)) = text.split_once(" key fingerprint is")
        && before.starts_with("The authenticity of host")
    {
        // Newer versions have a colon there.
        let rest = rest.trim_start_matches([':', ' ']);
        let fingerprint = rest.split_whitespace().next().unwrap_or_default();
        let kind = before.split_whitespace().next_back().unwrap_or_default();
        return Prompt::NewKey {
            kind: kind.to_owned(),
            fingerprint: fingerprint.trim_end_matches('.').to_owned(),
        };
    }
    match hint {
        "none" => return Prompt::Say(text.to_owned()),
        "confirm" => return Prompt::Confirm(text.to_owned()),
        _ => {}
    }
    if let Some((_, rest)) = text.split_once("passphrase for key '") {
        let path = rest.split('\'').next().unwrap_or_default();
        return Prompt::Passphrase(path.to_owned());
    }
    // `(ana@office) Password:` is from the other computer, and `ana@office's password:` from `ssh`.
    let last = text.rsplit(") ").next().unwrap_or_default();
    if text.ends_with("'s password:") || last.eq_ignore_ascii_case("password:") {
        return Prompt::Password;
    }
    if text.contains("(yes/no") || text.contains("'yes' or 'no'") {
        return Prompt::Confirm(text.to_owned());
    }
    Prompt::Other(text.to_owned())
}

/// Why there is no connection
#[derive(Debug, Clone, PartialEq)]
pub enum Why {
    NoSsh,
    /// BYO/OS isn't installed there.
    NoHost,
    Unknown,
    Refused,
    Silent,
    Unreachable,
    /// Its key is another one than before.
    OtherKey,
    /// Someone has said that it isn't the right one.
    NotTrusted,
    Rejected,
    /// What a VNC server says, or is
    Vnc(String),
    /// A linked device
    Linked(Error),
    /// What `byo-remote` says about one, and whether it could work by itself later
    Said(String, bool),
    Other,
}

impl Why {
    /// From what `ssh` has written
    pub fn read(errors: &str) -> Self {
        let has = |text: &str| errors.contains(text);
        if has("HOST IDENTIFICATION HAS CHANGED") {
            Self::OtherKey
        } else if has("Host key verification failed") {
            Self::NotTrusted
        } else if has("Permission denied") || has("Too many authentication failures") {
            Self::Rejected
        } else if has("Could not resolve hostname") {
            Self::Unknown
        } else if has("Connection refused") || has("open failed: connect failed") {
            Self::Refused
        } else if has("timed out") || has("not responding") {
            Self::Silent
        } else if has("No route to host") || has("unreachable") {
            Self::Unreachable
        } else {
            Self::Other
        }
    }

    /// It could work by itself later.
    pub fn can_pass(&self) -> bool {
        match self {
            Self::Linked(e) => e.can_pass(),
            Self::Said(_, can_pass) => *can_pass,
            _ => matches!(
                self,
                Self::Unknown | Self::Refused | Self::Silent | Self::Unreachable | Self::Other
            ),
        }
    }

    /// For people. `name` is what they call the computer.
    pub fn text(&self, name: &str, is_vnc: bool) -> String {
        match self {
            Self::NoSsh => tr!("OpenSSH isn’t installed on this computer").into(),
            Self::NoHost => tr!(
                "BYO/OS isn’t installed on “{name}”. To use its built-in screen sharing, edit the connection and choose VNC.",
                name
            ),
            Self::Unknown => tr!("Can’t find “{name}”. Check the address.", name),
            Self::Refused if is_vnc => tr!(
                "“{name}” refused the connection. Make sure screen sharing is turned on there.",
                name
            ),
            Self::Refused => tr!(
                "“{name}” refused the connection. Make sure an SSH server is running there.",
                name
            ),
            Self::Silent => tr!("“{name}” isn’t responding", name),
            Self::Unreachable => tr!("“{name}” can’t be reached from this network", name),
            Self::OtherKey => tr!(
                "The host key of “{name}” has changed. Someone could be intercepting the connection, or the computer \
                 was set up again. If you expected this, remove its old key from ~/.ssh/known_hosts.",
                name
            ),
            Self::NotTrusted => tr!("The identity of “{name}” wasn’t confirmed", name),
            Self::Rejected => tr!("“{name}” rejected the user name, password or key", name),
            Self::Vnc(why) | Self::Said(why, _) => why.clone(),
            Self::Linked(e) => e.text(name),
            Self::Other => tr!("Can’t connect to “{name}”", name),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::computers::Kind;

    fn words(command: &Command) -> String {
        let words = command.get_args().map(|a| a.to_string_lossy());
        words.collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn what_is_started() {
        let mut computer = Computer {
            address: "ana@office".into(),
            port: Some(2222),
            ..Computer::default()
        };
        let all = words(&host(&computer, None));
        assert!(all.contains("-o StrictHostKeyChecking=ask"), "{all}");
        assert!(
            all.contains(" -p 2222 -- ana@office exec sh -c 'PATH="),
            "{all}"
        );
        assert!(all.ends_with("exec byo-remote-host'"), "{all}");
        computer.command = "/opt/x/byo-remote-host".into();
        assert!(words(&host(&computer, None)).ends_with(" -- ana@office /opt/x/byo-remote-host"));
        // A linked device has all it needs in a file.
        let linked = Linked {
            config: "/c/ssh_config".into(),
            host: "byo-d1".into(),
        };
        let own = Computer::default();
        let all = words(&host(&own, Some(&linked)));
        assert!(
            all.starts_with("-F /c/ssh_config -o StrictHostKeyChecking=yes -o"),
            "{all}"
        );
        assert!(all.contains(" -x -- byo-d1 exec sh"), "{all}");
        // The port is that of the VNC server then.
        computer.kind = Kind::Vnc;
        let all = words(&tunnel(&computer));
        assert!(all.ends_with("-x -W localhost:2222 -- ana@office"), "{all}");
    }

    #[test]
    fn questions_of_ssh() {
        let new = "The authenticity of host 'office (10.0.0.1)' can't be established.\n\
                   ED25519 key fingerprint is SHA256:abc/DEF+1.\n\
                   This key is not known by any other names.\n\
                   Are you sure you want to continue connecting (yes/no/[fingerprint])? ";
        let key = Prompt::NewKey {
            kind: "ED25519".into(),
            fingerprint: "SHA256:abc/DEF+1".into(),
        };
        assert_eq!(prompt(new, ""), key);
        assert_eq!(prompt(&new.replace("is SHA", "is: SHA"), ""), key);
        assert_eq!(prompt("ana@office's password: ", ""), Prompt::Password);
        assert_eq!(prompt("(ana@office) Password: ", ""), Prompt::Password);
        let phrase = "Enter passphrase for key '/home/ana/.ssh/id': ";
        let path = "/home/ana/.ssh/id".to_owned();
        assert_eq!(prompt(phrase, ""), Prompt::Passphrase(path));
        let code = "(ana@office) Verification code:";
        assert_eq!(prompt(code, ""), Prompt::Other(code.into()));
        assert_eq!(prompt("Touch it", "none"), Prompt::Say("Touch it".into()));
        // The other computer can't make its question look like that about a key.
        let odd = "(ana@office) x key fingerprint is SHA256:abc/DEF+1.";
        assert_eq!(prompt(odd, ""), Prompt::Other(odd.into()));
    }

    #[test]
    fn why_not() {
        for (text, why) in [
            (
                "ssh: Could not resolve hostname x: Name or service not known",
                Why::Unknown,
            ),
            (
                "ssh: connect to host x port 22: Connection refused",
                Why::Refused,
            ),
            (
                "ssh: connect to host x port 22: Operation timed out",
                Why::Silent,
            ),
            ("Timeout, server office not responding.", Why::Silent),
            (
                "REMOTE HOST IDENTIFICATION HAS CHANGED!\nHost key verification failed.",
                Why::OtherKey,
            ),
            ("Host key verification failed.", Why::NotTrusted),
            (
                "ana@x: Permission denied (publickey,password).",
                Why::Rejected,
            ),
            ("", Why::Other),
        ] {
            assert_eq!(Why::read(text), why, "{text}");
        }
        assert!(Why::Silent.can_pass() && !Why::Rejected.can_pass() && !Why::NoHost.can_pass());
    }
}
