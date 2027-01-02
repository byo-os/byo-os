//! Models behind an HTTP address: which there are, and having one write something.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use byo_kit::address::Address;
use byo_kit::formats;
use byo_kit::tr;
use serde_json::{Value, json};

use crate::engines::{ENGINES, Engine, Kind};
use crate::prompts::{LONGEST_ANSWER, Prompt};
use crate::web::{Stop, Trouble, Web};

/// Texts from this length on may need more than what Ollama gives a model by default.
const LONG: usize = 6000;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Model {
    pub id: String,
    pub name: String,
    /// It runs somewhere else, at the company that makes the engine.
    pub is_remote: bool,
    pub is_loaded: bool,
    /// How much it can think: `low` and so on. Empty if nobody knows.
    pub efforts: Vec<String>,
    /// Whether it can see pictures, if that is known
    pub sees: Option<bool>,
}

/// A server that answers
#[derive(Debug, Clone, PartialEq)]
pub struct Server {
    pub address: Address,
    pub engine: Option<&'static Engine>,
}

/// Models that only make numbers out of text
fn can_write(id: &str) -> bool {
    let id = id.to_lowercase();
    !["embed", "bge-", "rerank", "whisper", "tts"]
        .iter()
        .any(|w| id.contains(w))
}

fn read_ollama(value: &Value) -> Option<Vec<Model>> {
    let model = |v: &Value| {
        let id = v["name"].as_str().or(v["model"].as_str())?.to_owned();
        let is_there = |name: &str| v[name].as_str().is_some_and(|s| !s.is_empty());
        // Either is enough: it matters more than anything else here.
        let is_remote = is_there("remote_host")
            || is_there("remote_model")
            || id.ends_with("-cloud")
            || id.ends_with(":cloud");
        let name = match (is_remote, v["size"].as_u64()) {
            (true, _) => format!("{id} (Ollama Cloud)"),
            (_, Some(size @ 1..)) => format!("{id} ({})", formats::bytes(size)),
            _ => id.clone(),
        };
        can_write(&id).then_some(Model {
            id,
            name,
            is_remote,
            ..Model::default()
        })
    };
    Some(
        value["models"]
            .as_array()?
            .iter()
            .filter_map(model)
            .collect(),
    )
}

/// Of an API like that of OpenAI. `owner` is what it has to say about itself, if that is known.
fn read_open(value: &Value, owner: Option<&str>) -> Option<Vec<Model>> {
    let all = value["data"].as_array()?;
    let is_owner = |v: &Value| match owner {
        Some(owner) => v["owned_by"].as_str().unwrap_or_default() == owner,
        None => true,
    };
    if !all.iter().all(is_owner) || (all.is_empty() && owner.is_some()) {
        return None;
    }
    let model = |v: &Value| {
        let id = v["id"].as_str()?.to_owned();
        // LM Studio says these, too.
        let is_right = can_write(&id) && v["type"] != "embeddings";
        // Some are paths of files.
        let name = id
            .rsplit('/')
            .next()
            .unwrap_or(&id)
            .trim_end_matches(".gguf")
            .to_owned();
        is_right.then(|| Model {
            is_loaded: v["state"] == "loaded",
            sees: match v["type"].as_str() {
                Some("vlm") => Some(true),
                Some("llm") => Some(false),
                _ => None,
            },
            id,
            name,
            ..Model::default()
        })
    };
    Some(all.iter().filter_map(model).collect())
}

/// The models of a server, or `None` if it is something else
pub fn models(server: &Server, web: &dyn Web, stop: &Stop) -> Result<Vec<Model>, Trouble> {
    let get = |path: &str| web.get(&server.address.url(path), "", stop);
    let owner = server.engine.and_then(|e| e.owner);
    let is = |id: &str| server.engine.is_some_and(|e| e.id == id);
    if server.engine.is_some_and(|e| e.kind == Kind::Ollama) {
        return read_ollama(&get("/api/tags")?).ok_or(Trouble::Nobody);
    }
    if is("lmstudio")
        && let Some(all) = get("/api/v0/models").ok().and_then(|v| read_open(&v, None))
    {
        return Ok(all);
    }
    read_open(&get("/v1/models")?, owner).ok_or(Trouble::Nobody)
}

/// Where an engine answers, and its models. Only this computer is asked.
pub fn find(engine: &'static Engine, web: &dyn Web, stop: &Stop) -> Option<(Server, Vec<Model>)> {
    engine.ports.iter().find_map(|port| {
        let server = Server {
            address: Address::here(*port),
            engine: Some(engine),
        };
        let models = models(&server, web, stop).ok()?;
        Some((server, models))
    })
}

