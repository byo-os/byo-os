//! What there is to say about something that was copied, without what is in it.

use byo::Prop;
use byo_kit::formats;
use byo_kit::out::{lines, val};
use byo_kit::props::get;
use byo_kit::tr;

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
            Self::Text => tr!("Text"),
            Self::Link => tr!("Links"),
            Self::Color => tr!("Colors"),
            Self::Picture => tr!("Images"),
            Self::Files => tr!("Files"),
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
    /// How long ago it was copied
    pub fn ago(&self, now: i64) -> String {
        formats::capital(&formats::ago(now, self.time))
    }

    /// The answer to `?entries`
    pub fn write_all(rows: &[Self]) -> Vec<Prop> {
        let yes = |is: bool| if is { "yes" } else { "" }.to_owned();
        vec![
            val("count", rows.len().to_string()),
            lines("ids", rows, |r| r.id.to_string()),
            lines("kinds", rows, |r| r.kind.name().to_owned()),
            lines("titles", rows, |r| one_line(&r.title)),
            lines("apps", rows, |r| one_line(&r.app)),
            lines("icons", rows, |r| one_line(&r.icon)),
            lines("times", rows, |r| r.time.to_string()),
            lines("sizes", rows, |r| r.bytes.to_string()),
            lines("pinned", rows, |r| yes(r.is_pinned)),
            lines("rich", rows, |r| yes(r.is_rich)),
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
}
