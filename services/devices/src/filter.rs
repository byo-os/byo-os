//! What goes through `byo-devices-pipe`, between a stream from another device and our orchestrator. The orchestrator has the
//! rules for who may do what, with the profile of the feature. This is only about what must never leave a device, whatever
//! rules someone adds, and about sizes.

use std::collections::BTreeSet;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use byo::emitter::Emitter;
use byo::parser::parse;
use byo::protocol::PragmaKind;
use byo::scanner::{Handler, Scanner};
use byo::{Command, EventKind, Prop};
use byo_kit::out::val;
use byo_kit::props::get;
use byo_link::grants::limits;

/// How long one batch can be, and one value in it
const BATCH: usize = 4 << 20;
const VALUE: usize = 1 << 20;
const COMMANDS: usize = 10_000;
/// How many objects the other device can have here
const OBJECTS: usize = 2_000;
/// What is pasted goes along if it isn't larger. There are streams for everything else.
const PASTED: u64 = 700 << 10;

/// Props that only mean something on the computer where they are from, or that nobody else should have
const LOCAL: [&str; 14] = [
    "path",
    "paths",
    "folder",
    "file",
    "files",
    "place",
    "places",
    "desktop-picture",
    "socket",
    "token",
    "password",
    "pid",
    "fd",
    "command",
];

/// The other side doesn't keep to what is possible. The stream ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TooMuch;

fn name(prop: &Prop) -> &str {
    match prop {
        Prop::Value { key, .. }
        | Prop::Boolean { key }
        | Prop::Remove { key }
        | Prop::Refer { key, .. } => key,
    }
}

fn may_leave(prop: &Prop) -> bool {
    !LOCAL.contains(&name(prop))
}

fn is_too_long(prop: &Prop) -> bool {
    matches!(prop, Prop::Value { value, .. } if value.len() > VALUE)
}

fn flags(props: &[Prop]) -> Vec<&str> {
    let is_set = |p: &&Prop| !matches!(p, Prop::Remove { .. });
    props.iter().filter(is_set).map(name).collect()
}

/// Takes batches out of what comes. Text between them, and pictures, don't go anywhere.
#[derive(Default)]
pub struct Reader {
    scanner: Scanner,
    /// Since the last batch
    waiting: usize,
}

struct Batches(Vec<Vec<Command>>, bool, bool);

impl Handler for Batches {
    fn on_byo(&mut self, payload: &[u8]) {
        self.2 = true;
        if payload.len() > BATCH {
            self.1 = true;
            return;
        }
        match std::str::from_utf8(payload).ok().map(parse) {
            Some(Ok(commands)) if commands.len() <= COMMANDS => self.0.push(commands),
            Some(Ok(_)) => self.1 = true,
            // Nothing of it can be used, as with any other program.
            _ => tracing::warn!("a batch can't be read"),
        }
    }
}

impl Reader {
    pub fn feed(&mut self, data: &[u8]) -> Result<Vec<Vec<Command>>, TooMuch> {
        let mut found = Batches(Vec::new(), false, false);
        self.scanner.feed(data, &mut found);
        self.waiting = match found.2 {
            true => 0,
            false => self.waiting.saturating_add(data.len()),
        };
        match found.1 || self.waiting > BATCH + data.len() {
            true => Err(TooMuch),
            false => Ok(found.0),
        }
    }
}

/// As it goes over the wire
pub fn write(commands: &[Command]) -> Vec<u8> {
    let mut out = Vec::new();
    if !commands.is_empty()
        && let Err(e) = Emitter::new(&mut out).frame(|em| em.commands(commands))
    {
        tracing::error!("can't write commands: {e}");
        out.clear();
    }
    out
}

/// From the other device to our orchestrator
#[derive(Default)]
pub struct Inward {
    objects: BTreeSet<String>,
}

