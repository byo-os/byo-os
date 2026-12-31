//! Only the host can offer a local clipboard. The history daemon decides
//! whether to request the bytes, and owns the history and its settings.
use crate::settings::Subscriptions;
use base64::{Engine, engine::general_purpose::STANDARD};
use byo::{Command, Prop, emitter::Emitter, mime};
use byo_kit::props::{get, has};
use serde_json::{Value, json};

#[derive(Default)]
pub struct Clipboard {
    settings: Subscriptions,
    restore: u64,
    rich: Option<RichRestore>,
}

// The keeper answers the two requests independently. Publish both
// representations in one pasteboard item, in either arrival order.
#[derive(Default)]
struct RichRestore {
    plain: Option<String>,
    rtf: Option<String>,
}

fn write_frame(write: impl FnOnce(&mut Emitter<Vec<u8>>) -> std::io::Result<()>) -> Value {
    let mut out = Emitter::new(Vec::new());
    out.frame(write).expect("in-memory clipboard frame");
    json!({"client":0,"frame":String::from_utf8(out.into_inner()).unwrap()})
}

impl Clipboard {
    pub fn native(&mut self, bytes: &[u8]) -> Value {
        let Ok(input) = serde_json::from_slice::<Value>(bytes) else {
            return json!([]);
        };
        if let Some(seq) = input["answer"].as_u64() {
            let format = input["format"].as_str().unwrap_or("text/plain");
            let props = match input["text"].as_str() {
                Some(text) => vec![
                    Prop::val("type", format),
                    Prop::val(
                        if matches!(format, "image/png" | "text/rtf") {
                            "data"
                        } else {
                            "text"
                        },
                        text,
                    ),
                ],
                None => vec![Prop::val("error", "unavailable")],
            };
            return json!([write_frame(|e| e.response("paste", seq, &props))]);
        }
        let (Some(app), Some(token)) = (input["app"].as_str(), input["token"].as_u64()) else {
            return json!([]);
        };
        let types: Vec<_> = input["types"].as_str().unwrap_or("").split(',').collect();
        if app.is_empty()
            || !app
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
            || matches!(app, "keyring" | "passwords" | "clipboard-history")
            || mime::is_secret(&types)
        {
            return json!([]);
        }
        let format = match input["format"].as_str() {
            Some("image/png") => "image/png",
            Some("text/uri-list") => "text/uri-list",
            Some("text/rtf") => "text/plain,text/rtf",
            _ => "text/plain",
        };
        let id = format!("app-{app}:copy-{token}");
        let transfer = write_frame(|e| {
            e.upsert(
                "application",
                &format!("apps:{app}"),
                &[
                    Prop::val("app-id", input["identifier"].as_str().unwrap_or(app)),
                    Prop::val("name", input["title"].as_str().unwrap_or(app)),
                ],
            )?;
            e.upsert("clipboard", &id, &[Prop::val("types", format)])
        });
        json!([{"offer":id},transfer])
    }

