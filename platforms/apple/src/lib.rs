#[path = "../../../services/webview/src/address.rs"]
pub mod address;
mod audio;
#[cfg(target_os = "macos")]
#[path = "../../../services/hardware/src/core_audio.rs"]
mod core_audio;
#[cfg(target_os = "macos")]
#[allow(dead_code)]
#[path = "../../../services/hardware/src/mac.rs"]
mod sound;
#[cfg(target_os = "macos")]
enum Input {
    Sound(Option<sound::News>),
}
mod camera;
mod characters;
mod clipboard;
#[path = "../../../services/pickers/src/color.rs"]
pub mod color;
mod documents;
mod flex;
mod hardware;
#[path = "../../../services/webview/src/html.rs"]
mod html;
#[path = "../../../services/pickers/src/ink.rs"]
pub mod ink;
#[path = "../../../services/pickers/src/letters.rs"]
pub mod letters;
#[path = "marks.rs"]
mod mark_codec;
#[path = "../../../services/pickers/src/marks.rs"]
pub mod marks;
#[path = "../../../services/pickers/src/paint.rs"]
pub mod paint;
#[path = "../../../services/pickers/src/pdf.rs"]
pub mod pdf;
#[path = "../../../services/pickers/src/pixels.rs"]
pub mod pixels;
#[path = "../../../services/pickers/src/stamps.rs"]
pub mod stamps;

#[cfg(target_os = "ios")]
mod microphone;
#[path = "../../../apps/browser/src/places.rs"]
pub mod places;
mod preview;
mod relay;
mod settings;
mod sites;
mod terminal;
mod webp;
mod worker;

use byo::{
    Command, Prop,
    emitter::Emitter,
    scanner::{Handler, Scanner},
};
use byo_runtime::bridge::{Bridge, action};
use serde_json::{Value, json};
use std::ffi::{CString, c_char};

#[derive(Default)]
pub struct Session {
    scanner: Scanner,
    relay: relay::Relay,
    settings: settings::Settings,
    state: State,
    result: CString,
}

#[derive(Default)]
struct State {
    characters: Option<characters::Picker>,
    audio: audio::Subscription,
    hardware: hardware::Subscription,
    terminals: terminal::Terminals,
    subscriptions: settings::Subscriptions,
    places: Option<places::Places>,
    bridge: Bridge,
    // Recovery records belong to the session manager. A controller may
    // use the same local identifier for a draft and its visible editor.
    recovery: byo_orchestrator::saved::Saved,
    batches: Vec<Value>,
    anonymous: u64,
    sequence: u64,
    pending_drags: std::collections::BTreeMap<u64, String>,
    pending_copy: Option<(u64, String)>,
    legacy: std::collections::HashSet<String>,
}

impl Handler for State {
    fn on_kitty_gfx(&mut self, bytes: &[u8]) {
        if let Ok(frame) = std::str::from_utf8(bytes) {
            self.batches.push(json!({"graphics":frame}));
        }
    }

