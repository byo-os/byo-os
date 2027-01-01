//! A server that turns speech into text, with the API of OpenAI (`/v1/audio/transcriptions`). It hears what is said, so nothing
//! gets here before someone has agreed to that, see [`Service`](crate::service::Service).
//!
//! A sentence is sent once, when it is over. Servers that can say what they have understood so far do that meanwhile.

use std::hash::{BuildHasher as _, Hasher as _};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

use byo_kit::address::Address;
use byo_kit::tr;
use byo_kit::web::{Stop, quoted};
use byo_speech::wav::{self, Sound};
use serde_json::Value;

use crate::engine::{Engine, Tell, clean};
use crate::listen::RATE;

/// What OpenAI recommends for this, as of December 2026
pub const ADDRESS: &str = "https://api.openai.com";
pub const MODEL: &str = "gpt-transcribe";

/// Nothing that is said in half a minute is longer.
const LONGEST: u64 = 1 << 20;

/// What comes before the status, at the end
const STATUS: &str = "byo-status ";

/// What a key can look like: nothing that could be more than one line of a header
pub fn is_key(text: &str) -> bool {
    text.len() <= 1000 && text.chars().all(|c| c.is_ascii_graphic())
}

/// The same for the name of a model
pub fn is_model(text: &str) -> bool {
    let is_fine = |c: char| c.is_ascii_alphanumeric() || "._-:/".contains(c);
    (1..=100).contains(&text.len()) && text.chars().all(is_fine)
}

pub struct Online {
    pub address: Address,
    pub key: String,
    pub model: String,
    pub language: String,
    /// Has the request, so that it can be ended
    pub stop: Stop,
}

impl Online {
    /// What `curl` should do, which nobody else can see
    fn settings(&self, mark: &str) -> String {
        let mut lines = vec![
            format!(
                "url = {}",
                quoted(&self.address.url("/v1/audio/transcriptions"))
            ),
            "silent".to_owned(),
            "no-buffer".to_owned(),
            "globoff".to_owned(),
            "connect-timeout = 15".to_owned(),
            "max-time = 60".to_owned(),
            // It isn't sent on to anyone else.
            "max-redirs = 0".to_owned(),
            format!("write-out = \"\\n{STATUS}%{{http_code}}\\n\""),
            "data-binary = \"@-\"".to_owned(),
            "header = \"Expect:\"".to_owned(),
        ];
        let kind = format!("Content-Type: multipart/form-data; boundary={mark}");
        lines.push(format!("header = {}", quoted(&kind)));
        if !self.key.is_empty() && is_key(&self.key) {
            let key = format!("Authorization: Bearer {}", self.key);
            lines.push(format!("header = {}", quoted(&key)));
        }
        lines.push(match self.address.is_secure {
            true => "proto = \"=https\"".to_owned(),
            false => "proto = \"=http\"".to_owned(),
        });
        if self.address.is_here() {
            // Something on this computer isn't asked through another one.
            lines.push("noproxy = \"*\"".to_owned());
        }
        lines.join("\n") + "\n"
    }

    /// The form that is sent
    fn body(&self, mark: &str, sound: &[u8]) -> Vec<u8> {
        let mut fields = vec![("model", self.model.as_str()), ("response_format", "json")];
        fields.push(("stream", "true"));
        if self.language != "auto" {
            // The newer models can be told several.
            let name = match self.model.starts_with("gpt-transcribe") {
                true => "languages[]",
                false => "language",
            };
            fields.push((name, self.language.as_str()));
        }
        let mut body = Vec::new();
        for (name, value) in fields {
            let head =
                format!("--{mark}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n");
            body.extend(head.bytes().chain(value.bytes()).chain(*b"\r\n"));
        }
        let head = format!(
            "--{mark}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"speech.wav\"\r\n\
             Content-Type: audio/wav\r\n\r\n"
        );
        body.extend(head.bytes());
        body.extend_from_slice(sound);
        body.extend(format!("\r\n--{mark}--\r\n").bytes());
        body
    }

