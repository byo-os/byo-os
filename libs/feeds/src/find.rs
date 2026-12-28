//! The feeds that a website says it has

use serde::{Deserialize, Serialize};

use crate::{address, markup};

const MOST: usize = 50;

/// A feed that somebody could add
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    pub url: String,
    /// What the website calls it, which can be empty
    pub title: String,
}

/// Those in the head of a page (`<link rel="alternate">`), or else links in it that look like one
pub fn links(html: &str, url: &str) -> Vec<Link> {
    let page = markup::html(html);
    let base = page
        .find("base")
        .and_then(|b| address::join(url, b.get("href")?));
    let base = base.unwrap_or_else(|| url.to_owned());
    let mut found: Vec<Link> = Vec::new();
    let mut add = |to: &str, title: &str| {
        let link = address::join(&base, to).map(|url| Link {
            url,
            title: markup::line(title),
        });
        let link = link.filter(|l| !to.trim().is_empty() && found.iter().all(|f| f.url != l.url));
        if let Some(link) = link.filter(|_| found.len() < MOST) {
            found.push(link);
        }
    };
    page.each(&mut |e| {
        if e.name != "link" {
            return;
        }
        let rel = e.get("rel").unwrap_or_default().to_ascii_lowercase();
        let kind = e.get("type").unwrap_or_default().to_ascii_lowercase();
        let is_feed = ["rss+xml", "atom+xml", "rdf+xml", "feed+json"]
            .iter()
            .any(|k| kind.contains(k));
        let is_one = rel
            .split_whitespace()
            .any(|r| r == "alternate" || r == "feed");
        if let (true, Some(to)) = (is_feed && is_one || rel == "feed", e.get("href")) {
            add(to, e.get("title").unwrap_or_default());
        }
    });
    if !found.is_empty() {
        return found;
    }
    let mut found: Vec<Link> = Vec::new();
    page.each(&mut |e| {
        let Some(to) = e.get("href").filter(|_| e.name == "a") else {
            return;
        };
        let Some(to) = address::join(&base, to) else {
            return;
        };
        let path = to
            .split('?')
            .next()
            .unwrap_or_default()
            .trim_end_matches('/')
            .to_ascii_lowercase();
        let is_like_one = [
            ".rss",
            ".atom",
            "/rss",
            "/atom",
            "/feed",
            "/rss.xml",
            "/feed.xml",
            "/atom.xml",
            "/index.xml",
            "/feed.json",
        ];
        let is_one = is_like_one.iter().any(|end| path.ends_with(end));
        if is_one && found.len() < MOST && found.iter().all(|f| f.url != to) {
            found.push(Link {
                url: to,
                title: markup::line(&e.text()),
            });
        }
    });
    found
}

/// The icon of a website, for a feed that has none: the best one that it names, or else `/favicon.ico`
pub fn icon(html: &str, url: &str) -> Option<String> {
    let page = markup::html(html);
    let mut best: Option<(u32, String)> = None;
    page.each(&mut |e| {
        let rel = e.get("rel").unwrap_or_default().to_ascii_lowercase();
        let is_icon = e.name == "link"
            && rel
                .split_whitespace()
                .any(|r| r == "icon" || r == "apple-touch-icon");
        let Some(to) = e.value("href").filter(|_| is_icon) else {
            return;
        };
        let is_drawing = e.get("type").is_some_and(|t| t.contains("svg")) || to.ends_with(".svg");
        let sizes = e.get("sizes").unwrap_or_default().to_ascii_lowercase();
        let size = sizes
            .split(['x', ' '])
            .next()
            .and_then(|s| s.parse::<u32>().ok());
        let size = size.unwrap_or(if rel.contains("apple") { 180 } else { 16 });
        // Something around 64 is enough. Drawings of websites can be anything, so rather a picture.
        let rank = match size {
            _ if is_drawing => 1,
            0..=47 => size + 2,
            _ => 10_000 - size.abs_diff(96).min(9_000),
        };
        if let (Some(to), true) = (
            address::join(url, to),
            best.as_ref().is_none_or(|(r, _)| rank > *r),
        ) {
            best = Some((rank, to));
        }
    });
    best.map(|(_, to)| to)
        .or_else(|| address::join(url, "/favicon.ico"))
}
