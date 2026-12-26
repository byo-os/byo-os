//! What the processes of Ladybird send each other, in bytes.
//!
//! The schema in `engine/` has all messages and what is in them. So there are no types for them here, only
//! [`Value`], which has the names of the schema. What a newer version adds has a default, so that most
//! versions only need a new schema.

use std::collections::HashMap;
use std::os::fd::OwnedFd;
use std::sync::Arc;

use crate::platform::{self, Handle};

/// How something is written
#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    Bool,
    /// How many bytes, and whether there is a sign
    Int(usize, bool),
    Float(usize),
    Text,
    Text16,
    Bytes,
    File,
    Empty,
    /// How many bytes the length has
    List(usize, Box<Kind>),
    Optional(Box<Kind>),
    Variant(Vec<Kind>),
    Named(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Definition {
    Record(Arc<Vec<(String, Kind)>>),
    Choice(Kind, Vec<(String, i128)>),
    Same(Kind),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    pub name: String,
    pub id: i32,
    pub fields: Arc<Vec<(String, Kind)>>,
}

#[derive(Debug, Clone, Default)]
pub struct Endpoint {
    pub magic: u32,
    pub messages: Vec<Message>,
}

impl Endpoint {
    pub fn message(&self, name: &str) -> Option<&Message> {
        self.messages.iter().find(|m| m.name == name)
    }
}

/// Everything that can be sent
#[derive(Debug, Default)]
pub struct Schema {
    definitions: HashMap<String, Definition>,
    /// What we get
    pub client: Endpoint,
    /// What we send
    pub server: Endpoint,
}

/// Something that was sent, or will be
#[derive(Debug, Clone)]
pub enum Value {
    Empty,
    Bool(bool),
    Int(i128),
    Float(f64),
    Text(String),
    Bytes(Vec<u8>),
    File(Arc<Handle>),
    /// The name in the schema, and the number
    Choice(String, i128),
    List(Vec<Value>),
    Optional(Option<Box<Value>>),
    Variant(usize, Box<Value>),
    Record(Vec<(String, Value)>),
}

/// It isn't what the schema says.
#[derive(Debug, Clone, PartialEq)]
pub struct Unreadable(pub String);

type Result<T> = std::result::Result<T, Unreadable>;

fn unreadable<T>(what: impl Into<String>) -> Result<T> {
    Err(Unreadable(what.into()))
}

static NOTHING: Value = Value::Empty;

impl Value {
    /// Something in a record, also in one that may be missing
    pub fn get(&self, name: &str) -> &Value {
        match self {
            Self::Record(fields) => fields
                .iter()
                .find(|(n, _)| n == name)
                .map_or(&NOTHING, |(_, v)| v),
            Self::Optional(Some(value)) | Self::Variant(_, value) => value.get(name),
            _ => &NOTHING,
        }
    }

    /// The text of strings, bytes and URLs
    pub fn text(&self) -> String {
        match self {
            Self::Text(text) => text.clone(),
            Self::Bytes(bytes) => String::from_utf8_lossy(bytes).into_owned(),
            Self::Optional(Some(value)) | Self::Variant(_, value) => value.text(),
            Self::Record(fields) => fields.first().map(|(_, v)| v.text()).unwrap_or_default(),
            Self::Choice(name, _) => name.clone(),
            _ => String::new(),
        }
    }

    pub fn number(&self) -> f64 {
        match self {
            Self::Int(n) | Self::Choice(_, n) => *n as f64,
            Self::Float(n) => *n,
            Self::Bool(is) => f64::from(u8::from(*is)),
            Self::Optional(Some(value)) | Self::Variant(_, value) => value.number(),
            _ => 0.0,
        }
    }

    pub fn id(&self) -> u64 {
        match self {
            Self::Int(n) | Self::Choice(_, n) => *n as u64,
            Self::Optional(Some(value)) | Self::Variant(_, value) => value.id(),
            _ => 0,
        }
    }

    /// Whether it is true, or that choice
    pub fn is(&self, name: &str) -> bool {
        matches!(self, Self::Choice(is, _) if is == name)
    }

    pub fn flag(&self) -> bool {
        self.number() != 0.0
    }

    pub fn list(&self) -> &[Value] {
        match self {
            Self::List(values) => values,
            _ => &[],
        }
    }

    pub fn exists(&self) -> bool {
        !matches!(self, Self::Empty | Self::Optional(None))
    }

    /// Without the wrapping of something that may be missing
    pub fn inner(&self) -> &Value {
        match self {
            Self::Optional(Some(value)) => value.inner(),
            _ => self,
        }
    }
}

macro_rules! from {
    ($($from:ty => $value:ident: $variant:ident($to:expr),)*) => {
        $(impl From<$from> for Value {
            fn from($value: $from) -> Self {
                Self::$variant($to)
            }
        })*
    };
}

from! {
    bool => v: Bool(v),
    u8 => v: Int(v.into()),
    u16 => v: Int(v.into()),
    u32 => v: Int(v.into()),
    i32 => v: Int(v.into()),
    u64 => v: Int(v.into()),
    i64 => v: Int(v.into()),
    f64 => v: Float(v),
    &str => v: Text(v.to_owned()),
    String => v: Text(v),
    Vec<u8> => v: Bytes(v),
    OwnedFd => v: File(Arc::new(platform::handle(v))),
    Vec<Value> => v: List(v),
}

impl<T: Into<Value>> From<Option<T>> for Value {
    fn from(value: Option<T>) -> Self {
        Self::Optional(value.map(|v| Box::new(v.into())))
    }
}

/// `record!{ url: "about:blank", is_tab: true }`. What isn't mentioned is 0, empty or missing.
#[macro_export]
macro_rules! record {
    ($($name:ident: $value:expr),* $(,)?) => {
        $crate::wire::Value::Record(vec![$((stringify!($name).to_owned(), $value.into())),*])
    };
}

/// As in `AK::string_hash`
fn hash(name: &str) -> u32 {
    let mut hash = 0_u32;
    for byte in name.bytes() {
        hash = hash.wrapping_add(u32::from(byte));
        hash = hash.wrapping_add(hash << 10);
        hash ^= hash >> 6;
    }
    hash = hash.wrapping_add(hash << 3);
    hash ^= hash >> 11;
    hash.wrapping_add(hash << 15)
}

/// Parts at commas that aren't in `<>`
fn split(text: &str) -> Vec<&str> {
    let (mut parts, mut depth, mut start) = (Vec::new(), 0, 0);
    for (at, char) in text.char_indices() {
        match char {
            '<' => depth += 1,
            '>' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(text[start..at].trim());
                start = at + 1;
            }
            _ => {}
        }
    }
    parts.push(text[start..].trim());
    parts.retain(|part| !part.is_empty());
    parts
}

