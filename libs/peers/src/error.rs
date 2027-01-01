//! Why there is no stream, for programs and for people.

use std::{fmt, io};

use byo_kit::tr;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Someone doesn't allow it there, or has just said no.
    Denied,
    /// The other device doesn't know yet that this one is really ours.
    Unconfirmed,
    /// Nobody answered the question there.
    Unanswered,
    /// The device isn't known, or has nothing by that name.
    Unknown,
    /// Someone has to unlock the device first.
    Locked,
    /// It does too much at once.
    Busy,
    Offline,
    Asleep,
    /// The connection ended before there was an answer.
    Lost,
    /// Someone has said that the device itself is lost, so nothing is sent to it.
    ReportedLost,
    /// This program may not use other devices.
    NotAllowed,
    /// `byo-devices` isn't running here, or there is no account yet.
    NotReady,
    /// The socket of `byo-devices`, or what came over it, wasn't right.
    Failed(String),
}

impl Error {
    /// The word for it between programs
    pub fn word(&self) -> &str {
        match self {
            Self::Denied => "denied",
            Self::Unconfirmed => "unconfirmed",
            Self::Unanswered => "unanswered",
            Self::Unknown => "unknown",
            Self::Locked => "locked",
            Self::Busy => "busy",
            Self::Offline => "offline",
            Self::Asleep => "asleep",
            Self::Lost => "interrupted",
            Self::ReportedLost => "lost",
            Self::NotAllowed => "not-allowed",
            Self::NotReady => "not-ready",
            Self::Failed(_) => "failed",
        }
    }

    pub fn of(word: &str) -> Self {
        match word {
            "denied" => Self::Denied,
            "unconfirmed" => Self::Unconfirmed,
            "unanswered" => Self::Unanswered,
            "unknown" => Self::Unknown,
            "locked" => Self::Locked,
            "busy" => Self::Busy,
            "offline" => Self::Offline,
            "asleep" => Self::Asleep,
            "interrupted" => Self::Lost,
            "lost" => Self::ReportedLost,
            "not-allowed" => Self::NotAllowed,
            "not-ready" | "unhandled" => Self::NotReady,
            // Whatever another device writes doesn't belong into the interface.
            _ => Self::Failed("unknown answer".into()),
        }
    }

    /// Whether to try again later without anyone asking for it, see [`crate::Backoff`]
    pub fn can_pass(&self) -> bool {
        matches!(
            self,
            Self::Busy | Self::Offline | Self::Asleep | Self::Lost | Self::NotReady
        )
    }

    /// For people. `device` is its name, such as “Ana’s laptop”, or nothing if it isn't known.
    pub fn text(&self, device: &str) -> String {
        let is_known = !device.is_empty();
        match self {
            Self::Denied if is_known => tr!("“{device}” doesn’t allow this.", device),
            Self::Denied => tr!("The other device doesn’t allow this.").to_owned(),
            Self::Unconfirmed if is_known => tr!("“{device}” hasn’t confirmed this device. Confirm it in Settings on “{device}”, then try again.", device),
            Self::Unconfirmed => tr!("The other device hasn’t confirmed this device. Confirm it in Settings on the other device, then try again.").to_owned(),
            Self::Unanswered if is_known => tr!("Nobody answered on “{device}”.", device),
            Self::Unanswered => tr!("Nobody answered on the other device.").to_owned(),
            Self::Unknown if is_known => tr!("“{device}” doesn’t support this.", device),
            Self::Unknown => tr!("The other device doesn’t support this.").to_owned(),
            Self::Locked if is_known => tr!("“{device}” is locked.", device),
            Self::Locked => tr!("The other device is locked.").to_owned(),
            Self::Busy if is_known => tr!("“{device}” is busy.", device),
            Self::Busy => tr!("The other device is busy.").to_owned(),
            Self::Offline if is_known => tr!("“{device}” is offline.", device),
            Self::Offline => tr!("The other device is offline.").to_owned(),
            Self::Asleep if is_known => tr!("“{device}” is asleep.", device),
            Self::Asleep => tr!("The other device is asleep.").to_owned(),
            Self::Lost if is_known => tr!("The connection to “{device}” was lost.", device),
            Self::Lost => tr!("The connection to the other device was lost.").to_owned(),
            Self::ReportedLost if is_known => tr!("“{device}” was reported as lost, so nothing is sent to it.", device),
            Self::ReportedLost => tr!("The other device was reported as lost, so nothing is sent to it.").to_owned(),
            Self::NotAllowed => tr!("This app isn’t allowed to use other devices.").to_owned(),
            Self::NotReady => tr!("Connected devices aren’t set up on this computer.").to_owned(),
            Self::Failed(error) if is_known => tr!("Can’t connect to “{device}”: {error}", device, error),
            Self::Failed(error) => tr!("Can’t connect to the other device: {error}", error),
        }
    }

