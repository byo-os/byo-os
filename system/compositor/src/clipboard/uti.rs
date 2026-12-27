//! What macOS calls kinds of data, and what it wants to be different about them.

use byo::mime::TEXT;

pub const PNG: &str = "public.png";
pub const TIFF: &str = "public.tiff";
pub const FILE: &str = "public.file-url";

/// Its names, and those of ours that they are offered as
const KINDS: [(&str, &str); 7] = [
    (FILE, "text/uri-list"),
    ("public.html", "text/html"),
    ("public.rtf", "text/rtf"),
    ("public.utf8-plain-text", TEXT),
    (PNG, "image/png"),
    // Many programs have nothing else. It is made into the other one.
    (TIFF, "image/png"),
    ("public.jpeg", "image/jpeg"),
];

/// The types that there are, by our names where they have one. The others say more about them, such as that nobody
/// should keep them.
pub fn to_mime(names: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    for name in names {
        let known = KINDS.iter().find(|(uti, _)| *uti == name);
        let name = known.map_or(name, |(_, kind)| (*kind).to_owned());
        if !all.contains(&name) {
            all.push(name);
        }
    }
    all
}

pub fn of_mime(kind: &str) -> Option<&'static str> {
    let known = KINDS.iter().find(|(_, mime)| *mime == kind);
    known.map(|(uti, _)| *uti)
}

/// Programs there think that HTML is Latin-1 unless it says something else.
pub fn with_charset(html: &str) -> String {
    let start: String = html.chars().take(2000).collect();
    match start.to_lowercase().contains("charset") {
        true => html.to_owned(),
        false => format!("<meta charset=\"utf-8\">{html}"),
    }
}

/// The addresses in a `text/uri-list` that programs elsewhere understand. Those of our own sources, such as
/// archives, aren't among them.
pub fn links(list: &str) -> Vec<&str> {
    let is_link = |line: &&str| {
        let starts = ["file://", "http://", "https://"];
        starts.iter().any(|s| line.starts_with(s))
    };
    list.lines().map(str::trim).filter(is_link).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_both() {
        let names = [
            "public.tiff",
            "public.png",
            "NSStringPboardType",
            "public.utf8-plain-text",
        ];
        let all = to_mime(names.map(str::to_owned));
        assert_eq!(all, ["image/png", "NSStringPboardType", TEXT]);
        assert_eq!(of_mime("image/png"), Some(PNG));
        assert_eq!(of_mime(TEXT), Some("public.utf8-plain-text"));
        assert_eq!(of_mime("video/mp4"), None);
    }

    #[test]
    fn html_says_what_it_is() {
        assert_eq!(with_charset("<b>ü"), "<meta charset=\"utf-8\"><b>ü");
        let own = "<META CharSet=utf-8>ü";
        assert_eq!(with_charset(own), own);
    }

    #[test]
    fn only_links_that_others_know() {
        let list = "# c\r\nfile:///a%20b\r\narchive:/x.zip/y\r\nhttps://x.org\r\n";
        assert_eq!(links(list), ["file:///a%20b", "https://x.org"]);
    }
}
