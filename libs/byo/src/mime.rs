//! Kinds of data, as MIME types.
//!
//! Many have several names, and programs often only know one of them. These functions find
//! what someone wants among what there is, whatever it is called.

/// Text in the kind that everyone understands.
pub const TEXT: &str = "text/plain;charset=utf-8";

/// Pixels as they are in memory. They are described like those of a `buffer`.
pub const PIXELS: &str = "image/vnd.byo.pixels";

/// Names for the same thing. The first one is the right one.
const SAME: &[&[&str]] = &[
    &[TEXT, "UTF8_STRING", "text/plain", "TEXT", "STRING"],
    &[
        "text/rtf",
        "application/rtf",
        "application/x-rtf",
        "text/richtext",
    ],
    &["text/csv", "text/comma-separated-values", "application/csv"],
    &["text/markdown", "text/x-markdown"],
    &["application/json", "text/json"],
    &["application/xml", "text/xml"],
    &["application/pdf", "application/x-pdf"],
    &["image/jpeg", "image/jpg", "image/pjpeg"],
    &["image/png", "image/x-png"],
    &["image/svg+xml", "image/svg", "image/svg-xml"],
    &[
        "image/bmp",
        "image/x-bmp",
        "image/x-ms-bmp",
        "image/x-MS-bmp",
        "image/x-win-bitmap",
    ],
    &[
        "image/vnd.microsoft.icon",
        "image/x-icon",
        "image/ico",
        "image/icon",
    ],
    &["image/tiff", "image/tif", "image/x-tiff"],
    &["image/avif", "image/x-avif"],
    &["image/x-exr", "image/aces"],
    &["image/vnd.radiance", "image/x-hdr"],
    &[
        "image/vnd.adobe.photoshop",
        "image/x-psd",
        "application/x-photoshop",
    ],
    &[
        "audio/wav",
        "audio/x-wav",
        "audio/wave",
        "audio/vnd.wave",
        "audio/x-pn-wav",
    ],
    &["audio/flac", "audio/x-flac"],
    &["audio/mpeg", "audio/mp3", "audio/x-mp3", "audio/x-mpeg"],
    &["audio/mp4", "audio/x-m4a", "audio/m4a"],
    &["audio/aac", "audio/x-aac", "audio/aacp"],
    &["audio/ogg", "audio/x-vorbis+ogg", "audio/x-opus+ogg"],
    &["audio/aiff", "audio/x-aiff"],
    &["audio/midi", "audio/x-midi", "audio/mid"],
    &["video/matroska", "video/x-matroska"],
    &["video/mp4", "video/x-m4v"],
    &["video/quicktime", "video/x-quicktime"],
    &[
        "video/vnd.avi",
        "video/x-msvideo",
        "video/avi",
        "video/msvideo",
    ],
    &["video/mp2t", "video/mpeg-ts"],
    &["model/gltf-binary", "application/gltf-binary"],
    &[
        "model/stl",
        "application/sla",
        "application/vnd.ms-pki.stl",
        "model/x.stl-binary",
        "model/x.stl-ascii",
    ],
    &[
        "model/3mf",
        "application/vnd.ms-package.3dmanufacturing-3dmodel+xml",
    ],
    &["model/vnd.usdz+zip", "model/vnd.pixar.usd", "model/usd"],
    &["model/vnd.collada+xml", "application/collada+xml"],
    &["model/step", "application/step", "application/x-step"],
    &["font/ttf", "application/x-font-ttf", "application/font-ttf"],
    &[
        "font/otf",
        "application/x-font-otf",
        "application/font-otf",
        "application/vnd.ms-opentype",
    ],
    &[
        "font/woff",
        "application/font-woff",
        "application/x-font-woff",
    ],
    &["font/woff2", "application/font-woff2"],
    &["application/x-color", "x-application/color"],
];

/// Without parameters that don't make it another kind.
fn plain(kind: &str) -> &str {
    let (name, params) = kind.split_once(';').unwrap_or((kind, ""));
    let is_charset = |p: &str| {
        let (key, value) = p.split_once('=').unwrap_or((p, ""));
        let value = value.trim().trim_matches('"');
        key.trim().eq_ignore_ascii_case("charset")
            && !["utf-8", "utf8", "us-ascii"]
                .iter()
                .any(|c| value.eq_ignore_ascii_case(c))
    };
    match params.split(';').any(is_charset) {
        true => kind,
        false => name.trim(),
    }
}

