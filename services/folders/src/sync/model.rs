//! How it is with a synchronized folder, in words for people. It never only says that it waits, but always for what.

use byo_kit::formats;
use byo_kit::{tr, trn};
use byo_transfer::names::line;

/// What Syncthing says about a folder
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Status {
    pub state: String,
    pub error: String,
    /// Files and bytes that are still to come
    pub need_files: u64,
    pub need_bytes: u64,
    pub files: u64,
    pub bytes: u64,
    /// All that were ever deleted
    pub deleted: u64,
    /// How many files couldn't be updated
    pub errors: u64,
}

impl Status {
    /// From `/rest/db/status`
    pub fn parse(value: &serde_json::Value) -> Self {
        let number = |name: &str| value[name].as_u64().unwrap_or(0);
        let text = |name: &str| value[name].as_str().unwrap_or_default().to_owned();
        Self {
            state: text("state"),
            error: text("error"),
            need_files: number("needFiles") + number("needDeletes"),
            need_bytes: number("needBytes"),
            files: number("globalFiles"),
            bytes: number("globalBytes"),
            deleted: number("globalDeleted"),
            errors: number("errors").max(number("pullErrors")),
        }
    }
}

/// All that decides about the words
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Situation {
    pub status: Option<Status>,
    /// Something that has to be solved before anything can happen, in a sentence
    pub trouble: Option<String>,
    pub is_paused: bool,
    pub is_metered: bool,
    /// The names of devices that have it and that are connected
    pub online: Vec<String>,
    pub offline: Vec<String>,
    /// Seconds since anything has come or gone
    pub quiet: Option<u64>,
    /// Bytes per second, if it is known
    pub speed: u64,
    pub conflicts: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Current,
    Checking,
    Active,
    Waiting,
    Paused,
    Attention,
}

impl State {
    pub fn word(self) -> &'static str {
        match self {
            Self::Current => "current",
            Self::Checking => "checking",
            Self::Active => "active",
            Self::Waiting => "waiting",
            Self::Paused => "paused",
            Self::Attention => "attention",
        }
    }
}

fn trouble(error: &str) -> String {
    // The ones that happen, as Syncthing says them for people who know it
    let known = [
        (
            "folder marker missing",
            tr!("The folder isn’t the one that was there. Is its disk connected?"),
        ),
        (
            "folder path missing",
            tr!("The folder isn’t there. Is its disk connected?"),
        ),
        (
            "insufficient space",
            tr!("There isn’t enough space on this disk."),
        ),
        (
            "permission denied",
            tr!("You don’t have permission to change this folder."),
        ),
    ];
    let found = known.iter().find(|(part, _)| error.contains(part));
    match found {
        Some((_, text)) => (*text).to_owned(),
        None => tr!("Syncthing can’t go on: {error}", error = line(error, 200)),
    }
}

/// The state, and what people read about it
pub fn describe(now: &Situation) -> (State, String) {
    if let Some(text) = &now.trouble {
        return (State::Attention, text.clone());
    }
    if now.is_paused {
        return (State::Paused, tr!("Paused").into());
    }
    if now.is_metered {
        return (State::Paused, tr!("Paused on mobile data").into());
    }
    let Some(status) = &now.status else {
        return (State::Checking, tr!("Starting…").into());
    };
    if !status.error.is_empty() || status.state == "error" {
        return (State::Attention, trouble(&status.error));
    }
    if matches!(&*status.state, "scanning" | "cleaning") || status.state.ends_with("-waiting") {
        return (State::Checking, tr!("Looking for changes").into());
    }
    if status.errors > 0 {
        let text = trn!(
            "{count} item couldn’t be updated",
            "{count} items couldn’t be updated",
            status.errors
        );
        return (State::Attention, text);
    }
    if now.online.is_empty() {
        let text = match (&now.offline[..], now.quiet) {
            ([], _) => tr!("Not on other devices yet").into(),
            (some, quiet) => {
                let names: Vec<String> = some
                    .iter()
                    .take(3)
                    .map(|n| tr!("“{name}”", name = &**n))
                    .collect();
                let offline = trn!(
                    "{names} is offline",
                    "{names} are offline",
                    some.len(),
                    names = formats::list(&names)
                );
                match quiet {
                    Some(seconds) => {
                        // Translators: {time} is such as “5 minutes ago”.
                        let last = tr!("Last updated {time}", time = ago(seconds));
                        format!("{last} · {offline}")
                    }
                    None => offline,
                }
            }
        };
        return (State::Waiting, text);
    }
    if status.need_files > 0 {
        let text = trn!(
            "Downloading {count} item",
            "Downloading {count} items",
            status.need_files
        );
        let left = formats::left(status.need_bytes as f64 / now.speed as f64);
        let left = left.filter(|_| now.speed > 0);
        let text = match left {
            Some(left) => format!("{text} · {left}"),
            None => text,
        };
        return (State::Active, text);
    }
    if now.conflicts > 0 {
        let text = trn!(
            "{count} file has two versions",
            "{count} files have two versions",
            now.conflicts
        );
        return (State::Attention, text);
    }
    (State::Current, tr!("Up to date").into())
}

