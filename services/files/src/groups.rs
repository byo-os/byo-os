//! What files have in common, for stacks of them.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::folder::Entry;
use byo_kit::{tr, tr_later};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Grouping {
    #[default]
    None,
    Kind,
    Opened,
    Added,
    Modified,
    Created,
    Size,
    Name,
    Tags,
    App,
}

pub const GROUPINGS: [(Grouping, &str, &str); 10] = [
    (Grouping::None, "none", tr_later!("None")),
    (Grouping::Kind, "kind", tr_later!("Kind")),
    (Grouping::Opened, "opened", tr_later!("Date Last Opened")),
    (Grouping::Added, "added", tr_later!("Date Added")),
    (Grouping::Modified, "modified", tr_later!("Date Modified")),
    (Grouping::Created, "created", tr_later!("Date Created")),
    (Grouping::Size, "size", tr_later!("Size")),
    (Grouping::Name, "name", tr_later!("Name")),
    (Grouping::Tags, "tags", tr_later!("Tags")),
    (Grouping::App, "app", tr_later!("Application")),
];

/// What comes after all others
const LAST: u32 = u32::MAX;

/// What a stack is called that a file of a kind belongs to
fn kind_group(kind: &str) -> &'static str {
    const DOCUMENTS: [&str; 8] = [
        "application/pdf",
        "application/msword",
        "application/vnd.",
        "application/rtf",
        "application/epub",
        "application/json",
        "application/xml",
        "text/",
    ];
    const ARCHIVES: [&str; 6] = ["zip", "tar", "gzip", "7z", "rar", "compress"];
    match kind.split('/').next() {
        Some("image") => tr!("Images"),
        Some("video") => tr!("Videos"),
        Some("audio") => tr!("Audio"),
        Some("font") => tr!("Fonts"),
        _ if ARCHIVES.iter().any(|a| kind.contains(a)) => tr!("Archives"),
        _ if DOCUMENTS.iter().any(|d| kind.starts_with(d)) => tr!("Documents"),
        _ => tr!("Other"),
    }
}

fn size_group(size: u64) -> (u32, &'static str) {
    const KB: u64 = 1000;
    match size {
        0..KB => (0, tr!("Up to 1 KB")),
        s if s < 1000 * KB => (1, tr!("1 KB to 1 MB")),
        s if s < 100_000 * KB => (2, tr!("1 to 100 MB")),
        s if s < 1_000_000 * KB => (3, tr!("100 MB to 1 GB")),
        _ => (4, tr!("More than 1 GB")),
    }
}

fn time_group(time: Option<SystemTime>, now: &jiff::Zoned) -> (u32, String) {
    let time = time.and_then(|t| jiff::Timestamp::try_from(t).ok());
    let Some(day) = time.map(|t| t.to_zoned(now.time_zone().clone()).date()) else {
        return (LAST, tr!("No date").to_owned());
    };
    let ago = day.until(now.date()).map_or(0, |span| span.get_days());
    let (rank, label) = match ago {
        // Clocks of other computers can be ahead.
        ..=0 => (0, tr!("Today")),
        1 => (1, tr!("Yesterday")),
        2..=7 => (2, tr!("Previous 7 days")),
        8..=30 => (3, tr!("Previous 30 days")),
        _ => {
            let year = i32::from(day.year());
            return (20_000_u32.saturating_add_signed(-year), year.to_string());
        }
    };
    (rank, label.to_owned())
}

fn name_group(name: &str) -> (u32, String) {
    match name.trim_start_matches('.').chars().next() {
        Some(c) if c.is_numeric() => (0, "0–9".to_owned()),
        Some(c) if c.is_alphabetic() => (1, c.to_uppercase().collect()),
        _ => (LAST, tr!("Other").to_owned()),
    }
}

impl Grouping {
    /// `true` is what it was before there were several.
    pub fn parse(name: &str) -> Self {
        let found = GROUPINGS.iter().find(|(_, n, _)| *n == name);
        match name {
            "false" => Self::None,
            _ => found.map_or(Self::Kind, |(g, ..)| *g),
        }
    }

    pub fn name(self) -> &'static str {
        let found = GROUPINGS.iter().find(|(g, ..)| *g == self);
        found.map_or("none", |(_, name, _)| name)
    }

    /// The stack for a file: stacks are in the order of the number, and then of the name.
    pub fn stack_of(
        self,
        file: &Entry,
        added: Option<SystemTime>,
        now: &jiff::Zoned,
    ) -> (u32, String) {
        let or = |name: Option<&String>, other: &str| match name {
            Some(name) => (0, name.clone()),
            None => (LAST, other.to_owned()),
        };
        match self {
            Self::None | Self::Kind => (0, kind_group(file.kind).to_owned()),
            Self::Opened => time_group(file.facts.opened, now),
            Self::Added => time_group(added, now),
            Self::Modified => time_group(file.modified, now),
            Self::Created => time_group(file.facts.created, now),
            Self::Size => {
                let (rank, label) = size_group(file.size);
                (rank, label.to_owned())
            }
            Self::Name => name_group(&file.name),
            Self::Tags => or(file.facts.tags.first(), tr!("No tags")),
            Self::App => or(file.facts.app.as_ref(), tr!("Unknown app")),
        }
    }

    /// Whether any of these files says what it takes
    pub fn is_known<'a>(self, mut files: impl Iterator<Item = &'a Entry>, has_added: bool) -> bool {
        match self {
            Self::Opened => files.any(|f| f.facts.opened.is_some()),
            Self::Added => has_added,
            Self::Created => files.any(|f| f.facts.created.is_some()),
            Self::Tags => files.any(|f| !f.facts.tags.is_empty()),
            Self::App => files.any(|f| f.facts.app.is_some()),
            _ => true,
        }
    }
}