/// All names of a kind, the right one first. It is empty if there is only this one.
pub fn names(kind: &str) -> &'static [&'static str] {
    let kind = plain(kind);
    let has = |names: &&&[&str]| names.iter().any(|n| plain(n).eq_ignore_ascii_case(kind));
    SAME.iter().find(has).copied().unwrap_or_default()
}

pub fn is_same(a: &str, b: &str) -> bool {
    if plain(a).eq_ignore_ascii_case(plain(b)) {
        return true;
    }
    let names = names(a);
    names
        .iter()
        .any(|n| plain(n).eq_ignore_ascii_case(plain(b)))
}

pub fn is_text(kind: &str) -> bool {
    is_same(kind, TEXT)
}

/// What to use of what is `offered`. `wanted` can be several, separated by commas and the
/// best one first, and with `*` as in `image/*`.
///
/// ```
/// use byo::mime::choose;
///
/// let offered = ["text/html", "image/x-png", "image/bmp"];
/// assert_eq!(choose(&offered, "image/png"), Some("image/x-png"));
/// assert_eq!(choose(&offered, "image/webp, image/*"), Some("image/x-png"));
/// assert_eq!(choose(&offered, "video/*"), None);
/// ```
pub fn choose<'a, S: AsRef<str>>(offered: &'a [S], wanted: &str) -> Option<&'a str> {
    let offered = || offered.iter().map(AsRef::as_ref);
    wanted.split(',').map(str::trim).find_map(|wanted| {
        if let Some(start) = plain(wanted).strip_suffix('*') {
            return offered().find(|o| {
                let start_of_it = o.get(..start.len());
                // What isn't a MIME type is only there for the program itself.
                (o.contains('/') || is_text(o))
                    && (matches!(start, "" | "*/")
                        || start_of_it.is_some_and(|s| s.eq_ignore_ascii_case(start)))
            });
        }
        if let Some(exact) = offered().find(|o| *o == wanted) {
            return Some(exact);
        }
        let rank = |o: &&str| names(o).iter().position(|n| n == o).unwrap_or(usize::MAX);
        offered().filter(|o| is_same(o, wanted)).min_by_key(rank)
    })
}

/// Everything that is offered by all of its names.
pub fn with_names<S: AsRef<str>>(offered: &[S]) -> Vec<String> {
    let mut all: Vec<String> = offered.iter().map(|o| o.as_ref().to_owned()).collect();
    for kind in offered {
        for name in names(kind.as_ref()) {
            if !all.iter().any(|k| k == name) {
                all.push((*name).to_owned());
            }
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn several_names() {
        assert!(is_same("audio/x-wav", "audio/vnd.wave"));
        assert!(is_same("text/plain", "UTF8_STRING"));
        assert!(is_same("video/webm;codecs=vp9", "VIDEO/WebM"));
        assert!(is_same("application/sla", "model/stl"));
        assert!(!is_same("image/png", "image/webp"));
        assert!(!is_same("text/plain;charset=utf-16", "text/plain"));
        assert!(!is_same("text/html", "text/plain"));
        let mut all: Vec<_> = SAME.iter().flat_map(|n| *n).map(|n| n.to_owned()).collect();
        let count = all.len();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), count, "each is only there once");
    }

    #[test]
    fn the_best_of_what_there_is() {
        let texts = [
            "STRING",
            "text/plain;charset=utf-16",
            "UTF8_STRING",
            "text/html",
        ];
        assert_eq!(choose(&texts, TEXT), Some("UTF8_STRING"));
        assert_eq!(choose(&texts, "STRING"), Some("STRING"));
        assert_eq!(
            choose(&texts, "image/png,text/html,text/plain"),
            Some("text/html")
        );
        let all = [
            "chromium/x-web-custom-data",
            "TIMESTAMP",
            "model/gltf-binary",
        ];
        assert_eq!(choose(&all[1..], "*/*"), Some("model/gltf-binary"));
        assert_eq!(choose(&all, "model/*;q=0.5"), Some("model/gltf-binary"));
        assert_eq!(choose(&all, "ä/*, "), None);
        assert_eq!(choose::<&str>(&[], "*/*"), None);
    }

    #[test]
    fn all_names_are_offered() {
        let all = with_names(&["audio/x-flac", "x/y"]);
        assert_eq!(all, ["audio/x-flac", "x/y", "audio/flac"]);
        assert!(with_names(&["text/plain"]).contains(&"UTF8_STRING".to_owned()));
    }
}
