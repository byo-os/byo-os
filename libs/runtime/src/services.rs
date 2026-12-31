//! Correlate asynchronous host actions without trusting a foreign sequence number
//! or a callback-provided BYO command. Each issued ticket can be used once.
use crate::Runtime;
use byo::{Command, EventKind, Prop, ResponseKind};
use serde_json::{Value, json};
use std::collections::BTreeMap;

enum Pending {
    Dialog(String),
    Request(ResponseKind, u64),
}

#[derive(Default)]
pub(crate) struct Services {
    last: u32,
    pending: BTreeMap<u32, Pending>,
}

impl Services {
    fn ticket(&mut self, pending: Pending) -> u32 {
        // Adapters without service support may never send replies.
        if self.pending.len() >= 1024 {
            self.pending.pop_first();
        }
        self.last = self.last.checked_add(1).expect("service tickets exhausted");
        self.pending.insert(self.last, pending);
        self.last
    }

    pub fn project(
        &mut self,
        runtime: &Runtime,
        commands: &[Command],
        nodes: &[Value],
        removed: &[String],
    ) -> Vec<Value> {
        let mut tasks = Vec::new();
        self.pending.retain(|_, pending| match pending {
            Pending::Dialog(id) => !removed.contains(id) && !nodes.iter().any(|n| n["id"] == *id),
            Pending::Request(..) => true,
        });
        for node in nodes {
            if node["kind"] == "file-dialog" && node["parent"].is_null() {
                let id = node["id"].as_str().unwrap();
                let ticket = self.ticket(Pending::Dialog(id.to_owned()));
                tasks.push(
                    json!({"ticket":ticket,"kind":"file-dialog","id":id,"props":node["props"]}),
                );
            }
        }
        for cmd in commands {
            let Command::Request {
                seq,
                kind,
                targets,
                props,
            } = cmd
            else {
                continue;
            };
            let ticket = self.ticket(Pending::Request(
                ResponseKind::from_wire(kind.as_str()),
                *seq,
            ));
            let target = match &targets[..] {
                [one] => one.as_ref(),
                _ => "",
            };
            // No shell, process or filesystem passthrough. Drop unknown payloads
            // before they cross the bridge and report unsupported to the caller.
            let fields: &[&str] = match (target, kind.as_str()) {
                (_, "write")
                    if runtime
                        .tree()
                        .get(&target.to_owned())
                        .is_some_and(|n| n.kind.as_type() == Some("tty")) =>
                {
                    &["data"]
                }
                ("web:capture", "pixels") => &["size", "x", "y"],
                ("icons:all", "icons") => &["set"],
                ("icons:all", "icon") => &["name"],
                ("icons:all", "picture") => &["name", "size", "accent"],
                ("apps:opener", "open") => &["url"],
                ("web:clipboard", "paste") => &["type"],
                (_, "text-hit") => &["client-x", "client-y"],
                (_, "measure") => &["index"],
                (_, "save")
                    if runtime
                        .tree()
                        .get(&target.to_owned())
                        .is_some_and(|n| n.kind.as_type() == Some("annotation-view")) =>
                {
                    &["to", "data", "format"]
                }
                ("host:files", "read") => &["path", "encoding"],
                ("host:files", "write") => &["path", "text", "base64"],
                ("host:files", "release") => &["path"],
                _ => &[],
            };
            let props: Value = props
                .iter()
                .filter_map(|prop| match prop {
                    Prop::Value { key, value } if fields.contains(&key.as_ref()) => {
                        Some((key.to_string(), Value::String(value.to_string())))
                    }
                    Prop::Boolean { key }
                        if fields.contains(&key.as_ref()) && key.as_ref() == "accent" =>
                    {
                        Some(("accent".to_owned(), Value::Bool(true)))
                    }
                    _ => None,
                })
                .collect();
            tasks.push(json!({"ticket":ticket,"kind":kind.as_str(),"target":target,"props":props}));
        }
        tasks
    }

