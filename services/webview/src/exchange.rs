//! What goes between pages and others: what is copied, and files. Also answers for what we don't do.

use byo_kit::tr;
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use byo::Prop;
use byo_kit::out::val;
use byo_kit::props::{get, has};

use crate::platform;
use crate::record;
use crate::wire::Value;

/// How much may be copied from and to pages
const MOST_COPIED: u64 = 64 << 20;
/// What goes through the pipes, instead of a file
const INLINE: usize = 48 * 1024;

/// What can be read from the clipboard of others for a page, by the names that both use
pub const COPIED: [&str; 3] = ["text/plain", "text/html", "image/png"];
pub const PLAIN: &str = "text/plain;charset=utf-8";

/// A type and the data
pub type Item = (String, Vec<u8>);

/// The answer to `?paste`, if someone wants what a page has copied
pub fn paste(items: &[Item], props: &[Prop]) -> Vec<Prop> {
    let error = |what: &str| vec![val("error", what)];
    let kinds: Vec<&str> = items.iter().map(|(kind, _)| kind.as_str()).collect();
    let chosen = byo::mime::choose(&kinds, get(props, "type").unwrap_or("*/*"));
    let Some((kind, data)) = chosen.and_then(|kind| items.iter().find(|(k, _)| k == kind)) else {
        return error("no-such-type");
    };
    let mut answer = vec![val("type", &**kind)];
    if data.len() <= INLINE || has(props, "inline") {
        answer.push(
            match std::str::from_utf8(data)
                .ok()
                .filter(|_| kind.starts_with("text/"))
            {
                Some(text) => val("text", text),
                None => val("data", BASE64.encode(data)),
            },
        );
        return answer;
    }
    let file = byo::memory::anonymous().and_then(|mut file| {
        std::io::Write::write_all(&mut file, data)?;
        Ok(file)
    });
    let Ok(file) = file else {
        return error("failed");
    };
    answer.push(val("path", byo::memory::path_of(&file)));
    // They open it at once.
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(5));
        drop(file);
    });
    answer
}

/// The data of an answer to `?paste`
pub fn copied(props: &[Prop]) -> Option<Vec<u8>> {
    if let Some(text) = get(props, "text") {
        return Some(text.as_bytes().to_vec());
    }
    if let Some(data) = get(props, "data") {
        return BASE64.decode(data).ok();
    }
    byo::memory::read(get(props, "path")?, MOST_COPIED).ok()
}

/// Something that was copied, for the engine
pub fn representation(kind: &str, data: Vec<u8>) -> Value {
    let kind = kind.split(';').next().unwrap_or(kind);
    record! { name: kind, data: Value::Variant(0, Box::new(Value::Bytes(data))) }
}

/// What a page has copied, from an `app_insert_clipboard_item`
pub fn items(value: &Value) -> Vec<Item> {
    let data = |r: &Value| match r.get("data") {
        Value::Variant(0, data) => match &**data {
            Value::Bytes(bytes) => bytes.clone(),
            other => other.text().into_bytes(),
        },
        file => match file.get("file_or_contents") {
            Value::Variant(0, file) => match &**file {
                Value::File(file) => platform::contents(file, MOST_COPIED),
                _ => Vec::new(),
            },
            Value::Variant(_, bytes) => match &**bytes {
                Value::Bytes(bytes) => bytes.clone(),
                _ => Vec::new(),
            },
            _ => Vec::new(),
        },
    };
    let all = value
        .get("item")
        .get("system_clipboard_representation")
        .list();
    let item = |r: &Value| {
        let kind = r.get("name").text();
        let kind = if kind == "text/plain" {
            PLAIN.into()
        } else {
            kind
        };
        (kind, data(r))
    };
    all.iter().map(item).collect()
}

/// The names of files that a page takes, as in the `filters` of a `file-dialog`
pub fn filters(value: &Value) -> Option<String> {
    let filters = value.get("accepted_file_types").get("filters").list();
    let patterns: Vec<String> = filters.iter().flat_map(patterns).collect();
    (!patterns.is_empty()).then(|| {
        let (theirs, all) = (tr!("Supported files"), tr!("All files"));
        format!("{theirs}:{};{all}:*", patterns.join(" "))
    })
}

