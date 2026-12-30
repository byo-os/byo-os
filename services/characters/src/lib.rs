//! Unicode data, search and requests shared by the daemon and embedded hosts.
pub mod categories;
pub mod data;
pub mod details;
pub mod embedded;
pub mod search;
pub mod used;
pub mod view;

use byo::Prop;
use byo_kit::{out::val, props::get};
use data::from_codes;

/// What a message or request is about: `text`, or `code` for what can't be written
pub fn text_of(props: &[Prop]) -> Option<String> {
    let text = get(props, "text").filter(|t| !t.is_empty());
    text.map(str::to_owned)
        .or_else(|| from_codes(get(props, "code")?))
}

pub fn request(kind: &str, props: &[Prop], used: &used::Used) -> Vec<Prop> {
    match kind {
        "categories" => {
            let all = categories::all();
            let lines = |of: fn(&categories::Category) -> &str| {
                all.iter().map(of).collect::<Vec<_>>().join("\n")
            };
            vec![
                val("ids", lines(|c| &c.id)),
                val("labels", lines(|c| &c.label)),
                val("groups", lines(|c| c.group)),
                val("glyphs", lines(|c| &c.glyph)),
            ]
        }
        "character" => {
            let text = text_of(props).unwrap_or_default();
            let code = get(props, "code").filter(|_| text.is_empty());
            let code = code.and_then(|c| u32::from_str_radix(c, 16).ok());
            let details = details::details(&text, code, used);
            details.unwrap_or_else(|| vec![val("error", "not-found")])
        }
        _ => vec![val("error", "unhandled")],
    }
}
