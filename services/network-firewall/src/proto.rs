//! What the service of OpenSnitch and its window say to each other: as much of its `ui.proto` as is needed here, in the format of
//! Protocol Buffers.

/// A field: its number, and what is in it
type Field<'a> = (u32, Value<'a>);

#[derive(Debug, Clone, Copy, PartialEq)]
enum Value<'a> {
    Number(u64),
    Bytes(&'a [u8]),
    /// Nothing that we use has this kind.
    Other,
}

impl Value<'_> {
    fn number(self) -> u64 {
        match self {
            Self::Number(n) => n,
            _ => 0,
        }
    }

    fn text(self) -> String {
        match self {
            Self::Bytes(bytes) => String::from_utf8_lossy(bytes).into_owned(),
            _ => String::new(),
        }
    }

    fn bytes(&self) -> &[u8] {
        match self {
            Self::Bytes(bytes) => bytes,
            _ => &[],
        }
    }
}

fn number(data: &mut &[u8]) -> Option<u64> {
    let mut value = 0u64;
    for shift in (0..64).step_by(7) {
        let all = *data;
        let (byte, rest) = all.split_first()?;
        *data = rest;
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

fn skip<'a>(data: &mut &[u8], count: usize) -> Option<Value<'a>> {
    let all = *data;
    *data = all.get(count..)?;
    Some(Value::Other)
}

/// All fields of a message, or nothing if it isn't one
fn fields(mut data: &[u8]) -> Option<Vec<Field<'_>>> {
    let mut all = Vec::new();
    while !data.is_empty() {
        let key = number(&mut data)?;
        let value = match key & 7 {
            0 => Value::Number(number(&mut data)?),
            1 => skip(&mut data, 8)?,
            2 => {
                let count = usize::try_from(number(&mut data)?).ok()?;
                let (bytes, rest) = data.split_at_checked(count)?;
                data = rest;
                Value::Bytes(bytes)
            }
            5 => skip(&mut data, 4)?,
            _ => return None,
        };
        all.push((u32::try_from(key >> 3).ok()?, value));
    }
    Some(all)
}

fn put_number(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push((value as u8) | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

/// What is 0 or empty doesn't have to be said.
fn put(out: &mut Vec<u8>, field: u32, value: u64) {
    if value != 0 {
        put_number(out, u64::from(field) << 3);
        put_number(out, value);
    }
}

fn put_text(out: &mut Vec<u8>, field: u32, text: &str) {
    if !text.is_empty() {
        put_message(out, field, text.as_bytes());
    }
}

/// This is there even if it is empty.
fn put_message(out: &mut Vec<u8>, field: u32, message: &[u8]) {
    put_number(out, (u64::from(field) << 3) | 2);
    put_number(out, message.len() as u64);
    out.extend_from_slice(message);
}

/// A connection that a program wants to make
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Connection {
    pub protocol: String,
    pub ip: String,
    /// The name that was looked up for the address, if any was
    pub host: String,
    pub port: u32,
    pub path: String,
    pub arguments: Vec<String>,
}

impl Connection {
    pub fn read(data: &[u8]) -> Option<Self> {
        let mut new = Self::default();
        for (field, value) in fields(data)? {
            match field {
                1 => new.protocol = value.text(),
                4 => new.ip = value.text(),
                5 => new.host = value.text(),
                6 => new.port = value.number() as u32,
                9 => new.path = value.text(),
                11 => new.arguments.push(value.text()),
                _ => {}
            }
        }
        Some(new)
    }

    /// The name of the other computer, or its address
    pub fn to(&self) -> &str {
        if self.host.is_empty() {
            &self.ip
        } else {
            &self.host
        }
    }

    #[cfg(test)]
    pub fn write(&self) -> Vec<u8> {
        let mut out = Vec::new();
        put_text(&mut out, 1, &self.protocol);
        put_text(&mut out, 4, &self.ip);
        put_text(&mut out, 5, &self.host);
        put(&mut out, 6, self.port.into());
        put_text(&mut out, 9, &self.path);
        for argument in &self.arguments {
            put_message(&mut out, 11, argument.as_bytes());
        }
        out
    }
}

/// What has to be true for a rule to count
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Operator {
    /// `simple`, `regexp`, `network`, `list` and so on
    pub kind: String,
    /// What is compared, such as `process.path`
    pub operand: String,
    pub data: String,
    pub is_sensitive: bool,
    /// All of these, if it is a list
    pub list: Vec<Operator>,
}

/// Lists in lists aren't what people make. Nobody should be able to make this run out of memory.
const DEPTH: u32 = 8;

impl Operator {
    pub fn simple(operand: &str, data: &str) -> Self {
        Self {
            kind: "simple".to_owned(),
            operand: operand.to_owned(),
            data: data.to_owned(),
            ..Self::default()
        }
    }

    fn read(data: &[u8], depth: u32) -> Option<Self> {
        let mut new = Self::default();
        for (field, value) in fields(data)? {
            match field {
                1 => new.kind = value.text(),
                2 => new.operand = value.text(),
                3 => new.data = value.text(),
                4 => new.is_sensitive = value.number() != 0,
                5 if depth > 0 => new.list.push(Self::read(value.bytes(), depth - 1)?),
                5 => return None,
                _ => {}
            }
        }
        Some(new)
    }

    fn write(&self) -> Vec<u8> {
        let mut out = Vec::new();
        put_text(&mut out, 1, &self.kind);
        put_text(&mut out, 2, &self.operand);
        put_text(&mut out, 3, &self.data);
        put(&mut out, 4, self.is_sensitive.into());
        for operator in &self.list {
            put_message(&mut out, 5, &operator.write());
        }
        out
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Rule {
    /// In seconds since 1970
    pub created: i64,
    /// Its file has this name, too.
    pub name: String,
    pub description: String,
    pub is_on: bool,
    /// Those after it don't count if this one does.
    pub is_first: bool,
    pub is_quiet: bool,
    /// `allow`, `deny` or `reject`
    pub action: String,
    /// `once`, `until restart`, `always`, or a time such as `5m`
    pub duration: String,
    pub operator: Operator,
}

impl Rule {
    pub fn read(data: &[u8]) -> Option<Self> {
        let mut new = Self::default();
        for (field, value) in fields(data)? {
            match field {
                1 => new.created = value.number() as i64,
                2 => new.name = value.text(),
                3 => new.description = value.text(),
                4 => new.is_on = value.number() != 0,
                5 => new.is_first = value.number() != 0,
                6 => new.is_quiet = value.number() != 0,
                7 => new.action = value.text(),
                8 => new.duration = value.text(),
                9 => new.operator = Operator::read(value.bytes(), DEPTH)?,
                _ => {}
            }
        }
        Some(new)
    }

    pub fn write(&self) -> Vec<u8> {
        let mut out = Vec::new();
        put(&mut out, 1, self.created as u64);
        put_text(&mut out, 2, &self.name);
        put_text(&mut out, 3, &self.description);
        put(&mut out, 4, self.is_on.into());
        put(&mut out, 5, self.is_first.into());
        put(&mut out, 6, self.is_quiet.into());
        put_text(&mut out, 7, &self.action);
        put_text(&mut out, 8, &self.duration);
        put_message(&mut out, 9, &self.operator.write());
        out
    }
}

/// Something that has happened
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Event {
    pub connection: Connection,
    /// The one that has decided, if any has
    pub rule: Option<Rule>,
    /// Since 1970
    pub nanoseconds: i64,
}

impl Event {
    fn read(data: &[u8]) -> Option<Self> {
        let mut new = Self::default();
        for (field, value) in fields(data)? {
            match field {
                2 => new.connection = Connection::read(value.bytes())?,
                3 => new.rule = Some(Rule::read(value.bytes())?),
                4 => new.nanoseconds = value.number() as i64,
                _ => {}
            }
        }
        Some(new)
    }

    #[cfg(test)]
    pub fn write(&self) -> Vec<u8> {
        let mut out = Vec::new();
        put_message(&mut out, 2, &self.connection.write());
        if let Some(rule) = &self.rule {
            put_message(&mut out, 3, &rule.write());
        }
        put(&mut out, 4, self.nanoseconds as u64);
        out
    }
}

/// It is still there, and this has happened since the last time.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Ping {
    pub id: u64,
    pub events: Vec<Event>,
}

impl Ping {
    pub fn read(data: &[u8]) -> Option<Self> {
        let mut new = Self::default();
        for (field, value) in fields(data)? {
            match field {
                1 => new.id = value.number(),
                2 => {
                    for (field, value) in fields(value.bytes())? {
                        if field == 17 {
                            new.events.push(Event::read(value.bytes())?);
                        }
                    }
                }
                _ => {}
            }
        }
        Some(new)
    }

    pub fn answer(&self) -> Vec<u8> {
        let mut out = Vec::new();
        put(&mut out, 1, self.id);
        out
    }

    #[cfg(test)]
    pub fn write(&self) -> Vec<u8> {
        let mut statistics = Vec::new();
        for event in &self.events {
            put_message(&mut statistics, 17, &event.write());
        }
        let mut out = self.answer();
        put_message(&mut out, 2, &statistics);
        out
    }
}

/// What the service says about itself
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Client {
    pub id: u64,
    pub name: String,
    pub version: String,
    /// Its configuration, as JSON
    pub config: String,
    pub rules: Vec<Rule>,
}

impl Client {
    pub fn read(data: &[u8]) -> Option<Self> {
        let mut new = Self::default();
        for (field, value) in fields(data)? {
            match field {
                1 => new.id = value.number(),
                2 => new.name = value.text(),
                3 => new.version = value.text(),
                5 => new.config = value.text(),
                7 => new.rules.push(Rule::read(value.bytes())?),
                _ => {}
            }
        }
        Some(new)
    }

    /// The answer has the configuration again, as the service only then knows what to do with questions that nobody
    /// answers. It doesn't need the rules.
    pub fn write(&self) -> Vec<u8> {
        let mut out = Vec::new();
        put(&mut out, 1, self.id);
        put_text(&mut out, 2, &self.name);
        put_text(&mut out, 3, &self.version);
        put_text(&mut out, 5, &self.config);
        out
    }

    /// As the service writes it
    #[cfg(test)]
    pub fn write_all(&self) -> Vec<u8> {
        let mut out = self.write();
        for rule in &self.rules {
            put_message(&mut out, 7, &rule.write());
        }
        out
    }

    /// `allow`, `deny` or `reject`
    pub fn default_action(&self) -> String {
        let config = serde_json::from_str::<serde_json::Value>(&self.config);
        let config = config.unwrap_or_default();
        let action = config.get("DefaultAction").and_then(|a| a.as_str());
        action.unwrap_or_default().to_owned()
    }
}

/// What the service should do with a rule
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Wish {
    TurnOn = 7,
    TurnOff = 8,
    Delete = 9,
    /// Also adds it
    Change = 10,
}

/// A `Notification`, which has nothing to do with those that people see
pub fn wish(id: u64, wish: Wish, rule: &Rule) -> Vec<u8> {
    let mut out = Vec::new();
    put(&mut out, 1, id);
    put(&mut out, 4, wish as u64);
    put_message(&mut out, 6, &rule.write());
    out
}

/// Which wish this is the answer to, and why it couldn't be done
pub fn read_reply(data: &[u8]) -> Option<(u64, Result<(), String>)> {
    let (mut id, mut has_failed, mut text) = (0, false, String::new());
    for (field, value) in fields(data)? {
        match field {
            1 => id = value.number(),
            2 => has_failed = value.number() != 0,
            3 => text = value.text(),
            _ => {}
        }
    }
    Some((id, if has_failed { Err(text) } else { Ok(()) }))
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn rule(name: &str, action: &str, path: &str) -> Rule {
        Rule {
            name: name.into(),
            is_on: true,
            action: action.into(),
            duration: "always".into(),
            operator: Operator::simple("process.path", path),
            ..Rule::default()
        }
    }

    #[test]
    fn bytes_as_others_write_them() {
        // From the guide of Protocol Buffers: field 1 is 150, and field 2 “testing”
        assert_eq!(fields(&[8, 0x96, 1]), Some(vec![(1, Value::Number(150))]));
        let data = [0x12, 7, 0x74, 0x65, 0x73, 0x74, 0x69, 0x6e, 0x67];
        assert_eq!(fields(&data), Some(vec![(2, Value::Bytes(b"testing"))]));
        let mut out = Vec::new();
        put(&mut out, 1, 150);
        put_text(&mut out, 2, "testing");
        assert_eq!(out, [&[8, 0x96, 1][..], &data].concat());
        // Negative numbers have all bytes.
        let mut out = Vec::new();
        put(&mut out, 1, -1i64 as u64);
        assert_eq!(out.len(), 11);
        assert_eq!(fields(&out), Some(vec![(1, Value::Number(u64::MAX))]));
        // Kinds that aren't used are skipped.
        let data = [9, 1, 2, 3, 4, 5, 6, 7, 8, 0x15, 1, 2, 3, 4, 0x18, 1];
        let all = fields(&data).unwrap();
        assert_eq!(all[2], (3, Value::Number(1)));
    }

    #[test]
    fn what_makes_no_sense() {
        let long = [0xff; 11];
        for data in [&[8][..], &[0x12, 9, 1], &[9, 1], &[0x0b], &long] {
            assert_eq!(fields(data), None, "{data:?}");
        }
        assert_eq!(Rule::read(&[0x4a, 2, 0x2a, 9]), None);
        // Lists in lists in lists
        let mut deep = Operator::default();
        for _ in 0..20 {
            deep = Operator {
                list: vec![deep],
                ..Operator::default()
            };
        }
        assert_eq!(Operator::read(&deep.write(), DEPTH), None);
    }

    #[test]
    fn rules_stay_as_they_are() {
        let mut rule = rule("allow-curl", "allow", "/usr/bin/curl");
        rule.created = 1_800_000_000;
        rule.description = "“x”".into();
        rule.is_first = true;
        rule.operator = Operator {
            kind: "list".into(),
            operand: "list".into(),
            list: vec![
                Operator::simple("process.path", "/usr/bin/curl"),
                Operator {
                    kind: "regexp".into(),
                    is_sensitive: true,
                    ..Operator::simple("dest.host", ".*\\.example\\.com")
                },
            ],
            ..Operator::default()
        };
        assert_eq!(Rule::read(&rule.write()), Some(rule));
    }

    #[test]
    fn pings_and_clients() {
        let ping = Ping {
            id: 7,
            events: vec![Event {
                connection: Connection {
                    protocol: "tcp".into(),
                    ip: "192.0.2.1".into(),
                    port: 443,
                    path: "/usr/bin/curl".into(),
                    arguments: vec!["curl".into(), String::new(), "x".into()],
                    ..Connection::default()
                },
                rule: None,
                nanoseconds: 5,
            }],
        };
        assert_eq!(Ping::read(&ping.write()), Some(ping.clone()));
        assert_eq!(ping.answer(), [8, 7]);
        assert_eq!(ping.events[0].connection.to(), "192.0.2.1");
        let client = Client {
            config: r#"{"DefaultAction": "deny", "LogLevel": 2}"#.into(),
            rules: vec![rule("a", "deny", "/x")],
            ..Client::default()
        };
        assert_eq!(Client::read(&client.write_all()), Some(client.clone()));
        assert_eq!(client.default_action(), "deny");
        assert_eq!(Client::default().default_action(), "");
    }

    #[test]
    fn wishes() {
        let out = wish(3, Wish::Delete, &rule("a", "deny", "/x"));
        let all = fields(&out).unwrap();
        assert_eq!(all[..2], [(1, Value::Number(3)), (4, Value::Number(9))]);
        assert_eq!(all[2].0, 6);
        assert_eq!(read_reply(&[8, 3]), Some((3, Ok(()))));
        assert_eq!(
            read_reply(&[8, 3, 16, 1, 26, 1, b'x']),
            Some((3, Err("x".into())))
        );
    }
}
