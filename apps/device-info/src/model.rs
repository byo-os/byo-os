//! What there is to say about a computer: sections with groups of labels and values. How to find
//! something in them, copy them, and write them down.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::fmt::Write;

use byo_kit::find::simplify;
use byo_kit::formats;
use byo_kit::localized::source;
use byo_kit::out::clean;
use byo_kit::{tr, tr_later, tr_now, trn};
use serde_json::{Value, json};

/// The sections: their name, title and picture, in the order in which they are shown
pub const SECTIONS: [(&str, &str, &str); 15] = [
    (
        "overview",
        tr_later!("Overview"),
        "sf:info.circle.fill fd:help-about fd:computer",
    ),
    ("processor", tr_later!("Processor"), "sf:cpu.fill fd:cpu"),
    (
        "memory",
        tr_later!("Memory"),
        "sf:memorychip.fill fd:media-flash",
    ),
    (
        "graphics",
        // Translators: The graphics card of the computer
        tr_later!("Graphics"),
        "sf:cube.transparent fd:video-display",
    ),
    (
        "displays",
        tr_later!("Displays"),
        "sf:display fd:video-display",
    ),
    (
        "storage",
        tr_later!("Storage"),
        "sf:internaldrive.fill fd:drive-harddisk",
    ),
    (
        "network",
        tr_later!("Network"),
        "sf:network fd:network-wired",
    ),
    (
        "bluetooth",
        tr_later!("Bluetooth"),
        "sf:wave.3.right fd:bluetooth",
    ),
    (
        "sound",
        tr_later!("Sound"),
        "sf:speaker.wave.2.fill fd:audio-volume-high",
    ),
    (
        "usb",
        tr_later!("USB"),
        "sf:cable.connector fd:drive-removable-media-usb",
    ),
    (
        "pci",
        tr_later!("PCI"),
        "sf:puzzlepiece.extension.fill fd:audio-card",
    ),
    (
        "input",
        tr_later!("Input Devices"),
        "sf:keyboard.fill fd:input-keyboard",
    ),
    ("battery", tr_later!("Battery"), "sf:battery.100 fd:battery"),
    (
        "sensors",
        tr_later!("Sensors"),
        "sf:thermometer.medium fd:temperature-symbolic fd:utilities-system-monitor",
    ),
    (
        "software",
        tr_later!("Software"),
        "sf:shippingbox.fill fd:package-x-generic",
    ),
];

/// Those with values that change all the time
pub const LIVE: [&str; 8] = [
    "overview",
    "processor",
    "memory",
    "graphics",
    "storage",
    "network",
    "battery",
    "sensors",
];

/// The place of a section in [`SECTIONS`]
pub fn place_of(section: &str) -> Option<usize> {
    SECTIONS.iter().position(|(name, ..)| *name == section)
}

/// What it is called, for people
pub fn title_of(section: &str) -> &'static str {
    place_of(section).map_or("", |i| tr_now!(SECTIONS[i].1))
}

/// A name that comes from this program, which is in English and marked with `tr_later!`, so that others can also find
/// something by it, or else one that is ready to be shown
pub type Name = Cow<'static, str>;