/// All engines that run now
pub fn find_all(web: &dyn Web, stop: &Stop) -> Vec<(&'static Engine, Vec<Model>)> {
    let all = ENGINES.iter();
    all.filter_map(|engine| Some((engine, find(engine, web, stop)?.1)))
        .collect()
}

/// The one that someone has chosen, or else one that is ready, and never one that is somewhere else by itself
pub fn choose<'a>(models: &'a [Model], wanted: &str) -> Option<&'a Model> {
    if !wanted.is_empty() {
        return models.iter().find(|m| m.id == wanted);
    }
    let is_here = |m: &&Model| !m.is_remote;
    let loaded = models.iter().filter(is_here).find(|m| m.is_loaded);
    loaded.or(models.iter().find(is_here))
}

/// Whether a model can see pictures, if anyone knows that
pub fn can_see(server: &Server, model: &Model, web: &dyn Web, stop: &Stop) -> Option<bool> {
    if server.engine.is_none_or(|e| e.kind != Kind::Ollama) {
        return model.sees;
    }
    let body = json!({ "model": model.id }).to_string();
    let about = web
        .get(&server.address.url("/api/show"), &body, stop)
        .ok()?;
    Some(
        about["capabilities"]
            .as_array()?
            .iter()
            .any(|c| c == "vision"),
    )
}

/// What Ollama knows about how much a model can think: `false`, `true`, or names
fn thinking(server: &Server, model: &str, web: &dyn Web, stop: &Stop) -> Vec<Value> {
    let body = json!({ "model": model }).to_string();
    let about = web.get(&server.address.url("/api/show"), &body, stop);
    let values = about
        .ok()
        .and_then(|v| v["thinking"]["values"].as_array().cloned());
    values.unwrap_or_default()
}

/// The names that can be chosen besides the default one, which is as little as possible
pub fn efforts(server: &Server, model: &str, web: &dyn Web, stop: &Stop) -> Vec<String> {
    let names = |all: &[&str]| all.iter().map(|n| (*n).to_owned()).collect();
    match server.engine {
        Some(engine) if engine.kind == Kind::Ollama => {
            let values = thinking(server, model, web, stop);
            let named: Vec<_> = values.iter().filter_map(Value::as_str).collect();
            match named.is_empty() {
                true if values.iter().any(|v| *v == true) => names(&["high"]),
                true => Vec::new(),
                false => names(&named),
            }
        }
        // Its documentation says that others are given to the model as they are.
        Some(engine) if engine.id == "llama" => names(&["low", "medium", "high"]),
        _ => Vec::new(),
    }
}

fn body(server: &Server, model: &str, effort: &str, thinks: &[Value], prompt: &Prompt) -> Value {
    let mut messages = json!([
        {"role": "system", "content": prompt.system},
        {"role": "user", "content": prompt.text},
    ]);
    let kind = server.engine.map_or(Kind::OpenAi, |e| e.kind);
    if !prompt.picture.is_empty() {
        let data = BASE64.encode(&prompt.picture);
        match kind {
            Kind::Ollama => messages[1]["images"] = json!([data]),
            Kind::OpenAi => {
                let url = format!("data:image/png;base64,{data}");
                messages[1]["content"] = json!([
                    {"type": "text", "text": prompt.text},
                    {"type": "image_url", "image_url": {"url": url}},
                ]);
            }
        }
    }
    let mut body = json!({"model": model, "messages": messages, "stream": true});
    let id = server.engine.map_or("", |e| e.id);
    if id == "ollama" {
        // Those that can't do without it think as little as they can then.
        body["think"] = match effort {
            "" => json!(false),
            effort if thinks.iter().any(|v| v == effort) => json!(effort),
            _ => json!(thinks.iter().any(|v| *v == true)),
        };
        let length = prompt.system.len() + prompt.text.len();
        if length > LONG {
            // For the text and an answer that is as long, with about three letters for each part
            let size = (length / 3 * 2 + 1024).next_multiple_of(4096);
            body["options"] = json!({ "num_ctx": size });
        }
    } else if id == "llama" {
        let effort = if effort.is_empty() { "none" } else { effort };
        body["reasoning_effort"] = json!(effort);
    }
    body
}

/// A part of an answer, from one line
#[derive(Debug, PartialEq)]
enum Part {
    Text(String),
    End,
    Wrong(String),
    Nothing,
}

fn read_part(kind: Kind, line: &str) -> Part {
    let text = match kind {
        Kind::Ollama => line,
        Kind::OpenAi => match line.strip_prefix("data:").map(str::trim) {
            Some("[DONE]") => return Part::End,
            Some(data) => data,
            // Errors come without that, and comments are no answer.
            None if line.starts_with('{') => line,
            None => return Part::Nothing,
        },
    };
    let Ok(value) = serde_json::from_str::<Value>(text) else {
        return Part::Nothing;
    };
    let error = &value["error"];
    if let Some(error) = error["message"].as_str().or(error.as_str()) {
        return Part::Wrong(error.to_owned());
    }
    let new = match kind {
        Kind::Ollama => &value["message"]["content"],
        Kind::OpenAi => &value["choices"][0]["delta"]["content"],
    };
    match new.as_str() {
        Some(text) if !text.is_empty() => Part::Text(text.to_owned()),
        _ if value["done"] == true => Part::End,
        _ => Part::Nothing,
    }
}

