//! What browsers ask, and what they get, without a network. The same for `byo-devices-server` and in the local network.

use serde_json::{Value, json};

use crate::store::{Refusal, Store, is_id};
use crate::{MOST_PARTS, SEALED};

/// All that can be asked, for servers that need a list
pub const PATHS: &[(&str, &str)] = &[
    ("GET", "/drop"),
    ("GET", "/drop/drop.css"),
    ("GET", "/drop/crypt.js"),
    ("GET", "/drop/zip.js"),
    ("GET", "/drop/drop.js"),
    ("GET", "/drop/about"),
    ("GET", "/drop/part"),
    ("GET", "/drop/all"),
    ("POST", "/drop/take"),
    ("POST", "/drop/begin"),
    ("POST", "/drop/part"),
    ("POST", "/drop/end"),
    ("POST", "/drop/delete"),
];

/// The header with a key or ticket, which isn't in addresses, as those are in logs
pub const KEY: &str = "x-drop-key";
/// The longest body of a request
pub const LONGEST: usize = SEALED;

/// For every answer. The page can only load what is from the same server, and no other page can have it inside.
pub const HEADERS: &[(&str, &str)] = &[
    (
        "Content-Security-Policy",
        "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; \
         base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
    ),
    ("Referrer-Policy", "no-referrer"),
    ("X-Content-Type-Options", "nosniff"),
    ("X-Robots-Tag", "noindex"),
    ("Cache-Control", "no-store"),
];

pub struct Ask<'a> {
    pub method: &'a str,
    pub path: &'a str,
    pub query: &'a str,
    /// What is in the header `KEY`
    pub key: &'a str,
    pub body: &'a [u8],
}

#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    pub status: u16,
    pub kind: &'static str,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn json(status: u16, value: &Value) -> Self {
        Self {
            status,
            kind: "application/json",
            body: value.to_string().into_bytes(),
        }
    }

    pub fn refusal(refusal: Refusal) -> Self {
        let status = match refusal {
            Refusal::Gone => 404,
            Refusal::Full => 413,
            Refusal::Changed => 409,
            Refusal::Invalid => 400,
            Refusal::Failed => 500,
        };
        Self::json(status, &json!({ "error": refusal.word() }))
    }

    fn page(kind: &'static str, text: &str) -> Self {
        Self {
            status: 200,
            kind,
            body: text.as_bytes().to_vec(),
        }
    }
}

/// There is nothing in our addresses that would have to be decoded.
fn value<'a>(query: &'a str, name: &str) -> Option<&'a str> {
    let pairs = query.split('&').filter_map(|p| p.split_once('='));
    pairs.into_iter().find(|(n, _)| *n == name).map(|(_, v)| v)
}

/// `now` is in seconds since 1970.
pub fn answer(store: &Store, ask: &Ask<'_>, now: u64) -> Reply {
    const SCRIPT: &str = "text/javascript; charset=utf-8";
    match (ask.method, ask.path) {
        ("GET", "/drop") => Reply::page(
            "text/html; charset=utf-8",
            include_str!("../page/drop.html"),
        ),
        ("GET", "/drop/drop.css") => {
            Reply::page("text/css; charset=utf-8", include_str!("../page/drop.css"))
        }
        ("GET", "/drop/crypt.js") => Reply::page(SCRIPT, include_str!("../page/crypt.js")),
        ("GET", "/drop/zip.js") => Reply::page(SCRIPT, include_str!("../page/zip.js")),
        ("GET", "/drop/drop.js") => Reply::page(SCRIPT, include_str!("../page/drop.js")),
        _ => about_drop(store, ask, now).unwrap_or_else(Reply::refusal),
    }
}