fn patterns(filter: &Value) -> Vec<String> {
    let images = [
        "png", "jpg", "jpeg", "gif", "webp", "svg", "avif", "bmp", "heic",
    ];
    let videos = ["mp4", "webm", "mkv", "mov", "avi", "ogv"];
    let sounds = ["mp3", "m4a", "ogg", "opus", "flac", "wav"];
    let all = |ends: &[&str]| ends.iter().map(|end| format!("*.{end}")).collect();
    let text = filter.text();
    match (filter, text.as_str()) {
        (Value::Variant(0, _), "Image") | (_, "image/*") => all(&images),
        (Value::Variant(0, _), "Video") | (_, "video/*") => all(&videos),
        (Value::Variant(0, _), "Audio") | (_, "audio/*") => all(&sounds),
        (Value::Variant(1, _), "image/jpeg") => all(&["jpg", "jpeg"]),
        (Value::Variant(1, _), "text/plain") => all(&["txt"]),
        (Value::Variant(1, _), kind) => {
            // `image/svg+xml` is `svg`.
            let end = kind
                .rsplit('/')
                .next()
                .unwrap_or(kind)
                .split('+')
                .next()
                .unwrap_or(kind);
            let is_plain = end.chars().all(|c| c.is_ascii_alphanumeric()) && end.len() < 6;
            if is_plain {
                vec![format!("*.{end}")]
            } else {
                Vec::new()
            }
        }
        (_, end) => {
            let end: String = end
                .trim_start_matches('.')
                .chars()
                .filter(|c| c.is_alphanumeric())
                .collect();
            if end.is_empty() {
                Vec::new()
            } else {
                vec![format!("*.{end}")]
            }
        }
    }
}

/// Files that someone has chosen, one path per line, for `view_file_picker_closed`
pub fn chosen_files(paths: &str) -> Vec<Value> {
    let files = paths.lines().filter_map(|path| {
        let file = std::fs::File::open(path).ok()?;
        let modified = file.metadata().ok().and_then(|m| m.modified().ok());
        let modified = modified
            .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as i64);
        let name = Path::new(path).file_name()?.to_string_lossy().into_owned();
        let file = Value::Variant(0, Box::new(OwnedFd::from(file).into()));
        Some(record! { name: name, file_or_contents: file, last_modified: modified })
    });
    files.collect()
}

pub fn downloads_folder() -> PathBuf {
    let usual = || byo_kit::folders::home().join("Downloads");
    std::env::var_os("XDG_DOWNLOAD_DIR").map_or_else(usual, PathBuf::from)
}

/// Whatever we don't do needs an answer, too, as something waits for that.
pub fn refusal(view: u64, name: &str, value: &Value) -> Option<(&'static str, Value)> {
    let answer = value.get("answer_id").id();
    Some(match name {
        // Nobody sees them any more.
        "view_request_before_unload" => (
            "view_answer",
            record! { view_id: view, answer_id: answer, answer: true },
        ),
        "view_request_external_url_confirmation"
        | "view_request_paste_confirmation"
        | "view_request_security_key_prompt" => (
            "view_answer",
            record! { view_id: view, answer_id: answer, answer: false },
        ),
        "view_request_permission" => (
            "view_answer_permission_request",
            record! { view_id: view, answer_id: answer, outcome: "Dismissed" },
        ),
        "view_request_passkey_choice" => (
            "view_answer_passkey_choice",
            record! { view_id: view, answer_id: answer },
        ),
        "view_request_pin" => (
            "view_answer_pin",
            record! { view_id: view, answer_id: answer },
        ),
        "view_request_authentication" => (
            "view_authentication_closed",
            record! { view_id: view, request_id: value.get("request_id").id() },
        ),
        _ => return None,
    })
}