    /// The same, with what someone can do about it, if that isn't in it
    fn advice(&self, device: &str) -> String {
        let is_known = !device.is_empty();
        match self {
            Self::Unanswered if is_known => {
                tr!("Nobody answered on “{device}”. Try again.", device)
            }
            Self::Unanswered => tr!("Nobody answered on the other device. Try again.").to_owned(),
            Self::Locked if is_known => {
                tr!("“{device}” is locked. Unlock it, then try again.", device)
            }
            Self::Locked => {
                tr!("The other device is locked. Unlock it, then try again.").to_owned()
            }
            Self::Busy if is_known => tr!("“{device}” is busy. Try again in a moment.", device),
            Self::Busy => tr!("The other device is busy. Try again in a moment.").to_owned(),
            Self::Offline if is_known => tr!(
                "“{device}” is offline. Make sure that it is on and connected to a network.",
                device
            ),
            Self::Offline => tr!(
                "The other device is offline. Make sure that it is on and connected to a network."
            )
            .to_owned(),
            Self::Lost if is_known => {
                tr!("The connection to “{device}” was lost. Try again.", device)
            }
            Self::Lost => tr!("The connection to the other device was lost. Try again.").to_owned(),
            _ => self.text(device),
        }
    }
}

/// What a word of `byo-devices` in `error` means, for people. `device` is the name of the other one, or nothing. `None` if the word
/// says nothing to them.
pub fn reason(word: &str, device: &str) -> Option<String> {
    let simple = match word {
        "unhandled" => tr!("The service for this isn’t running."),
        "not-ready" => tr!("This device isn’t ready for this yet. Try again in a moment."),
        "unknown" | "not-found" => tr!("This is no longer available."),
        "not-allowed" => tr!("The rules of your family or group don’t allow this."),
        "expired" => tr!("The code has expired. Create a new one on the other device."),
        "used" => tr!("This code was used already. Create a new one on the other device."),
        "wrong" | "wrong-code" => tr!("This code is incorrect. Check it, then try again."),
        "void" | "too-many" => {
            tr!(
                "The code was entered incorrectly too many times. Create a new one on the other device."
            )
        }
        "wrong-purpose" => {
            tr!(
                "This code is for something else. Codes for your own devices and for people are different."
            )
        }
        "mismatch" => {
            tr!(
                "The numbers didn’t match, so nothing was connected. Someone in this network may be interfering."
            )
        }
        "cancelled" => tr!("This was canceled on the other device."),
        "known" => tr!("You’re already connected with this device."),
        "self" => tr!("This code is from this device. Enter it on the other one."),
        "both" => {
            tr!(
                "Both devices were set up already. Choose “Remove This Device…” on one of them, then try again."
            )
        }
        "neither" => {
            tr!(
                "Neither device was set up yet. Choose “Set Up This Device…” on one of them, then try again."
            )
        }
        "no-server" => {
            tr!(
                "Short codes only work in the same network without a server. Use the QR code or its text."
            )
        }
        "too-large" => tr!("This is too large to be sent."),
        "full" => tr!("The server has no more room for this."),
        "name" => tr!("This name can’t be used. Choose another one."),
        "taken" => tr!("Someone else has this name. Choose another one."),
        "invitation" => tr!("This server requires an invitation. Ask the person who runs it."),
        "no-address" => tr!("Nobody has this address. Check it, then try again."),
        "address-changed" => {
            tr!(
                "This address leads to someone else than before. Ask the person whether that is right."
            )
        }
        "not-trusted" => tr!("This person hasn’t chosen you as a trusted person."),
        "no-passphrase" => tr!("Choose a passphrase for remote access first."),
        "not-administrator" => tr!("The person there isn’t an administrator of that device."),
        "not-managed" => tr!("This device doesn’t allow you to manage it."),
        "asked" => tr!("An adult has to allow this first. They have been asked."),
        "weak" => tr!("This password is too easy to guess. Choose a longer one."),
        "wrong-password" => {
            tr!("The address or password is incorrect. Check both, then try again.")
        }
        "no-password" => tr!("This server doesn’t let anyone sign in with a password."),
        "last-organizer" => tr!("You’re the only organizer. Make someone else an organizer first."),
        "refused" => tr!("One of your devices has refused this."),
        "no-app" => tr!("No app can open this."),
        "version" => {
            tr!("The other device has a different version of BYO/OS. Update both, then try again.")
        }
        "" | "failed" => tr!("Something went wrong. Try again."),
        "timeout" if device.is_empty() => tr!("The other device isn’t responding."),
        "timeout" => return Some(tr!("“{device}” isn’t responding.", device)),
        _ => {
            return match Error::of(word) {
                Error::Failed(_) => None,
                error => Some(error.advice(device)),
            };
        }
    };
    Some(simple.to_owned())
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Failed(why) => write!(f, "failed: {why}"),
            other => f.write_str(other.word()),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        match e.kind() {
            io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => Self::NotReady,
            io::ErrorKind::UnexpectedEof
            | io::ErrorKind::BrokenPipe
            | io::ErrorKind::ConnectionReset => Self::Lost,
            _ => Self::Failed(e.to_string()),
        }
    }
}

