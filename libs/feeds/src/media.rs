//! What kind of file something is

/// What the feed says, or else what the end of the address does
pub fn mime(said: &str, url: &str) -> String {
    let said = said
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    let is_useful = said.contains('/')
        && !matches!(
            said.as_str(),
            "application/octet-stream" | "binary/octet-stream"
        );
    if is_useful {
        return match said.as_str() {
            "audio/mp3" | "audio/x-mp3" | "audio/mpeg3" => "audio/mpeg".into(),
            "audio/x-m4a" | "audio/m4a" => "audio/mp4".into(),
            _ => said,
        };
    }
    let path = url.split(['?', '#']).next().unwrap_or_default();
    let end = path
        .rsplit('/')
        .next()
        .and_then(|name| name.rsplit_once('.'));
    let end = end.map(|(_, end)| end.to_ascii_lowercase());
    let known = match end.as_deref() {
        Some("mp3") => "audio/mpeg",
        Some("m4a" | "m4b" | "aac") => "audio/mp4",
        Some("ogg" | "oga" | "opus") => "audio/ogg",
        Some("flac") => "audio/flac",
        Some("wav") => "audio/wav",
        Some("mp4" | "m4v") => "video/mp4",
        Some("webm") => "video/webm",
        Some("mov") => "video/quicktime",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("png") => "image/png",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("pdf") => "application/pdf",
        Some("epub") => "application/epub+zip",
        Some("vtt") => "text/vtt",
        Some("srt") => "application/x-subrip",
        Some("json") => "application/json",
        _ => "",
    };
    if known.is_empty() {
        said
    } else {
        known.to_owned()
    }
}