fn ago(seconds: u64) -> String {
    formats::ago(i64::try_from(seconds).unwrap_or(i64::MAX), 0)
}

/// Notices when many files are deleted at once, which is rarely what anyone wanted.
#[derive(Debug, Default)]
pub struct Guard {
    /// How many were deleted and how many there were, at some times within the last minutes
    seen: Vec<(u64, u64, u64)>,
}

/// For so long, deletions count as one.
const WINDOW: u64 = 600;

impl Guard {
    /// `time` is in seconds. Returns how many files have vanished if people should hear of it, and since when.
    pub fn look(&mut self, time: u64, status: &Status) -> Option<(u64, u64)> {
        self.seen.retain(|(t, ..)| t + WINDOW >= time && *t <= time);
        let first = self.seen.first().copied();
        if self.seen.last().is_none_or(|l| l.1 != status.deleted) {
            self.seen.push((time, status.deleted, status.files));
        }
        let (since, before, files) = first?;
        let gone = status.deleted.saturating_sub(before);
        if gone > 50 || (gone >= 5 && gone * 5 > files) {
            // Once is enough.
            self.seen = vec![(time, status.deleted, status.files)];
            return Some((gone, since));
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(state: &str, need: u64) -> Situation {
        Situation {
            status: Some(Status {
                state: state.into(),
                need_files: need,
                need_bytes: need * 1000,
                ..Status::default()
            }),
            online: vec!["Office".into()],
            ..Situation::default()
        }
    }

    #[test]
    fn words() {
        let is = |now: &Situation, state: State, text: &str| {
            assert_eq!(describe(now), (state, text.to_owned()));
        };
        is(&at("idle", 0), State::Current, "Up to date");
        is(&at("scanning", 0), State::Checking, "Looking for changes");
        is(
            &at("sync-waiting", 4),
            State::Checking,
            "Looking for changes",
        );
        is(&at("syncing", 3), State::Active, "Downloading 3 items");
        let mut off = at("idle", 0);
        off.online.clear();
        is(&off, State::Waiting, "Not on other devices yet");
        off.offline = vec!["Office".into()];
        is(&off, State::Waiting, "“Office” is offline");
        off.quiet = Some(600);
        let text = "Last updated 10 minutes ago · “Office” is offline";
        is(&off, State::Waiting, text);
        off.is_metered = true;
        is(&off, State::Paused, "Paused on mobile data");
        let mut odd = at("error", 0);
        odd.status.as_mut().unwrap().error = "folder marker missing (…)".into();
        assert_eq!(describe(&odd).0, State::Attention);
        let mut bad = at("idle", 2);
        bad.status.as_mut().unwrap().errors = 2;
        is(&bad, State::Attention, "2 items couldn’t be updated");
        let mut twice = at("idle", 0);
        twice.conflicts = 1;
        is(&twice, State::Attention, "1 file has two versions");
    }

    #[test]
    fn many_deletions() {
        let status = |files, deleted| Status {
            files,
            deleted,
            ..Status::default()
        };
        let mut guard = Guard::default();
        assert_eq!(guard.look(0, &status(1000, 10)), None);
        assert_eq!(guard.look(10, &status(980, 30)), None);
        // Slowly is still at once.
        assert_eq!(guard.look(60, &status(940, 70)), Some((60, 0)));
        assert_eq!(guard.look(61, &status(940, 70)), None);
        // Over a whole day, it is ordinary.
        let mut guard = Guard::default();
        for hour in 0..24 {
            assert_eq!(guard.look(hour * 3600, &status(1000, hour * 40)), None);
        }
        // A few of a few are many.
        let mut guard = Guard::default();
        guard.look(0, &status(20, 0));
        assert_eq!(guard.look(1, &status(12, 8)), Some((8, 0)));
    }
}