    fn on_byo(&mut self, bytes: &[u8]) {
        let mut commands = match byo::parser::parse_bytes(bytes.to_vec().into()) {
            Ok(commands) => commands,
            Err(error) => {
                self.batches.push(json!({"error":error.to_string()}));
                return;
            }
        };
        let audio = self.audio.observe(&commands);
        let hardware = self.hardware.observe(&commands);
        let services = relay::needed(&commands);
        let settings = self.subscriptions.split(&mut commands);
        let outbound = commands
            .iter()
            .filter(|cmd| relay::request(cmd))
            .cloned()
            .collect::<Vec<_>>();
        commands.retain(|cmd| !relay::request(cmd));
        self.recovery.take("controller", &mut commands);
        let mut messages = vec![];
        let mut samples = vec![];
        let mut announcements = vec![];
        let mut drag_answers = vec![];
        let mut copied = None;
        for cmd in &mut commands {
            match cmd {
                Command::Upsert { kind, id, props } => {
                    if *id == "_" {
                        self.anonymous += 1;
                        *id = format!("_anon-{}", self.anonymous).into();
                    }
                    // A replacement announces again even with identical properties.
                    // A patch only edits the existing presentation.
                    if *kind == "notification" {
                        announcements.push(id.to_string());
                    }
                    // Older desktop split views only declare panes.
                    if *kind == "navigation-view" && !props.iter().any(|p| p.key() == "route") {
                        self.legacy.insert(id.to_string());
                        props.retain(|p| p.key() != "name");
                        let key = id.bytes().map(|b| format!("{b:02x}")).collect::<String>();
                        props.push(Prop::val("name", format!("split-{key}")));
                        props.push(Prop::val("route", "/"));
                        props.push(Prop::flag("private"));
                    }
                }
                Command::Patch { kind, id, props }
                    if *kind == "navigation-view" && self.legacy.contains(&id.to_string()) =>
                {
                    props.retain(|p| p.key() != "name");
                }
                Command::Request {
                    kind,
                    seq,
                    targets,
                    props,
                } if kind.as_str() == "pixels"
                    && targets.len() == 1
                    && targets[0] == "host:capture" =>
                {
                    let mut request = json!({"seq":seq.to_string()});
                    for key in ["size", "x", "y", "since", "last"] {
                        if let Some(value) = byo_kit::props::get(props, key) {
                            request[key] = json!(value);
                        }
                    }
                    samples.push(request);
                }
                Command::Request {
                    kind,
                    targets,
                    props,
                    ..
                } if kind.as_str() == "write" && targets.len() == 1 => {
                    if let Some(Prop::Value { value, .. }) =
                        props.iter().find(|p| p.key() == "data")
                    {
                        messages.push(json!({"kind":"write","target":targets[0].to_string(),"data":value.to_string()}));
                    }
                }
                Command::Response {
                    kind, seq, props, ..
                } if kind.as_str() == "paste"
                    && self
                        .pending_copy
                        .as_ref()
                        .is_some_and(|(expected, _)| expected == seq) =>
                {
                    let (_, id) = self.pending_copy.take().unwrap();
                    if let Some(Prop::Value { value, .. }) =
                        props.iter().find(|p| p.key() == "text")
                    {
                        copied = Some(json!({"id": id, "text": value.to_string()}));
                    } else if byo_kit::props::get(props, "type") == Some("image/png")
                        && let Some(data) = byo_kit::props::get(props, "data")
                    {
                        copied = Some(json!({"id":id,"png":data}));
                    }
                }
                Command::Ack { kind, seq, props } if kind.as_str() == "dragover" => {
                    if let Some(id) = self.pending_drags.remove(seq) {
                        let value = |name: &str| {
                            props.iter().find_map(|p| match p {
                                Prop::Value { key, value } if key == name => Some(&**value),
                                Prop::Boolean { key } if key == name => Some("true"),
                                _ => None,
                            })
                        };
                        let accept = value("handled") == Some("true")
                            && matches!(value("action"), None | Some("copy"));
                        drag_answers.push(json!({"id":id, "accepted":accept}));
                    }
                }
                Command::Message {
                    kind,
                    target,
                    props,
                    ..
                } => {
                    let fields: Value = props
                        .iter()
                        .filter_map(|p| match p {
                            Prop::Value { key, value } => {
                                Some((key.to_string(), json!(value.to_string())))
                            }
                            Prop::Boolean { key } => Some((key.to_string(), json!(true))),
                            _ => None,
                        })
                        .collect();
                    messages.push(
                        json!({"kind":kind.as_str(),"target":target.to_string(),"props":fields}),
                    );
                }
                _ => {}
            }
        }
        // A pending long poll is owned by the sampler. The generic service
        // dispatcher would also send an unsupported reply for the same seq.
        if !samples.is_empty() {
            commands.retain(|cmd| {
                !matches!(cmd, Command::Request { kind, targets, .. }
                if kind.as_str() == "pixels" && targets.len() == 1 && targets[0] == "host:capture")
            });
        }
        let mut delta: Value = serde_json::from_str(&self.bridge.apply(&commands)).unwrap();
        if !announcements.is_empty() {
            delta["announcements"] = json!(announcements);
        }
        if let Some(kinds) = hardware {
            delta["hardware"] = kinds;
        }
        if let Some(active) = audio {
            delta["audio"] = json!(active);
        }
        if !settings.is_empty() {
            delta["settings"] = json!(settings);
        }
        if !services.is_empty() {
            delta["needs"] = json!(services);
        }
        if !outbound.is_empty() {
            delta["provider"] = json!(relay::frame(&outbound));
        }
        if let Some(value) = copied {
            delta["copied"] = value;
        }
        if !drag_answers.is_empty() {
            delta["dragAnswers"] = json!(drag_answers);
        }
        if !samples.is_empty() {
            delta["pixelRequests"] = json!(samples);
        }
        delta["messages"] = json!(messages);
        self.batches.push(delta);
    }
}

