//! How `ssh` is started, and what it says. It is always that of the system, so keys, agents and `~/.ssh/config` work as in
//! a terminal.

use std::path::Path;
use std::process::{Command, Stdio};

use byo_peers::Error;

use crate::hosts::Computer;
use crate::keys::{Files, SHELL, host_of};
use byo_kit::tr;

/// Where people often put programs that a shell without a terminal doesn't find. We put the helper into the first one, and it
/// has to count more than an older one elsewhere. Linked devices say in `BYO_PROGRAMS` where theirs are (`shell.rs`).
pub const PATHS: &str = "$HOME/.local/bin:${BYO_PROGRAMS:+$BYO_PROGRAMS:}$PATH:$HOME/.cargo/bin:/usr/local/bin:/opt/homebrew/bin:/usr/lib/byo-os";

/// What the script writes if there is no helper
pub const NO_HELPER: &str = "byo-remote-no-helper";

/// For the shell of the other computer. `fish` reads it in the same way.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// A script of ours for `sh` as one line, whatever shell someone has there. It should have no line breaks, which not all of
/// them can have in quotes.
pub fn script(text: &str) -> String {
    format!("exec sh -c {}", quoted(text))
}

/// The command for the helper there. The words are encoded, so none of them means anything to a shell.
pub fn helper(words: &[&str]) -> String {
    let words: Vec<String> = words
        .iter()
        // An empty one would be gone.
        .map(|w| {
            if w.is_empty() {
                "\"\"".into()
            } else {
                byo_remote_helper::encode(w)
            }
        })
        .collect();
    let script = format!(
        "PATH=\"{PATHS}\"; export PATH; \
         command -v byo-remote-helper >/dev/null 2>&1 || {{ echo {NO_HELPER}; exit 127; }}; \
         exec byo-remote-helper {}",
        words.join(" ")
    );
    self::script(&script)
}

/// Which system runs there, as `uname` says it
pub const SYSTEM: &str = "uname -sm";

fn ssh(options: &[&str]) -> Command {
    let mut command = Command::new("ssh");
    for option in options {
        command.args(["-o", option]);
    }
    // No terminal, and nothing of this computer for the other one
    command.args(["-T", "-a", "-x"]);
    command
}

/// The connection that all others go through. It runs `cat`, which sends back what it gets, so one hears whether it is
/// still there, and how long that takes. `control` is where the others find it.
pub fn master(computer: &Computer, control: &Path) -> Command {
    let mut command = ssh(&[
        "ControlMaster=yes",
        "ControlPersist=no",
        // Whoever has turned this off for a computer also has to look at its key here.
        "StrictHostKeyChecking=ask",
        "NumberOfPasswordPrompts=3",
        "ConnectTimeout=20",
        // Short losses, such as a change of the network, are no reason to end everything. That it doesn't answer is shown
        // much earlier.
        "ServerAliveInterval=5",
        "ServerAliveCountMax=9",
        "ForwardAgent=no",
        "ForwardX11=no",
        "ClearAllForwardings=yes",
        "PermitLocalCommand=no",
        "RemoteCommand=none",
        "EscapeChar=none",
    ]);
    command.arg("-S").arg(control);
    if let Some(port) = computer.port {
        command.args(["-p", &port.to_string()]);
    }
    command.args(["--", &computer.address, "exec cat"]);
    command
}

/// For the shell that `ssh` runs a `ProxyCommand` with, which also has its own meaning for `%`
fn for_proxy(path: &Path) -> Option<String> {
    let path = path.to_str().filter(|p| !p.contains(char::is_control))?;
    Some(quoted(&path.replace('%', "%%")))
}

/// A path in an option, which can have several of them with spaces between
pub fn for_option(path: &Path) -> Option<String> {
    let path = path.to_str()?;
    let is_odd = |c: char| c.is_control() || "\"\\".contains(c);
    (!path.contains(is_odd)).then(|| format!("\"{}\"", path.replace('%', "%%")))
}

/// All that `ssh` has to know about a linked device: how it gets there, and that only the key counts that the device itself
/// has told us. These are also what is in the file for terminals.
pub fn linked(
    device: &str,
    user: &str,
    pipe: &Path,
    files: &Files,
) -> Option<Vec<(&'static str, String)>> {
    let host = host_of(device);
    let plain = |text: &str| text.to_owned();
    Some(vec![
        ("HostName", host.clone()),
        ("HostKeyAlias", host),
        ("User", plain(user)),
        (
            "ProxyCommand",
            format!("{} {device} {SHELL}", for_proxy(pipe)?),
        ),
        (
            "UserKnownHostsFile",
            for_option(&files.known_hosts(device))?,
        ),
        ("GlobalKnownHostsFile", plain("none")),
        ("StrictHostKeyChecking", plain("yes")),
        ("IdentityFile", for_option(&files.key())?),
        ("IdentitiesOnly", plain("yes")),
        ("PreferredAuthentications", plain("publickey")),
        // The way there survives short losses by itself.
        ("ServerAliveInterval", plain("15")),
        ("ServerAliveCountMax", plain("8")),
    ])
}

