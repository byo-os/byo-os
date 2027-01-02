//! A page as HTML, which the engine of the browser shows in a `web-view`, so that it can be selected and searched as any
//! other. Without an engine, `draw` shows the same pieces.
//!
//! All of it is written here. What others have written, such as manual pages, only ever becomes text, and the page can't
//! load or run anything.

use std::collections::BTreeMap;
use std::fmt::Write;
use std::ops::Range;

use byo::Prop;
use byo_kit::markdown::{BOLD, CODE, ITALIC, Rich, STRIKE};
use byo_kit::props::{get, has};
use byo_kit::uri;

use crate::content::{Kind, Piece};
use crate::draw::{COLUMN, COLUMNS, ROWS};
use crate::{App, Document};

/// The engine doesn't know where such links go, so it tells `byo-webview`, and that tells us.
const LINK: &str = "byo-link:";

/// The colors that a page uses, and what they are until the desktop has said it
const COLORS: [(&str, &str); 10] = [
    ("surface", "#ffffff"),
    ("field", "#ffffff"),
    ("fg", "#18181b"),
    ("on-field", "#18181b"),
    ("fg-muted", "#71717a"),
    ("accent", "#2563eb"),
    ("line", "#d4d4d8"),
    ("line-faint", "#e4e4e7"),
    ("control", "#f4f4f5"),
    ("raised", "#ffffff"),
];

const STYLE: &str = "\
body{margin:0;background:var(--back);color:var(--text);font:14px/1.45 system-ui,sans-serif;overflow-wrap:anywhere}\
main{max-width:48rem;margin:0 auto;padding:8px 32px 40px}\
h1{font-size:24px;line-height:1.3;font-weight:600;margin:0}\
h2{font-size:18px;line-height:1.4;font-weight:600;margin:0}\
h3{font-size:16px;line-height:1.5;font-weight:600;margin:0}\
p,blockquote,pre{margin:0}\
.note{color:var(--fg-muted)}\
.part{padding-top:12px}.part.head{padding-top:24px}.part.tight{padding-top:4px}\
blockquote{padding-inline-start:12px;border-inline-start:2px solid var(--accent)}\
.item{display:flex}.item>span{flex:none;width:24px;color:var(--fg-muted);user-select:none}.item>p{flex:1;min-width:0}\
pre,code{font-family:ui-monospace,monospace;font-size:12px}\
pre{white-space:pre-wrap;padding:8px 12px;border-radius:8px;background:color-mix(in srgb,var(--control) 50%,transparent)}\
p{white-space:pre-line}\
a{color:var(--accent);text-decoration:none}a:hover{text-decoration:underline}\
hr{border:0;height:1px;margin:0;background:var(--line)}\
table{width:100%;border-collapse:separate;border-spacing:0;table-layout:fixed;border:1px solid var(--line-faint);\
border-radius:8px;background:var(--raised);overflow:clip}\
th,td{padding:6px 12px;text-align:start;vertical-align:top}\
th{font-weight:600;background:color-mix(in srgb,var(--control) 50%,transparent)}\
td{border-top:1px solid var(--line-faint)}";

/// How the desktop looks, as far as a page shows it
#[derive(Debug, Default)]
pub struct Paint {
    colors: BTreeMap<&'static str, String>,
    is_dark: bool,
    /// The theme has pages look like fields.
    is_field: bool,
}

fn is_color(text: &str) -> bool {
    let digits = text.strip_prefix('#').unwrap_or_default();
    matches!(digits.len(), 6 | 8) && digits.bytes().all(|b| b.is_ascii_hexdigit())
}

impl Paint {
    /// From a `theme` or `skin`. Returns whether it is different now.
    pub fn learn(&mut self, kind: &str, props: &[Prop]) -> bool {
        if kind == "skin" {
            let is_field = get(props, "class")
                .unwrap_or_default()
                .split(' ')
                .any(|class| class == "bg-field");
            let is_it = get(props, "name") == Some("document");
            return is_it && std::mem::replace(&mut self.is_field, is_field) != is_field;
        }
        if !has(props, "current") {
            return false;
        }
        let color = |name| get(props, name).filter(|c| is_color(c)).map(str::to_owned);
        let colors = COLORS
            .iter()
            .filter_map(|(name, _)| Some((*name, color(name)?)))
            .collect();
        let is_dark = get(props, "color-scheme") == Some("dark");
        let is_same = (&self.colors, self.is_dark) == (&colors, is_dark);
        (self.colors, self.is_dark) = (colors, is_dark);
        !is_same
    }

    fn write(&self) -> String {
        let scheme = if self.is_dark { "dark" } else { "light" };
        let mut css = format!(":root{{color-scheme:{scheme}");
        for (name, usual) in COLORS {
            let color = self.colors.get(name).map_or(usual, |c| c);
            let _ = write!(css, ";--{name}:{color}");
        }
        let (back, text) = match self.is_field {
            true => ("field", "on-field"),
            false => ("surface", "fg"),
        };
        let _ = write!(css, ";--back:var(--{back});--text:var(--{text})}}");
        css
    }
}

