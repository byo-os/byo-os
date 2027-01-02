//! The Model Context Protocol, as far as a server with tools needs it: one message of JSON-RPC per line. What the tools do
//! is somebody else's business, and can take as long as it wants.

use serde_json::{Value, json};

use crate::rpc::{self, Failure, Message};

/// The versions that we know. What we use of them is the same in all.
const VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

/// Something that a model can have done
#[derive(Debug, Clone, PartialEq)]
pub struct Tool {
    pub name: &'static str,
    pub title: &'static str,
    /// For the model, and always in English
    pub about: String,
    /// A JSON Schema of its arguments
    pub input: Value,
    /// It changes nothing.
    pub only_reads: bool,
}

/// What a server says about itself
#[derive(Debug, Clone, PartialEq)]
pub struct Server {
    pub name: &'static str,
    pub title: &'static str,
    /// For the model: what it is good for, and how its tools belong together
    pub about: &'static str,
    pub tools: Vec<Tool>,
}

/// What has to be done because of a message
#[derive(Debug, Clone, PartialEq)]
pub enum Heard {
    /// Say this.
    Answer(Value),
    /// Use a tool, and then say [`answer`] with this ID.
    Call {
        id: Value,
        name: String,
        input: Value,
    },
    /// Nobody wants to know any more what came of that call.
    Cancel(Value),
    Nothing,
}

/// A piece of what came of a call
#[derive(Debug, Clone, PartialEq)]
pub enum Content {
    Text(String),
    /// Its MIME type, and the data
    Picture(&'static str, Vec<u8>),
}

/// What came of a call. An error is for the model, which can try something else then.
pub type Outcome = Result<Vec<Content>, String>;

pub fn text(text: impl Into<String>) -> Outcome {
    Ok(vec![Content::Text(text.into())])
}

pub fn answer(id: &Value, outcome: Outcome) -> Value {
    let is_error = outcome.is_err();
    let content = outcome.unwrap_or_else(|why| vec![Content::Text(why)]);
    let show = |content: Content| match content {
        Content::Text(text) => json!({"type": "text", "text": text}),
        Content::Picture(kind, data) => {
            json!({"type": "image", "mimeType": kind, "data": byo_kit::out::base64(&data)})
        }
    };
    let content: Vec<Value> = content.into_iter().map(show).collect();
    json!({"jsonrpc": "2.0", "id": id, "result": {"content": content, "isError": is_error}})
}

fn failed(id: &Value, failure: &Failure) -> Value {
    let error = json!({"code": failure.code, "message": failure.message});
    json!({"jsonrpc": "2.0", "id": id, "error": error})
}

impl Tool {
    fn show(&self) -> Value {
        json!({
            "name": self.name,
            "title": self.title,
            "description": self.about,
            "inputSchema": self.input,
            "annotations": {"readOnlyHint": self.only_reads, "openWorldHint": false},
        })
    }
}

impl Server {
    fn hello(&self, params: &Value) -> Value {
        let wanted = params["protocolVersion"].as_str();
        let version = wanted.filter(|v| VERSIONS.contains(v));
        json!({
            "protocolVersion": version.unwrap_or(VERSIONS[0]),
            "capabilities": {"tools": {}},
            "serverInfo": {
                "name": self.name,
                "title": self.title,
                "version": env!("CARGO_PKG_VERSION"),
            },
            "instructions": self.about,
        })
    }

    pub fn hear(&self, line: &str) -> Heard {
        let answer = |id: &Value, result: Value| {
            Heard::Answer(json!({"jsonrpc": "2.0", "id": id, "result": result}))
        };
        let wrong = |id: &Value, code: i64, why: String| {
            Heard::Answer(failed(id, &Failure::new(code, why)))
        };
        match rpc::read(line) {
            Some(Message::Request { id, method, params }) => match method.as_str() {
                "initialize" => answer(&id, self.hello(&params)),
                "ping" => answer(&id, json!({})),
                "tools/list" => {
                    let tools: Vec<Value> = self.tools.iter().map(Tool::show).collect();
                    answer(&id, json!({"tools": tools}))
                }
                "tools/call" => {
                    let name = params["name"].as_str().unwrap_or_default();
                    if !self.tools.iter().any(|t| t.name == name) {
                        return wrong(&id, rpc::WRONG, format!("There is no tool '{name}'"));
                    }
                    let input = match &params["arguments"] {
                        Value::Null => json!({}),
                        input => input.clone(),
                    };
                    let name = name.to_owned();
                    Heard::Call { id, name, input }
                }
                _ => wrong(&id, rpc::NOT_FOUND, "Method not found".to_owned()),
            },
            Some(Message::Notice { method, mut params }) if method == "notifications/cancelled" => {
                Heard::Cancel(params["requestId"].take())
            }
            _ => Heard::Nothing,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server() -> Server {
        Server {
            name: "byo-test",
            title: "Test",
            about: "For tests",
            tools: vec![Tool {
                name: "look",
                title: "Look",
                about: "Looks".into(),
                input: json!({"type": "object"}),
                only_reads: true,
            }],
        }
    }

    fn ask(line: &str) -> Value {
        match server().hear(line) {
            Heard::Answer(value) => value,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn what_it_says() {
        let hello = ask(
            r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}"#,
        );
        assert_eq!(hello["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(hello["result"]["instructions"], "For tests");
        let other = ask(r#"{"id":"a","method":"initialize","params":{"protocolVersion":"1"}}"#);
        assert_eq!(other["result"]["protocolVersion"], VERSIONS[0]);
        assert_eq!(other["id"], "a");
        let tools = ask(r#"{"id":1,"method":"tools/list"}"#);
        assert_eq!(tools["result"]["tools"][0]["name"], "look");
        assert_eq!(ask(r#"{"id":1,"method":"ping"}"#)["result"], json!({}));
        let none = ask(r#"{"id":1,"method":"resources/list"}"#);
        assert_eq!(none["error"]["code"], rpc::NOT_FOUND);
        let none = ask(r#"{"id":1,"method":"tools/call","params":{"name":"jump"}}"#);
        assert_eq!(none["error"]["code"], rpc::WRONG);
    }

    #[test]
    fn calls() {
        let line = r#"{"id":4,"method":"tools/call","params":{"name":"look","arguments":{"a":1}}}"#;
        let call = Heard::Call {
            id: json!(4),
            name: "look".into(),
            input: json!({"a": 1}),
        };
        assert_eq!(server().hear(line), call);
        let line = r#"{"method":"notifications/cancelled","params":{"requestId":4}}"#;
        assert_eq!(server().hear(line), Heard::Cancel(json!(4)));
        let line = r#"{"method":"notifications/initialized"}"#;
        assert_eq!(server().hear(line), Heard::Nothing);
        assert_eq!(server().hear("what?"), Heard::Nothing);

        let fine = answer(&json!(4), Ok(vec![Content::Picture("image/png", vec![1])]));
        let content = &fine["result"]["content"][0];
        assert_eq!(
            (&content["type"], &content["data"]),
            (&json!("image"), &json!("AQ=="))
        );
        let bad = answer(&json!(4), Err("No".into()));
        assert_eq!(bad["result"]["isError"], true);
        assert_eq!(bad["result"]["content"][0]["text"], "No");
    }
}
