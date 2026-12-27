//! What an app from a website can open, and what can be shared with it, as its manifest says.
//!
//! It is all from a stranger. So types and schemes are only those that make sense, and everything is opened by a page of the
//! app itself.

use byo_kit::{types, uri};
use byo_webview::url::Url;
use serde_json::{Map, Value, json};

/// How many types and so on there can be
const MOST: usize = 32;

/// Schemes that websites can handle apart from `web+…`. These are among those that browsers have for that.
const SCHEMES: [&str; 11] = [
    "geo", "im", "irc", "ircs", "magnet", "mailto", "matrix", "sms", "tel", "webcal", "xmpp",
];

/// Where files of some types are opened
#[derive(Debug, Clone, PartialEq)]
pub struct FileHandler {
    pub url: Url,
    pub types: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProtocolHandler {
    pub scheme: String,
    /// With `%s` in it
    pub url: Url,
}

/// How something gets to the app that is shared with it
#[derive(Debug, Clone, PartialEq)]
pub struct ShareTarget {
    pub url: Url,
    /// It is sent like a form, and not a part of the address.
    pub is_post: bool,
    /// What the fields for them are called
    pub title: Option<String>,
    pub text: Option<String>,
    pub link: Option<String>,
    /// The fields for files, with the types that they take
    pub files: Vec<(String, Vec<String>)>,
}

/// Something with one slash, which can't be more than that in a `.desktop` file
fn is_type(kind: &str) -> bool {
    let is_part = |part: &str| {
        let is_fine = |b: u8| b.is_ascii_alphanumeric() || b"+-._".contains(&b);
        !part.is_empty() && part.len() < 100 && part.bytes().all(is_fine)
    };
    kind.split_once('/').is_some_and(|(group, name)| {
        // `x-scheme-handler` and `inode` aren't for files.
        let groups = [
            "application",
            "audio",
            "font",
            "image",
            "model",
            "text",
            "video",
        ];
        groups.contains(&group) && is_part(name)
    })
}

/// Also `image/*` and `*/*`
fn is_group(kind: &str) -> bool {
    kind == "*/*"
        || matches!(
            kind,
            "image/*" | "audio/*" | "video/*" | "text/*" | "font/*"
        )
}

/// The type of files with names such as `.txt`
fn of_ending(ending: &str) -> Option<String> {
    let ending = ending.strip_prefix('.')?;
    let kind = types::by_name(&format!("file.{ending}"))?;
    Some(kind.to_owned()).filter(|k| is_type(k))
}

/// The same thing twice is once too often, and there can't be too many.
fn tidy(types: impl Iterator<Item = String>) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    for kind in types {
        if all.len() < MOST && !all.contains(&kind) {
            all.push(kind);
        }
    }
    all
}

fn words(list: &Value) -> impl Iterator<Item = String> {
    let one = list.as_str().map(str::to_owned);
    let many = list.as_array().into_iter().flatten();
    let many = many.filter_map(|w| w.as_str().map(str::to_owned));
    one.into_iter().chain(many)
}

fn files(list: &Value, own: impl Fn(&str) -> Option<Url>) -> Vec<FileHandler> {
    let handler = |handler: &Value| {
        let mut all = Vec::new();
        for (kind, endings) in handler["accept"].as_object()? {
            let kind = kind.to_ascii_lowercase();
            all.extend(Some(kind).filter(|k| is_type(k)));
            all.extend(words(endings).filter_map(|e| of_ending(&e)));
        }
        let mut types = tidy(all.into_iter());
        types.sort();
        let url = own(handler["action"].as_str()?)?;
        (!types.is_empty()).then_some(FileHandler { url, types })
    };
    let list = list.as_array().into_iter().flatten();
    list.take(MOST).filter_map(handler).collect()
}

