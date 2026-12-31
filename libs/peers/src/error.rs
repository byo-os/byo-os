//! Why there is no stream, for programs and for people.

use std::{fmt, io};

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
        let (who, it): (String, String) = match device {
            "" => ("The other device".into(), "the other device".into()),
            name => (format!("“{name}”"), format!("“{name}”")),
        };
        match self {
            Self::Denied => format!("{who} doesn’t allow this."),
            Self::Unconfirmed => format!(
                "{who} hasn’t confirmed this device. Confirm it in Settings on {it}, then try again."
            ),
            Self::Unanswered => format!("Nobody answered on {it}."),
            Self::Unknown => format!("{who} doesn’t support this."),
            Self::Locked => format!("{who} is locked."),
            Self::Busy => format!("{who} is busy."),
            Self::Offline => format!("{who} is offline."),
            Self::Asleep => format!("{who} is asleep."),
            Self::Lost => format!("The connection to {it} was lost."),
            Self::ReportedLost => {
                format!("{who} was reported as lost, so nothing is sent to it.")
            }
            Self::NotAllowed => "This app isn’t allowed to use other devices.".into(),
            Self::NotReady => "Connected devices aren’t set up on this computer.".into(),
            Self::Failed(why) => format!("Can’t connect to {it}: {why}"),
        }
    }
}

/// What a word of `byo-devices` in `error` means, for people. `device` is the name of the other one, or nothing. `None` if the word
/// says nothing to them.
pub fn reason(word: &str, device: &str) -> Option<String> {
    let simple = match word {
        "unhandled" => "The service for this isn’t running.",
        "not-ready" => "This device isn’t ready for this yet. Try again in a moment.",
        "unknown" | "not-found" => "This is no longer available.",
        "not-allowed" => "The rules of your family or group don’t allow this.",
        "expired" => "The code has expired. Create a new one on the other device.",
        "used" => "This code was used already. Create a new one on the other device.",
        "wrong" | "wrong-code" => "This code is incorrect. Check it, then try again.",
        "void" | "too-many" => {
            "The code was entered incorrectly too many times. Create a new one on the other device."
        }
        "wrong-purpose" => {
            "This code is for something else. Codes for your own devices and for people are different."
        }
        "mismatch" => {
            "The numbers didn’t match, so nothing was connected. Someone in this network may be interfering."
        }
        "cancelled" => "This was canceled on the other device.",
        "known" => "You’re already connected with this device.",
        "self" => "This code is from this device. Enter it on the other one.",
        "both" => {
            "Both devices were set up already. Choose “Remove This Device…” on one of them, then try again."
        }
        "neither" => {
            "Neither device was set up yet. Choose “Set Up This Device…” on one of them, then try again."
        }
        "no-server" => {
            "Short codes only work in the same network without a server. Use the QR code or its text."
        }
        "too-large" => "This is too large to be sent.",
        "full" => "The server has no more room for this.",
        "name" => "This name can’t be used. Choose another one.",
        "taken" => "Someone else has this name. Choose another one.",
        "invitation" => "This server requires an invitation. Ask the person who runs it.",
        "no-address" => "Nobody has this address. Check it, then try again.",
        "address-changed" => {
            "This address leads to someone else than before. Ask the person whether that is right."
        }
        "not-trusted" => "This person hasn’t chosen you as a trusted person.",
        "no-passphrase" => "Choose a passphrase for remote access first.",
        "not-administrator" => "The person there isn’t an administrator of that device.",
        "not-managed" => "This device doesn’t allow you to manage it.",
        "asked" => "An adult has to allow this first. They have been asked.",
        "weak" => "This password is too easy to guess. Choose a longer one.",
        "wrong-password" => "The address or password is incorrect. Check both, then try again.",
        "no-password" => "This server doesn’t let anyone sign in with a password.",
        "last-organizer" => "You’re the only organizer. Make someone else an organizer first.",
        "refused" => "One of your devices has refused this.",
        "no-app" => "No app can open this.",
        "version" => {
            "The other device has a different version of BYO/OS. Update both, then try again."
        }
        "" | "failed" => "Something went wrong. Try again.",
        "timeout" => match device {
            "" => "The other device isn’t responding.",
            name => return Some(format!("“{name}” isn’t responding.")),
        },
        _ => {
            let error = Error::of(word);
            let advice = match &error {
                Error::Failed(_) => return None,
                Error::Locked => " Unlock it, then try again.",
                Error::Busy => " Try again in a moment.",
                Error::Offline => " Make sure that it is on and connected to a network.",
                Error::Lost | Error::Unanswered => " Try again.",
                _ => "",
            };
            return Some(error.text(device) + advice);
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