/// How long after the first file the last one comes out of a stack at most, and how long after each
/// other they do with few of them, in milliseconds
const LATEST: usize = 250;
const APART: usize = 20;

/// When one of `count` files begins to move, so that they come out of a stack one after the other. They
/// go back in the other order.
pub fn delay(at: usize, count: usize) -> usize {
    match count.saturating_sub(1) {
        0 => 0,
        // With very many, some begin at the same time.
        last => at * (APART * last).min(LATEST) / last,
    }
}

/// The `transition` of files that get somewhere else. They slow down, and don't go too far.
pub fn moving(places: &[&str], delay: usize) -> String {
    let places = places.iter().chain(&["scale"]);
    let moves = places.map(|name| format!("{name} 280ms ease-out {delay}ms"));
    let moves = moves.collect::<Vec<_>>().join(", ");
    format!("{moves}, opacity 120ms ease-out {delay}ms")
}

/// What stands for a stack where paths of files are expected. No file can have that.
pub fn path_of(label: &str) -> PathBuf {
    PathBuf::from(format!("\0{label}"))
}

/// That of a stack in a folder. Several can be shown in a tree, with stacks of the same name.
pub fn path_in(folder: &Path, label: &str) -> PathBuf {
    let mut path = std::ffi::OsString::from("\0");
    path.push(folder);
    path.push("\0");
    path.push(label);
    path.into()
}

pub fn is_stack(path: &Path) -> bool {
    path.as_os_str().as_encoded_bytes().starts_with(b"\0")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn file(name: &str, kind: &'static str) -> Entry {
        let mut entry = Entry::group(name, format!("/x/{name}").into());
        entry.kind = kind;
        entry
    }

    #[test]
    fn kinds_sizes_and_names() {
        let now: jiff::Zoned = "2026-12-25T12:00[UTC]".parse().unwrap();
        let of = |g: Grouping, f: &Entry| g.stack_of(f, None, &now).1;
        let mut zip = file("10.zip", "application/zip");
        assert_eq!(of(Grouping::Kind, &zip), "Archives");
        assert_eq!(of(Grouping::Name, &zip), "0–9");
        assert_eq!(of(Grouping::Size, &zip), "Up to 1 KB");
        zip.size = 1000;
        assert_eq!(of(Grouping::Size, &zip), "1 KB to 1 MB");
        zip.size = 2_000_000_000;
        assert_eq!(of(Grouping::Size, &zip), "More than 1 GB");
        assert_eq!(of(Grouping::Name, &file("émile", "text/plain")), "É");
        assert_eq!(of(Grouping::Name, &file("_x", "text/plain")), "Other");
    }

    #[test]
    fn dates() {
        let now: jiff::Zoned = "2026-12-25T12:00[UTC]".parse().unwrap();
        let of = |time: &str| {
            let time: jiff::Timestamp = time.parse().unwrap();
            time_group(Some(time.into()), &now)
        };
        assert_eq!(of("2026-12-25T00:00:00Z").1, "Today");
        assert_eq!(of("2027-01-01T00:00:00Z").1, "Today");
        assert_eq!(of("2026-12-24T23:59:00Z").1, "Yesterday");
        assert_eq!(of("2026-12-18T12:00:00Z").1, "Previous 7 days");
        assert_eq!(of("2026-12-17T12:00:00Z").1, "Previous 30 days");
        assert_eq!(of("2026-10-01T12:00:00Z").1, "2026");
        // New ones are first.
        assert!(of("2025-10-01T12:00:00Z") < of("2024-10-01T12:00:00Z"));
        assert!(of("1999-10-01T12:00:00Z") < time_group(None, &now));
    }

    #[test]
    fn only_what_is_known() {
        let now: jiff::Zoned = "2026-12-25T12:00[UTC]".parse().unwrap();
        let mut a = file("a", "text/plain");
        let b = a.clone();
        assert!(!Grouping::Tags.is_known([&a, &b].into_iter(), true));
        a.facts.tags = vec!["work".into(), "red".into()];
        a.facts.created = Some(SystemTime::UNIX_EPOCH + Duration::from_secs(1));
        assert!(Grouping::Tags.is_known([&a, &b].into_iter(), true));
        assert!(!Grouping::App.is_known([&a, &b].into_iter(), true));
        assert!(!Grouping::Added.is_known([&a].into_iter(), false));
        assert_eq!(Grouping::Tags.stack_of(&a, None, &now).1, "work");
        let others = Grouping::Tags.stack_of(&b, None, &now);
        assert_eq!(others, (LAST, "No tags".to_owned()));
        assert_eq!(Grouping::Created.stack_of(&a, None, &now).1, "1970");
    }

    #[test]
    fn one_after_the_other() {
        assert_eq!([0, 1, 2].map(|i| delay(i, 3)), [0, 20, 40]);
        assert_eq!(
            (delay(0, 1), delay(99, 100), delay(999, 1000)),
            (0, 250, 250)
        );
        assert!(moving(&["left"], 40).starts_with("left 280ms ease-out 40ms, scale "));
    }

    #[test]
    fn names_of_groupings() {
        for (grouping, name, _) in GROUPINGS {
            assert_eq!(Grouping::parse(name), grouping);
            assert_eq!(grouping.name(), name);
        }
        assert_eq!(Grouping::parse("true"), Grouping::Kind);
        assert_eq!(Grouping::parse("false"), Grouping::None);
        assert!(is_stack(&path_of("Today")) && !is_stack("/a".as_ref()));
        let [a, b] = ["/a", "/b"].map(|f| path_in(f.as_ref(), "Today"));
        assert!(is_stack(&a) && a != b);
    }
}