impl State {
    fn emit(&mut self, input: &Value) -> Option<Vec<u8>> {
        if let Some(request) = input.get("characterGrid") {
            return characters::exchange(&mut self.characters, request);
        }
        if let Some(source) = input.get("hardwareSnapshot") {
            return Some(self.hardware.publish(source));
        }
        if let Some(devices) = input.get("audioSnapshot") {
            return Some(self.audio.publish(devices));
        }
        if let Some(subjects) = input["restore"].as_array() {
            let saved = self.recovery.restore("controller", |subject| {
                subjects.iter().any(|id| id.as_str() == Some(subject))
            });
            return Some(relay::frame(&saved).into_bytes());
        }
        if let Some(id) = input["tty"].as_str() {
            return serde_json::to_vec(&self.terminals.perform(id, input)).ok();
        }
        if input.get("site").is_some() {
            return sites::request(input);
        }
        if let Some(op) = input["browser"].as_str() {
            let url = input["url"].as_str().unwrap_or_default();
            let title = input["title"].as_str().unwrap_or_default();
            if op == "homepage" {
                return serde_json::to_vec(&json!({"url":address::meant(url)})).ok();
            }
            if op == "address" {
                let target = address::meant(url).unwrap_or_else(|| {
                    address::search(input["engine"].as_str().unwrap_or_default(), url)
                });
                return serde_json::to_vec(&json!({"url":target})).ok();
            }
            let places = self.places.get_or_insert_with(|| {
                if input["temporary"] == true {
                    places::Places::default()
                } else {
                    places::Places::load(byo_kit::folders::data().join("byo-os/browser"))
                }
            });
            match op {
                "before" => {
                    let tabs: Vec<_> = places
                        .before
                        .iter()
                        .flatten()
                        .map(|t| json!({"url":t.url, "title":t.title, "pinned":t.is_pinned}))
                        .collect();
                    return serde_json::to_vec(&json!({"tabs":tabs})).ok();
                }
                "keep" => {
                    let tabs = input["tabs"]
                        .as_array()?
                        .iter()
                        .map(|item| {
                            let url = item["url"].as_str()?;
                            if !url.starts_with("https://") && !url.starts_with("http://") {
                                return None;
                            }
                            Some(places::Open {
                                url: url.to_owned(),
                                title: item["title"].as_str().unwrap_or_default().to_owned(),
                                is_pinned: item["pinned"] == true,
                            })
                        })
                        .collect::<Option<places::Tabs>>()?;
                    if tabs.is_empty() {
                        places.keep_open(&[]);
                    } else {
                        places.keep_open(&[tabs]);
                    }
                    return Some(b"{}".to_vec());
                }
                "rename" => places.rename(url, title),
                "visit" => places.visit(url, title, input["time"].as_i64()?),
                "bookmark" => places.toggle(url, title),
                "clear" => places.forget_since(0),
                "list" => (),
                _ => return None,
            }
            let marks: Vec<_> = places
                .marks
                .iter()
                .map(|m| json!([m.url, m.title]))
                .collect();
            let recent: Vec<_> = places
                .newest(50)
                .iter()
                .map(|m| json!([m.url, m.title]))
                .collect();
            return serde_json::to_vec(&json!({"marks":marks,"recent":recent})).ok();
        }
        if let Some(source) = input["untrusted"].as_str() {
            let clean = html::clean(source, input["remote"] == true);
            return serde_json::to_vec(&json!({"html":clean.html,"blocked":clean.blocked})).ok();
        }
        if let Some(url) = input["document_link"].as_str() {
            return serde_json::to_vec(&json!({"url":html::link_of(url)})).ok();
        }
        if let Some(data) = input.get("signature") {
            return mark_codec::signature(data);
        }
        if let Some(data) = input.get("marks") {
            return mark_codec::convert(data);
        }
        let mut emitter = Emitter::new(vec![]);
        if let Some(kind) = input["event"].as_str() {
            // Only names supplied by the host. Property values are always escaped by Emitter.
            let id = input["id"].as_str()?;
            let valid = |s: &str| {
                !s.is_empty()
                    && s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"_.:-".contains(&b))
            };
            if !valid(kind) || !valid(id) {
                return None;
            }
            let mut props = vec![];
            for (key, value) in input["props"].as_object()? {
                if !valid(key) {
                    return None;
                }
                if value == true {
                    props.push(Prop::flag(key.as_str()));
                } else if let Some(v) = value.as_str() {
                    props.push(Prop::val(key.as_str(), v));
                }
            }
            self.sequence += 1;
            if input["request"] == true && kind == "paste" {
                let seq = self.sequence + (1 << 48);
                emitter.frame(|e| e.request(kind, seq, id, &props)).ok()?;
                self.pending_copy = Some((seq, id.to_owned()));
            } else if input["message"] == true {
                emitter.frame(|e| e.message(kind, id, &props)).ok()?;
            } else {
                let seq = self.sequence + (1 << 48);
                if kind == "dragover" {
                    // Bound outstanding metadata even if a controller never acknowledges.
                    if self.pending_drags.len() >= 128 {
                        self.pending_drags.pop_first();
                    }
                    self.pending_drags
                        .insert(seq, input["props"]["drag"].as_str()?.to_owned());
                }
                emitter.frame(|e| e.event(kind, seq, id, &props)).ok()?;
            }
        } else {
            let commands = if let Some(link) = input["link"].as_str() {
                self.bridge.link_events(link).ok()?
            } else {
                let action = action(input["code"].as_u64()?.try_into().ok()?, || {
                    input["value"].as_str().map(str::to_owned)
                })?;
                vec![
                    self.bridge
                        .control(input["handle"].as_u64()?.try_into().ok()?, action)?,
                ]
            };
            emitter.frame(|e| e.commands(&commands)).ok()?;
        }
        Some(emitter.into_inner())
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn apple_new() -> *mut Session {
    Box::into_raw(Box::default())
}

/// # Safety
/// Pass one live session, exclusively, with len readable bytes. Copy the
/// borrowed result before the next call. Null signals a fatal failure.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn apple_exchange(
    session: *mut Session,
    feed: bool,
    data: *const u8,
    len: usize,
) -> *const c_char {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let s = unsafe { &mut *session };
        let bytes = unsafe { std::slice::from_raw_parts(data, len) };
        let result = if feed {
            s.scanner.feed(bytes, &mut s.state);
            serde_json::to_vec(&std::mem::take(&mut s.state.batches)).unwrap()
        } else {
            serde_json::from_slice(bytes)
                .ok()
                .and_then(|v| s.state.emit(&v))
                .unwrap_or_default()
        };
        s.result = CString::new(result).unwrap();
        s.result.as_ptr()
    }))
    .unwrap_or(std::ptr::null())
}