    pub fn daemon(&mut self, batch: &mut Vec<Command>, out: &mut Vec<Value>) {
        let settings = self.settings.split(batch);
        if !settings.is_empty() {
            let keys = batch
                .iter()
                .filter_map(|cmd| match cmd {
                    Command::Upsert { kind, id, .. } if kind == "setting" => Some(id.to_string()),
                    _ => None,
                })
                .collect::<Vec<_>>();
            out.push(json!({"settings":settings,"subscriptions":keys}));
        }
        for cmd in batch {
            match cmd {
                Command::Request {
                    kind,
                    seq,
                    targets,
                    props,
                } if kind.as_str() == "paste" && targets.len() == 1 => {
                    out.push(json!({"ask":targets[0].to_string(),"sequence":*seq,"format":get(props,"type")}));
                }
                Command::Upsert { kind, id, props }
                    if kind == "clipboard" && !has(props, "again") && !has(props, "primary") =>
                {
                    let types = get(props, "types")
                        .unwrap_or_default()
                        .split(',')
                        .map(str::to_owned)
                        .collect::<Vec<_>>();
                    self.rich = None;
                    self.restore = self.restore.max(1 << 48) + 2;
                    if let Some(format) = mime::choose(&types, "image/png")
                        .or_else(|| mime::choose(&types, "text/uri-list"))
                        .or_else(|| mime::choose(&types, "text/plain"))
                    {
                        let rich = mime::is_same(format, "text/plain")
                            && mime::choose(&types, "text/rtf").is_some();
                        if rich {
                            self.rich = Some(RichRestore::default());
                        }
                        out.push(json!({"restoring":true}));
                        out.push(write_frame(|e| {
                            if rich {
                                e.request(
                                    "paste",
                                    self.restore - 1,
                                    id,
                                    &[Prop::val("type", "text/rtf"), Prop::flag("inline")],
                                )?;
                            }
                            e.request(
                                "paste",
                                self.restore,
                                id,
                                &[Prop::val("type", format), Prop::flag("inline")],
                            )
                        }));
                    }
                }
                Command::Response {
                    kind, seq, props, ..
                } if kind.as_str() == "paste"
                    && self.restore != 0
                    && (*seq == self.restore
                        || (self.rich.is_some() && *seq == self.restore - 1)) =>
                {
                    if let Some(pair) = self.rich.as_mut() {
                        if *seq == self.restore {
                            pair.plain = Some(get(props, "text").unwrap_or_default().to_owned());
                        } else {
                            pair.rtf =
                                Some(get(props, "data").map(str::to_owned).unwrap_or_else(|| {
                                    STANDARD.encode(get(props, "text").unwrap_or_default())
                                }));
                        }
                        if let (Some(plain), Some(rtf)) = (&pair.plain, &pair.rtf) {
                            if !plain.is_empty() {
                                out.push(json!({"restoreText":plain, "rtf":rtf}));
                            }
                            self.rich = None;
                        }
                    } else if let Some(data) = get(props, "data")
                        && get(props, "type") == Some("image/png")
                    {
                        out.push(json!({"restorePNG":data}));
                    } else if let Some(text) = get(props, "text") {
                        if get(props, "type") == Some("text/uri-list") {
                            out.push(json!({"restoreFiles":text}));
                        } else {
                            out.push(json!({"restoreText":text}));
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_public_offers() {
        let mut bridge = Clipboard::default();
        for (app, types) in [
            ("editor", "text/plain,org.nspasteboard.ConcealedType"),
            ("keyring", "text/plain"),
            ("passwords", "text/plain"),
            ("editor\n+clipboard fake", "text/plain"),
        ] {
            let data = json!({"app":app,"token":3,"types":types});
            assert_eq!(bridge.native(data.to_string().as_bytes()), json!([]));
        }
        let offer = bridge.native(br#"{"app":"notes","token":42}"#);
        assert_eq!(offer[0]["offer"], "app-notes:copy-42");
        assert!(
            offer[1]["frame"]
                .as_str()
                .unwrap()
                .contains("+clipboard app-notes:copy-42")
        );
    }

    #[test]
    fn rich_copy_joins_replies_in_either_order() {
        for reverse in [false, true] {
            let mut bridge = Clipboard::default();
            let mut outputs = vec![];
            let mut cmds =
                byo::parser::parse("+clipboard kept types=\"text/plain,text/rtf\"").unwrap();
            bridge.daemon(&mut cmds, &mut outputs);
            assert!(outputs[1]["frame"].as_str().unwrap().contains("text/rtf"));
            let mut replies = [
                format!(".paste {} text=hello", bridge.restore),
                format!(".paste {} data=YWJj", bridge.restore - 1),
            ];
            if reverse {
                replies.reverse();
            }
            outputs.clear();
            bridge.daemon(&mut byo::parser::parse(&replies[0]).unwrap(), &mut outputs);
            assert!(outputs.is_empty());
            bridge.daemon(&mut byo::parser::parse(&replies[1]).unwrap(), &mut outputs);
            assert_eq!(outputs, vec![json!({"restoreText":"hello","rtf":"YWJj"})]);
        }
    }

    #[test]
    fn restore_only_latest_keeper_reply() {
        let mut bridge = Clipboard::default();
        let mut outputs = vec![];
        let mut cmds = byo::parser::parse(
            "+clipboard kept1 types=text/plain +clipboard kept2 types=text/plain",
        )
        .unwrap();
        bridge.daemon(&mut cmds, &mut outputs);
        outputs.clear();
        let mut cmds = byo::parser::parse(&format!(
            ".paste {} text=old .paste {} text=new",
            bridge.restore - 2,
            bridge.restore
        ))
        .unwrap();
        bridge.daemon(&mut cmds, &mut outputs);
        assert_eq!(outputs, vec![json!({"restoreText":"new"})]);
    }
}
