//! Values as people see and type them, and as they are in a TOML file.

use byo_kit::{tr, tr_later, tr_now, trn};
use toml_edit::{Array, Datetime, DocumentMut, InlineTable, Item, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Text,
    Number,
    Switch,
    Date,
    List,
    Table,
}

/// Their names in the interface
pub static KINDS: [(Kind, &str, &str); 6] = [
    (Kind::Text, "text", tr_later!("Text")),
    // Translators: A kind of value
    (Kind::Number, "number", tr_later!("Number")),
    (Kind::Switch, "switch", tr_later!("Boolean")),
    (Kind::Date, "date", tr_later!("Date")),
    (Kind::List, "list", tr_later!("List")),
    // Translators: A kind of value in a file: names with values
    (Kind::Table, "table", tr_later!("Table")),
];

impl Kind {
    pub fn of(value: &Value) -> Self {
        match value {
            Value::String(_) => Self::Text,
            Value::Integer(_) | Value::Float(_) => Self::Number,
            Value::Boolean(_) => Self::Switch,
            Value::Datetime(_) => Self::Date,
            Value::Array(_) => Self::List,
            Value::InlineTable(_) => Self::Table,
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        let mut kinds = KINDS.iter();
        kinds.find(|(_, n, _)| *n == name).map(|k| k.0)
    }

    fn entry(self) -> &'static (Self, &'static str, &'static str) {
        let mut kinds = KINDS.iter();
        kinds.find(|k| k.0 == self).expect("all are there")
    }

    pub fn name(self) -> &'static str {
        self.entry().1
    }

    pub fn label(self) -> &'static str {
        tr_now!(self.entry().2)
    }

    /// What a new key of this type has at first. `now` is for dates.
    pub fn empty(self, now: Datetime) -> Value {
        match self {
            Self::Text => "".into(),
            Self::Number => 0.into(),
            Self::Switch => false.into(),
            Self::Date => now.into(),
            Self::List => Array::new().into(),
            Self::Table => InlineTable::new().into(),
        }
    }
}

/// What the icon of a value shows, which can say more than its type
#[derive(Debug, Clone, PartialEq)]
pub enum Look {
    Folder,
    Text,
    Number,
    Switch,
    Date,
    List,
    /// `#rrggbb`
    Color(String),
    /// Where a file or folder is
    Path,
}

impl Look {
    pub fn of(value: &Value) -> Self {
        match Kind::of(value) {
            Kind::Text => match value.as_str().unwrap_or_default() {
                text if is_color(text) => Self::Color(text.to_owned()),
                text if is_path(text) => Self::Path,
                _ => Self::Text,
            },
            Kind::Number => Self::Number,
            Kind::Switch => Self::Switch,
            Kind::Date => Self::Date,
            Kind::List => Self::List,
            Kind::Table => Self::Folder,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Folder => Kind::Table.label(),
            Self::Text => Kind::Text.label(),
            Self::Number => Kind::Number.label(),
            Self::Switch => Kind::Switch.label(),
            Self::Date => Kind::Date.label(),
            Self::List => Kind::List.label(),
            Self::Color(_) => tr!("Color"),
            Self::Path => tr!("Path"),
        }
    }
}

fn is_color(text: &str) -> bool {
    let digits = text.strip_prefix('#').unwrap_or_default();
    matches!(digits.len(), 3 | 6 | 8) && digits.chars().all(|c| c.is_ascii_hexdigit())
}

fn is_path(text: &str) -> bool {
    let is_start = text.starts_with(['/', '~']) && text.contains('/') && !text.starts_with("//");
    (is_start || text.starts_with("file://")) && !text.contains(['\n', '\r'])
}

/// The type as those who write TOML files know it
pub fn toml_type(value: &Value) -> &'static str {
    match value {
        Value::String(_) => "string",
        Value::Integer(_) => "integer",
        Value::Float(_) => "float",
        Value::Boolean(_) => "boolean",
        Value::Datetime(date) => match (date.value().date, date.value().time) {
            (Some(_), Some(_)) => "date-time",
            (Some(_), None) => "date",
            _ => "time",
        },
        Value::Array(_) => "array",
        Value::InlineTable(_) => "table",
    }
}