impl Inward {
    pub fn take(&mut self, commands: Vec<Command>) -> Result<Vec<Command>, TooMuch> {
        let mut kept = Vec::with_capacity(commands.len());
        for command in commands {
            if let Some(command) = self.one(command)? {
                kept.push(command);
            }
        }
        Ok(kept)
    }

    fn one(&mut self, mut command: Command) -> Result<Option<Command>, TooMuch> {
        match &mut command {
            Command::Upsert { id, props, .. } => {
                clean(props)?;
                if &**id != "_" {
                    self.objects.insert(id.to_string());
                }
                if self.objects.len() > OBJECTS {
                    return Err(TooMuch);
                }
            }
            Command::Destroy { id, .. } => drop(self.objects.remove(&**id)),
            Command::Patch { props, .. }
            | Command::Event { props, .. }
            | Command::Request { props, .. } => clean(props)?,
            Command::Ack { kind, .. } if kind.as_str() == "ping" => return Ok(None),
            Command::Ack { props, .. } => clean(props)?,
            // Nobody there should render, handle or redirect anything of ours.
            Command::Pragma(PragmaKind::Observe(_) | PragmaKind::Unobserve(_)) => {}
            Command::Pragma(_) => return Ok(None),
            Command::Response { props, body, .. } | Command::Message { props, body, .. } => {
                clean(props)?;
                if body.is_some() {
                    return Ok(None);
                }
            }
            Command::Push { .. } | Command::Pop => {}
        }
        Ok(Some(command))
    }
}

fn clean(props: &mut Vec<Prop>) -> Result<(), TooMuch> {
    if props.iter().any(is_too_long) {
        return Err(TooMuch);
    }
    props.retain(may_leave);
    Ok(())
}

/// From our orchestrator to the other device
#[derive(Default)]
pub struct Outward {
    /// Objects that the other device doesn't hear of, with what is in them
    hidden: BTreeSet<String>,
}

/// What to do with a batch
#[derive(Debug, Default, PartialEq)]
pub struct Said {
    /// For the other device
    pub on: Vec<Command>,
    /// Back to the orchestrator
    pub back: Vec<Command>,
}

impl Outward {
    pub fn take(&mut self, commands: Vec<Command>) -> Said {
        let mut said = Said::default();
        // How deep we are in something hidden, and whether the last object was that
        let mut depth = 0usize;
        let mut was_hidden = false;
        for command in commands {
            let is_inside = depth > 0;
            match command {
                Command::Event { kind, seq, .. } if kind.as_str() == "ping" => {
                    said.back.push(Command::Ack {
                        kind: EventKind::from_wire("ping"),
                        seq,
                        props: Vec::new(),
                    });
                }
                Command::Push { .. } if is_inside || was_hidden => {
                    depth += 1;
                    was_hidden = false;
                }
                Command::Pop if is_inside => {
                    depth -= 1;
                    was_hidden = false;
                }
                Command::Upsert { kind, id, props } => {
                    was_hidden = is_inside || !limits::object_may_leave(&kind, &flags(&props));
                    if !was_hidden {
                        self.hidden.remove(&*id);
                        let props = leaving(props);
                        said.on.push(Command::Upsert { kind, id, props });
                        continue;
                    }
                    if self.hidden.insert(id.to_string()) && !is_inside {
                        // It may have been there before.
                        said.on.push(Command::Destroy { kind, id });
                    }
                }
                Command::Patch { kind, id, props } => {
                    was_hidden = is_inside || self.hidden.contains(&*id);
                    if was_hidden {
                        continue;
                    }
                    if limits::object_may_leave(&kind, &flags(&props)) {
                        let props = leaving(props);
                        said.on.push(Command::Patch { kind, id, props });
                    } else {
                        was_hidden = true;
                        self.hidden.insert(id.to_string());
                        said.on.push(Command::Destroy { kind, id });
                    }
                }
                Command::Destroy { kind, id } => {
                    was_hidden = false;
                    if !self.hidden.remove(&*id) && !is_inside {
                        said.on.push(Command::Destroy { kind, id });
                    }
                }
                Command::Response {
                    kind,
                    seq,
                    props,
                    body: _,
                } => {
                    let props = match kind.as_str() {
                        "paste" => pasted(props),
                        _ => leaving(props),
                    };
                    let body = None;
                    said.on.push(Command::Response {
                        kind,
                        seq,
                        props,
                        body,
                    });
                }
                Command::Event {
                    kind,
                    seq,
                    id,
                    props,
                } if !self.hidden.contains(&*id) => {
                    let props = leaving(props);
                    said.on.push(Command::Event {
                        kind,
                        seq,
                        id,
                        props,
                    });
                }
                Command::Ack { kind, seq, props } => {
                    let props = leaving(props);
                    said.on.push(Command::Ack { kind, seq, props });
                }
                Command::Request {
                    kind,
                    seq,
                    targets,
                    props,
                } => {
                    let props = leaving(props);
                    said.on.push(Command::Request {
                        kind,
                        seq,
                        targets,
                        props,
                    });
                }
                Command::Message {
                    kind,
                    target,
                    props,
                    body: _,
                } => {
                    let props = leaving(props);
                    let body = None;
                    said.on.push(Command::Message {
                        kind,
                        target,
                        props,
                        body,
                    });
                }
                Command::Push { .. } | Command::Pop => {
                    was_hidden = false;
                    said.on.push(command);
                }
                // These are for the orchestrator, which doesn't send any, or about something hidden.
                Command::Pragma(_) | Command::Event { .. } => {}
            }
        }
        said
    }
}