fn protocols(list: &Value, own: impl Fn(&str) -> Option<Url>) -> Vec<ProtocolHandler> {
    let handler = |handler: &Value| {
        let scheme = handler["protocol"].as_str()?.to_ascii_lowercase();
        let own_name = scheme.strip_prefix("web+");
        let is_own = own_name.is_some_and(|n| {
            (1..40).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_lowercase())
        });
        if !is_own && !SCHEMES.contains(&scheme.as_str()) {
            return None;
        }
        let url = own(handler["url"].as_str()?)?;
        let has_place = url.to_string().contains("%s");
        has_place.then_some(ProtocolHandler { scheme, url })
    };
    let list = list.as_array().into_iter().flatten();
    list.take(MOST).filter_map(handler).collect()
}

fn share(target: &Value, own: impl Fn(&str) -> Option<Url>) -> Option<ShareTarget> {
    let params = target["params"].as_object()?;
    let name = |name: &Value| name.as_str().map(str::to_owned).filter(|n| n.len() < 200);
    let param = |key: &str| params.get(key).and_then(name).filter(|n| !n.is_empty());
    let is = |key: &str, value: &str| {
        let set = target[key].as_str().unwrap_or_default();
        set.eq_ignore_ascii_case(value)
    };
    let is_post = is("method", "post");
    let field = |file: &Value| {
        let kinds = words(&file["accept"]).filter_map(|a| match a.starts_with('.') {
            true => of_ending(&a),
            false => Some(a.to_ascii_lowercase()).filter(|a| is_type(a) || is_group(a)),
        });
        let kinds = tidy(kinds);
        Some((name(&file["name"])?, kinds)).filter(|(_, k)| !k.is_empty())
    };
    // Files can only be sent, and one field needn't be a list.
    let fields = params
        .get("files")
        .filter(|_| is_post && is("enctype", "multipart/form-data"));
    let fields: Vec<&Value> = match fields {
        Some(Value::Array(fields)) => fields.iter().collect(),
        Some(field) => vec![field],
        None => Vec::new(),
    };
    let target = ShareTarget {
        url: own(target["action"].as_str()?)?,
        is_post,
        title: param("title"),
        text: param("text"),
        link: param("url"),
        files: fields.into_iter().take(8).filter_map(field).collect(),
    };
    (!target.takes().is_empty()).then_some(target)
}

impl FileHandler {
    fn json(&self) -> Value {
        let types = self.types.iter().map(|t| (t.clone(), json!([])));
        json!({ "action": self.url.to_string(), "accept": types.collect::<Map<_, _>>() })
    }
}

impl ProtocolHandler {
    /// The page for an address with this scheme. `None` if it is for another one.
    pub fn page(&self, address: &str) -> Option<String> {
        let (scheme, _) = address.split_once(':')?;
        if !scheme.eq_ignore_ascii_case(&self.scheme) {
            return None;
        }
        let page = self.url.to_string();
        Some(page.replacen("%s", &uri::encode_part(address), 1))
    }
}

/// Whether a type is one of those that something takes, which can be `image/*`
fn fits(kind: &str, taken: &str) -> bool {
    match taken.strip_suffix('*') {
        Some("*/") => true,
        Some(start) => kind.starts_with(start),
        None => kind == taken,
    }
}

impl ShareTarget {
    /// For `X-BYO-Share`, see `SHARE.md`
    pub fn takes(&self) -> Vec<String> {
        let text = self.text.as_ref().or(self.title.as_ref());
        let texts = [
            text.map(|_| "text/plain".to_owned()),
            self.link.as_ref().map(|_| "text/uri-list".to_owned()),
        ];
        let files = self
            .files
            .iter()
            .flat_map(|(_, kinds)| kinds.iter().cloned());
        tidy(texts.into_iter().flatten().chain(files))
    }

    /// The field for a file
    pub fn field(&self, kind: &str) -> Option<&str> {
        let mut fields = self.files.iter();
        let found = fields.find(|(_, taken)| taken.iter().any(|t| fits(kind, t)));
        found.map(|(name, _)| name.as_str())
    }

