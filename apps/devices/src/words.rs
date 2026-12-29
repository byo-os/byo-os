//! How things are said to people.

use byo_kit::formats;
use jiff::Timestamp;
use jiff::tz::TimeZone;

use crate::model::{Account, Device, Model, State};

pub fn icon(kind: &str) -> &'static str {
    match kind {
        "laptop" => "sf:laptopcomputer fd:computer-laptop fd:computer",
        "phone" => "sf:iphone fd:phone",
        "tablet" => "sf:ipad fd:tablet fd:phone",
        "tv" => "sf:tv fd:video-television fd:video-display",
        "server" => "sf:server.rack fd:network-server fd:computer",
        _ => "sf:desktopcomputer fd:computer",
    }
}

pub fn kind(kind: &str) -> &'static str {
    match kind {
        "laptop" => "Laptop",
        "desktop" => "Desktop computer",
        "phone" => "Phone",
        "tablet" => "Tablet",
        "tv" => "TV",
        "server" => "Server",
        _ => "Device",
    }
}

/// A moment in the past, as in “Last seen 5 minutes ago”
pub fn ago(now: i64, then: i64) -> String {
    let some =
        |count: i64, what: &str| format!("{} ago", formats::count(count.max(1) as usize, what));
    match now.saturating_sub(then) {
        // Clocks of two devices are never quite the same.
        ..60 => "just now".to_owned(),
        s @ 60..3600 => some(s / 60, "minute"),
        s @ 3600..86_400 => some(s / 3600, "hour"),
        s @ 86_400..604_800 => some(s / 86_400, "day"),
        _ => {
            let Ok(time) = Timestamp::from_second(then) else {
                return "a long time ago".to_owned();
            };
            let day = time.to_zoned(TimeZone::system());
            format!("on {}", day.strftime(&formats::shown("%-d %B %Y")))
        }
    }
}

/// How it is with a device, in a few words
pub fn state(device: &Device, now: i64) -> String {
    match (device.state, &*device.way) {
        _ if device.is_this => "This device".to_owned(),
        // It is only connected while something is used there.
        _ if device.is_guest => match device.until {
            Some(until) => format!("Until {}", at(until)),
            None => "As a guest".to_owned(),
        },
        (State::Online, "local") => "On the same network".to_owned(),
        (State::Online, "relayed") => "Online, relayed".to_owned(),
        (State::Online, _) => "Online".to_owned(),
        (State::Asleep, _) => "Asleep".to_owned(),
        (State::Offline, _) => match device.seen {
            Some(seen) => format!("Last seen {}", ago(now, seen)),
            None => "Offline".to_owned(),
        },
    }
}

pub fn server(account: &Account) -> &'static str {
    match (&*account.server, &*account.server_state) {
        ("", _) => "Local network only",
        (_, "online" | "connected" | "ready") => "Connected",
        (_, "offline" | "failed" | "error" | "denied") => "Can’t connect",
        _ => "Connecting…",
    }
}

/// How someone gets back in to their account
pub fn back_in(model: &Model) -> String {
    if model.is_at_risk() {
        return "If you lose this device, you can’t get back in to your account.".to_owned();
    }
    let names: Vec<&str> = model.trusted().iter().map(|p| &*p.name).collect();
    let recovery = model.account.iter().flat_map(|a| &a.recovery);
    let ways = recovery.filter_map(|way| {
        Some(match (&**way, &names[..]) {
            ("devices", _) => "Your other devices can add a new one.".to_owned(),
            ("people", [one]) => format!("{one} can help you."),
            ("people", [one, other]) => format!("{one} and {other} can help you."),
            ("people", _) => "Trusted people can help you.".to_owned(),
            ("password", _) => "You can sign in with your email address and password.".to_owned(),
            ("kit", _) => "You have a recovery kit.".to_owned(),
            _ => return None,
        })
    });
    ways.collect::<Vec<_>>().join(" ")
}

/// How a device came in to the account, if not with another one
pub fn joined(way: &str) -> &'static str {
    match way {
        "password" => "got in with email and password",
        "people" => "got in with the help of a trusted person",
        "kit" => "got in with a recovery kit",
        _ => "got in without your other devices",
    }
}