fn leaving(mut props: Vec<Prop>) -> Vec<Prop> {
    props.retain(|p| may_leave(p) && !is_too_long(p));
    props
}

/// The answer to `?paste` can be in a file, which nobody could open there.
fn pasted(props: Vec<Prop>) -> Vec<Prop> {
    let Some(path) = get(&props, "path").map(str::to_owned) else {
        return leaving(props);
    };
    let mut rest = leaving(props);
    match read_small(&path) {
        Ok(data) => rest.push(val("data", STANDARD.encode(data))),
        Err(e) => {
            tracing::info!("something that was copied stays here: {e}");
            rest.push(val("error", "too-large"));
        }
    }
    rest
}

fn read_small(path: &str) -> std::io::Result<Vec<u8>> {
    use std::io::{Error, Read};
    let file = std::fs::File::open(path)?;
    if !file.metadata()?.is_file() {
        return Err(Error::other("it isn't a file"));
    }
    let mut data = Vec::new();
    file.take(PASTED + 1).read_to_end(&mut data)?;
    match data.len() as u64 > PASTED {
        true => Err(Error::other("it is too large")),
        false => Ok(data),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(commands: &[Command]) -> String {
        String::from_utf8(write(commands)).unwrap()
    }

    fn out(filter: &mut Outward, commands: &str) -> String {
        text(&filter.take(parse(commands).unwrap()).on)
    }

    #[test]
    fn secrets_stay_here() {
        let mut filter = Outward::default();
        let said = out(&mut filter, "+clipboard a:c types=\"text/plain\"");
        assert!(said.contains("+clipboard a:c"), "{said}");
        // It becomes secret, so it is gone there, and so is all that comes after.
        let said = out(&mut filter, "@clipboard a:c secret");
        assert!(said.contains("-clipboard a:c"), "{said}");
        assert!(!said.contains("secret"), "{said}");
        assert_eq!(out(&mut filter, "@clipboard a:c types=\"text/html\""), "");
        assert_eq!(out(&mut filter, "-clipboard a:c"), "");
        let said = out(&mut filter, "+clipboard a:c types=\"text/plain\"");
        assert!(said.contains("+clipboard a:c"), "{said}");
    }

    #[test]
    fn what_is_in_something_hidden_is_hidden_too() {
        let mut filter = Outward::default();
        let batch = "+clipboard a:c secret { +view a:x { +text a:t content=\"pin\" } } +view a:y { +text a:z content=\"b\" }";
        let said = out(&mut filter, batch);
        assert!(!said.contains("pin") && !said.contains("a:x"), "{said}");
        assert!(said.contains("a:y") && said.contains("a:z"), "{said}");
        assert_eq!(said.matches('{').count(), 1, "{said}");
        assert_eq!(out(&mut filter, "@text a:t content=\"1234\""), "");
    }

    #[test]
    fn paths_and_sockets_stay_here() {
        let mut filter = Outward::default();
        let said = out(
            &mut filter,
            "+media-player m:p title=A path=\"/home/ana/a.mp3\" pid=4",
        );
        assert!(said.contains("title=A"), "{said}");
        assert!(!said.contains("/home") && !said.contains("pid"), "{said}");
    }

    #[test]
    fn pings_are_answered_here() {
        let mut filter = Outward::default();
        let said = filter.take(parse("!ping 7 _ +view a:v").unwrap());
        assert_eq!(said.on.len(), 1);
        assert!(text(&said.back).contains("!ack ping 7"));
        // Nobody else can answer them.
        let mut inward = Inward::default();
        assert_eq!(inward.take(parse("!ack ping 7").unwrap()), Ok(vec![]));
    }

    #[test]
    fn others_can_only_observe() {
        let mut filter = Inward::default();
        let batch = "#observe notification #claim button #redirect a #handle view?measure #tap view!keydown";
        let kept = text(&filter.take(parse(batch).unwrap()).unwrap());
        assert!(kept.contains("#observe notification"), "{kept}");
        for word in ["claim", "redirect", "handle", "tap"] {
            assert!(!kept.contains(word), "{kept}");
        }
    }

    #[test]
    fn there_are_limits() {
        let mut filter = Inward::default();
        for i in 0..OBJECTS {
            filter.take(parse(&format!("+view v{i}")).unwrap()).unwrap();
        }
        // The same one again is fine.
        assert!(filter.take(parse("+view v0").unwrap()).is_ok());
        assert_eq!(filter.take(parse("+view more").unwrap()), Err(TooMuch));

        let long = format!("+view v content=\"{}\"", "a".repeat(VALUE + 1));
        assert!(Inward::default().take(parse(&long).unwrap()).is_err());

        let mut reader = Reader::default();
        let mut result = reader.feed(b"\x1b_B+view a content=\"");
        for _ in 0..100 {
            result = result.and_then(|_| reader.feed(&[b'a'; 65536]));
        }
        assert_eq!(result, Err(TooMuch));
    }

    #[test]
    fn batches_come_in_any_parts() {
        let data = b"text\x1b_B+view a\x1b\\more\x1b_Ga=t;x\x1b\\\x1b_B-view a\x1b\\";
        for size in 1..data.len() {
            let mut reader = Reader::default();
            let parts = data.chunks(size).map(|p| reader.feed(p).unwrap());
            let found: Vec<_> = parts.flatten().collect();
            assert_eq!(found.len(), 2);
        }
    }

    #[test]
    fn what_is_pasted_goes_along() {
        let path = std::env::temp_dir().join(format!("byo-devices-paste-{}", std::process::id()));
        std::fs::write(&path, b"abc").unwrap();
        let mut filter = Outward::default();
        let said = out(
            &mut filter,
            &format!(".paste 0 type=\"image/png\" path=\"{}\"", path.display()),
        );
        assert!(said.contains("YWJj") && !said.contains("path"), "{said}");
        std::fs::remove_file(&path).unwrap();
        let said = out(
            &mut filter,
            ".paste 0 type=\"image/png\" path=\"/dev/zero\"",
        );
        assert!(said.contains("error=too-large"), "{said}");
    }
}