impl Kind {
    fn parse(text: &str) -> Self {
        if let Some((outer, inner)) = text.strip_suffix('>').and_then(|t| t.split_once('<')) {
            return match outer {
                "Vector" => Self::List(4, Box::new(Self::parse(inner))),
                "Vector64" => Self::List(8, Box::new(Self::parse(inner))),
                "Optional" => Self::Optional(Box::new(Self::parse(inner))),
                "Variant" => Self::Variant(split(inner).into_iter().map(Self::parse).collect()),
                _ => Self::Named(text.to_owned()),
            };
        }
        match text {
            "bool" => Self::Bool,
            "String" => Self::Text,
            "Utf16String" => Self::Text16,
            "Bytes" => Self::Bytes,
            "File" => Self::File,
            "Empty" => Self::Empty,
            "f32" => Self::Float(4),
            "f64" => Self::Float(8),
            "u8" => Self::Int(1, false),
            "u16" => Self::Int(2, false),
            "u32" => Self::Int(4, false),
            "u64" => Self::Int(8, false),
            "i8" => Self::Int(1, true),
            "i16" => Self::Int(2, true),
            "i32" => Self::Int(4, true),
            "i64" => Self::Int(8, true),
            _ => Self::Named(text.to_owned()),
        }
    }

    /// `u64 id`
    fn field(text: &str) -> Option<(String, Self)> {
        let (kind, name) = text.trim().rsplit_once(' ')?;
        Some((name.to_owned(), Self::parse(kind)))
    }
}

