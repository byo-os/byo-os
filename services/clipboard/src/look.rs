//! What one of them looks like, in the list and next to it. The panel and the app use the same.

use byo::Prop;
use byo_kit::formats;
use byo_kit::out::{clean, val};
use byo_kit::page::{Page, Part};
use byo_kit::{tr, trn};

use crate::row::{Kind, Row};

/// More of a text than this isn't shown. Nobody reads that much there.
pub const MOST_TEXT: usize = 5000;

/// How many files are listed
const MOST_FILES: usize = 100;

/// How long the longer side of a picture is at most, in pixels
pub const PICTURE: u32 = 640;

pub const ROW: u32 = 44;

/// What is in one, as far as it can be seen
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Content {
    /// The text, or one path per line for files
    pub text: String,
    /// There is more of it.
    pub is_cut: bool,
    /// In pixels, for pictures
    pub width: u32,
    pub height: u32,
}

/// A `list-item` in a list with a height of [`ROW`]
pub fn item(id: &str, index: usize, row: &Row, now: i64) -> Part {
    Part::new("list-item", id, |id, page| {
        let class = "w-full h-full flex-row items-center px-2 gap-2.5";
        let props = [val("index", index.to_string()), val("class", class)];
        page.put_with("list-item", id, &props, |page| {
            sign(&format!("{id}-sign"), row, page);
            page.view(&format!("{id}-text"), "flex-1 min-w-0 flex-col", |page| {
                let class = "text-sm text-fg truncate w-full";
                page.text(&format!("{id}-title"), &row.title, class);
                let class = "text-xs text-fg-muted truncate w-full";
                page.text(&format!("{id}-note"), &note(row, now), class);
            });
            if row.is_pinned {
                let props = [
                    val("name", "sf:pin.fill fd:view-pin"),
                    val("size", "14"),
                    val("class", "shrink-0 opacity-70"),
                ];
                page.put("icon", &format!("{id}-pin"), &props);
            }
        });
    })
}

fn sign(id: &str, row: &Row, page: &mut Page) {
    if row.kind == Kind::Color {
        let props = [
            val(
                "class",
                "w-5 h-5 shrink-0 rounded-check border border-line-strong",
            ),
            val("background-color", &*row.title),
        ];
        return page.put("view", id, &props);
    }
    let props = [
        val("name", row.kind.icon()),
        val("size", "20"),
        val("class", "shrink-0"),
    ];
    page.put("icon", id, &props);
}

fn note(row: &Row, now: i64) -> String {
    let time = row.ago(now);
    match row.app.as_str() {
        "" => time,
        app => format!("{app} · {time}"),
    }
}

/// How large a picture is shown, which is never larger than it is
fn fit(content: &Content, space: (f64, f64)) -> (f64, f64) {
    let sides = [content.width, content.height].map(|s| f64::from(s.max(1)));
    let scale = (space.0 / sides[0]).min(space.1 / sides[1]).clamp(0.0, 1.0);
    ((sides[0] * scale).max(1.0), (sides[1] * scale).max(1.0))
}