/// # Safety
/// Release each live session exactly once, after all exchanges.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn apple_free(session: *mut Session) {
    drop(unsafe { Box::from_raw(session) });
}

/// # Safety
/// The same exclusive borrowing contract as apple_exchange. Empty input
/// asks for the initial provider objects for a newly attached client.
/// A non-null app must be a valid C string for the settings provider.
/// The empty name detaches a client (or identifies the daemon for client 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn apple_relay(
    session: *mut Session,
    client: u32,
    app: *const c_char,
    data: *const u8,
    len: usize,
) -> *const c_char {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let s = unsafe { &mut *session };
        let bytes = if len == 0 {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(data, len) }
        };
        let transfers = if app.is_null() {
            s.relay.run(client, bytes)
        } else {
            let name = unsafe { std::ffi::CStr::from_ptr(app) }.to_str().unwrap();
            s.settings.run(client, name, bytes)
        };
        s.result = CString::new(transfers.to_string()).unwrap();
        s.result.as_ptr()
    }))
    .unwrap_or(std::ptr::null())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pixel_requests_only_target_the_local_tool() {
        let mut state = State::default();
        state.on_byo(br#"?pixels 10 elsewhere size=9 ?pixels 11 host:capture size=17 x=-7 since=45 last="-7 8""#);
        assert_eq!(state.batches[0]["services"].as_array().unwrap().len(), 1);
        assert_eq!(
            state.batches[0]["pixelRequests"],
            json!([
                {"seq":"11","size":"17","x":"-7","since":"45","last":"-7 8"}
            ])
        );
    }

    #[test]
    fn browser_sessions_reopen_in_order_without_overwriting_the_startup_snapshot() {
        let dir = std::env::temp_dir().join(format!("apple-tabs-{}", std::process::id()));
        let fresh = || State {
            places: Some(places::Places::load(dir.clone())),
            ..State::default()
        };
        let tabs = json!([{"url":"https://example.invalid/", "title":"🍐", "pinned":true},
                          {"url":"http://localhost/", "title":"Local","pinned":false}]);
        let mut first = fresh();
        first.emit(&json!({"browser":"keep","tabs":tabs})).unwrap();
        assert!(
            first
                .emit(&json!({"browser":"keep","tabs":[{"url":"file:///tmp/book"}]}))
                .is_none()
        );
        let mut second = fresh();
        second.emit(&json!({"browser":"keep","tabs":[]})).unwrap();
        let before = |state: &mut State| -> Value {
            serde_json::from_slice(&state.emit(&json!({"browser":"before"})).unwrap()).unwrap()
        };
        assert_eq!(before(&mut second)["tabs"], tabs);
        assert_eq!(before(&mut fresh())["tabs"], json!([]));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn replacement_announces_again_but_a_progress_patch_does_not() {
        let mut state = State::default();
        for (cmd, announce) in [
            (
                "+notification n summary=Import default { +action stop label=Cancel }",
                true,
            ),
            ("@notification n progress=50", false),
            (
                "+notification n summary=Import progress=50 default { +action stop label=Cancel }",
                true,
            ),
            ("-notification n", false),
        ] {
            state.on_byo(cmd.as_bytes());
            let batch = state.batches.pop().unwrap();
            assert_eq!(batch["announcements"] == json!(["n"]), announce, "{batch}");
            if announce && !cmd.contains("progress") {
                assert!(
                    batch["nodes"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|n| n["kind"] == "notification" && n["children"] == json!(["stop"])),
                    "{batch}"
                );
            }
        }
    }

    #[test]
    fn split_stream_and_event_round_trip() {
        let mut session = Session::default();
        let bytes = b"\x1b_B+app-window main title=Example { +button ok label=OK }\x1b\\";
        for one in bytes.chunks(1) {
            session.scanner.feed(one, &mut session.state);
        }
        let nodes = session.state.batches[0]["nodes"].as_array().unwrap();
        let button = nodes.iter().find(|n| n["id"] == "ok").unwrap();
        let input = json!({"handle":button["handle"],"code":0});
        let out = session.state.emit(&input).unwrap();
        assert!(String::from_utf8(out).unwrap().contains("!press"));
        assert!(
            session
                .state
                .emit(&json!({"event":"press","id":"ok +button","props":{}}))
                .is_none()
        );
    }

    #[test]
    fn drag_answers_match_sequence_once_and_require_copy() {
        let mut state = State::default();
        for drag in ["first", "second", "third"] {
            state
                .emit(&json!({"event":"dragover","id":"view","props":{"drag":drag}}))
                .unwrap();
        }
        state.on_byo(b"!ack dragover 281474976710658 handled=true action=copy !ack dragover 281474976710657 handled=false !ack dragover 281474976710659 handled=true action=move");
        assert_eq!(
            state.batches[0]["dragAnswers"],
            json!([
                {"id":"second","accepted":true},{"id":"first","accepted":false},
                {"id":"third","accepted":false}
            ])
        );
        state.on_byo(b"!ack dragover 281474976710658 handled=true action=copy");
        assert!(state.batches[1].get("dragAnswers").is_none());
    }

    #[test]
    fn draft_does_not_replace_its_editor() {
        let mut state = State::default();
        state.on_byo(b"+view form { +text-field name }");
        state.on_byo(b"+state form text=Ada");
        let restore = json!({"restore":[]});
        let draft = String::from_utf8(state.emit(&restore).unwrap()).unwrap();
        assert!(draft.contains("+state form text=Ada"), "{draft}");
        assert_eq!(state.batches[1]["nodes"], json!([]));
        state.on_byo(b"-state form");
        assert!(state.emit(&restore).unwrap().is_empty());
        assert_eq!(state.batches[2]["removed"], json!([]));
        state.on_byo(b"@view form class=flex-col");
        assert_eq!(state.batches[3]["nodes"][0]["children"], json!(["name"]));
    }

    #[test]
    fn only_latest_copy_can_complete_once() {
        let mut state = State::default();
        for id in ["first", "second"] {
            let out = state
                .emit(
                    &json!({"event":"paste","request":true,"id":id,"props":{"type":"text/plain"}}),
                )
                .unwrap();
            assert!(String::from_utf8(out).unwrap().contains("?paste"));
        }
        for offset in [1, 2, 2] {
            state.on_byo(format!(r#".paste {} text="café 界""#, (1u64 << 48) + offset).as_bytes());
        }
        assert!(state.batches[0].get("copied").is_none());
        assert_eq!(
            state.batches[1]["copied"],
            json!({"id":"second","text":"café 界"})
        );
        assert!(state.batches[2].get("copied").is_none());
    }
}