/// The same for what isn't about a page
pub fn app_refusal(name: &str, value: &Value) -> Option<(&'static str, Value)> {
    let request = value.get("request_id").id();
    Some(match name {
        "window_request" => {
            let id = value.get("request").get("id").id();
            (
                "window_request_done",
                record! { request_id: id, error: Some("Not supported") },
            )
        }
        "geolocation_request_position" => {
            let error = record! { type: "PositionUnavailable" };
            (
                "geolocation_error",
                record! { id: value.get("id").id(), error: error },
            )
        }
        "extension_history_search" => (
            "extension_history_search_done",
            record! { search_id: value.get("search").get("id").id() },
        ),
        "extension_install_prompt" => (
            "answer_extension_install",
            record! { request_id: value.get("prompt").get("request_id").id(), accepted: false },
        ),
        "extension_permission_prompt" => (
            "answer_extension_permission_prompt",
            record! { request_id: value.get("prompt").get("request_id").id(), accepted: false },
        ),
        "translator_detect_language" => (
            "translator_language_detected",
            record! { request_id: request },
        ),
        "spell_checker_check" => ("spell_checker_checked", record! { request_id: request }),
        "spell_checker_guesses" => ("spell_checker_guessed", record! { request_id: request }),
        "spell_checker_suggest" => ("spell_checker_suggested", record! { request_id: request }),
        "spell_checker_find_text_replacement" => (
            "spell_checker_found_text_replacement",
            record! { request_id: request },
        ),
        _ => return None,
    })
}

/// The props of a `media-player` for what plays in a page, without the picture
pub fn player(state: &Value, app: &str, app_id: &str) -> Vec<Prop> {
    let status = match state.get("playback_state").text().as_str() {
        "playing" => "playing",
        "paused" => "paused",
        _ => "stopped",
    };
    let actions = state.get("supported_actions").list().iter();
    let can = actions.filter_map(|a| match a.text().as_str() {
        "play" => Some("play"),
        "pause" => Some("pause"),
        "nexttrack" => Some("next"),
        "previoustrack" => Some("previous"),
        "seekto" => Some("seek"),
        _ => None,
    });
    let can: Vec<&str> = can.chain(["raise"]).collect();
    let mut props = vec![
        val("app", app),
        val("app-id", app_id),
        val("status", status),
        val("can", can.join(" ")),
    ];
    for name in ["title", "artist", "album"] {
        let text = state.get(name).text();
        props.extend((!text.is_empty()).then(|| val(name, text)));
    }
    let position = state.get("position");
    if position.exists() {
        let ms = |name: &str| format!("{:.0}", position.get(name).number() * 1000.0);
        props.extend([
            val("duration", ms("duration")),
            val("position", ms("position")),
        ]);
        props.push(val(
            "rate",
            position.get("playback_rate").number().to_string(),
        ));
    }
    props
}

/// What the engine calls an event of a `media-player`
pub fn media_action(event: &str) -> Option<&str> {
    Some(match event {
        "play" | "pause" | "stop" => event,
        "play-pause" => "play",
        "next" => "nexttrack",
        "previous" => "previoustrack",
        "seek" => "seekto",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::Writer;

    #[test]
    fn everything_gets_an_answer() {
        let schema = crate::hub::schema();
        let check = |answer: Option<(&'static str, Value)>| {
            let (name, values) = answer.unwrap();
            let message = schema.server.message(name).expect(name);
            Writer::message(&schema, &schema.server, message, &values).unwrap();
        };
        let asked = schema.client.messages.iter().filter(|m| {
            let mut fields = m.fields.iter();
            m.name.starts_with("view_request_") && fields.any(|(name, _)| name == "answer_id")
        });
        for message in asked {
            check(refusal(1, &message.name, &record! {}));
        }
        for name in [
            "window_request",
            "geolocation_request_position",
            "extension_history_search",
            "extension_install_prompt",
            "extension_permission_prompt",
            "translator_detect_language",
            "spell_checker_check",
            "spell_checker_guesses",
            "spell_checker_suggest",
            "spell_checker_find_text_replacement",
        ] {
            assert!(schema.client.message(name).is_some(), "{name}");
            check(app_refusal(name, &record! {}));
        }
        assert!(refusal(1, "view_close", &record! {}).is_none());
    }

    #[test]
    fn kinds_of_files() {
        let kinds = vec![
            Value::Variant(0, Box::new(Value::Choice("Audio".into(), 0))),
            Value::Variant(1, Box::new(record! { value: "image/svg+xml" })),
            Value::Variant(2, Box::new(record! { value: ".t;x t" })),
        ];
        let value = record! { accepted_file_types: record! { filters: kinds } };
        let filters = filters(&value).unwrap();
        assert!(filters.starts_with("Supported files:*.mp3 "), "{filters}");
        assert!(filters.ends_with("*.svg *.txt;All files:*"), "{filters}");
        assert_eq!(super::filters(&record! {}), None);
    }
}