/// Have a model write. `tell` gets all that there is so far.
pub fn write(
    server: &Server,
    model: &str,
    effort: &str,
    prompt: &Prompt,
    web: &dyn Web,
    stop: &Stop,
    tell: &mut dyn FnMut(&str),
) -> Result<String, Trouble> {
    let kind = server.engine.map_or(Kind::OpenAi, |e| e.kind);
    let thinks = match (kind, effort) {
        (_, "") | (Kind::OpenAi, _) => Vec::new(),
        (Kind::Ollama, _) => thinking(server, model, web, stop),
    };
    let body = body(server, model, effort, &thinks, prompt).to_string();
    let path = match kind {
        Kind::Ollama => "/api/chat",
        Kind::OpenAi => "/v1/chat/completions",
    };
    let mut all = String::new();
    let mut wrong = None;
    let result = web.ask(&server.address.url(path), &body, stop, &mut |line| {
        match read_part(kind, line) {
            Part::Text(text) => {
                all.push_str(&text);
                tell(&all);
            }
            Part::Wrong(e) => wrong = Some(e),
            Part::End => return false,
            Part::Nothing => {}
        }
        wrong.is_none() && all.len() < LONGEST_ANSWER
    });
    match (result, wrong) {
        (_, Some(e)) => Err(Trouble::Said(byo_acp::words::line(&e, 200))),
        (Err(e), _) => Err(e),
        _ if all.len() >= LONGEST_ANSWER => {
            Err(Trouble::Said(tr!("The answer is too long.").to_owned()))
        }
        _ => Ok(all),
    }
}

#[cfg(test)]
pub mod testing {
    use std::sync::Mutex;

    use super::*;

    /// Servers that aren't there: the ends of addresses, and the lines that they answer
    #[derive(Default)]
    pub struct FakeWeb {
        pub answers: Vec<(&'static str, &'static str)>,
        /// The addresses and what they got
        pub asked: Mutex<Vec<(String, String)>>,
    }

    impl Web for FakeWeb {
        fn ask(
            &self,
            url: &str,
            body: &str,
            _: &Stop,
            line: &mut dyn FnMut(&str) -> bool,
        ) -> Result<(), Trouble> {
            self.asked
                .lock()
                .unwrap()
                .push((url.to_owned(), body.to_owned()));
            let answer = self.answers.iter().find(|(end, _)| url.ends_with(end));
            let (_, answer) = answer.ok_or(Trouble::Nobody)?;
            for text in answer.lines() {
                if !line(text) {
                    break;
                }
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::FakeWeb;
    use super::*;
    use crate::engines;

    const TAGS: &str = r#"{"models": [
        {"name": "clef:cloud", "size": 300},
        {"name": "looks-local", "remote_host": "https://ollama.com:443", "size": 300},
        {"name": "nomic-embed-text", "size": 300000000},
        {"name": "qwen4:8b", "size": 5200000000}]}"#;

    fn at(id: &str) -> Server {
        let engine = engines::find(id).unwrap();
        Server {
            address: Address::here(engine.ports[0]),
            engine: Some(engine),
        }
    }

    fn prompt() -> Prompt {
        Prompt {
            system: "Do it".into(),
            text: "#\nabc\n#".into(),
            picture: Vec::new(),
        }
    }

    #[test]
    fn which_are_here() {
        let web = FakeWeb {
            answers: vec![(":11434/api/tags", TAGS)],
            ..FakeWeb::default()
        };
        let all = models(&at("ollama"), &web, &Stop::default()).unwrap();
        let shown: Vec<_> = all.iter().map(|m| (m.name.as_str(), m.is_remote)).collect();
        let expected = [
            ("clef:cloud (Ollama Cloud)", true),
            ("looks-local (Ollama Cloud)", true),
            ("qwen4:8b (5.2 GB)", false),
        ];
        assert_eq!(shown, expected);
        // One that is somewhere else is only used if someone has chosen it.
        assert_eq!(choose(&all, "").unwrap().id, "qwen4:8b");
        assert!(choose(&all, "clef:cloud").unwrap().is_remote);
        assert_eq!(choose(&all, "gone"), None);
        assert_eq!(choose(&all[..2], ""), None);
    }

