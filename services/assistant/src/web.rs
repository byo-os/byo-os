//! Talking to servers, with the program `curl`. What is sent goes over its stdin, as others can see arguments.

use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

use byo_acp::{agents, words};
use serde_json::Value;

/// Longer lines, and longer lists of models, make no sense.
const LONGEST: u64 = 4 << 20;

/// What comes before the status, at the end
const STATUS: &str = "byo-status ";

/// So that something that goes on can be stopped, from another thread
#[derive(Clone, Default)]
pub struct Stop(Arc<Mutex<(bool, Option<Child>)>>);

impl Stop {
    fn with<T>(&self, f: impl FnOnce(&mut (bool, Option<Child>)) -> T) -> T {
        f(&mut self.0.lock().unwrap_or_else(|e| e.into_inner()))
    }

    pub fn stop(&self) {
        self.with(|(is_stopped, child)| {
            *is_stopped = true;
            if let Some(child) = child {
                let _ = child.kill();
            }
        });
    }

    pub fn is_stopped(&self) -> bool {
        self.with(|(is_stopped, _)| *is_stopped)
    }

    /// It is ended with the rest. Returns whether it can go on.
    fn hold(&self, mut new: Child) -> bool {
        self.with(|(is_stopped, child)| {
            if *is_stopped {
                let _ = new.kill();
                let _ = new.wait();
                return false;
            }
            *child = Some(new);
            true
        })
    }

    fn let_go(&self) {
        if let Some(mut child) = self.with(|(_, child)| child.take()) {
            let _ = child.wait();
        }
    }
}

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

fn arguments(url: &str, has_body: bool) -> Vec<String> {
    let is_secure = url.starts_with("https://");
    let mut all: Vec<&str> = vec![
        // First, so that nobody's settings count
        "-q",
        "--silent",
        "--no-buffer",
        "--globoff",
        "--max-time",
        "300",
        "--connect-timeout",
        if is_secure { "15" } else { "3" },
        // It isn't sent on to anyone else.
        "--proto",
        if is_secure { "=https" } else { "=http" },
        "--max-redirs",
        "0",
    ];
    if !is_secure {
        // Something on this computer isn't asked through another one.
        all.extend(["--noproxy", "*"]);
    }
    if has_body {
        all.extend([
            "--header",
            "Content-Type: application/json",
            "--header",
            "Expect:",
        ]);
        all.extend(["--data-binary", "@-"]);
    }
    let mut all: Vec<String> = all.into_iter().map(str::to_owned).collect();
    all.extend([
        "--write-out".to_owned(),
        format!("\\n{STATUS}%{{http_code}}\\n"),
    ]);
    all.extend(["--url".to_owned(), url.to_owned()]);
    all
}

/// Why, in the words of the server
fn reason(status: &str, body: &str) -> String {
    let value: Value = serde_json::from_str(body).unwrap_or_default();
    let error = &value["error"];
    let said = error["message"].as_str().or(error.as_str());
    let said = said.or(value["message"].as_str()).unwrap_or_default();
    match (status, words::line(&words::reveal(said), 200)) {
        ("401" | "403", _) => "The server requires a key, which isn’t supported yet.".to_owned(),
        (_, said) if !said.is_empty() => said,
        (status, _) => format!("The server answered with status {status}."),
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
        let missing = || Trouble::Said("This requires curl, which isn’t installed.".to_owned());
        let curl = agents::find("curl").ok_or_else(missing)?;
        let mut child = Command::new(curl)
            .args(arguments(url, !body.is_empty()))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| Trouble::Said(e.to_string()))?;
        let (input, output) = (child.stdin.take(), child.stdout.take());
        if !stop.hold(child) {
            return Err(Trouble::Nobody);
        }
        let body = body.to_owned();
        // It may answer before it has read everything.
        std::thread::spawn(move || {
            if let Some(mut input) = input {
                let _ = input.write_all(body.as_bytes());
            }
        });
        let result = output.map_or(Err(Trouble::Nobody), |o| read(BufReader::new(o), line));
        if result.is_err() || stop.is_stopped() {
            stop.with(|(_, child)| child.as_mut().map(Child::kill));
        }
        stop.let_go();
        result
    }
}

/// The lines of an answer. The status only comes at the end, so what isn't an answer looks like one until then.
fn read(mut from: impl BufRead, line: &mut dyn FnMut(&str) -> bool) -> Result<(), Trouble> {
    let mut wants_more = true;
    // The start of it, for what went wrong
    let mut start = String::new();
    let mut data = Vec::new();
    loop {
        data.clear();
        let count = from.by_ref().take(LONGEST).read_until(b'\n', &mut data);
        if !count.is_ok_and(|count| count > 0) {
            return Err(Trouble::Nobody);
        }
        let text = String::from_utf8_lossy(&data);
        let text = text.trim_end_matches(['\n', '\r']);
        if let Some(status) = text.strip_prefix(STATUS) {
            return match status {
                "000" => Err(Trouble::Nobody),
                _ if status.starts_with('2') => Ok(()),
                _ => Err(Trouble::Said(reason(status, &start))),
            };
        }
        if start.len() < 4096 {
            start.push_str(text);
        }
        if wants_more && !text.is_empty() {
            wants_more = line(text);
        }
        if !wants_more {
            return Ok(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str) -> (Vec<String>, Result<(), Trouble>) {
        let mut all = Vec::new();
        let result = read(text.as_bytes(), &mut |line| {
            all.push(line.to_owned());
            line != "enough"
        });
        (all, result)
    }

    #[test]
    fn what_comes_back() {
        assert_eq!(
            lines("a\r\n\nb\nbyo-status 200\n"),
            (vec!["a".into(), "b".into()], Ok(()))
        );
        assert_eq!(lines("a\nenough\nb\n").0, ["a", "enough"]);
        assert_eq!(lines("\nbyo-status 000\n").1, Err(Trouble::Nobody));
        // curl was ended.
        assert_eq!(lines("a\n").1, Err(Trouble::Nobody));
        let error = "{\"error\": {\"message\": \"model not found\"}}\nbyo-status 404\n";
        assert_eq!(lines(error).1, Err(Trouble::Said("model not found".into())));
        assert_eq!(
            reason("500", "<html>"),
            "The server answered with status 500."
        );
        assert!(reason("401", "").contains("key"));
    }

    #[test]
    fn who_is_asked() {
        let here = arguments("http://127.0.0.1:1/", true);
        assert_eq!(
            (here[0].as_str(), here.last().unwrap().as_str()),
            ("-q", "http://127.0.0.1:1/")
        );
        assert!(here.contains(&"--noproxy".into()) && here.contains(&"=http".into()));
        let there = arguments("https://a.org/", false);
        assert!(there.contains(&"=https".into()) && !there.contains(&"--noproxy".into()));
        assert!(!there.contains(&"@-".into()) && !there.iter().any(|a| a == "--location"));
    }

    #[test]
    fn stopping() {
        let stop = Stop::default();
        assert!(!stop.is_stopped());
        stop.clone().stop();
        assert!(stop.is_stopped());
    }
}