impl From<Error> for io::Error {
    fn from(e: Error) -> Self {
        io::Error::other(e)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_go_there_and_back() {
        let all = [
            Error::Denied,
            Error::Unconfirmed,
            Error::Unanswered,
            Error::Unknown,
            Error::Locked,
            Error::Busy,
            Error::Offline,
            Error::Asleep,
            Error::Lost,
            Error::ReportedLost,
            Error::NotAllowed,
            Error::NotReady,
        ];
        for error in all {
            assert_eq!(Error::of(error.word()), error);
        }
        assert!(matches!(Error::of("\x1b_B"), Error::Failed(_)));
    }

    #[test]
    fn a_lost_device_and_a_lost_connection() {
        assert_eq!(Error::of("lost"), Error::ReportedLost);
        // It stays so until someone has found it.
        assert!(!Error::ReportedLost.can_pass() && Error::Lost.can_pass());
        assert!(
            Error::ReportedLost
                .text("Phone")
                .starts_with("“Phone” was reported as lost")
        );
        assert!(Error::Lost.text("Phone").contains("connection to “Phone”"));
    }

    #[test]
    fn reasons() {
        let of = |word| reason(word, "Laptop").unwrap();
        assert_eq!(
            of("locked"),
            "“Laptop” is locked. Unlock it, then try again."
        );
        assert!(of("unconfirmed").contains("in Settings on “Laptop”"));
        assert!(of("weak").contains("password"));
        assert_eq!(
            reason("busy", "").unwrap(),
            "The other device is busy. Try again in a moment."
        );
        assert_eq!(reason("\x1b_B", "Laptop"), None);
    }
}