    /// What goes into which field, as far as there are some
    pub fn fields(&self, title: &str, text: &str, link: &str) -> Vec<(String, String)> {
        // Without a place for a link, it is a part of the text.
        let text = match &self.link {
            None if !link.is_empty() => format!("{text} {link}").trim().to_owned(),
            _ => text.to_owned(),
        };
        let all = [
            (&self.title, title.to_owned()),
            (&self.text, text),
            (&self.link, link.to_owned()),
        ];
        let all = all.into_iter().filter(|(_, value)| !value.is_empty());
        all.filter_map(|(name, value)| Some((name.clone()?, value)))
            .collect()
    }

    /// The page for this, if nothing is sent
    pub fn page(&self, fields: &[(String, String)]) -> String {
        let address = self.url.to_string();
        let start = address.split('?').next().unwrap_or_default();
        let part = |(name, value): &(String, String)| {
            format!("{}={}", uri::encode_part(name), uri::encode_part(value))
        };
        let parts: Vec<String> = fields.iter().map(part).collect();
        format!("{start}?{}", parts.join("&"))
    }

    fn json(&self) -> Value {
        let files = self.files.iter();
        let files = files.map(|(name, accept)| json!({ "name": name, "accept": accept }));
        json!({
            "action": self.url.to_string(),
            "method": if self.is_post { "POST" } else { "GET" },
            "enctype": "multipart/form-data",
            "params": {
                "title": self.title,
                "text": self.text,
                "url": self.link,
                "files": files.collect::<Vec<_>>(),
            },
        })
    }
}

/// All that an app can open
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Handlers {
    pub files: Vec<FileHandler>,
    pub protocols: Vec<ProtocolHandler>,
    pub share: Option<ShareTarget>,
}

impl Handlers {
    /// From a manifest. `own` is for addresses in it, and only has those that belong to the app.
    pub fn read(all: &Value, own: impl Fn(&str) -> Option<Url>) -> Self {
        Self {
            files: files(&all["file_handlers"], &own),
            protocols: protocols(&all["protocol_handlers"], &own),
            share: share(&all["share_target"], &own),
        }
    }

    /// How a manifest says the same, for the file of the app
    pub fn write(&self) -> [(&'static str, Value); 3] {
        let files = self.files.iter().map(FileHandler::json);
        let protocols = self.protocols.iter();
        let protocols =
            protocols.map(|p| json!({ "protocol": p.scheme, "url": p.url.to_string() }));
        let share = self.share.as_ref();
        [
            ("file_handlers", files.collect()),
            ("protocol_handlers", protocols.collect()),
            ("share_target", share.map_or(Value::Null, ShareTarget::json)),
        ]
    }

    /// What it can open, as in a `.desktop` file
    pub fn types(&self) -> Vec<String> {
        let files = self.files.iter().flat_map(|f| f.types.iter().cloned());
        let schemes = self.protocols.iter();
        let schemes = schemes.map(|p| format!("x-scheme-handler/{}", p.scheme));
        let mut all: Vec<String> = files.chain(schemes).collect();
        all.sort();
        all.dedup();
        all
    }

    /// The page that opens files of a type
    pub fn page_for(&self, kind: &str) -> Option<&Url> {
        let mut files = self.files.iter();
        let found = files.find(|f| f.types.iter().any(|t| t == kind));
        found.map(|f| &f.url)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn own(text: &str) -> Option<Url> {
        let app = Url::parse("https://a.org/app/").unwrap();
        app.join(text).filter(|u| u.is_within(&app))
    }

    /// What there is after it was written and read again
    fn again(key: &str, manifest: &Value) -> Handlers {
        let written = Handlers::read(manifest, own).write();
        let (_, value) = written.into_iter().find(|(k, _)| *k == key).unwrap();
        let mut all = json!({});
        all[key] = value;
        Handlers::read(&all, own)
    }

    #[test]
    fn files_that_it_opens() {
        let list = json!([
            { "action": "open", "accept": {
                "text/plain": [".txt"],
                "application/x-own": ".png",
                "x-scheme-handler/https": [],
                "inode/directory": [],
                "a;b/c": [],
                "image/*": [".gif", "jpg"],
            }},
            { "action": "https://b.org/", "accept": { "text/plain": [] } },
            { "action": "/elsewhere", "accept": { "text/plain": [] } },
            { "action": "nothing", "accept": {} },
            5,
        ]);
        let all = files(&list, own);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].url.to_string(), "https://a.org/app/open");
        let types = &all[0].types;
        assert!(types.contains(&"text/plain".to_owned()), "{types:?}");
        assert!(types.contains(&"application/x-own".to_owned()), "{types:?}");
        assert!(types.iter().all(|t| is_type(t)), "{types:?}");
        // What is written is read again.
        assert_eq!(
            again("file_handlers", &json!({ "file_handlers": list })).files,
            all
        );
    }