    /// Why there is no text, for people
    fn reason(&self, status: &str, answer: &str) -> String {
        let name = self.address.name();
        let value: Value = serde_json::from_str(answer).unwrap_or_default();
        let error = &value["error"];
        let said = error["message"]
            .as_str()
            .or(error.as_str())
            .unwrap_or_default();
        let said = byo_kit::page::cut(&byo_kit::out::clean(said, 1000).replace('\n', " "), 200);
        match status {
            "000" => tr!("{name} isn’t responding.", name),
            // What it says could have a part of the key in it.
            "401" | "403" => {
                tr!(
                    "{name} didn’t accept the key. Check it in the Dictation settings.",
                    name
                )
            }
            "404" => tr!(
                "{name} doesn’t have the model “{model}”.",
                name,
                model = self.model
            ),
            "429" => tr!(
                "{name} doesn’t accept more requests from you at the moment.",
                name
            ),
            _ if !said.is_empty() => tr!("{name} says: {text}", name, text = said),
            _ => tr!("{name} answered with status {status}.", name, status),
        }
    }
}

/// What the answer says until now
#[derive(Default)]
struct Answer {
    /// All that isn't an event, which is one JSON object if there are none
    plain: String,
    text: String,
    /// It said that this is all.
    is_whole: bool,
}

impl Answer {
    /// Returns whether there is more text.
    fn hear(&mut self, line: &str) -> bool {
        let Some(data) = line.strip_prefix("data:") else {
            if !line.starts_with("event:") && !line.starts_with(':') {
                self.plain.push_str(line);
            }
            return false;
        };
        let event: Value = serde_json::from_str(data.trim()).unwrap_or_default();
        match event["type"].as_str() {
            Some("transcript.text.delta") => {
                self.text
                    .push_str(event["delta"].as_str().unwrap_or_default());
                true
            }
            Some("transcript.text.done") => {
                if let Some(text) = event["text"].as_str() {
                    text.clone_into(&mut self.text);
                }
                self.is_whole = true;
                false
            }
            _ => false,
        }
    }

    fn end(self) -> Option<String> {
        if self.is_whole {
            return Some(self.text);
        }
        let value: Value = serde_json::from_str(&self.plain).ok()?;
        value["text"].as_str().map(str::to_owned)
    }
}

/// The text, or the status and what the server says about it
fn read(from: impl BufRead, tell: Tell) -> Result<Option<String>, (String, String)> {
    let mut answer = Answer::default();
    let mut from = from.take(LONGEST);
    let mut data = Vec::new();
    loop {
        data.clear();
        if !from
            .read_until(b'\n', &mut data)
            .is_ok_and(|count| count > 0)
        {
            return Err(("000".to_owned(), String::new()));
        }
        let line = String::from_utf8_lossy(&data);
        let line = line.trim_end_matches(['\n', '\r']);
        if let Some(status) = line.strip_prefix(STATUS) {
            return match status.starts_with('2') {
                true => Ok(answer.end()),
                false => Err((status.to_owned(), answer.plain)),
            };
        }
        if answer.hear(line) {
            let text = clean(&answer.text);
            if !text.is_empty() {
                tell(text);
            }
        }
    }
}

impl Engine for Online {
    /// Nothing is sent before a sentence is over.
    fn hear(&mut self, _: &[f32], _: bool, _: Tell) -> Result<(), String> {
        Ok(())
    }

    fn end(&mut self, said: Vec<f32>, tell: Tell) -> Result<String, String> {
        // Nothing in the sound can look like it.
        let mut hash = std::hash::RandomState::new().build_hasher();
        hash.write_u8(0);
        let mark = format!("byo-{:016x}", hash.finish());
        let sound = wav::write(&Sound {
            rate: RATE,
            samples: said,
        });
        let body = self.body(&mark, &sound);
        let settings = self.settings(&mark);
        // The sound comes over stdin, and what to do, which has the key in it, where errors would go otherwise. So neither is
        // in a file, or in a list of processes.
        let (its_settings, mut our_settings) = std::io::pipe().map_err(|e| e.to_string())?;
        let mut command = Command::new("curl");
        // First, so that nobody's settings count
        command.args(["-q", "--config", "/dev/fd/2"]);
        command.stdin(Stdio::piped()).stdout(Stdio::piped());
        command.stderr(Stdio::from(its_settings));
        let missing = |e: std::io::Error| match e.kind() {
            std::io::ErrorKind::NotFound => {
                tr!("This requires curl, which isn’t installed.").to_owned()
            }
            _ => e.to_string(),
        };
        let mut child = command.spawn().map_err(missing)?;
        // Our copy of its end has to go, or else it would never fail.
        drop(command);
        let (input, output) = (child.stdin.take(), child.stdout.take());
        if !self.stop.hold(child) {
            return Ok(String::new());
        }
        let writer = std::thread::spawn(move || {
            // If this fails, it says why.
            let _ = our_settings.write_all(settings.as_bytes());
            drop(our_settings);
            if let Some(mut input) = input {
                let _ = input.write_all(&body);
            }
        });
        let result = match output {
            Some(output) => read(BufReader::new(output), tell),
            None => Err(("000".to_owned(), String::new())),
        };
        // It has said all, or too much.
        self.stop.kill();
        self.stop.end();
        let _ = writer.join();
        match result {
            Ok(Some(text)) => Ok(clean(&text)),
            Ok(None) => Err(tr!(
                "The answer of {name} isn’t the text of a recording.",
                name = self.address.name()
            )),
            Err((status, answer)) => Err(self.reason(&status, &answer)),
        }
    }

