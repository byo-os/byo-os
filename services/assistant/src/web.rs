//! Talking to servers, which answer bit by bit

use std::io::{BufRead, BufReader, Read};
use std::time::Duration;

use byo_acp::{agents, words};
use byo_kit::tr;
pub use byo_kit::web::Stop;
use byo_kit::web::{HAS_CURL, Request, open};
use serde_json::Value;

/// Longer lines, and longer lists of models, make no sense.
const LONGEST: u64 = 4 << 20;

const LONGEST_ANSWER: Duration = Duration::from_secs(300);

const AGENT: &str = concat!("byo-assistant/", env!("CARGO_PKG_VERSION"));

/// What went wrong
#[derive(Debug, Clone, PartialEq)]
pub enum Trouble {
    /// Nobody answers there.
    Nobody,
    Said(String),
}

pub trait Web: Send + Sync {
    /// Send something, or only ask if `body` is empty, and get the lines of the answer one by one. `line` returns
    /// whether it wants more.
    fn ask(
        &self,
        url: &str,
        body: &str,
        stop: &Stop,
        line: &mut dyn FnMut(&str) -> bool,
    ) -> Result<(), Trouble>;

    /// The whole answer
    fn get(&self, url: &str, body: &str, stop: &Stop) -> Result<Value, Trouble> {
        let mut all = String::new();
        self.ask(url, body, stop, &mut |line| {
            all.push_str(line);
            all.len() < LONGEST as usize
        })?;
        serde_json::from_str(&all).map_err(|_| Trouble::Nobody)
    }
}

pub struct Curl;

/// Why, in the words of the server
fn reason(status: &str, body: &str) -> String {
    let value: Value = serde_json::from_str(body).unwrap_or_default();
    let error = &value["error"];
    let said = error["message"].as_str().or(error.as_str());
    let said = said.or(value["message"].as_str()).unwrap_or_default();
    match (status, words::line(&words::reveal(said), 200)) {
        ("401" | "403", _) => {
            tr!("The server requires a key, which isn’t supported yet.").to_owned()
        }
        (_, said) if !said.is_empty() => said,
        (status, _) => tr!("The server answered with status {status}.", status),
    }
}

impl Web for Curl {
    fn ask(
        &self,
        url: &str,
        body: &str,
        stop: &Stop,
        line: &mut dyn FnMut(&str) -> bool,
    ) -> Result<(), Trouble> {
        let missing =
            || Trouble::Said(tr!("This requires curl, which isn’t installed.").to_owned());
        if HAS_CURL && agents::find("curl").is_none() {
            return Err(missing());
        }
        let (reply, body) = open(&request(url, body, stop)).map_err(|_| Trouble::Nobody)?;
        read(reply.status, BufReader::new(body), line)
    }
}

fn request(url: &str, body: &str, stop: &Stop) -> Request {
    let has_body = !body.is_empty();
    let json = has_body.then(|| "Content-Type: application/json".to_owned());
    // So that each word comes at once
    let headers = [Some("Accept-Encoding: identity".to_owned()), json];
    let is_secure = url.starts_with("https://");
    Request {
        // It isn't sent on to anyone else, as nobody has agreed to that.
        moves: 0,
        may_be_plain: true,
        headers: headers.into_iter().flatten().collect(),
        body: has_body.then(|| body.to_owned()),
        connect: Duration::from_secs(if is_secure { 15 } else { 3 }),
        // Some think for long before they say anything.
        time: LONGEST_ANSWER,
        stall: LONGEST_ANSWER,
        largest: 1 << 30,
        stop: stop.clone(),
        ..Request::new(url, AGENT)
    }
}

/// The lines of an answer
fn read(
    status: u16,
    mut from: impl BufRead,
    line: &mut dyn FnMut(&str) -> bool,
) -> Result<(), Trouble> {
    let is_good = (200..300).contains(&status);
    // The start of it, for what went wrong
    let mut start = String::new();
    let mut data = Vec::new();
    loop {
        data.clear();
        let count = from.by_ref().take(LONGEST).read_until(b'\n', &mut data);
        let text = String::from_utf8_lossy(&data);
        let text = text.trim_end_matches(['\n', '\r']);
        match count {
            Err(_) if is_good => return Err(Trouble::Nobody),
            Err(_) | Ok(0) if !is_good => {
                let status = status.to_string();
                return Err(Trouble::Said(reason(&status, &start)));
            }
            Err(_) | Ok(0) => return Ok(()),
            Ok(_) if !is_good => {
                if start.len() < 4096 {
                    start.push_str(text);
                }
            }
            Ok(_) => {
                if !text.is_empty() && !line(text) {
                    return Ok(());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(status: u16, text: impl Read) -> (Vec<String>, Result<(), Trouble>) {
        let mut all = Vec::new();
        let result = read(status, BufReader::new(text), &mut |line| {
            all.push(line.to_owned());
            line != "enough"
        });
        (all, result)
    }

    #[test]
    fn what_comes_back() {
        assert_eq!(
            lines(200, &b"a\r\n\nb"[..]),
            (vec!["a".into(), "b".into()], Ok(()))
        );
        assert_eq!(lines(200, &b"a\nenough\nb\n"[..]).0, ["a", "enough"]);
        // It breaks off.
        struct Broken;
        impl Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                Err(std::io::Error::other(byo_kit::web::Trouble::Broken))
            }
        }
        let (all, result) = lines(200, (&b"a\n"[..]).chain(Broken));
        assert_eq!((all.len(), result), (1, Err(Trouble::Nobody)));
        // What isn't an answer isn't taken for one.
        let (all, result) = lines(
            404,
            &b"{\"error\": {\n\"message\": \"model not found\"}}"[..],
        );
        assert_eq!(
            (all.len(), result),
            (0, Err(Trouble::Said("model not found".into())))
        );
        assert_eq!(
            reason("500", "<html>"),
            "The server answered with status 500."
        );
        assert!(reason("401", "").contains("key"));
    }

    #[test]
    fn who_is_asked() {
        let stop = Stop::default();
        let here = request("http://127.0.0.1:1/", "{}", &stop);
        assert!(here.may_be_plain && here.headers.len() == 2);
        assert_eq!(here.body.as_deref(), Some("{}"));
        let there = request("https://a.org/", "", &stop);
        assert!(there.body.is_none() && there.headers.len() == 1 && there.moves == 0);
    }

    #[test]
    fn stopping() {
        let stop = Stop::default();
        assert!(!stop.is_stopped());
        stop.clone().stop();
        assert!(stop.is_stopped());
    }
}
