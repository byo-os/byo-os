//! JSON Feed 1 and 1.1: <https://www.jsonfeed.org/version/1.1/>

use serde_json::Value;

use crate::{
    Enclosure, Feed, Item, LONGEST_TEXT, MOST_ITEMS, MOST_PARTS, address, dates, entities, markup,
    media,
};

/// Also if it is written as text
pub fn number(value: &Value) -> Option<f64> {
    let number = value
        .as_f64()
        .or_else(|| value.as_str()?.trim().parse().ok());
    number.filter(|n| n.is_finite())
}

fn list(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

fn author(value: &Value) -> String {
    let all = list(&value["authors"]).chain([&value["author"]]);
    let names = all.filter_map(|a| a["name"].as_str()).map(markup::line);
    let mut names: Vec<_> = names.filter(|n| !n.is_empty()).take(MOST_PARTS).collect();
    names.dedup();
    names.join(", ")
}

pub fn parse(text: &str, url: &str) -> Option<Feed> {
    let file: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    let is_feed = file["version"]
        .as_str()
        .is_some_and(|v| v.contains("jsonfeed.org"));
    if !is_feed && (file["items"].as_array().is_none() || file["title"].as_str().is_none()) {
        return None;
    }
    let line = |value: &Value| markup::line(value.as_str().unwrap_or_default());
    let home = link(&file["home_page_url"], url).unwrap_or_default();
    Some(Feed {
        title: line(&file["title"]),
        description: line(&file["description"]),
        address: link(&file["feed_url"], url).unwrap_or_default(),
        icon: link(&file["favicon"], url),
        image: link(&file["icon"], url),
        author: author(&file),
        language: line(&file["language"]),
        next: link(&file["next_url"], url),
        items: list(&file["items"])
            .take(MOST_ITEMS)
            .map(|i| item(i, if home.is_empty() { url } else { &home }))
            .collect(),
        home,
        ..Feed::default()
    })
}

fn link(value: &Value, base: &str) -> Option<String> {
    let text = value.as_str().filter(|t| !t.trim().is_empty())?;
    address::join(base, text)
}

fn item(value: &Value, base: &str) -> Item {
    let text = |name: &str| {
        let text = value[name].as_str().unwrap_or_default();
        text[..text.floor_char_boundary(LONGEST_TEXT)].to_owned()
    };
    let content = match text("content_html") {
        html if html.is_empty() => plain(&text("content_text")),
        html => html,
    };
    let id = match &value["id"] {
        Value::String(id) => id.trim().to_owned(),
        Value::Number(id) => id.to_string(),
        _ => String::new(),
    };
    let time = |name: &str| dates::parse(value[name].as_str()?);
    let enclosures = list(&value["attachments"])
        .take(MOST_PARTS)
        .filter_map(|a| {
            let url = link(&a["url"], base)?;
            Some(Enclosure {
                mime: media::mime(a["mime_type"].as_str().unwrap_or_default(), &url),
                size: a["size_in_bytes"].as_u64().filter(|s| *s > 0),
                title: markup::line(a["title"].as_str().unwrap_or_default()),
                url,
            })
        });
    let durations = list(&value["attachments"]).find_map(|a| number(&a["duration_in_seconds"]));
    Item {
        id,
        title: markup::line(value["title"].as_str().unwrap_or_default()),
        url: link(&value["url"], base)
            .or_else(|| link(&value["external_url"], base))
            .unwrap_or_default(),
        author: author(value),
        published: time("date_published"),
        updated: time("date_modified"),
        summary: plain(&text("summary")),
        content,
        image: link(&value["image"], base).or_else(|| link(&value["banner_image"], base)),
        categories: list(&value["tags"])
            .filter_map(Value::as_str)
            .map(markup::line)
            .take(MOST_PARTS)
            .collect(),
        enclosures: enclosures.collect(),
        duration: durations
            .filter(|d| (1.0..1e8).contains(d))
            .map(|d| d as u32),
        ..Item::default()
    }
}

/// Plain text as HTML
fn plain(text: &str) -> String {
    let paragraphs = text.split("\n\n").map(str::trim).filter(|p| !p.is_empty());
    let one = |p: &str| format!("<p>{}</p>", entities::escape(p).replace('\n', "<br>"));
    paragraphs.map(one).collect()
}