    pub fn reply(&mut self, runtime: &mut Runtime, ticket: u32, input: &str) -> Option<Command> {
        let mut body: Value = serde_json::from_str(input).ok()?;
        let fields = body.as_object_mut()?;
        let mut props = vec![];
        let mut take = |key: &'static str| {
            if let Some(Value::String(value)) = fields.remove(key) {
                props.push(Prop::val(key, value));
                true
            } else {
                false
            }
        };
        match self.pending.remove(&ticket)? {
            Pending::Dialog(id) => {
                let kind = if take("paths") {
                    take("filter");
                    "select"
                } else {
                    take("error");
                    "close"
                };
                runtime.event(&id, EventKind::from_wire(kind), props)
            }
            Pending::Request(kind, seq) => {
                if !take("error") {
                    let keys: &[&str] = match kind.as_str() {
                        "pixels" => &["pixels", "x", "y", "time"],
                        "icons" => &["text", "count", "themes"],
                        "icon" => &["name", "theme", "found", "file", "files", "same"],
                        "picture" => &["type", "data", "width", "height"],
                        "save" => &["path", "name", "download"],
                        "paste" => &["type", "text"],
                        "text-hit" => &["target", "index"],
                        "measure" => &["x", "y", "width", "height"],
                        _ => &["text", "base64", "name", "type", "size", "app", "download"],
                    };
                    for key in keys {
                        take(key);
                    }
                }
                if kind.as_str() == "save"
                    && fields.get("flattened") == Some(&Value::Bool(true))
                    && !props.iter().any(|p| p.key() == "error")
                {
                    props.push(Prop::flag("flattened"));
                }
                Some(Command::Response {
                    kind,
                    seq,
                    props,
                    body: None,
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{Action, bridge::Bridge};
    use byo::{Command, Prop, parser::parse};
    use serde_json::Value;

    fn apply(bridge: &mut Bridge, src: &str) -> Value {
        serde_json::from_str(&bridge.apply(&parse(src).unwrap())).unwrap()
    }

    #[test]
    fn replies_match_original_request_and_ignore_replays() {
        let mut b = Bridge::default();
        let result = apply(
            &mut b,
            r#"?open 9007199254740993 apps:opener url="https://example.com" ?launch 8 apps:opener command=secret"#,
        );
        assert!(!result.to_string().contains("secret"));
        let ticket = |i: usize| result["services"][i]["ticket"].as_u64().unwrap() as u32;
        let error = Action::Service(r#"{"error":"unsupported"}"#.into());
        assert!(matches!(
            b.control(ticket(1), error),
            Some(Command::Response { seq: 8, .. })
        ));
        let answer = Action::Service(r#"{"app":"browser","seq":"42","kind":"launch"}"#.into());
        let Some(Command::Response {
            kind, seq, props, ..
        }) = b.control(ticket(0), answer)
        else {
            panic!()
        };
        assert_eq!(kind.as_str(), "open");
        assert_eq!(seq, 9007199254740993);
        assert_eq!(props, [Prop::val("app", "browser")]);
        assert!(b.control(ticket(0), Action::Service("{}".into())).is_none());
    }

    #[test]
    fn icon_requests_use_inline_data_and_keep_the_original_sequence() {
        let mut b = Bridge::default();
        let result = apply(
            &mut b,
            "?picture 19 icons:all name=sf:star size=24 accent path=secret",
        );
        let task = &result["services"][0];
        assert_eq!(
            task["props"],
            serde_json::json!({"name":"sf:star","size":"24","accent":true})
        );
        let reply = Action::Service(r#"{"data":"abc","path":"ignored","seq":"88"}"#.into());
        let Some(Command::Response { seq, props, .. }) =
            b.control(task["ticket"].as_u64().unwrap() as u32, reply)
        else {
            panic!()
        };
        assert_eq!(seq, 19);
        assert_eq!(props, [Prop::val("data", "abc")]);
    }

    #[test]
    fn stale_dialog_cannot_deliver_to_reused_id() {
        let mut b = Bridge::default();
        let dialog = "+file-dialog dlg mode=open";
        let first = apply(&mut b, dialog)["services"][0]["ticket"]
            .as_u64()
            .unwrap() as u32;
        apply(&mut b, "-file-dialog dlg");
        let second = apply(&mut b, dialog)["services"][0]["ticket"]
            .as_u64()
            .unwrap() as u32;
        assert!(b.control(first, Action::Service("{}".into())).is_none());
        assert!(
            matches!(b.control(second,Action::Service("{}".into())),Some(Command::Event{kind,..}) if kind.as_str()=="close")
        );
    }
}