fn escape(text: &str, html: &mut String) {
    for c in text.chars() {
        match c {
            '&' => html.push_str("&amp;"),
            '<' => html.push_str("&lt;"),
            '>' => html.push_str("&gt;"),
            '"' => html.push_str("&quot;"),
            '\0' => {}
            c => html.push(c),
        }
    }
}

/// A text with its styles and links, which can begin and end anywhere
fn rich(app: &App, rich: &Rich, html: &mut String) {
    let letters: Vec<char> = rich.text.chars().collect();
    let links = rich.links.iter();
    let links: Vec<_> = links.filter(|(_, address)| app.can_open(address)).collect();
    let ranges = rich.spans.iter().map(|(range, _)| range);
    let ranges = ranges.chain(links.iter().map(|(range, _)| range));
    let mut ends: Vec<usize> = ranges.flat_map(|r| [r.start, r.end]).collect();
    ends.extend([0, letters.len()]);
    ends.retain(|end| *end <= letters.len());
    ends.sort_unstable();
    ends.dedup();
    let covers = |range: &Range<usize>, at: usize| range.contains(&at);
    let mut open: Option<usize> = None;
    for pair in ends.windows(2) {
        let (start, end) = (pair[0], pair[1]);
        let link = links.iter().position(|(range, _)| covers(range, start));
        if link != open {
            if open.is_some() {
                html.push_str("</a>");
            }
            if let Some(link) = link {
                let address = uri::encode_part(&links[link].1);
                let _ = write!(html, "<a href=\"{LINK}{address}\">");
            }
            open = link;
        }
        let spans = rich.spans.iter().filter(|(range, _)| covers(range, start));
        let style = spans.fold(0, |all, (_, style)| all | style);
        let tags = [(BOLD, "b"), (ITALIC, "i"), (STRIKE, "s"), (CODE, "code")];
        let tags = tags.iter().filter(|(one, _)| one & style != 0);
        let tags: Vec<&str> = tags.map(|(_, tag)| *tag).collect();
        for tag in &tags {
            let _ = write!(html, "<{tag}>");
        }
        escape(&letters[start..end].iter().collect::<String>(), html);
        for tag in tags.iter().rev() {
            let _ = write!(html, "</{tag}>");
        }
    }
    if open.is_some() {
        html.push_str("</a>");
    }
}

/// What a piece is called in the page, to scroll there
pub fn id(index: usize) -> String {
    format!("piece-{index}")
}

fn piece(app: &App, index: usize, piece: &Piece, html: &mut String) {
    let space = match (&piece.kind, piece.is_tight) {
        (_, true) => " tight",
        (Kind::Heading(..), _) => " head",
        _ => "",
    };
    let _ = write!(html, "<div id=\"{}\" class=\"part{space}\"", id(index));
    let left = piece.indent.min(COLUMNS) * COLUMN;
    if left > 0 {
        let _ = write!(html, " style=\"padding-inline-start:{left}px\"");
    }
    html.push('>');
    let mut within = |before: &str, text: &Rich, after: &str| {
        html.push_str(before);
        rich(app, text, html);
        html.push_str(after);
    };
    match &piece.kind {
        Kind::Text(text) => within("<p dir=\"auto\">", text, "</p>"),
        Kind::Heading(0..=2, text) => within("<h2 dir=\"auto\">", text, "</h2>"),
        Kind::Heading(_, text) => within("<h3 dir=\"auto\">", text, "</h3>"),
        Kind::Quote(text) => within("<blockquote dir=\"auto\">", text, "</blockquote>"),
        Kind::Fixed(text) => within("<pre dir=\"ltr\">", text, "</pre>"),
        Kind::Item(sign, text) => {
            html.push_str("<div class=\"item\"><span>");
            escape(sign, html);
            html.push_str("</span><p dir=\"auto\">");
            rich(app, text, html);
            html.push_str("</p></div>");
        }
        Kind::Table(rows) => {
            html.push_str("<table>");
            for (i, row) in rows.iter().take(ROWS).enumerate() {
                let cell = if i == 0 { "th" } else { "td" };
                html.push_str("<tr>");
                for text in row {
                    let _ = write!(html, "<{cell} dir=\"auto\">");
                    rich(app, text, html);
                    let _ = write!(html, "</{cell}>");
                }
                html.push_str("</tr>");
            }
            html.push_str("</table>");
        }
        Kind::Rule => html.push_str("<hr>"),
    }
    html.push_str("</div>\n");
}

pub fn write(app: &App, document: &Document) -> String {
    let mut html = String::from(
        "<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\">\
         <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'\"><title>",
    );
    escape(&document.title, &mut html);
    let _ = write!(
        html,
        "</title><style>{}{STYLE}</style></head>\n<body><main>\n<h1 dir=\"auto\">",
        app.paint.write()
    );
    escape(&document.title, &mut html);
    html.push_str("</h1>\n");
    if !document.note.is_empty() {
        html.push_str("<p class=\"note\" dir=\"auto\">");
        escape(&document.note, &mut html);
        html.push_str("</p>\n");
    }
    for (i, one) in document.pieces.iter().enumerate() {
        piece(app, i, one, &mut html);
    }
    html.push_str("</main></body></html>\n");
    html
}