impl Schema {
    pub fn parse(text: &str) -> Self {
        let mut schema = Self::default();
        let mut endpoint: Option<(String, Endpoint, i32)> = None;
        for line in text.lines() {
            if let Some((name, mut found, id)) = endpoint.take() {
                if line == "}" {
                    found.magic = hash(&name);
                    match name.as_str() {
                        "HubClient" => schema.client = found,
                        _ => schema.server = found,
                    }
                    continue;
                }
                let (message, rest) = line.trim().split_once('(').unwrap_or((line, ")"));
                let (inputs, outputs) = match rest.split_once(") => (") {
                    Some((inputs, outputs)) => (inputs, outputs.strip_suffix(')')),
                    None => (rest.strip_suffix(')').unwrap_or(rest), None),
                };
                let fields = |text: &str| {
                    Arc::new(split(text).into_iter().filter_map(Kind::field).collect())
                };
                let (name_of, mut id) = (message.to_owned(), id + 1);
                let fields_of = fields(inputs);
                found.messages.push(Message {
                    name: name_of,
                    id,
                    fields: fields_of,
                });
                if let Some(outputs) = outputs {
                    id += 1;
                    let name = format!("{message}.answer");
                    found.messages.push(Message {
                        name,
                        id,
                        fields: fields(outputs),
                    });
                }
                endpoint = Some((name, found, id));
                continue;
            }
            let Some((what, rest)) = line.split_once(' ') else {
                continue;
            };
            let inside = rest
                .split_once('{')
                .and_then(|(_, r)| r.strip_suffix('}'))
                .unwrap_or_default();
            let head = rest.split(" {").next().unwrap_or_default();
            match what {
                "endpoint" => endpoint = Some((head.to_owned(), Endpoint::default(), 0)),
                "struct" => {
                    let fields = inside.split(';').filter_map(Kind::field).collect();
                    schema
                        .definitions
                        .insert(head.to_owned(), Definition::Record(Arc::new(fields)));
                }
                "enum" => {
                    let (name, size) = head.split_once(" : ").unwrap_or((head, "u8"));
                    let values = split(inside).into_iter().filter_map(|value| {
                        let (name, number) = value.split_once(" = ")?;
                        Some((name.to_owned(), number.parse().ok()?))
                    });
                    let choice = Definition::Choice(Kind::parse(size), values.collect());
                    schema.definitions.insert(name.to_owned(), choice);
                }
                "using" => {
                    if let Some((name, kind)) = rest.trim_end_matches(';').split_once(" = ") {
                        let same = Definition::Same(Kind::parse(kind));
                        schema.definitions.insert(name.to_owned(), same);
                    }
                }
                _ => {}
            }
        }
        schema
    }

    /// What isn't in a schema, such as a type that `schema.py` could not read
    #[cfg(test)]
    pub fn missing(&self) -> Vec<String> {
        fn look(schema: &Schema, kind: &Kind, missing: &mut Vec<String>) {
            match kind {
                Kind::List(_, inner) | Kind::Optional(inner) => look(schema, inner, missing),
                Kind::Variant(kinds) => kinds.iter().for_each(|k| look(schema, k, missing)),
                Kind::Named(name) if !schema.definitions.contains_key(name) => {
                    missing.push(name.clone())
                }
                _ => {}
            }
        }
        let mut missing = Vec::new();
        for definition in self.definitions.values() {
            match definition {
                Definition::Record(fields) => {
                    fields.iter().for_each(|(_, k)| look(self, k, &mut missing))
                }
                Definition::Choice(kind, _) | Definition::Same(kind) => {
                    look(self, kind, &mut missing)
                }
            }
        }
        for message in self.client.messages.iter().chain(&self.server.messages) {
            message
                .fields
                .iter()
                .for_each(|(_, k)| look(self, k, &mut missing));
        }
        missing
    }
}

/// Bytes, and the files that belong to them
#[derive(Debug, Default)]
pub struct Writer {
    pub bytes: Vec<u8>,
    pub files: Vec<Arc<Handle>>,
}

impl Writer {
    fn int(&mut self, size: usize, number: i128) {
        self.bytes.extend_from_slice(&number.to_le_bytes()[..size]);
    }

    pub fn message(
        schema: &Schema,
        endpoint: &Endpoint,
        message: &Message,
        values: &Value,
    ) -> Result<Self> {
        let mut writer = Self::default();
        writer.int(4, endpoint.magic.into());
        writer.int(4, message.id.into());
        writer.fields(schema, &message.fields, values)?;
        Ok(writer)
    }