fn shown(name: &Name) -> &str {
    match name {
        Cow::Borrowed(ours) => tr_now!(*ours),
        Cow::Owned(name) => name,
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Row {
    pub label: Name,
    pub value: String,
    /// How full or busy it is, from 0 to 1
    pub share: Option<f64>,
    /// It says which computer this is, or where, so it isn't in reports unless someone wants that.
    pub is_private: bool,
}

impl Row {
    pub fn shown_label(&self) -> &str {
        shown(&self.label)
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Group {
    pub title: Name,
    /// What kind of computer it is, in English, for the one that has a picture
    pub looks: &'static str,
    pub rows: Vec<Row>,
}

impl Group {
    pub fn new(title: impl Into<Name>) -> Self {
        Self {
            title: title.into(),
            looks: "",
            rows: Vec::new(),
        }
    }

    pub fn shown_title(&self) -> &str {
        shown(&self.title)
    }

    /// The kind of computer, marked with `tr_later!`
    pub fn kind(mut self, kind: &'static str) -> Self {
        self.looks = kind;
        self.row(tr_later!("Kind"), tr_now!(kind).to_owned())
    }

    fn with(mut self, label: impl Into<Name>, value: Option<String>, share: Option<f64>) -> Self {
        // It comes from firmware and devices, which can have anything in there.
        let value = value.unwrap_or_default();
        let value = value.split_whitespace().collect::<Vec<_>>().join(" ");
        let value = clean(&value, 8000);
        if !value.is_empty() {
            self.rows.push(Row {
                label: label.into(),
                value,
                share: share.filter(|s| s.is_finite()).map(|s| s.clamp(0.0, 1.0)),
                is_private: false,
            });
        }
        self
    }

    /// Something that isn't known isn't there.
    pub fn row(self, label: impl Into<Name>, value: impl Into<Option<String>>) -> Self {
        self.with(label, value.into(), None)
    }

    /// With a bar
    pub fn bar(
        self,
        label: impl Into<Name>,
        value: impl Into<Option<String>>,
        share: Option<f64>,
    ) -> Self {
        self.with(label, value.into(), share)
    }

    pub fn private(self, label: impl Into<Name>, value: impl Into<Option<String>>) -> Self {
        let before = self.rows.len();
        let mut new = self.row(label, value);
        new.rows[before..]
            .iter_mut()
            .for_each(|r| r.is_private = true);
        new
    }

    /// By the label in English
    pub fn value(&self, label: &str) -> Option<&str> {
        let row = self
            .rows
            .iter()
            .find(|r| source(&r.label) == source(label))?;
        Some(&row.value)
    }
}

/// Without those that have nothing in them
pub fn filled(groups: impl IntoIterator<Item = Group>) -> Vec<Group> {
    let groups = groups.into_iter();
    groups.filter(|g| !g.rows.is_empty()).collect()
}

// How values are written

fn round(value: f64) -> String {
    let digits = match value {
        ..10.0 => 2,
        ..100.0 => 1,
        _ => 0,
    };
    formats::number(value, digits)
}

/// As memory is sold: 1 GB is 1024 MB
pub fn memory(count: u64) -> String {
    const STEP: f64 = 1024.0;
    let mut value = count as f64;
    let mut unit = 0;
    // What would be rounded to 1000 is in the next one.
    while value >= 999.5 && unit < 5 {
        value /= STEP;
        unit += 1;
    }
    let size = round(value);
    match unit {
        0 => trn!("{count} byte", "{count} bytes", count),
        1 => tr!("{size} KB", size),
        2 => tr!("{size} MB", size),
        3 => tr!("{size} GB", size),
        4 => tr!("{size} TB", size),
        _ => tr!("{size} PB", size),
    }
}

/// Signs for units are the same everywhere, so they aren't translated.
pub fn hertz(count: u64) -> String {
    match count {
        1_000_000_000.. => format!("{} GHz", formats::fixed(count as f64 / 1e9, 2)),
        1_000_000.. => format!("{} MHz", formats::fixed(count as f64 / 1e6, 0)),
        _ => format!("{} kHz", formats::fixed(count as f64 / 1e3, 0)),
    }
}

pub fn percent(share: f64) -> String {
    formats::percent(share)
}

pub fn celsius(degrees: f64) -> String {
    format!("{} °C", formats::fixed(degrees, 0))
}

/// How fast something sends, in Mbit/s
pub fn rate(speed: f64) -> String {
    match speed {
        1000.0.. => format!("{} Gbit/s", formats::number(speed / 1000.0, 2)),
        _ => format!("{} Mbit/s", formats::number(speed, 1)),
    }
}

pub fn of(part: String, all: String) -> String {
    tr!("{used} of {total}", used = part, total = all)
}

pub fn duration(seconds: u64) -> String {
    let minutes = seconds / 60;
    let (days, hours, minutes) = (minutes / 1440, minutes / 60 % 24, minutes % 60);
    let parts = [
        (days > 0).then(|| trn!("{count} day", "{count} days", days)),
        (hours > 0).then(|| trn!("{count} hour", "{count} hours", hours)),
        (minutes > 0).then(|| trn!("{count} minute", "{count} minutes", minutes)),
    ];
    let text: Vec<String> = parts.into_iter().flatten().take(2).collect();
    match text.is_empty() {
        true => tr!("Less than a minute").to_owned(),
        false => text.join(", "),
    }
}

// What is shown

/// A group as it is shown, which can be without some of its rows
#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    pub section: &'static str,
    /// Which one it is in its section
    pub group: usize,
    pub title: String,
    /// Rows, and which ones they are in the group
    pub rows: Vec<(usize, Row)>,
}

pub fn show(section: &'static str, groups: &[Group]) -> Vec<Shown> {
    let groups = groups.iter().enumerate();
    let shown = groups.map(|(i, group)| Shown {
        section,
        group: i,
        title: group.shown_title().to_owned(),
        rows: group.rows.iter().cloned().enumerate().collect(),
    });
    shown.collect()
}

/// Everything that has all of the words in it, or in the titles above
pub fn search(sections: &[(&'static str, Vec<Group>)], text: &str) -> Vec<Shown> {
    let words: Vec<String> = text.split_whitespace().map(simplify).collect();
    let mut found = Vec::new();
    for (section, groups) in sections {
        let section: &'static str = section;
        let title = title_of(section);
        for (i, group) in groups.iter().enumerate() {
            let own_title = group.shown_title();
            // People may know what something is called in English, too.
            let above = simplify(&format!(
                "{title} {section} {own_title} {}",
                source(&group.title)
            ));
            let rows = group.rows.iter().cloned().enumerate().filter(|(_, row)| {
                let own = simplify(&format!(
                    "{} {} {}",
                    row.shown_label(),
                    source(&row.label),
                    row.value
                ));
                words.iter().all(|w| own.contains(w) || above.contains(w))
            });
            let rows: Vec<_> = rows.collect();
            if rows.is_empty() {
                continue;
            }
            found.push(Shown {
                section,
                group: i,
                title: match own_title.is_empty() {
                    true => title.to_owned(),
                    false => format!("{title} › {own_title}"),
                },
                rows,
            });
        }
    }
    found
}

/// One line of the list. All are as high as each other, so a long value has several.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    /// Which of the groups that are shown
    pub at: usize,
    /// Which of its rows, or none for the title
    pub row: Option<usize>,
    pub text: String,
    /// It isn't the first one of its value.
    pub goes_on: bool,
}

/// Break a text between words, or in a word that is longer than a line.
fn wrap(text: &str, most: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    let mut length = 0;
    for word in text.split(' ') {
        let mut word: Vec<char> = word.chars().collect();
        if length > 0 && length + 1 + word.len() > most {
            lines.push(String::new());
            length = 0;
        }
        while word.len() > most {
            let rest = word.split_off(most);
            lines.last_mut().expect("there is one").extend(word);
            lines.push(String::new());
            word = rest;
        }
        let line = lines.last_mut().expect("there is one");
        if length > 0 {
            line.push(' ');
            length += 1;
        }
        length += word.len();
        line.extend(word);
    }
    lines
}

pub fn lines(shown: &[Shown], most: usize) -> Vec<Line> {
    let mut lines = Vec::new();
    for (at, group) in shown.iter().enumerate() {
        if !group.title.is_empty() {
            lines.push(Line {
                at,
                row: None,
                text: group.title.clone(),
                goes_on: false,
            });
        }
        for (i, (_, row)) in group.rows.iter().enumerate() {
            let parts = match row.share {
                // It is short, and has a bar next to it.
                Some(_) => vec![row.value.clone()],
                None => wrap(&row.value, most.max(8)),
            };
            lines.extend(parts.into_iter().enumerate().map(|(n, text)| Line {
                at,
                row: Some(i),
                text,
                goes_on: n > 0,
            }));
        }
    }
    lines
}

/// The text of some lines. A single value is only that. A title stands for all that is below it.
pub fn copy(shown: &[Shown], lines: &[Line], chosen: &[usize]) -> String {
    let chosen = chosen.iter().filter_map(|i| lines.get(*i));
    let mut rows: BTreeSet<(usize, Option<usize>)> = BTreeSet::new();
    for line in chosen {
        rows.insert((line.at, line.row));
        if line.row.is_none() {
            rows.extend((0..shown[line.at].rows.len()).map(|i| (line.at, Some(i))));
        }
    }
    if let [(at, Some(i))] = rows.iter().copied().collect::<Vec<_>>()[..] {
        return shown[at].rows[i].1.value.clone();
    }
    let mut text = String::new();
    for (at, row) in rows {
        let group = &shown[at];
        match row {
            None => {
                let gap = if text.is_empty() { "" } else { "\n" };
                let _ = writeln!(text, "{gap}{}", group.title);
            }
            Some(i) => {
                let row = &group.rows[i].1;
                let _ = writeln!(text, "{}: {}", row.shown_label(), row.value);
            }
        }
    }
    text
}

// Reports

fn may_say(row: &Row, with_private: bool) -> bool {
    with_private || !row.is_private
}

pub fn report_text(
    sections: &[(&'static str, Vec<Group>)],
    when: &str,
    with_private: bool,
) -> String {
    let mut text = tr!("Device Info, {time}", time = when) + "\n";
    for (section, groups) in sections {
        let title = title_of(section);
        let _ = write!(text, "\n\n{title}\n{}\n", "=".repeat(title.chars().count()));
        for group in groups {
            let rows = group.rows.iter().filter(|r| may_say(r, with_private));
            let rows: Vec<_> = rows.collect();
            if rows.is_empty() {
                continue;
            }
            text.push('\n');
            if !group.title.is_empty() {
                let _ = writeln!(text, "{}", group.shown_title());
            }
            let labels = rows.iter().map(|r| r.shown_label().chars().count() + 1);
            let width = labels.max().unwrap_or(0);
            for row in rows {
                let label = format!("{}:", row.shown_label());
                let _ = writeln!(text, "  {label:width$} {}", row.value);
            }
        }
    }
    text
}

pub fn report_json(
    sections: &[(&'static str, Vec<Group>)],
    when: &str,
    with_private: bool,
) -> String {
    let sections = sections.iter().map(|(section, groups)| {
        let groups = groups.iter().filter_map(|group| {
            let rows = group.rows.iter().filter(|r| may_say(r, with_private));
            let rows: Vec<Value> = rows
                .map(|r| json!({"label": r.shown_label(), "value": r.value}))
                .collect();
            let is_empty = rows.is_empty();
            (!is_empty).then(|| json!({"title": group.shown_title(), "values": rows}))
        });
        let groups: Vec<Value> = groups.collect();
        json!({"section": section, "groups": groups})
    });
    let sections: Vec<Value> = sections.collect();
    let all = json!({"made": when, "sections": sections});
    format!("{all:#}\n")
}
