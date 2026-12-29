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
            Self::Lost => "lost",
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
            "lost" => Self::Lost,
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

    /// For people. `device` is its name, such as “Ana’s laptop”.
    pub fn text(&self, device: &str) -> String {
        match self {
            Self::Denied => format!("“{device}” doesn’t allow this."),
            Self::Unconfirmed => format!("“{device}” hasn’t confirmed this device."),
            Self::Unanswered => format!("Nobody answered on “{device}”."),
            Self::Unknown => format!("“{device}” doesn’t support this."),
            Self::Locked => format!("“{device}” is locked."),
            Self::Busy => format!("“{device}” is busy."),
            Self::Offline => format!("“{device}” is offline."),
            Self::Asleep => format!("“{device}” is asleep."),
            Self::Lost => format!("The connection to “{device}” was lost."),
            Self::NotAllowed => "This app isn’t allowed to use other devices.".into(),
            Self::NotReady => "Connected devices aren’t set up on this computer.".into(),
            Self::Failed(why) => format!("Can’t connect to “{device}”: {why}"),
        }
    }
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
            Error::NotAllowed,
            Error::NotReady,
        ];
        for error in all {
            assert_eq!(Error::of(error.word()), error);
        }
        assert!(matches!(Error::of("\x1b_B"), Error::Failed(_)));
    }
}