    #[test]
    fn who_is_at_a_port() {
        let list = |owner: &str| format!("{{\"data\": [{{\"id\": \"/m/qwen.gguf\"{owner}}}]}}");
        let read = |owner: &str, wanted| {
            let value = serde_json::from_str(&list(owner)).unwrap();
            read_open(&value, wanted).map(|m| m[0].name.clone())
        };
        let name = Some("qwen".to_owned());
        assert_eq!(read(", \"owned_by\": \"llamacpp\"", Some("llamacpp")), name);
        assert_eq!(read(", \"owned_by\": \"llamacpp\"", Some("")), None);
        assert_eq!(read("", Some("")), name);
        assert_eq!(read(", \"owned_by\": \"x\"", None), name);
        assert_eq!(read_open(&json!({"ok": 1}), None), None);

        let web = FakeWeb {
            answers: vec![(
                ":1234/api/v0/models",
                r#"{"data": [{"id": "a", "type": "embeddings"}, {"id": "b", "state": "not-loaded"},
                    {"id": "c", "state": "loaded"}]}"#,
            )],
            ..FakeWeb::default()
        };
        let found = find_all(&web, &Stop::default());
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].0.id, found[0].1.len()), ("lmstudio", 2));
        assert_eq!(choose(&found[0].1, "").unwrap().id, "c");
        // Nobody but this computer was asked.
        let asked = web.asked.lock().unwrap();
        assert!(
            asked
                .iter()
                .all(|(url, _)| url.starts_with("http://127.0.0.1:"))
        );
    }

    #[test]
    fn writing() {
        let web = FakeWeb {
            answers: vec![
                (
                    "/v1/chat/completions",
                    ": hi\ndata: {\"choices\": [{\"delta\": {\"role\": \"assistant\"}}]}\n\
                     data: {\"choices\": [{\"delta\": {\"content\": \"Hel\"}}]}\n\
                     data: {\"choices\": [{\"delta\": {\"content\": \"lo\"}}]}\ndata: [DONE]\ndata: x",
                ),
                (
                    "/api/chat",
                    "{\"message\": {\"thinking\": \"Hm\", \"content\": \"\"}}\n\
                     {\"message\": {\"content\": \"Yes\"}, \"done\": false}\n{\"done\": true}",
                ),
            ],
            ..FakeWeb::default()
        };
        let mut parts = Vec::new();
        let mut run = |id: &str| {
            let mut tell = |all: &str| parts.push(all.to_owned());
            write(
                &at(id),
                "m",
                "",
                &prompt(),
                &web,
                &Stop::default(),
                &mut tell,
            )
        };
        assert_eq!(run("llama"), Ok("Hello".into()));
        assert_eq!(run("ollama"), Ok("Yes".into()));
        assert_eq!(parts, ["Hel", "Hello", "Yes"]);
        let asked = web.asked.lock().unwrap();
        let body: Value = serde_json::from_str(&asked[0].1).unwrap();
        assert_eq!(body["reasoning_effort"], "none");
        assert_eq!(body["messages"][1]["content"], "#\nabc\n#");
        let body: Value = serde_json::from_str(&asked[1].1).unwrap();
        assert!(body["think"] == false && body["options"].is_null());
    }

    #[test]
    fn effort() {
        let web = FakeWeb {
            answers: vec![("/api/show", r#"{"thinking": {"values": ["low", "high"]}}"#)],
            ..FakeWeb::default()
        };
        let stop = Stop::default();
        assert_eq!(efforts(&at("ollama"), "m", &web, &stop), ["low", "high"]);
        assert!(efforts(&at("mlx"), "m", &web, &stop).is_empty());
        let values = [json!("low"), json!("high")];
        assert_eq!(
            body(&at("ollama"), "m", "high", &values, &prompt())["think"],
            "high"
        );
        assert_eq!(
            body(&at("ollama"), "m", "high", &[json!(true)], &prompt())["think"],
            true
        );
        assert_eq!(
            body(&at("ollama"), "m", "high", &[], &prompt())["think"],
            false
        );
        assert!(body(&at("vllm"), "m", "", &[], &prompt())["reasoning_effort"].is_null());
        let long = Prompt {
            text: "x".repeat(9000),
            ..prompt()
        };
        assert_eq!(
            body(&at("ollama"), "m", "", &[], &long)["options"]["num_ctx"],
            8192
        );
    }

    #[test]
    fn what_goes_wrong() {
        let web = FakeWeb {
            answers: vec![("/api/chat", "{\"error\": \"model not found\"}")],
            ..FakeWeb::default()
        };
        let ask = |id: &str| {
            write(
                &at(id),
                "m",
                "",
                &prompt(),
                &web,
                &Stop::default(),
                &mut |_| (),
            )
        };
        assert_eq!(ask("ollama"), Err(Trouble::Said("model not found".into())));
        assert_eq!(ask("vllm"), Err(Trouble::Nobody));
    }
}