    fn fields(&mut self, schema: &Schema, fields: &[(String, Kind)], values: &Value) -> Result<()> {
        if let Value::Record(given) = values
            && let Some((name, _)) = given
                .iter()
                .find(|(name, _)| fields.iter().all(|(f, _)| f != name))
        {
            return unreadable(format!("there is no {name}"));
        }
        for (at, (name, kind)) in fields.iter().enumerate() {
            let value = match values {
                // A URL is mostly text.
                Value::Text(_) if at == 0 => values,
                _ => values.get(name),
            };
            self.value(schema, kind, value)
                .map_err(|Unreadable(why)| Unreadable(format!("{name}: {why}")))?;
        }
        Ok(())
    }

    pub fn value(&mut self, schema: &Schema, kind: &Kind, value: &Value) -> Result<()> {
        match (kind, value) {
            (Kind::Optional(inner), value) => {
                let value = match value {
                    Value::Optional(value) => value.as_deref(),
                    Value::Empty => None,
                    value => Some(value),
                };
                self.bytes.push(value.is_some().into());
                if let Some(value) = value {
                    self.value(schema, inner, value)?;
                }
            }
            (Kind::Empty, _) => {}
            (Kind::Bool, value) => self.bytes.push(value.flag().into()),
            (Kind::Int(size, _), Value::Empty) => self.int(*size, 0),
            (Kind::Int(size, _), Value::Int(n) | Value::Choice(_, n)) => self.int(*size, *n),
            (Kind::Float(4), value) => self
                .bytes
                .extend_from_slice(&(value.number() as f32).to_le_bytes()),
            (Kind::Float(_), value) => self.bytes.extend_from_slice(&value.number().to_le_bytes()),
            (Kind::Text | Kind::Bytes, Value::Bytes(bytes)) => {
                self.int(4, bytes.len() as i128);
                self.bytes.extend_from_slice(bytes);
            }
            (Kind::Text | Kind::Bytes, value) => {
                let text = value.text();
                self.int(4, text.len() as i128);
                self.bytes.extend_from_slice(text.as_bytes());
            }
            (Kind::Text16, value) => {
                let text = value.text();
                // Text without anything else has a byte for each character.
                self.bytes.push(text.is_ascii().into());
                if text.is_ascii() {
                    self.int(4, text.len() as i128);
                    self.bytes.extend_from_slice(text.as_bytes());
                } else {
                    let units: Vec<u16> = text.encode_utf16().collect();
                    self.int(4, units.len() as i128);
                    self.bytes
                        .extend(units.iter().flat_map(|unit| unit.to_le_bytes()));
                }
            }
            (Kind::File, Value::File(file)) => self.files.push(file.clone()),
            (Kind::List(size, _), Value::Empty) => self.int(*size, 0),
            (Kind::List(size, inner), Value::List(values)) => {
                self.int(*size, values.len() as i128);
                for value in values {
                    self.value(schema, inner, value)?;
                }
            }
            (Kind::List(size, _), Value::Bytes(bytes)) => {
                self.int(*size, bytes.len() as i128);
                self.bytes.extend_from_slice(bytes);
            }
            (Kind::Variant(kinds), value) => {
                let (at, value) = match value {
                    Value::Variant(at, value) => (*at, &**value),
                    value => (0, value),
                };
                let Some(kind) = kinds.get(at) else {
                    return unreadable("no such variant");
                };
                self.bytes.push(at as u8);
                self.value(schema, kind, value)?;
            }
            (Kind::Named(name), value) => match schema.definitions.get(name) {
                Some(Definition::Same(kind)) => self.value(schema, kind, value)?,
                Some(Definition::Record(fields)) => self.fields(schema, fields, value)?,
                Some(Definition::Choice(size, choices)) => {
                    let number = match value {
                        Value::Text(chosen) => {
                            match choices.iter().find(|(name, _)| name == chosen) {
                                Some((_, number)) => *number,
                                None => return unreadable(format!("{name} has no {chosen}")),
                            }
                        }
                        value => value.number() as i128,
                    };
                    match size {
                        Kind::Bool => self.bytes.push((number != 0).into()),
                        Kind::Int(size, _) => self.int(*size, number),
                        _ => return unreadable(name.clone()),
                    }
                }
                None => return unreadable(name.clone()),
            },
            (kind, value) => return unreadable(format!("{value:?} is not {kind:?}")),
        }
        Ok(())
    }
}

