//! What these widgets look like.

use byo::Prop;
use byo_kit::page::Page;
use byo_kit::props::get;
use byo_kit::widgets::{Draw, Timeline};

/// A widget on a color of its own has white text.
pub const ON_COLOR: &str = "text-white";
pub const ON_COLOR_MUTED: &str = "text-white/75";

/// Large numbers
pub const BIG: &str = "text-4xl font-semibold leading-none";

/// What a widget is about, at its top
pub fn title(page: &mut Page, icon: &str, text: &str, class: &str) {
    page.view(
        "title",
        "w-full shrink-0 flex-row items-center gap-1.5",
        |page| {
            page.symbol("title-icon", icon, 14, class);
            let class = format!("flex-1 min-w-0 truncate text-xs font-semibold {class}");
            page.text("title-text", text, &class);
        },
    );
}

/// Pushes what comes after it to the other end
pub fn space(page: &mut Page, id: &str) {
    page.view(id, "flex-1", |_| ());
}

/// There is nothing to show, and why.
pub fn nothing(now: i64, icon: &str, text: &str, open: &str) -> Timeline {
    Timeline::new().at(now, "", |page| {
        let class = "w-full h-full flex-col items-center justify-center gap-2";
        let content = |page: &mut Page| {
            page.symbol("nothing-icon", icon, 28, "text-fg-faint");
            page.text("nothing-text", text, "text-xs text-fg-muted text-center");
        };
        match open {
            "" => page.view("nothing", class, content),
            open => page.link("nothing", open, class, content),
        }
    })
}

/// Columns of an answer that has a line for each thing in several props
pub fn rows<const N: usize>(props: &[Prop], names: [&str; N]) -> Vec<[String; N]> {
    let columns = names.map(|n| {
        let text = get(props, n).unwrap_or_default();
        text.split('\n').map(str::to_owned).collect::<Vec<_>>()
    });
    if columns[0].iter().all(String::is_empty) {
        return Vec::new();
    }
    let row = |i: usize| std::array::from_fn(|n| columns[n].get(i).cloned().unwrap_or_default());
    (0..columns[0].len()).map(row).collect()
}

/// A color of someone else, if it is one
pub fn color<'a>(color: &'a str, usual: &'a str) -> &'a str {
    let is_color = color
        .strip_prefix('#')
        .is_some_and(|c| matches!(c.len(), 3 | 6 | 8) && c.chars().all(|c| c.is_ascii_hexdigit()));
    if is_color { color } else { usual }
}

/// Midnight of a day, in seconds since 1970
pub fn midnight(date: jiff::civil::Date) -> i64 {
    let time = date.to_zoned(jiff::tz::TimeZone::system());
    time.map_or(0, |t| t.timestamp().as_second())
}

/// A time of the clock here
pub fn second(time: jiff::civil::DateTime) -> i64 {
    let time = time.to_zoned(jiff::tz::TimeZone::system());
    time.map_or(0, |t| t.timestamp().as_second())
}

pub fn format(time: &jiff::Zoned, usual: &str) -> String {
    let format = byo_kit::formats::shown(usual);
    let text = jiff::fmt::strtime::format(&format, time);
    text.unwrap_or_default().trim().to_owned()
}
