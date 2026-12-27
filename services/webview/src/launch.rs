//! What an installed app is opened with: files, or something that is shared with it. Its page gets it from `app.js`.
//!
//! The app gives us what is in the files, and not where they are, as we may be able to read more than it.

use std::ops::Range;
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use byo::Prop;
use byo_kit::props::get;
use serde_json::{Value, json};

use crate::url::Url;

/// How large all files can be together
pub const MOST: u64 = 32 << 20;
/// How many there can be
pub const FILES: usize = 64;
/// How long all texts together can be
const LONGEST: usize = 512 * 1024;
/// How much goes into one message. The engine takes up to 1 MB, and base64 makes it a third larger.
const PIECE: usize = 512 * 1024;
/// How long it waits for a page
const PATIENCE: Duration = Duration::from_secs(60);

#[derive(Debug)]
struct File {
    name: String,
    kind: String,
    /// In a form, if there is one
    field: String,
    data: Range<usize>,
}

#[derive(Debug)]
pub struct Launch {
    /// The page that gets it
    url: Url,
    /// Where to send it as a form. Otherwise, the page gets it as it is.
    post: Option<Url>,
    fields: Vec<(String, String)>,
    files: Vec<File>,
    data: Vec<u8>,
    since: Instant,
    /// A page is still on its way that this isn't for.
    has_stray: bool,
}

