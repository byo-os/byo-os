//! What there is to say about something that was copied, without what is in it.

use byo::Prop;
use byo_kit::out::val;
use byo_kit::props::get;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Text,
    Link,
    Color,
    Picture,
    Files,
}

impl Kind {
    pub const ALL: [Self; 5] = [
        Self::Text,
        Self::Link,
        Self::Color,
        Self::Picture,
        Self::Files,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Link => "link",
            Self::Color => "color",
            Self::Picture => "picture",
            Self::Files => "files",
        }
    }

    /// What several of them are called
    pub fn label(self) -> &'static str {
        match self {
            Self::Text => "Text",
            Self::Link => "Links",
            Self::Color => "Colors",
            Self::Picture => "Pictures",
            Self::Files => "Files",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.name() == name)
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::Text => "sf:doc.text fd:text-x-generic",
            Self::Link => "sf:link fd:insert-link",
            Self::Color => "sf:paintpalette fd:color-select",
            Self::Picture => "sf:photo fd:image-x-generic",
            Self::Files => "sf:folder fd:folder",
        }
    }
}

/// One in the list
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Row {
    pub id: u64,
    pub kind: Kind,
    /// One line. For a color, that is `#rrggbb`.
    pub title: String,
    /// The app that it is from, for people, and the ID of its `application` object. Both can be empty.
    pub app: String,
    pub icon: String,
    /// When it was copied, in seconds since 1970
    pub time: i64,
    pub bytes: u64,
    pub is_pinned: bool,
    /// It has styles, so pasting only the text is something else.
    pub is_rich: bool,
}

/// A single line, as each of them has one in an answer
pub fn one_line(text: &str) -> String {
    let shown = |c: char| if c.is_control() { ' ' } else { c };
    text.chars().map(shown).collect()
}

impl Row {
    /// The answer to `?entries`
    pub fn write_all(rows: &[Self]) -> Vec<Prop> {
        let lines = |of: &dyn Fn(&Self) -> String| {
            let all: Vec<_> = rows.iter().map(of).collect();
            all.join("\n")
        };
        let yes = |is: bool| if is { "yes" } else { "" }.to_owned();
        vec![
            val("count", rows.len().to_string()),
            val("ids", lines(&|r| r.id.to_string())),
            val("kinds", lines(&|r| r.kind.name().to_owned())),
            val("titles", lines(&|r| one_line(&r.title))),
            val("apps", lines(&|r| one_line(&r.app))),
            val("icons", lines(&|r| one_line(&r.icon))),
            val("times", lines(&|r| r.time.to_string())),
            val("sizes", lines(&|r| r.bytes.to_string())),
            val("pinned", lines(&|r| yes(r.is_pinned))),
            val("rich", lines(&|r| yes(r.is_rich))),
        ]
    }

    pub fn read_all(props: &[Prop]) -> Vec<Self> {
        let count = get(props, "count").and_then(|c| c.parse().ok());
        let names = [
            "ids", "kinds", "titles", "apps", "icons", "times", "sizes", "pinned", "rich",
        ];
        let columns = names.map(|n| {
            let all = get(props, n).unwrap_or_default().split('\n');
            all.collect::<Vec<_>>()
        });
        let read = |i: usize| {
            let get = |column: usize| columns[column].get(i).copied().unwrap_or_default();
            Some(Self {
                id: get(0).parse().ok()?,
                kind: Kind::from_name(get(1))?,
                title: get(2).to_owned(),
                app: get(3).to_owned(),
                icon: get(4).to_owned(),
                time: get(5).parse().unwrap_or(0),
                bytes: get(6).parse().unwrap_or(0),
                is_pinned: !get(7).is_empty(),
                is_rich: !get(8).is_empty(),
            })
        };
        let count: usize = count.unwrap_or(0);
        (0..count.min(columns[0].len())).filter_map(read).collect()
    }
}

/// How long ago it was
pub fn ago(seconds: i64) -> String {
    let several = |count: i64, what: &str| match count {
        1 => format!("1 {what} ago"),
        count => format!("{count} {what}s ago"),
    };
    match seconds {
        ..60 => "Just now".to_owned(),
        60..3600 => several(seconds / 60, "minute"),
        3600..86400 => several(seconds / 3600, "hour"),
        _ => several(seconds / 86400, "day"),
    }
}

pub fn size(bytes: u64) -> String {
    let value = bytes as f64;
    match value {
        ..1000.0 if bytes == 1 => "1 byte".to_owned(),
        ..1000.0 => format!("{bytes} bytes"),
        ..1e6 => format!("{:.0} KB", value / 1e3),
        _ => format!("{:.1} MB", value / 1e6),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_arrive_as_they_were() {
        let rows = [
            Row {
                id: 7,
                title: "a b=c \"x\"".into(),
                app: "Notes".into(),
                time: 12,
                bytes: 3,
                is_rich: true,
                ..Row::default()
            },
            Row {
                id: 9,
                kind: Kind::Color,
                title: "#ff0000".into(),
                is_pinned: true,
                ..Row::default()
            },
        ];
        assert_eq!(Row::read_all(&Row::write_all(&rows)), rows);
        assert_eq!(Row::read_all(&Row::write_all(&[])), []);
        assert_eq!(Row::read_all(&[]), []);
    }

    #[test]
    fn words() {
        assert_eq!(ago(-5), "Just now");
        assert_eq!(ago(61), "1 minute ago");
        assert_eq!(ago(7300), "2 hours ago");
        assert_eq!(ago(86400 * 3), "3 days ago");
        assert_eq!(size(1), "1 byte");
        assert_eq!(size(1500), "2 KB");
        assert_eq!(size(2_340_000), "2.3 MB");
    }
}