/// The connection to a linked device, as [`master`]. Nothing of `~/.ssh/config` counts for it, and it never asks anything.
pub fn master_linked(options: &[(&str, String)], device: &str, control: &Path) -> Command {
    let mut command = Command::new("ssh");
    command.args(["-F", "none"]);
    for (name, value) in options {
        command.args(["-o", &format!("{name}={value}")]);
    }
    for option in [
        "BatchMode=yes",
        "ControlMaster=yes",
        "ControlPersist=no",
        "ConnectTimeout=30",
        "EscapeChar=none",
    ] {
        command.args(["-o", option]);
    }
    command.args(["-T", "-a", "-x", "-S"]).arg(control);
    command.args(["--", &host_of(device), "exec cat"]);
    command
}

/// Something else over a connection that is there. It never makes one of its own.
fn over(control: &Path) -> Command {
    let mut command = ssh(&[
        "ControlMaster=no",
        // It would ask for the password again otherwise, if the connection has just ended.
        "ProxyCommand=false",
        "BatchMode=yes",
        "RemoteCommand=none",
        "ForwardAgent=no",
        "ForwardX11=no",
        "ClearAllForwardings=yes",
        "PermitLocalCommand=no",
        "EscapeChar=none",
    ]);
    command
        .arg("-S")
        .arg(control)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

pub fn run(address: &str, control: &Path, line: &str) -> Command {
    let mut command = over(control);
    command.args(["--", address, line]);
    command
}

pub fn sftp(address: &str, control: &Path) -> Command {
    let mut command = over(control);
    command.args(["-s", "--", address, "sftp"]);
    command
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
    let text: String = text
        .chars()
        .filter(|c| !c.is_control() || *c == '\n')
        .take(2000)
        .collect();
    let text = text.trim();
    if let Some(rest) = text.split(" key fingerprint is").nth(1)
        && text.contains("authenticity of host")
    {
        let before = text.split(" key fingerprint is").next().unwrap_or_default();
        let kind = before.split_whitespace().next_back().unwrap_or_default();
        // Newer versions have a colon there.
        let rest = rest.trim_start_matches([':', ' ']);
        let fingerprint = rest.split_whitespace().next().unwrap_or_default();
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
    if let Some(rest) = text.split("passphrase for key '").nth(1) {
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    NoSsh,
    Unknown,
    Refused,
    Silent,
    Unreachable,
    /// Its key is another one than before.
    OtherKey,
    /// Someone has said that it isn't the right one.
    NotTrusted,
    Rejected,
    /// A linked device is offline or asleep. We hear when it is back.
    Away,
    /// Someone doesn't allow it there.
    Denied,
    Unanswered,
    /// It doesn't know yet that this device is really ours.
    Unconfirmed,
    /// Someone has said that it is lost, so it gets nothing.
    ReportedLost,
    Locked,
    /// It is a linked device without this service.
    NoService,
    /// It has no SSH server.
    NoServer,
    /// Its SSH server doesn't work.
    Broken,
    /// Devices aren't set up on this computer.
    NotLinked,
    Other,
}

impl From<&Error> for Why {
    fn from(error: &Error) -> Self {
        match error {
            Error::Denied | Error::NotAllowed => Self::Denied,
            Error::Unanswered => Self::Unanswered,
            Error::Unconfirmed => Self::Unconfirmed,
            Error::ReportedLost => Self::ReportedLost,
            Error::Unknown => Self::NoService,
            Error::Locked => Self::Locked,
            Error::Offline | Error::Asleep => Self::Away,
            Error::NotReady => Self::NotLinked,
            _ => Self::Other,
        }
    }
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
        } else if has("Connection refused") {
            Self::Refused
        } else if has("timed out") {
            Self::Silent
        } else if has("No route to host") || has("unreachable") {
            Self::Unreachable
        } else {
            Self::Other
        }
    }

    /// It could work by itself later.
    pub fn can_pass(self) -> bool {
        matches!(
            self,
            Self::Unknown
                | Self::Refused
                | Self::Silent
                | Self::Unreachable
                | Self::Away
                | Self::NotLinked
                | Self::Other
        )
    }

    /// For people. `name` is what they call the computer.
    pub fn text(self, name: &str, address: &str) -> String {
        match self {
            Self::NoSsh => tr!("OpenSSH isn’t installed on this computer").into(),
            Self::Unknown => tr!("Can’t find a computer named “{address}”", address),
            Self::Refused => {
                tr!(
                    "“{name}” refused the connection. Make sure that an SSH server is running there.",
                    name
                )
            }
            Self::Silent => tr!("“{name}” isn’t responding", name),
            Self::Unreachable => tr!("“{name}” can’t be reached from this network", name),
            Self::OtherKey => tr!(
                "The host key of “{name}” has changed. Someone could be intercepting the connection, or the computer was \
                 set up again. If you expected this, remove its old key from ~/.ssh/known_hosts.",
                name
            ),
            Self::NotTrusted => tr!("The identity of “{name}” wasn’t confirmed", name),
            Self::Rejected => tr!("“{name}” rejected the user name, password or key", name),
            Self::Away => tr!("“{name}” is offline or asleep", name),
            Self::Denied => tr!(
                "“{name}” doesn’t allow this. You can change that there, in Settings, with “Terminal, Apps and Files”.",
                name
            ),
            Self::Unanswered => tr!("Nobody answered on “{name}”", name),
            Self::Unconfirmed => Error::Unconfirmed.text(name),
            Self::ReportedLost => Error::ReportedLost.text(name),
            Self::Locked => tr!("“{name}” is locked", name),
            Self::NoService => tr!("Remote Apps isn’t available on “{name}”", name),
            Self::NoServer => tr!(
                "“{name}” has no SSH server. Install OpenSSH Server there, in Settings > Components.",
                name
            ),
            Self::Broken => tr!("The SSH server of “{name}” can’t start", name),
            Self::NotLinked => {
                tr!("Devices aren’t available on this computer at the moment").into()
            }
            Self::Other => tr!("Can’t connect to “{name}”", name),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn words(command: &Command) -> Vec<String> {
        let words = command.get_args().map(|a| a.to_string_lossy().into_owned());
        words.collect()
    }

    #[test]
    fn nobody_is_asked_again_and_again() {
        for error in [
            Error::Denied,
            Error::Unanswered,
            Error::Unconfirmed,
            Error::ReportedLost,
            Error::Locked,
            Error::Unknown,
        ] {
            assert!(!Why::from(&error).can_pass(), "{error}");
        }
        for error in [Error::Offline, Error::Lost, Error::NotReady] {
            assert!(Why::from(&error).can_pass(), "{error}");
        }
        let text = Why::Unconfirmed.text("Laptop", "");
        assert!(text.contains("in Settings on “Laptop”"), "{text}");
    }

    #[test]
    fn nothing_is_accepted_silently() {
        let computer = Computer {
            id: "office".into(),
            name: "Office".into(),
            address: "ana@office".into(),
            port: Some(2222),
            is_added: true,
            device: None,
        };
        let control = PathBuf::from("/run/c1");
        let all = words(&master(&computer, &control)).join(" ");
        assert!(all.contains("-o StrictHostKeyChecking=ask"), "{all}");
        assert!(
            all.ends_with("-S /run/c1 -p 2222 -- ana@office exec cat"),
            "{all}"
        );
        // Without the first connection, others end.
        for command in [run("office", &control, "x"), sftp("office", &control)] {
            let all = words(&command).join(" ");
            assert!(
                all.contains("-o ProxyCommand=false -o BatchMode=yes"),
                "{all}"
            );
            assert!(all.contains(" -- office "), "{all}");
        }
    }

    #[test]
    fn a_linked_device_needs_no_question() {
        let files = Files::new("/home/ana/50% \u{fc}/remote".into());
        let options = linked("abc", "ana", Path::new("/opt/it's/pipe"), &files).unwrap();
        let all = words(&master_linked(&options, "abc", Path::new("/run/c2"))).join(" ");
        for one in [
            "-F none -o HostName=byo-abc -o HostKeyAlias=byo-abc -o User=ana",
            r"-o ProxyCommand='/opt/it'\''s/pipe' abc shell -o",
            "-o UserKnownHostsFile=\"/home/ana/50%% ü/remote/known-abc\" -o GlobalKnownHostsFile=none",
            "-o StrictHostKeyChecking=yes",
            "-o BatchMode=yes",
        ] {
            assert!(all.contains(one), "no {one} in {all}");
        }
        assert!(all.ends_with("-S /run/c2 -- byo-abc exec cat"), "{all}");
        assert!(linked("abc", "ana", Path::new("/a\nb"), &files).is_none());
        assert!(linked("abc", "ana", Path::new("/a"), &Files::new("/a\"b".into())).is_none());
    }

    #[test]
    fn words_for_the_helper() {
        let line = helper(&["app", "a b", "'; rm -rf ~", ""]);
        assert!(line.starts_with("exec sh -c 'PATH="));
        assert!(
            line.ends_with("exec byo-remote-helper app a%20b %27%3B%20rm%20-rf%20%7E \"\"'"),
            "{line}"
        );
        assert_eq!(quoted("a'b"), "'a'\\''b'");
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
        let phrase = "Enter passphrase for key '/home/ana/.ssh/id_ed25519': ";
        let path = "/home/ana/.ssh/id_ed25519".to_owned();
        assert_eq!(prompt(phrase, ""), Prompt::Passphrase(path));
        let code = "(ana@office) Verification code: ";
        assert_eq!(prompt(code, ""), Prompt::Other(code.trim().into()));
        let touch = "Confirm user presence for key ED25519-SK";
        assert_eq!(prompt(touch, "none"), Prompt::Say(touch.into()));
        // Whoever asks for a password can't make it look like a new key.
        let odd = "x key fingerprint is y\nPassword:";
        assert_ne!(prompt(odd, ""), key);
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
            (
                "@ WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED! @\nHost key verification failed.",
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
    }
}