/// A moment that is still to come
pub fn at(time: i64) -> String {
    let Ok(time) = Timestamp::from_second(time) else {
        return "later".to_owned();
    };
    let time = time.to_zoned(TimeZone::system());
    time.strftime(&formats::shown("%-d %B %Y at %H:%M"))
        .to_string()
}

/// `482915` as `482 915`, which is easier to compare. Anything but digits isn't shown at all.
pub fn digits(digits: &str) -> String {
    let all: Vec<char> = digits
        .chars()
        .filter(char::is_ascii_digit)
        .take(12)
        .collect();
    let parts: Vec<String> = all.chunks(3).map(|c| c.iter().collect()).collect();
    parts.join(" ")
}

/// What went wrong, for people. Words that we don't know say nothing to them.
pub fn error(name: &str) -> String {
    reason(name)
        .unwrap_or("Something went wrong. Try again.")
        .to_owned()
}

/// What the words of `byo-devices` for errors mean
pub fn reason(name: &str) -> Option<&'static str> {
    Some(match name {
        "denied" => "The other device didn’t allow this.",
        "unhandled" => "The service for this isn’t running.",
        "locked" => "The other device is locked. Unlock it, then try again.",
        "busy" => "The other device is busy. Try again in a moment.",
        "offline" => {
            "The other device can’t be reached. Make sure that it is on and connected to a network."
        }
        "asleep" => "The other device is asleep.",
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
        "lost" => "The connection was lost. Try again.",
        "unanswered" => "Nobody answered. Try again.",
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
        "not-ready" => "This device isn’t ready for this yet. Try again in a moment.",
        "unknown" | "not-found" => "This is no longer available.",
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
        "unconfirmed" => {
            "The other device hasn’t confirmed this one. Confirm it there, then try again."
        }
        "no-passphrase" => "Choose a passphrase for remote access first.",
        "not-administrator" => "The person there isn’t an administrator of that device.",
        "not-managed" => "This device doesn’t allow you to manage it.",
        "not-allowed" => "The rules of your family or group don’t allow this.",
        "asked" => "An adult has to allow this first. They have been asked.",
        "weak" => "This password is too easy to guess. Choose a longer one.",
        "wrong-password" => "The address or password is incorrect. Check both, then try again.",
        "no-password" => "This server doesn’t let anyone sign in with a password.",
        "last-organizer" => "You’re the only organizer. Make someone else an organizer first.",
        "refused" => "One of your devices has refused this.",
        "no-app" => "No app can open this.",
        "timeout" => "The other device isn’t responding.",
        "version" => {
            "The other device has a different version of BYO/OS. Update both, then try again."
        }
        "" | "failed" => "Something went wrong. Try again.",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn states() {
        let mut device = Device {
            state: State::Online,
            way: "local".into(),
            ..Device::default()
        };
        assert_eq!(state(&device, 0), "On the same network");
        device.way = "relayed".into();
        assert_eq!(state(&device, 0), "Online, relayed");
        device.state = State::Offline;
        assert_eq!(state(&device, 0), "Offline");
        device.seen = Some(1000);
        assert_eq!(state(&device, 1000 + 300), "Last seen 5 minutes ago");
        assert_eq!(state(&device, 1000 + 3700), "Last seen 1 hour ago");
        // Its clock is ahead.
        assert_eq!(state(&device, 10), "Last seen just now");
        device.seen = Some(i64::MAX);
        assert_eq!(state(&device, i64::MIN), "Last seen just now");
    }

    #[test]
    fn numbers_in_groups() {
        assert_eq!(digits("482915"), "482 915");
        assert_eq!(digits("48\u{202e}2 915"), "482 915");
        assert_eq!(digits(""), "");
    }

    /// Those that the service says it has
    #[test]
    fn each_error_has_a_sentence() {
        let all = include_str!("../../../services/devices/DAEMON.md");
        let (_, all) = all.split_once("Words in `error`:").expect("the list");
        let (all, _) = all.split_once("\n\n").expect("its end");
        let names: Vec<&str> = all.split('`').skip(1).step_by(2).collect();
        assert!(names.len() > 20, "{names:?}");
        for name in
            names
                .into_iter()
                .chain(["neither", "self", "full", "refused", "no-password", "known"])
        {
            assert!(reason(name).is_some(), "{name}");
        }
        assert_eq!(error("frobnicated"), "Something went wrong. Try again.");
    }
}