/// How a value is edited
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Text,
    Number,
    Switch,
    Date,
    /// A list with a text in each line
    Texts,
    /// One with a number, date or so in each line
    Scalars,
    /// Any other list, as it is written in a file
    Raw,
    /// What is in it has editors of its own.
    Table,
}

impl Shape {
    pub fn of(value: &Value) -> Self {
        match value {
            Value::String(_) => Self::Text,
            Value::Integer(_) | Value::Float(_) => Self::Number,
            Value::Boolean(_) => Self::Switch,
            Value::Datetime(_) => Self::Date,
            Value::InlineTable(_) => Self::Table,
            Value::Array(all) => {
                // Lines without anything in them don't count, so such a text would be lost.
                let fits = |v: &Value| {
                    let text = v.as_str();
                    text.is_some_and(|t| !t.trim().is_empty() && !t.contains(['\n', '\r']))
                };
                let is_scalar = |v: &Value| !(v.is_str() || v.is_array() || v.is_inline_table());
                if all.iter().all(fits) {
                    Self::Texts
                } else if all.iter().all(is_scalar) {
                    Self::Scalars
                } else {
                    Self::Raw
                }
            }
        }
    }

    /// Whether Enter begins another line
    pub fn has_lines(self) -> bool {
        matches!(self, Self::Texts | Self::Scalars | Self::Raw)
    }

    /// What is in the text field
    pub fn show(self, value: &Value) -> String {
        match (self, value) {
            (Self::Texts | Self::Scalars, Value::Array(all)) => {
                all.iter().map(plain).collect::<Vec<_>>().join("\n")
            }
            (Self::Raw, Value::Array(all)) => {
                let lines = all.iter().map(|v| format!("  {},\n", written(v)));
                format!("[\n{}]", lines.collect::<String>())
            }
            _ => plain(value),
        }
    }

    /// What someone meant with what they have typed
    pub fn read(self, text: &str) -> Result<Value, String> {
        let lines = || text.lines().filter(|l| !l.trim().is_empty());
        match self {
            Self::Text => Ok(text.into()),
            Self::Number => number(text),
            Self::Switch => match text.trim().to_lowercase().as_str() {
                "true" | "yes" | "on" | "1" => Ok(true.into()),
                "false" | "no" | "off" | "0" => Ok(false.into()),
                _ => Err(tr!("“{text}” isn’t true or false", text = text.trim())),
            },
            Self::Date => date(text).map(Value::from),
            Self::Texts => Ok(Value::Array(lines().collect())),
            Self::Scalars => {
                let all = lines().map(|line| {
                    let line = line.trim();
                    let found = number(line).or_else(|_| Self::Switch.read(line));
                    let found = found.or_else(|_| Self::Date.read(line));
                    found.map_err(|_| tr!("“{line}” isn’t a number, but the other items are", line))
                });
                Ok(Value::Array(all.collect::<Result<_, _>>()?))
            }
            Self::Raw => match text.trim().parse::<Value>() {
                Ok(value) if value.is_array() => Ok(clean(&value)),
                Ok(_) => Err(tr!("Lists start with [ and end with ]").into()),
                Err(e) => Err(reason(&e)),
            },
            Self::Table => {
                let document = text.parse::<DocumentMut>();
                let table = document.map_err(|e| reason(&e))?.into_table();
                Ok(clean(&table.into_inline_table().into()))
            }
        }
    }
}

/// What is wrong with some TOML, without the drawing of where it is
pub fn reason(error: &toml_edit::TomlError) -> String {
    let message = error.message().trim();
    let line = message.lines().next().unwrap_or_default();
    match line {
        "" => tr!("The value is incomplete").to_owned(),
        line => line.to_owned(),
    }
}

fn number(text: &str) -> Result<Value, String> {
    let text = text.trim();
    if let Ok(whole) = text.parse::<i64>() {
        return Ok(whole.into());
    }
    // Such as 0xff, 1_000 and inf
    let written = text.parse::<Value>().ok();
    if let Some(value) = written.filter(|v| v.is_integer() || v.is_float()) {
        return Ok(value);
    }
    let number = text.parse::<f64>().ok().filter(|n| n.is_finite());
    number
        .map(Value::from)
        .ok_or_else(|| tr!("“{text}” isn’t a number", text))
}