fn about_drop(store: &Store, ask: &Ask<'_>, now: u64) -> Result<Reply, Refusal> {
    let id = value(ask.query, "id").filter(|id| is_id(id));
    let id = id.ok_or(Refusal::Invalid)?;
    let number = |name| {
        let number = value(ask.query, name).and_then(|n| n.parse::<u32>().ok());
        number.filter(|n| *n <= MOST_PARTS).ok_or(Refusal::Invalid)
    };
    let fine = |value: Value| Ok(Reply::json(200, &value));
    match (ask.method, ask.path) {
        ("GET", "/drop/about") => {
            let shown = store.about(id, now)?;
            fine(json!({ "ask": shown.ask, "until": shown.until, "left": shown.left }))
        }
        ("GET", "/drop/part") => Ok(Reply {
            status: 200,
            kind: "application/octet-stream",
            body: store.get(id, number("n")?, ask.key, now)?,
        }),
        ("GET", "/drop/all") => fine(json!({ "drops": store.answers(id, ask.key, now)? })),
        ("POST", "/drop/take") => fine(json!({ "ticket": store.take(id, now)? })),
        ("POST", "/drop/begin") => {
            let (id, key) = store.begin(id, now)?;
            fine(json!({ "id": id, "key": key }))
        }
        ("POST", "/drop/part") => {
            store.put(id, number("n")?, ask.key, ask.body, now)?;
            fine(json!({}))
        }
        ("POST", "/drop/end") => {
            store.end(id, number("parts")?, ask.key, now)?;
            fine(json!({}))
        }
        ("POST", "/drop/delete") => {
            store.delete(id, ask.key)?;
            fine(json!({}))
        }
        _ => Err(Refusal::Invalid),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Wish;
    use crate::store::tests::store;

    #[test]
    fn a_whole_drop() {
        let it = store();
        let ask = |method: &str, what: &str, query: &str, key: &str, body: &[u8]| {
            let path = format!("/drop{what}");
            let ask = Ask {
                method,
                path: &path,
                query,
                key,
                body,
            };
            answer(&it.0, &ask, 0)
        };
        let get = |reply: &Reply, name: &str| {
            let value: Value = serde_json::from_slice(&reply.body).unwrap();
            value[name].as_str().unwrap().to_owned()
        };
        let wish = Wish {
            ask: true,
            bytes: 100,
            until: 1000,
            uses: 1,
        };
        let (id, key) = it.0.create("ana", &wish, 0).unwrap();
        let of = |rest: &str| format!("id={id}{rest}");
        assert_eq!(
            ask("POST", "/part", &of("&n=0"), &key, b"question").status,
            200
        );
        assert_eq!(ask("GET", "/part", &of("&n=0"), "", b"").body, b"question");
        assert_eq!(ask("GET", "/part", &of(""), "", b"").status, 400);
        let begun = ask("POST", "/begin", &of(""), "", b"");
        let (its, its_key) = (get(&begun, "id"), get(&begun, "key"));
        let part = format!("id={its}&n=0");
        assert_eq!(ask("POST", "/part", &part, &its_key, b"answer").status, 200);
        assert_eq!(ask("POST", "/part", &part, &key, b"answer").status, 404);
        assert_eq!(
            ask("POST", "/end", &format!("id={its}&parts=1"), &its_key, b"").status,
            200
        );
        let all: Value =
            serde_json::from_slice(&ask("GET", "/all", &of(""), &key, b"").body).unwrap();
        assert_eq!(all, json!({ "drops": [[its, 1]] }));
        assert_eq!(get(&ask("GET", "/all", &of(""), "", b""), "error"), "gone");
        assert_eq!(ask("GET", "/about", "id=../../etc", "", b"").status, 400);
        assert_eq!(ask("GET", "/other", &of(""), "", b"").status, 400);
        for (method, path) in PATHS.iter().filter(|p| p.0 == "GET" && !p.1.ends_with("t")) {
            let what = path.strip_prefix("/drop").unwrap();
            if what != "/all" {
                assert_eq!(ask(method, what, "", "", b"").status, 200, "{path}");
            }
        }
        assert_eq!(ask("POST", "/delete", &of(""), &key, b"").status, 200);
        assert_eq!(ask("GET", "/about", &of(""), "", b"").status, 404);
    }
}
