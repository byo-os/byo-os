//! How things are said to people.

use byo_kit::tr;
use byo_kit::{dates, formats};
use jiff::tz::TimeZone;
use jiff::{Timestamp, Zoned};

use crate::model::{Account, Device, State};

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
        "laptop" => tr!("Laptop"),
        "desktop" => tr!("Desktop computer"),
        "phone" => tr!("Phone"),
        "tablet" => tr!("Tablet"),
        "tv" => tr!("TV"),
        "server" => tr!("Server"),
        _ => tr!("Device"),
    }
}

/// A moment in the past, as in “Last seen 5 minutes ago”
pub fn ago(now: i64, then: i64) -> String {
    match now.saturating_sub(then) {
        ..604_800 => formats::ago(now, then),
        _ => {
            let Ok(time) = Timestamp::from_second(then) else {
                return tr!("a long time ago").to_owned();
            };
            let day = time.to_zoned(TimeZone::system());
            // Translators: When something was, such as after “Last seen”
            tr!("on {date}", date = formats::time(&day, "%-d %B %Y"))
        }
    }
}

/// How it is with a device, in a few words
pub fn state(device: &Device, now: i64) -> String {
    match device.state {
        _ if device.is_this => tr!("This device").to_owned(),
        // It is only connected while something is used there.
        _ if device.is_guest => match device.until {
            Some(until) => tr!("Until {time}", time = at(until)),
            None => tr!("As a guest").to_owned(),
        },
        State::Online => tr!("Online").to_owned(),
        // Translators: The state of a device
        State::Asleep => tr!("Asleep").to_owned(),
        State::Offline => match device.seen {
            // Translators: “Last seen 5 minutes ago” or “Last seen on 3 May 2026”
            Some(seen) => tr!("Last seen {time}", time = ago(now, seen)),
            None => tr!("Offline").to_owned(),
        },
    }
}

pub fn server(account: &Account) -> &'static str {
    match (&*account.server, &*account.server_state) {
        ("", _) => tr!("Local network only"),
        (_, "online" | "connected" | "ready") => tr!("Connected"),
        (_, "uninvited") => tr!("Can’t connect without a valid invitation"),
        (_, "offline" | "failed" | "error" | "denied") => tr!("Can’t connect"),
        _ => tr!("Connecting…"),
    }
}

/// How a device came in to the account, if not with another one
pub fn joined(device: &Device) -> String {
    let way = &*device.joined;
    let device = &*device.name;
    match way {
        "password" => tr!("“{device}” was added with email and password", device),
        "people" => tr!(
            "“{device}” was added with the help of a trusted person",
            device
        ),
        "kit" => tr!("“{device}” was added with a recovery kit", device),
        _ => tr!("“{device}” was added without your other devices", device),
    }
}

/// A moment that is still to come
pub fn at(time: i64) -> String {
    dates::moment(time, &Zoned::now())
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
        .unwrap_or(tr!("Something went wrong. Try again."))
        .to_owned()
}

/// What the words of `byo-devices` for errors mean
pub fn reason(name: &str) -> Option<&'static str> {
    Some(match name {
        "denied" => tr!("The other device didn’t allow this."),
        "unhandled" => tr!("The service for this isn’t running."),
        "locked" => tr!("The other device is locked. Unlock it, then try again."),
        "busy" => tr!("The other device is busy. Try again in a moment."),
        "offline" => {
            tr!(
                "The other device can’t be reached. Make sure that it is on and connected to a network."
            )
        }
        "asleep" => tr!("The other device is asleep."),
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
        "interrupted" => tr!("The connection was lost. Try again."),
        "lost" => tr!("This device was reported as lost."),
        "unanswered" => tr!("Nobody answered. Try again."),
        "known" => tr!("You’re already connected with this device."),
        "self" => tr!("This code is from this device. Enter it on the other one."),
        "both" => {
            tr!(
                "Both devices have an account already. Open Devices on one of them, and choose “Remove This Device…”, then try again."
            )
        }
        "neither" => {
            tr!("Neither device has an account yet. Try again, and enter your name on one of them.")
        }
        "no-server" => {
            tr!(
                "Short codes only work in the same network without a server. Use the QR code or its text."
            )
        }
        "not-ready" => tr!("This device isn’t ready for this yet. Try again in a moment."),
        "unknown" | "not-found" => tr!("This is no longer available."),
        "too-large" => tr!("This is too large to be sent."),
        "full" => tr!("The server has no more room for this."),
        "name" => tr!("This name can’t be used. Choose another one."),
        "taken" => tr!("Someone else has this name. Choose another one."),
        "invitation" => {
            tr!("This server requires an invitation. Ask the person who runs it for one.")
        }
        "no-address" => tr!("Nobody has this address. Check it, then try again."),
        "address-changed" => {
            tr!(
                "This address leads to someone else than before. Ask the person whether that is right."
            )
        }
        "not-trusted" => tr!("This person hasn’t chosen you as a trusted person."),
        "unconfirmed" => {
            tr!("The other device hasn’t confirmed this one. Confirm it there, then try again.")
        }
        "no-passphrase" => tr!("Set a passphrase for remote access first."),
        "not-administrator" => tr!("The person there isn’t an administrator of that device."),
        "not-managed" => tr!("This device doesn’t allow you to manage it."),
        "not-allowed" => tr!("The rules of your family or group don’t allow this."),
        "asked" => tr!("An adult has to allow this first. They have been asked."),
        "weak" => tr!("This password is too easy to guess. Choose a longer one."),
        "wrong-password" => {
            tr!("The address or password is incorrect. Check both, then try again.")
        }
        "no-password" => tr!("This server doesn’t let anyone sign in with a password."),
        "last-organizer" => tr!("You’re the only organizer. Make someone else an organizer first."),
        "refused" => tr!("One of your devices has refused this."),
        "no-app" => tr!("No app can open this."),
        "timeout" => tr!("The other device isn’t responding."),
        "version" => {
            tr!("The other device has a different version of BYO/OS. Update both, then try again.")
        }
        "" | "failed" => tr!("Something went wrong. Try again."),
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
            ..Device::default()
        };
        assert_eq!(state(&device, 0), "Online");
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
        let all = include_str!("../../DAEMON.md");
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