    #[test]
    fn addresses_that_it_opens() {
        let list = json!([
            { "protocol": "web+tea", "url": "tea?type=%s" },
            { "protocol": "mailto", "url": "/app/write?to=%s&again=%s" },
            { "protocol": "https", "url": "x?%s" },
            { "protocol": "file", "url": "x?%s" },
            { "protocol": "web+", "url": "x?%s" },
            { "protocol": "web+a;b", "url": "x?%s" },
            { "protocol": "web+none", "url": "x" },
            { "protocol": "tel", "url": "https://b.org/%s" },
        ]);
        let all = protocols(&list, own);
        let schemes: Vec<&str> = all.iter().map(|p| p.scheme.as_str()).collect();
        assert_eq!(schemes, ["web+tea", "mailto"]);
        assert_eq!(
            all[0].page("WEB+tea:a/../b?c&d#e").as_deref(),
            Some("https://a.org/app/tea?type=WEB%2Btea%3Aa%2F..%2Fb%3Fc%26d%23e")
        );
        assert_eq!(all[0].page("mailto:x"), None);
        // Only the first place, and what is put there isn't one.
        assert_eq!(
            all[1].page("mailto:%s").as_deref(),
            Some("https://a.org/app/write?to=mailto%3A%25s&again=%s")
        );
        let list = json!({ "protocol_handlers": list });
        assert_eq!(again("protocol_handlers", &list).protocols, all);
    }

    #[test]
    fn what_is_shared_with_it() {
        let get = json!({ "action": "new", "params": { "title": "t", "text": "x" } });
        let get = share(&get, own).unwrap();
        assert_eq!(get.takes(), ["text/plain"]);
        let fields = get.fields("A & B", "", "https://b.org/");
        assert_eq!(
            get.page(&fields),
            "https://a.org/app/new?t=A%20%26%20B&x=https%3A%2F%2Fb.org%2F"
        );
        let post = json!({
            "action": "share", "method": "post", "enctype": "multipart/form-data",
            "params": { "url": "link", "files": [
                { "name": "pictures", "accept": ["image/*", "x;y/z"] },
                { "name": "others", "accept": "text/csv" },
            ]},
        });
        let post = share(&post, own).unwrap();
        assert!(post.is_post);
        assert_eq!(post.takes(), ["text/uri-list", "image/*", "text/csv"]);
        assert_eq!(post.field("image/png"), Some("pictures"));
        assert_eq!(post.field("text/csv"), Some("others"));
        assert_eq!(post.field("text/plain"), None);
        for target in [get, post] {
            assert_eq!(share(&target.json(), own), Some(target));
        }
        // Files can't be a part of an address, and nothing goes to others.
        let files = json!([{ "name": "f", "accept": "*/*" }]);
        for target in [
            json!({ "action": "x", "params": { "files": files } }),
            json!({ "action": "https://b.org/", "params": { "text": "t" } }),
            json!({ "action": "x" }),
            Value::Null,
        ] {
            assert_eq!(share(&target, own), None, "{target}");
        }
    }
}