    fn forget(&mut self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    fn online(address: &str, model: &str, language: &str) -> Online {
        Online {
            address: Address::parse(address).unwrap(),
            key: "sk-1\"2".to_owned(),
            model: model.to_owned(),
            language: language.to_owned(),
            stop: Stop::default(),
        }
    }

    #[test]
    fn what_is_sent() {
        let there = online(ADDRESS, MODEL, "de");
        let settings = there.settings("m");
        assert!(settings.contains("url = \"https://api.openai.com/v1/audio/transcriptions\"\n"));
        assert!(settings.contains("header = \"Authorization: Bearer sk-1\\\"2\"\n"));
        assert!(settings.contains("proto = \"=https\"") && !settings.contains("noproxy"));
        assert!(
            settings.contains("write-out = \"\\nbyo-status %{http_code}\\n\"\n"),
            "{settings}"
        );
        let body = String::from_utf8(there.body("m", b"RIFF")).unwrap();
        assert!(body.starts_with("--m\r\n") && body.ends_with("RIFF\r\n--m--\r\n"));
        assert!(body.contains("name=\"languages[]\"\r\n\r\nde\r\n"));
        let here = online("localhost:8000", "whisper-1", "de");
        let settings = here.settings("m");
        assert!(settings.contains("noproxy") && settings.contains("\"=http\""));
        let body = String::from_utf8(here.body("m", b"")).unwrap();
        assert!(body.contains("name=\"language\"\r\n\r\nde\r\n"));
        let auto = online(ADDRESS, MODEL, "auto");
        let body = String::from_utf8(auto.body("m", b"")).unwrap();
        assert!(!body.contains("language"));
    }

    #[test]
    fn what_comes_back() {
        let hear = |answer: &str| {
            let mut told = Vec::new();
            let result = read(answer.as_bytes(), &mut |t| told.push(t));
            (result, told)
        };
        let answer = "data: {\"type\":\"transcript.text.delta\",\"delta\":\"Good \"}\n\n\
                      data: {\"type\":\"transcript.text.delta\",\"delta\":\"day\"}\n\n\
                      data: {\"type\":\"transcript.text.done\",\"text\":\"Good day.\"}\n\n\
                      data: [DONE]\n\nbyo-status 200\n";
        let (result, told) = hear(answer);
        assert_eq!(result, Ok(Some("Good day.".to_owned())));
        assert_eq!(told, ["Good", "Good day"]);
        // Those that don't know `stream`
        let (result, told) = hear("{\n\"text\": \"Good day.\"\n}\nbyo-status 200\n");
        assert_eq!(result, Ok(Some("Good day.".to_owned())));
        assert!(told.is_empty());
        // It ended before it was done.
        let (result, _) =
            hear("data: {\"type\":\"transcript.text.delta\",\"delta\":\"Go\"}\nbyo-status 200\n");
        assert_eq!(result, Ok(None));
        assert_eq!(hear("<html>\nbyo-status 200\n").0, Ok(None));
        assert_eq!(hear("{\"text\":").0.unwrap_err().0, "000");
    }

    #[test]
    fn what_went_wrong() {
        let there = online(ADDRESS, MODEL, "de");
        let (status, answer) = read(
            "{\"error\": {\"message\": \"Too\\nshort\"}}\nbyo-status 400\n".as_bytes(),
            &mut |_| (),
        )
        .unwrap_err();
        assert_eq!(
            there.reason(&status, &answer),
            "api.openai.com says: Too short"
        );
        let secret = "{\"error\": {\"message\": \"Incorrect key: sk-1\"}}";
        assert!(!there.reason("401", secret).contains("sk-1"));
        assert_eq!(
            there.reason("500", "x"),
            "api.openai.com answered with status 500."
        );
        assert!(is_key("sk-proj_1.2") && !is_key("a\nb") && !is_key("ä"));
        assert!(is_model("openai/whisper-1") && !is_model("") && !is_model("a b"));
    }
}