/// A whole number that someone has typed, as `0xff` or `255`, if it can be both
pub fn based(text: &str, is_hex: bool) -> Option<String> {
    let whole = number(text).ok()?.as_integer().filter(|n| *n >= 0)?;
    Some(match is_hex {
        true => format!("0x{whole:x}"),
        false => whole.to_string(),
    })
}

/// Whether two values are the same, however they are written
pub fn is_same(one: &Value, other: &Value) -> bool {
    let whole = one.as_integer().zip(other.as_integer());
    whole.is_some_and(|(a, b)| a == b) || written(one) == written(other)
}

/// With a space between date and time, and without the seconds, as most people write it
fn date(text: &str) -> Result<Datetime, String> {
    let text = text.trim();
    let wrong =
        || format!("“{text}” isn’t a date or time, such as 2026-12-24, 2026-12-24 18:00 or 18:00");
    let (day, time) = match text.split_once([' ', 'T', 't']) {
        Some((day, time)) => (Some(day), time.trim()),
        None if text.contains(':') => (None, text),
        None => return text.parse().map_err(|_| wrong()),
    };
    // What is after it is the time zone.
    let end = time.find(['Z', 'z', '+', '-']).unwrap_or(time.len());
    let (time, zone) = time.split_at(end);
    let seconds = match time.matches(':').count() {
        1 => ":00",
        _ => "",
    };
    let day = day.map(|d| format!("{d}T")).unwrap_or_default();
    let zone = zone.to_uppercase();
    let whole = format!("{day}{time}{seconds}{zone}");
    whole.parse().map_err(|_| wrong())
}

/// Without comments, and with the usual spaces
pub fn clean(value: &Value) -> Value {
    let mut value = match value {
        Value::Array(all) => Value::Array(all.iter().map(clean).collect()),
        Value::InlineTable(table) => {
            let all = table.iter().map(|(key, value)| (key, clean(value)));
            Value::InlineTable(all.collect())
        }
        other => other.clone(),
    };
    value.decor_mut().clear();
    value
}

/// A value of any kind in a file, also a table with a header
pub fn of_item(item: &Item) -> Option<Value> {
    Some(clean(&item.clone().into_value().ok()?))
}

/// As it is in a TOML file
pub fn written(value: &Value) -> String {
    clean(value).to_string().trim().to_owned()
}

/// Without quotes around a text
fn plain(value: &Value) -> String {
    match value.as_str() {
        Some(text) => text.to_owned(),
        None => written(value),
    }
}

/// `3 keys`, as in a table or a domain
pub fn keys(count: usize) -> String {
    trn!("{count} key", "{count} keys", count)
}

/// In a single line, for tables and lists of keys
pub fn short(value: &Value) -> String {
    const MOST: usize = 200;
    let text = match value {
        Value::Array(all) => {
            let some = all.iter().take(MOST).map(plain);
            some.collect::<Vec<_>>().join(", ")
        }
        Value::InlineTable(table) => keys(table.len()),
        other => plain(other),
    };
    let text = text.replace(['\n', '\r', '\t'], " ");
    byo_kit::page::cut(&text, MOST)
}

/// The same with another type, as far as that makes sense
pub fn convert(value: &Value, kind: Kind, now: Datetime) -> Value {
    if Kind::of(value) == kind {
        return clean(value);
    }
    let text = match value {
        Value::Array(all) => all.iter().map(plain).collect::<Vec<_>>().join(", "),
        Value::Boolean(is_on) if kind == Kind::Number => i64::from(*is_on.value()).to_string(),
        other => plain(other),
    };
    let new = match kind {
        Kind::Text => Shape::Text.read(&text).ok(),
        Kind::Number => Shape::Number.read(&text).ok(),
        Kind::Switch => Shape::Switch.read(&text).ok(),
        Kind::Date => Shape::Date.read(&text).ok(),
        Kind::Table => Shape::Table.read(&text).ok(),
        Kind::List => match value {
            Value::String(_) => Shape::Texts.read(&text).ok(),
            Value::InlineTable(table) if table.is_empty() => None,
            other => Some(Value::Array(std::iter::once(clean(other)).collect())),
        },
    };
    new.unwrap_or_else(|| kind.empty(now))
}