impl Launch {
    /// `scope` is what belongs to the app, and nothing is sent anywhere else.
    pub fn parse(props: &[Prop], scope: &Url, now: Instant) -> Result<Self, &'static str> {
        let url = get(props, "url").and_then(Url::parse).ok_or("invalid")?;
        let about = get(props, "about").ok_or("invalid")?;
        let data = match get(props, "path") {
            Some(path) => byo::memory::read(path, MOST).map_err(|_| "unreadable")?,
            None => Vec::new(),
        };
        Self::read(url, about, data, scope, now).ok_or("invalid")
    }

    fn read(url: Url, about: &str, data: Vec<u8>, scope: &Url, now: Instant) -> Option<Self> {
        if about.len() > LONGEST || !url.is_within(scope) {
            return None;
        }
        let about: Value = serde_json::from_str(about).ok()?;
        let post = match about["post"].as_str() {
            Some(url) => Some(Url::parse(url).filter(|u| u.is_within(scope))?),
            None => None,
        };
        let list = |name: &str| about[name].as_array().cloned().unwrap_or_default();
        let field = |field: &Value| {
            let text = |at: usize| field[at].as_str().map(str::to_owned);
            Some((text(0)?, text(1)?))
        };
        let fields = list("fields").iter().map(field).collect::<Option<_>>()?;
        let mut at = 0_usize;
        let mut files = Vec::new();
        for file in list("files") {
            let text = |name: &str| file[name].as_str().unwrap_or_default().to_owned();
            let end = at.checked_add(usize::try_from(file["size"].as_u64()?).ok()?)?;
            if end > data.len() || files.len() == FILES {
                return None;
            }
            files.push(File {
                name: text("name"),
                kind: text("type"),
                field: text("field"),
                data: at..end,
            });
            at = end;
        }
        Some(Self {
            url,
            post,
            fields,
            files,
            data,
            since: now,
            has_stray: false,
        })
    }

    pub fn url(&self) -> &Url {
        &self.url
    }

    /// Whether the page at this address can have it at once. A form can be sent from any page of the app.
    pub fn is_for(&self, url: &str) -> bool {
        self.post.is_some() || Url::parse(url).as_ref() == Some(&self.url)
    }

    /// The page is loaded for it now. Another one may still come before that.
    pub fn wait(&mut self, has_stray: bool) {
        self.has_stray = has_stray;
    }

    /// Whether it is for a page that is there now. It can have another address, as websites send people on.
    pub fn meets(&mut self, url: &str) -> bool {
        self.is_for(url) || !std::mem::take(&mut self.has_stray)
    }

    /// The page that it is for has never come.
    pub fn is_late(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.since) > PATIENCE
    }

    /// What `app.js` gets, one after the other
    pub fn messages(&self) -> Vec<Value> {
        let files = self.files.iter();
        let files = files.map(|f| json!({ "name": f.name, "type": f.kind, "field": f.field }));
        let mut messages = vec![json!({
            "kind": "launch",
            "post": self.post.as_ref().map(Url::to_string),
            "fields": self.fields,
            "files": files.collect::<Vec<_>>(),
        })];
        for (i, file) in self.files.iter().enumerate() {
            let pieces = self.data[file.data.clone()].chunks(PIECE);
            messages.extend(pieces.map(|piece| {
                let data = BASE64.encode(piece);
                json!({ "kind": "piece", "file": i, "data": data })
            }));
        }
        messages.push(json!({ "kind": "end" }));
        messages
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(about: &Value, data: &[u8]) -> Option<Launch> {
        let scope = Url::parse("https://a.org/app/").unwrap();
        let url = scope.join("open").unwrap();
        Launch::read(
            url,
            &about.to_string(),
            data.to_vec(),
            &scope,
            Instant::now(),
        )
    }

    #[test]
    fn files_come_in_pieces() {
        let data = vec![7; PIECE + 5];
        let about = json!({ "files": [
            { "name": "a", "type": "text/plain", "size": 2 },
            { "name": "b", "type": "image/png", "size": PIECE + 3 },
            { "name": "empty", "size": 0 },
        ]});
        let launch = read(&about, &data).unwrap();
        let messages = launch.messages();
        let kinds: Vec<&str> = messages.iter().filter_map(|m| m["kind"].as_str()).collect();
        assert_eq!(kinds, ["launch", "piece", "piece", "piece", "end"]);
        assert_eq!(messages[0]["files"][1]["name"], "b");
        assert_eq!(messages[0]["post"], Value::Null);
        assert_eq!(messages[1]["data"], "Bwc=");
        assert_eq!(messages[3]["file"], 1);
        // With what is around it, each is less than the engine takes.
        assert!(messages.iter().all(|m| m.to_string().len() < 1 << 20));
        assert!(!launch.is_late(Instant::now()));
        assert!(launch.is_late(Instant::now() + Duration::from_secs(61)));
    }

    #[test]
    fn it_finds_its_page() {
        let mut launch = read(&json!({}), b"").unwrap();
        let (own, other) = ("https://a.org/app/open#x", "https://a.org/app/");
        assert!(launch.is_for(own) && !launch.is_for(other));
        launch.wait(true);
        assert!(!launch.meets(other) && launch.meets(own));
        // The website has sent it on.
        assert!(launch.meets(other));
        let post = json!({ "post": "https://a.org/app/share" });
        assert!(read(&post, b"").unwrap().is_for(other));
    }

    #[test]
    fn what_doesnt_fit_is_refused() {
        // More than there is
        assert!(read(&json!({ "files": [{ "size": 3 }] }), b"ab").is_none());
        assert!(
            read(
                &json!({ "files": [{ "size": u64::MAX }, { "size": 5 }] }),
                b"ab"
            )
            .is_none()
        );
        assert!(read(&json!({ "files": [{ "name": "x" }] }), b"ab").is_none());
        assert!(read(&json!({ "fields": [["a"]] }), b"").is_none());
        // Somewhere else
        for url in ["https://b.org/app/", "https://a.org/", "javascript:x"] {
            assert!(read(&json!({ "post": url }), b"").is_none(), "{url}");
        }
        let about = json!({ "post": "https://a.org/app/share", "fields": [["title", "\"T\"\n"]] });
        let messages = read(&about, b"").unwrap().messages();
        assert_eq!(messages[0]["post"], "https://a.org/app/share");
        assert_eq!(messages[0]["fields"], json!([["title", "\"T\"\n"]]));
    }
}