/// Reads a message, which comes from a process that may do anything.
pub struct Reader<'a> {
    bytes: &'a [u8],
    files: std::collections::VecDeque<Handle>,
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8], files: Vec<Handle>) -> Self {
        Self {
            bytes,
            files: files.into(),
        }
    }

    fn take(&mut self, size: usize) -> Result<&'a [u8]> {
        let Some((taken, rest)) = self.bytes.split_at_checked(size) else {
            return unreadable("it is too short");
        };
        self.bytes = rest;
        Ok(taken)
    }

    fn int(&mut self, size: usize, is_signed: bool) -> Result<i128> {
        let taken = self.take(size)?;
        let is_negative = is_signed && taken.last().is_some_and(|byte| byte & 0x80 != 0);
        let mut bytes = [if is_negative { 0xff } else { 0 }; 16];
        bytes[..size].copy_from_slice(taken);
        Ok(i128::from_le_bytes(bytes))
    }

    fn length(&mut self, size: usize) -> Result<usize> {
        let length = self.int(size, false)? as usize;
        // Each has at least one byte or file, so that nobody can ask for lots of memory.
        match length > self.bytes.len() + self.files.len() {
            true => unreadable("it is too long"),
            false => Ok(length),
        }
    }

    /// Which message it is, and what is in it
    pub fn message<'s>(
        &mut self,
        schema: &'s Schema,
        endpoints: &[&'s Endpoint],
    ) -> Result<(&'s str, Value)> {
        let (magic, id) = (self.int(4, false)? as u32, self.int(4, true)? as i32);
        let message = endpoints
            .iter()
            .find(|e| e.magic == magic)
            .and_then(|e| e.messages.iter().find(|m| m.id == id));
        let Some(message) = message else {
            return unreadable(format!("there is no message {id} of {magic}"));
        };
        match self.fields(schema, &message.fields) {
            Ok(_) if !self.bytes.is_empty() => {
                unreadable(format!("{}: it is too long", message.name))
            }
            Ok(fields) => Ok((&message.name, fields)),
            Err(Unreadable(why)) => unreadable(format!("{}: {why}", message.name)),
        }
    }

    fn fields(&mut self, schema: &Schema, fields: &[(String, Kind)]) -> Result<Value> {
        let read = fields
            .iter()
            .map(|(name, kind)| Ok((name.clone(), self.value(schema, kind)?)));
        Ok(Value::Record(read.collect::<Result<_>>()?))
    }

    pub fn value(&mut self, schema: &Schema, kind: &Kind) -> Result<Value> {
        Ok(match kind {
            Kind::Empty => Value::Empty,
            Kind::Bool => Value::Bool(self.int(1, false)? != 0),
            Kind::Int(size, is_signed) => Value::Int(self.int(*size, *is_signed)?),
            Kind::Float(4) => Value::Float(f32::from_bits(self.int(4, false)? as u32).into()),
            Kind::Float(_) => Value::Float(f64::from_bits(self.int(8, false)? as u64)),
            Kind::Text => {
                let length = self.length(4)?;
                Value::Text(String::from_utf8_lossy(self.take(length)?).into_owned())
            }
            Kind::Bytes => {
                let length = self.length(4)?;
                Value::Bytes(self.take(length)?.to_vec())
            }
            Kind::Text16 => {
                let is_narrow = self.int(1, false)? != 0;
                let length = self.length(4)?;
                if is_narrow {
                    Value::Text(
                        self.take(length)?
                            .iter()
                            .map(|&byte| char::from(byte))
                            .collect(),
                    )
                } else {
                    let taken = self.take(length * 2)?;
                    let units: Vec<u16> = taken
                        .chunks(2)
                        .map(|c| u16::from_le_bytes([c[0], c[1]]))
                        .collect();
                    Value::Text(String::from_utf16_lossy(&units))
                }
            }
            Kind::File => match self.files.pop_front() {
                Some(file) => Value::File(Arc::new(file)),
                None => return unreadable("there is no file"),
            },
            Kind::List(size, inner) => {
                let length = self.length(*size)?;
                Value::List(
                    (0..length)
                        .map(|_| self.value(schema, inner))
                        .collect::<Result<_>>()?,
                )
            }
            Kind::Optional(inner) => match self.int(1, false)? {
                0 => Value::Optional(None),
                _ => Value::Optional(Some(Box::new(self.value(schema, inner)?))),
            },
            Kind::Variant(kinds) => {
                let at = self.int(1, false)? as usize;
                match kinds.get(at) {
                    Some(kind) => Value::Variant(at, Box::new(self.value(schema, kind)?)),
                    None => return unreadable("there is no such variant"),
                }
            }
            Kind::Named(name) => match schema.definitions.get(name) {
                Some(Definition::Same(kind)) => self.value(schema, kind)?,
                Some(Definition::Record(fields)) => self.fields(schema, fields)?,
                Some(Definition::Choice(size, choices)) => {
                    let number = self.value(schema, size)?.number() as i128;
                    let name = choices
                        .iter()
                        .find(|(_, n)| *n == number)
                        .map(|(name, _)| name.clone());
                    Value::Choice(name.unwrap_or_default(), number)
                }
                None => return unreadable(name.clone()),
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::schema;

    #[test]
    fn nothing_is_missing_in_the_schema() {
        let schema = schema();
        assert_eq!(schema.missing(), Vec::<String>::new());
        assert!(schema.client.messages.len() > 150);
        assert_eq!(schema.server.messages[0].name, "initialize");
        assert_eq!(schema.server.messages[1].name, "initialize.answer");
        assert_eq!(schema.server.messages[2].id, 3);
    }

    #[test]
    fn what_is_written_can_be_read() {
        let schema = schema();
        let message = schema.server.message("view_enqueue_mouse_event").unwrap();
        let values = record! {
            view_id: 7_u64,
            event: record! {
                type: "MouseWheel",
                position: record! { x: -3, y: 40 },
                wheel_delta_y: -1.5,
                pointer_data: record! {},
                locked_pointer_movement: Some(record! { x: 0.5, y: 2.0 }),
            },
        };
        let writer = Writer::message(&schema, &schema.server, message, &values).unwrap();
        let mut reader = Reader::new(&writer.bytes, Vec::new());
        let (name, read) = reader.message(&schema, &[&schema.server]).unwrap();
        assert_eq!(name, "view_enqueue_mouse_event");
        assert_eq!(read.get("view_id").id(), 7);
        let event = read.get("event");
        assert!(event.get("type").is("MouseWheel"));
        assert_eq!(event.get("position").get("x").number(), -3.0);
        assert_eq!(event.get("wheel_delta_y").number(), -1.5);
        assert_eq!(event.get("locked_pointer_movement").get("y").number(), 2.0);
        assert!(!event.get("scrollbar_dragged_by_compositor").exists());
    }

    #[test]
    fn text_and_urls() {
        let schema = schema();
        for text in ["plain", "Grüße 🌍", ""] {
            let mut writer = Writer::default();
            writer.value(&schema, &Kind::Text16, &text.into()).unwrap();
            let read = Reader::new(&writer.bytes, Vec::new())
                .value(&schema, &Kind::Text16)
                .unwrap();
            assert_eq!(read.text(), text);
        }
        let url = Kind::Optional(Box::new(Kind::Named("URL::URL".into())));
        let mut writer = Writer::default();
        writer
            .value(&schema, &url, &"https://a.example/".into())
            .unwrap();
        assert_eq!(writer.bytes.len(), 1 + 4 + 18 + 1);
        assert_eq!(
            Reader::new(&writer.bytes, Vec::new())
                .value(&schema, &url)
                .unwrap()
                .text(),
            "https://a.example/"
        );
    }

    #[test]
    fn what_is_wrong_is_an_error() {
        let schema = schema();
        let message = schema.server.message("view_load").unwrap();
        let written = Writer::message(&schema, &schema.server, message, &record! { nothing: 1 });
        assert!(written.is_err());
        let written = Writer::message(
            &schema,
            &schema.server,
            message,
            &record! { history_behavior: "no" },
        );
        assert!(written.is_err());
        // Cut off anywhere
        let written = Writer::message(
            &schema,
            &schema.server,
            message,
            &record! { url: "about:blank" },
        )
        .unwrap();
        for length in 0..written.bytes.len() {
            let mut reader = Reader::new(&written.bytes[..length], Vec::new());
            assert!(reader.message(&schema, &[&schema.server]).is_err());
        }
        // A list with more than there can be
        let list = Kind::List(4, Box::new(Kind::Int(8, false)));
        assert!(
            Reader::new(&[255, 255, 255, 127], Vec::new())
                .value(&schema, &list)
                .is_err()
        );
    }
}
