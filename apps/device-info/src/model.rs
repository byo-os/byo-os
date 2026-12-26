//! What there is to say about a computer: sections with groups of labels and values. How to find
//! something in them, copy them, and write them down.

use std::collections::BTreeSet;
use std::fmt::Write;

use byo_kit::out::clean;
use serde_json::{Value, json};

/// The sections: their name, title and picture, in the order in which they are shown
pub const SECTIONS: [(&str, &str, &str); 15] = [
    (
        "overview",
        "Overview",
        "sf:info.circle.fill fd:help-about fd:computer",
    ),
    ("processor", "Processor", "sf:cpu.fill fd:cpu"),
    ("memory", "Memory", "sf:memorychip.fill fd:media-flash"),
    (
        "graphics",
        "Graphics",
        "sf:cube.transparent fd:video-display",
    ),
    ("displays", "Displays", "sf:display fd:video-display"),
    (
        "storage",
        "Storage",
        "sf:internaldrive.fill fd:drive-harddisk",
    ),
    ("network", "Network", "sf:network fd:network-wired"),
    ("bluetooth", "Bluetooth", "sf:wave.3.right fd:bluetooth"),
    (
        "sound",
        "Sound",
        "sf:speaker.wave.2.fill fd:audio-volume-high",
    ),
    (
        "usb",
        "USB",
        "sf:cable.connector fd:drive-removable-media-usb",
    ),
    ("pci", "PCI", "sf:puzzlepiece.extension.fill fd:audio-card"),
    (
        "input",
        "Input devices",
        "sf:keyboard.fill fd:input-keyboard",
    ),
    ("battery", "Battery", "sf:battery.100 fd:battery"),
    (
        "sensors",
        "Sensors",
        "sf:thermometer.medium fd:temperature-symbolic fd:utilities-system-monitor",
    ),
    (
        "software",
        "Software",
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

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Row {
    pub label: String,
    pub value: String,
    /// How full or busy it is, from 0 to 1
    pub share: Option<f64>,
    /// It says which computer this is, or where, so it isn't in reports unless someone wants that.
    pub is_private: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Group {
    pub title: String,
    pub rows: Vec<Row>,
}

impl Group {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            rows: Vec::new(),
        }
    }

    fn with(mut self, label: &str, value: Option<String>, share: Option<f64>) -> Self {
        // It comes from firmware and devices, which can have anything in there.
        let value = value.unwrap_or_default();
        let value = value.split_whitespace().collect::<Vec<_>>().join(" ");
        let value = clean(&value, 8000);
        if !value.is_empty() {
            self.rows.push(Row {
                label: label.to_owned(),
                value,
                share: share.filter(|s| s.is_finite()).map(|s| s.clamp(0.0, 1.0)),
                is_private: false,
            });
        }
        self
    }

    /// Something that isn't known isn't there.
    pub fn row(self, label: &str, value: impl Into<Option<String>>) -> Self {
        self.with(label, value.into(), None)
    }

    /// With a bar
    pub fn bar(self, label: &str, value: impl Into<Option<String>>, share: Option<f64>) -> Self {
        self.with(label, value.into(), share)
    }

    pub fn private(self, label: &str, value: impl Into<Option<String>>) -> Self {
        let before = self.rows.len();
        let mut new = self.row(label, value);
        new.rows[before..]
            .iter_mut()
            .for_each(|r| r.is_private = true);
        new
    }

    pub fn value(&self, label: &str) -> Option<&str> {
        let row = self.rows.iter().find(|r| r.label == label)?;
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
    match value {
        ..10.0 => {
            let text = format!("{value:.2}");
            text.trim_end_matches('0').trim_end_matches('.').to_owned()
        }
        ..100.0 => {
            let text = format!("{value:.1}");
            text.trim_end_matches(".0").to_owned()
        }
        _ => format!("{value:.0}"),
    }
}

fn scaled(count: u64, step: f64) -> String {
    let mut value = count as f64;
    for unit in ["bytes", "kB", "MB", "GB", "TB"] {
        // What would be rounded to 1000 is in the next one.
        if value < step.min(999.5) {
            return format!("{} {unit}", round(value));
        }
        value /= step;
    }
    format!("{} PB", round(value))
}

/// As disks are sold
pub fn bytes(count: u64) -> String {
    scaled(count, 1000.0)
}

/// As memory is sold: 1 GB is 1024 MB
pub fn memory(count: u64) -> String {
    scaled(count, 1024.0)
}

pub fn hertz(count: u64) -> String {
    match count {
        1_000_000_000.. => format!("{:.2} GHz", count as f64 / 1e9),
        1_000_000.. => format!("{:.0} MHz", count as f64 / 1e6),
        _ => format!("{:.0} kHz", count as f64 / 1e3),
    }
}

pub fn percent(share: f64) -> String {
    format!("{:.0} %", share * 100.0)
}

pub fn celsius(degrees: f64) -> String {
    format!("{degrees:.0} °C")
}

pub fn duration(seconds: u64) -> String {
    let minutes = seconds / 60;
    let parts = [
        (minutes / 1440, "day"),
        (minutes / 60 % 24, "hour"),
        (minutes % 60, "minute"),
    ];
    let known = parts.iter().filter(|(count, _)| *count > 0).take(2);
    let text = known.map(|(count, unit)| match count {
        1 => format!("1 {unit}"),
        _ => format!("{count} {unit}s"),
    });
    let text: Vec<_> = text.collect();
    match text.is_empty() {
        true => "Less than a minute".to_owned(),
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
        title: group.title.clone(),
        rows: group.rows.iter().cloned().enumerate().collect(),
    });
    shown.collect()
}

/// Everything that has all of the words in it, or in the titles above
pub fn search(sections: &[(&'static str, Vec<Group>)], text: &str) -> Vec<Shown> {
    let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
    let mut found = Vec::new();
    for (section, groups) in sections {
        let section: &'static str = section;
        let title = place_of(section).map_or("", |i| SECTIONS[i].1);
        for (i, group) in groups.iter().enumerate() {
            let above = format!("{title} {}", group.title).to_lowercase();
            let rows = group.rows.iter().cloned().enumerate().filter(|(_, row)| {
                let own = format!("{} {}", row.label, row.value).to_lowercase();
                words.iter().all(|w| own.contains(w) || above.contains(w))
            });
            let rows: Vec<_> = rows.collect();
            if rows.is_empty() {
                continue;
            }
            found.push(Shown {
                section,
                group: i,
                title: match group.title.is_empty() {
                    true => title.to_owned(),
                    false => format!("{title} › {}", group.title),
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

/// Ranges as lists say them, such as `0-4 7`
pub fn ranges(text: &str, count: usize) -> Vec<usize> {
    if text == "all" {
        return (0..count).collect();
    }
    let parts = text.split([' ', ',']).filter_map(|part| {
        let (first, last) = part.split_once('-').unwrap_or((part, part));
        let (first, last): (usize, usize) = (first.parse().ok()?, last.parse().ok()?);
        Some(first..last.saturating_add(1).min(count))
    });
    parts.flatten().collect()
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
                let _ = writeln!(text, "{}: {}", row.label, row.value);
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
    let mut text = format!("Device Info, {when}\n");
    for (section, groups) in sections {
        let title = place_of(section).map_or("", |i| SECTIONS[i].1);
        let _ = write!(text, "\n\n{title}\n{}\n", "=".repeat(title.len()));
        for group in groups {
            let rows = group.rows.iter().filter(|r| may_say(r, with_private));
            let rows: Vec<_> = rows.collect();
            if rows.is_empty() {
                continue;
            }
            text.push('\n');
            if !group.title.is_empty() {
                let _ = writeln!(text, "{}", group.title);
            }
            let labels = rows.iter().map(|r| r.label.chars().count() + 1);
            let width = labels.max().unwrap_or(0);
            for row in rows {
                let label = format!("{}:", row.label);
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
                .map(|r| json!({"label": r.label, "value": r.value}))
                .collect();
            let is_empty = rows.is_empty();
            (!is_empty).then(|| json!({"title": group.title, "values": rows}))
        });
        let groups: Vec<Value> = groups.collect();
        json!({"section": section, "groups": groups})
    });
    let sections: Vec<Value> = sections.collect();
    let all = json!({"made": when, "sections": sections});
    format!("{all:#}\n")
}