/// What is in it, and where it is from. `start` is what all IDs start with, and `picture` the prop with the
/// image, if there is one. It gets as large as fits into `space`. What scrolls goes over the padding `around` it,
/// such as `6` for `px-6`, so that its bar is at the edge.
pub fn preview(
    start: &str,
    row: &Row,
    content: &Content,
    picture: Option<Prop>,
    space: (f64, f64),
    around: &str,
    now: i64,
) -> Vec<Part> {
    let id = |name: &str| format!("{start}-{name}");
    let outside = format!("flex-1 min-h-0 -mx-{around}");
    let what = match row.kind {
        Kind::Picture => Part::new("view", id("picture"), |id, page| {
            let (width, height) = fit(content, space);
            let mut props = vec![
                val("class", "shrink-0"),
                val("width", format!("{width:.0}")),
                val("height", format!("{height:.0}")),
            ];
            props.extend(picture);
            page.view(
                id,
                "w-full flex-1 min-h-0 flex-col items-center justify-center",
                |page| {
                    page.put("view", &format!("{id}-in"), &props);
                },
            );
        }),
        Kind::Color => Part::new("view", id("color"), |id, page| {
            let props = [
                val(
                    "class",
                    "w-full flex-1 min-h-0 rounded-card border border-line",
                ),
                val("background-color", &*row.title),
            ];
            page.put("view", id, &props);
        }),
        Kind::Files => Part::new("scroll-view", id("files-scroll"), |_, page| {
            let id = id("files");
            let class = format!("flex-col gap-1.5 px-{around}");
            page.scroll(&id, &outside, &class, |page| {
                let count = content.text.lines().count();
                for (i, path) in content.text.lines().take(MOST_FILES).enumerate() {
                    file(&format!("{id}-{i}"), path, page);
                }
                if count > MOST_FILES {
                    // Translators: Files that were copied
                    let more = trn!("{count} more", "{count} more", count - MOST_FILES);
                    page.text(&format!("{id}-more"), &more, "text-xs text-fg-muted");
                }
            });
        }),
        Kind::Text | Kind::Link => Part::new("scroll-view", id("text-scroll"), |_, page| {
            let id = id("text");
            let class = format!("flex-col px-{around}");
            page.scroll(&id, &outside, &class, |page| {
                let mut text = clean(&content.text.replace('\t', "    "), MOST_TEXT);
                if content.is_cut {
                    text.push('…');
                }
                let props = [
                    val("content", text),
                    val("class", "w-full text-sm text-fg break-words"),
                ];
                page.put("text", &format!("{id}-in"), &props);
            });
        }),
    };
    let about = Part::new("view", id("about"), |id, page| {
        let class = "w-full shrink-0 flex-row items-center gap-2 pt-2 border-t border-line-faint";
        page.view(id, class, |page| {
            if !row.icon.is_empty() {
                let props = [
                    val("name", format!("app:{}", row.icon)),
                    val("size", "24"),
                    val("class", "shrink-0"),
                ];
                page.put("icon", &format!("{id}-app"), &props);
            }
            page.view(&format!("{id}-lines"), "flex-1 min-w-0 flex-col", |page| {
                let from = match row.app.as_str() {
                    "" => tr!("Unknown app"),
                    app => app,
                };
                let class = "text-xs font-medium text-fg truncate w-full";
                page.text(&format!("{id}-from"), from, class);
                let class = "text-xs text-fg-muted truncate w-full";
                page.text(&format!("{id}-more"), &details(row, content, now), class);
            });
        });
    });
    vec![what, about]
}

fn file(id: &str, path: &str, page: &mut Page) {
    page.view(id, "w-full flex-row items-center gap-2 shrink-0", |page| {
        let icon = [
            val("path", path),
            val("size", "20"),
            val("class", "shrink-0"),
        ];
        page.put("file-icon", &format!("{id}-icon"), &icon);
        page.view(&format!("{id}-lines"), "flex-1 min-w-0 flex-col", |page| {
            let (folder, name) = path
                .trim_end_matches('/')
                .rsplit_once('/')
                .unwrap_or(("", path));
            page.text(
                &format!("{id}-name"),
                name,
                "text-sm text-fg truncate w-full",
            );
            let class = "text-xs text-fg-muted truncate w-full";
            page.text(&format!("{id}-folder"), folder, class);
        });
    });
}

fn details(row: &Row, content: &Content, now: i64) -> String {
    let mut parts = vec![row.ago(now)];
    match row.kind {
        Kind::Picture if content.width > 0 => {
            parts.push(format!("{} × {}", content.width, content.height));
        }
        Kind::Color => parts.push(row.title.clone()),
        Kind::Text if row.is_rich => parts.push(tr!("Formatted text").to_owned()),
        _ => {}
    }
    if row.kind != Kind::Files && row.kind != Kind::Color {
        parts.push(formats::bytes(row.bytes));
    }
    parts.join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_keep_their_shape() {
        let fit = |width, height| {
            let content = Content {
                width,
                height,
                ..Content::default()
            };
            fit(&content, (300.0, 200.0))
        };
        assert_eq!(fit(600, 100), (300.0, 50.0));
        assert_eq!(fit(100, 400), (50.0, 200.0));
        assert_eq!(fit(20, 10), (20.0, 10.0));
        assert_eq!(fit(0, 0), (1.0, 1.0));
    }
}