fn quoted(text: &str) -> String {
    let is_plain = |c: char| c.is_ascii_alphanumeric() || "-_./:@%+,=".contains(c);
    match !text.is_empty() && text.chars().all(is_plain) {
        true => text.to_owned(),
        false => format!("'{}'", text.replace('\'', r"'\''")),
    }
}

/// What to type into a terminal to set a key, which can't be in a table
pub fn command(domain: &str, key: &str, value: &Value) -> String {
    let (kind, words) = match (Shape::of(value), value) {
        (Shape::Text, _) => ("string", vec![plain(value)]),
        // The command only knows ordinary numbers.
        (Shape::Number, _) if plain(value).parse::<f64>().is_ok_and(f64::is_finite) => {
            ("number", vec![plain(value)])
        }
        (Shape::Switch, _) => ("bool", vec![plain(value)]),
        (Shape::Texts, Value::Array(all)) => ("list", all.iter().map(plain).collect()),
        _ => ("toml", vec![written(value)]),
    };
    // An empty list has no words, which isn't a command.
    let (kind, words) = match words.is_empty() {
        true => ("toml", vec![written(value)]),
        false => (kind, words),
    };
    let words: Vec<_> = words.iter().map(|w| quoted(w)).collect();
    let (domain, key) = (quoted(domain), quoted(key));
    format!(
        "byo-settings write {domain} {key} -{kind} {}",
        words.join(" ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(text: &str) -> Value {
        text.parse().unwrap()
    }

    fn now() -> Datetime {
        "2026-12-24T18:00:00".parse().unwrap()
    }

    #[test]
    fn what_people_type() {
        let read = |shape: Shape, text: &str| shape.read(text).map(|v| written(&v));
        assert_eq!(read(Shape::Number, " 12 ").unwrap(), "12");
        assert_eq!(read(Shape::Number, "1.50").unwrap(), "1.50");
        assert_eq!(read(Shape::Number, ".5").unwrap(), "0.5");
        assert_eq!(read(Shape::Number, "0xff").unwrap(), "0xff");
        assert!(read(Shape::Number, "true").is_err() && read(Shape::Number, "").is_err());
        assert_eq!(read(Shape::Switch, "Yes").unwrap(), "true");
        assert_eq!(read(Shape::Text, "a \"b\"").unwrap(), "'a \"b\"'");
        assert_eq!(read(Shape::Date, "2026-12-24").unwrap(), "2026-12-24");
        assert_eq!(read(Shape::Date, "18:00").unwrap(), "18:00:00");
        let time = read(Shape::Date, "2026-12-24 18:00+01:00").unwrap();
        assert_eq!(time, "2026-12-24T18:00:00+01:00");
        assert!(read(Shape::Date, "2026-13-24").is_err() && read(Shape::Date, "soon").is_err());
        assert_eq!(read(Shape::Texts, "a\n\nb c\n").unwrap(), r#"["a", "b c"]"#);
        assert_eq!(read(Shape::Scalars, "1\n2.5\n").unwrap(), "[1, 2.5]");
        assert!(read(Shape::Scalars, "1\nx").unwrap_err().contains("“x”"));
        assert_eq!(
            read(Shape::Raw, "[\n 1, # one\n 'a',\n]").unwrap(),
            "[1, 'a']"
        );
        assert!(read(Shape::Raw, "1").is_err() && read(Shape::Raw, "[1").is_err());
        assert_eq!(read(Shape::Table, "a = 1").unwrap(), "{ a = 1 }");
    }

    #[test]
    fn what_they_see() {
        let show = |text: &str| {
            let value = value(text);
            (Shape::of(&value), Shape::of(&value).show(&value))
        };
        assert_eq!(show("'a'"), (Shape::Text, "a".into()));
        assert_eq!(show("['a', 'b']"), (Shape::Texts, "a\nb".into()));
        assert_eq!(show("[]"), (Shape::Texts, String::new()));
        assert_eq!(show("[1, 2]"), (Shape::Scalars, "1\n2".into()));
        // A text that is empty would be lost otherwise.
        assert_eq!(show("['', 'b']").0, Shape::Raw);
        let (shape, text) = show("[{ a = 1 }, 2]");
        assert_eq!((shape, &*text), (Shape::Raw, "[\n  { a = 1 },\n  2,\n]"));
        assert_eq!(written(&shape.read(&text).unwrap()), "[{ a = 1 }, 2]");
        assert_eq!(short(&value("['a', 1]")), "a, 1");
        assert_eq!(short(&value("{ a = 1 }")), "1 key");
        assert_eq!(short(&value("\"a\\nb\"")), "a b");
    }

    #[test]
    fn icons_and_types() {
        let look = |text: &str| Look::of(&value(text));
        assert_eq!(look("'#3b82f6'"), Look::Color("#3b82f6".into()));
        assert_eq!(look("'#1 of all'"), Look::Text);
        assert_eq!(look("'#añb'"), Look::Text);
        assert_eq!(look("'/usr/share/a.png'"), Look::Path);
        assert_eq!(look("'~/Pictures'"), Look::Path);
        assert_eq!(look("'~'"), Look::Text);
        assert_eq!(look("'// no'"), Look::Text);
        assert_eq!(look("''"), Look::Text);
        assert_eq!(look("{ a = 1 }"), Look::Folder);
        assert_eq!(toml_type(&value("1.0")), "float");
        assert_eq!(toml_type(&value("18:00:00")), "time");
        assert_eq!(toml_type(&value("2026-12-24T18:00:00Z")), "date-time");
    }

    #[test]
    fn hexadecimal() {
        assert_eq!(based("64", true).as_deref(), Some("0x40"));
        assert_eq!(based(" 0xFF", false).as_deref(), Some("255"));
        assert_eq!(based("-1", true), None);
        assert_eq!(based("1.5", true), None);
        assert_eq!(based("x", false), None);
        assert!(is_same(&value("0x40"), &value("64")));
        assert!(!is_same(&value("'64'"), &value("64")));
        assert!(is_same(&value("[1,2]"), &value("[1, 2]")));
    }

    #[test]
    fn other_types() {
        let to = |text: &str, kind| written(&convert(&value(text), kind, now()));
        assert_eq!(to("'5'", Kind::Number), "5");
        assert_eq!(to("'five'", Kind::Number), "0");
        assert_eq!(to("true", Kind::Number), "1");
        assert_eq!(to("5", Kind::Text), "\"5\"");
        assert_eq!(to("1", Kind::Switch), "true");
        assert_eq!(to("'a'", Kind::List), r#"["a"]"#);
        assert_eq!(to("''", Kind::List), "[]");
        assert_eq!(to("5", Kind::List), "[5]");
        assert_eq!(to("['a', 'b']", Kind::Text), "\"a, b\"");
        assert_eq!(to("5", Kind::Date), "2026-12-24T18:00:00");
        assert_eq!(to("'a = 1'", Kind::Table), "{ a = 1 }");
    }

    #[test]
    fn command_lines() {
        let line = |text: &str| command("dock", "size", &value(text));
        assert_eq!(line("5"), "byo-settings write dock size -number 5");
        assert_eq!(
            line("\"it's\""),
            r"byo-settings write dock size -string 'it'\''s'"
        );
        assert_eq!(line("''"), "byo-settings write dock size -string ''");
        assert_eq!(
            line("['a', 'b c']"),
            "byo-settings write dock size -list a 'b c'"
        );
        assert_eq!(line("[]"), "byo-settings write dock size -toml '[]'");
        assert_eq!(
            line("{ a = 1 }"),
            "byo-settings write dock size -toml '{ a = 1 }'"
        );
        assert_eq!(
            line("2026-12-24"),
            "byo-settings write dock size -toml 2026-12-24"
        );
    }
}
