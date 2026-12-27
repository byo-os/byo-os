//! Copies of data. Some things can't wait on the shelf until someone drags them on, such as what Wayland apps let one
//! drag. So we take what is in them, and offer that.

use std::fs::File;
use std::io::{self, Write as _};
use std::path::PathBuf;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use byo::Prop;
use byo::memory::{self, Stash};
use byo::mime;
use byo_kit::out::val;
use byo_kit::props::{get, has};
use byo_kit::uri;

/// What is larger is a file.
const SMALL: usize = 64 * 1024;

/// The most that goes through the pipes
const MAX_INLINE: u64 = 32 * 1024 * 1024;

/// The most that is kept of one thing in one type
const LARGEST: u64 = 256 * 1024 * 1024;

/// How many types of one thing are kept
const MAX_TYPES: usize = 8;

/// The longest list of files, and the longest text to find a name in
const LONGEST: u64 = 4 * 1024 * 1024;

pub const FILES: &str = "text/uri-list";

pub fn types_of(props: &[Prop]) -> Vec<String> {
    let types = get(props, "types").unwrap_or_default().split(',');
    let types = types.map(str::trim).filter(|t| !t.is_empty());
    types.map(str::to_owned).collect()
}

/// Those that are worth having, each by one name only
pub fn wanted(types: &[String]) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    for kind in types {
        let is_data = kind.contains('/') || mime::is_text(kind);
        // Pixels are nothing without what describes them.
        if is_data && kind != mime::PIXELS && !all.iter().any(|k| mime::is_same(k, kind)) {
            all.push(kind.clone());
        }
    }
    all.truncate(MAX_TYPES);
    all
}

enum Data {
    Text(String),
    File(File),
}

/// Data in several types, the best one first
#[derive(Default)]
pub struct Kept(Vec<(String, Data)>);

/// What came of an answer to `?paste`
#[derive(Debug, PartialEq)]
pub enum Taken {
    Done,
    /// It is on another machine, so it has to be asked for with `inline`.
    Elsewhere,
}

impl Kept {
    /// Keep what an answer to `?paste` has.
    pub fn take(&mut self, kind: &str, props: &[Prop]) -> Taken {
        let data = match (get(props, "path"), get(props, "text"), get(props, "data")) {
            (Some(path), ..) => match open(path) {
                Ok(file) => file.map(Data::File),
                Err(_) => return Taken::Elsewhere,
            },
            (_, Some(text), _) if text.len() <= SMALL => Some(Data::Text(text.to_owned())),
            (_, Some(text), _) => stash(text.as_bytes()),
            (.., Some(data)) => BASE64.decode(data).ok().and_then(|d| stash(&d)),
            _ => None,
        };
        self.0.extend(data.map(|data| (kind.to_owned(), data)));
        Taken::Done
    }

    /// In the order in which they were offered
    pub fn sort(&mut self, types: &[String]) {
        self.0
            .sort_by_key(|(kind, _)| types.iter().position(|t| t == kind));
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn types(&self) -> Vec<String> {
        self.0.iter().map(|(kind, _)| kind.clone()).collect()
    }

    /// An answer to `?paste`
    pub fn give(&self, props: &[Prop]) -> Vec<Prop> {
        let types = self.types();
        let kind = mime::choose(&types, get(props, "type").unwrap_or("*/*"));
        let Some((kind, data)) = self.0.iter().find(|(k, _)| Some(k.as_str()) == kind) else {
            return vec![val("error", "no-such-type")];
        };
        let content = match data {
            Data::Text(text) => val("text", &**text),
            Data::File(file) if !has(props, "inline") => val("path", memory::path_of(file)),
            Data::File(file) => match memory::read(&memory::path_of(file), MAX_INLINE) {
                Ok(data) => val("data", BASE64.encode(data)),
                Err(_) => return vec![val("error", "too-large")],
            },
        };
        vec![val("type", &**kind), content]
    }

    /// What there is as text for one of these types, if it isn't too long
    pub fn text(&self, wanted: &str) -> Option<String> {
        let types = self.types();
        let kind = mime::choose(&types, wanted)?;
        let (_, data) = self.0.iter().find(|(k, _)| k == kind)?;
        match data {
            Data::Text(text) => Some(text.clone()),
            Data::File(file) => {
                let data = memory::read(&memory::path_of(file), LONGEST).ok()?;
                String::from_utf8(data).ok()
            }
        }
    }

    pub fn paths(&self) -> Vec<PathBuf> {
        let list = self.text(FILES).unwrap_or_default();
        uri::to_paths(&list)
    }
}

/// A list of files in an answer to `?paste`
pub fn list_in(props: &[Prop]) -> Option<String> {
    match (get(props, "text"), get(props, "path")) {
        (Some(text), _) => Some(text.to_owned()),
        (_, Some(path)) => String::from_utf8(memory::read(path, LONGEST).ok()?).ok(),
        _ => None,
    }
}

/// `None` if it is too large. It stays even if its owner closes it.
fn open(path: &str) -> io::Result<Option<File>> {
    let file = memory::open(path)?;
    let length = file.metadata()?.len();
    Ok((length <= LARGEST).then_some(file))
}

fn stash(data: &[u8]) -> Option<Data> {
    let file = Stash::new().and_then(|mut stash| {
        stash.write_all(data)?;
        stash.into_file()
    });
    match file {
        Ok(file) => Some(Data::File(file)),
        Err(e) => {
            tracing::warn!("can't keep what was dropped: {e}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies() {
        let types = ["TARGETS", "text/plain", "UTF8_STRING", "image/png"].map(str::to_owned);
        assert_eq!(wanted(&types), ["text/plain", "image/png"]);
        let mut kept = Kept::default();
        let picture = [val("data", BASE64.encode([1, 2, 3]))];
        assert_eq!(kept.take("image/png", &picture), Taken::Done);
        assert_eq!(kept.take("text/plain", &[val("text", "Hi")]), Taken::Done);
        assert_eq!(kept.take("text/html", &[val("error", "x")]), Taken::Done);
        let gone = [val("path", "/nowhere/at/all")];
        assert_eq!(kept.take("text/html", &gone), Taken::Elsewhere);
        kept.sort(&types);
        assert_eq!(kept.types(), ["text/plain", "image/png"]);
        assert_eq!(kept.text("text/plain").as_deref(), Some("Hi"));
        let answer = kept.give(&[val("type", "image/*"), byo_kit::out::flag("inline")]);
        assert_eq!(get(&answer, "data"), Some("AQID"));
        let path = kept.give(&[val("type", "image/*")]);
        let path = get(&path, "path").unwrap();
        assert_eq!(memory::read(path, 9).unwrap(), [1, 2, 3]);
        assert!(has(&kept.give(&[val("type", "audio/*")]), "error"));
        assert!(kept.paths().is_empty());
    }
}
