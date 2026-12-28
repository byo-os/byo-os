//! The article in a page of a website, without what is around it.
//!
//! This looks for the element with the most text in paragraphs, as other programs with a reading view do. It is only done if
//! someone asks for the full text, as that asks the website itself.

use byo_feeds::address;
use byo_feeds::markup::{self, Element, Node};

/// Less than that isn't an article.
const SHORTEST: usize = 200;

/// Names of classes and IDs with something else than the article
const OTHERS: [&str; 26] = [
    "comment",
    "sidebar",
    "footer",
    "header",
    "menu",
    "navigation",
    "navbar",
    "related",
    "share",
    "sharing",
    "social",
    "promo",
    "advert",
    "sponsor",
    "newsletter",
    "subscribe",
    "cookie",
    "consent",
    "banner",
    "popup",
    "modal",
    "breadcrumb",
    "widget",
    "recommend",
    "pagination",
    "toolbar",
];

fn is_other(e: &Element) -> bool {
    if matches!(
        e.name.as_str(),
        "nav" | "aside" | "footer" | "dialog" | "button" | "input" | "select"
    ) {
        return true;
    }
    // A page can have all of it in something with such a name, and its headings in a `header`.
    if matches!(
        e.name.as_str(),
        "body" | "article" | "main" | "h1" | "h2" | "h3"
    ) {
        return false;
    }
    let role = e.get("role").unwrap_or_default();
    let names = format!(
        "{} {}",
        e.get("class").unwrap_or_default(),
        e.get("id").unwrap_or_default()
    );
    let names = names.to_ascii_lowercase();
    let mut words = names.split(|c: char| !c.is_ascii_alphanumeric());
    matches!(
        role,
        "navigation" | "complementary" | "banner" | "contentinfo" | "dialog"
    ) || words.any(|w| {
        OTHERS
            .iter()
            .any(|o| w == *o || w.strip_suffix('s') == Some(o))
    })
}

/// Without the parts that aren't the article
fn clean(e: &Element) -> Element {
    let keep = |node: &Node| match node {
        Node::Text(text) => Some(Node::Text(text.clone())),
        Node::Element(inner)
            if matches!(inner.name.as_str(), "script" | "style" | "form") || is_other(inner) =>
        {
            None
        }
        Node::Element(inner) => Some(Node::Element(clean(inner))),
    };
    Element {
        name: e.name.clone(),
        attributes: e.attributes.clone(),
        children: e.children.iter().filter_map(keep).collect(),
    }
}

/// How much there is to read right in an element: paragraphs count, and links don't.
fn score(e: &Element) -> f64 {
    let mut sum = 0.0;
    for child in e.elements() {
        let is_text = matches!(
            child.name.as_str(),
            "p" | "pre" | "blockquote" | "ul" | "ol" | "figure"
        ) || markup_heading(&child.name);
        if is_text {
            sum += length(child) - 2.0 * links(child);
        }
    }
    // Some have no paragraphs, but only lines.
    let own = e.children.iter().map(|n| match n {
        Node::Text(text) => text.trim().chars().count() as f64,
        Node::Element(_) => 0.0,
    });
    sum + own.sum::<f64>()
}

fn markup_heading(name: &str) -> bool {
    matches!(name, "h1" | "h2" | "h3" | "h4")
}

fn length(e: &Element) -> f64 {
    e.text()
        .split_whitespace()
        .map(|w| w.chars().count() + 1)
        .sum::<usize>() as f64
}

fn links(e: &Element) -> f64 {
    let mut sum = 0.0;
    e.each(&mut |a| {
        if a.name == "a" {
            sum += length(a);
        }
    });
    sum
}

/// The article of a page, as HTML with whole addresses, or nothing if there seems to be none
pub fn article(html: &str, url: &str) -> Option<String> {
    let page = markup::html(html);
    let base = page
        .find("base")
        .and_then(|b| address::join(url, b.get("href")?));
    let base = base.unwrap_or_else(|| url.to_owned());
    let body = clean(page.find("body").unwrap_or(&page));
    let mut best: Option<(f64, &Element)> = None;
    let mut look = |e| {
        let score = score(e);
        // What is inside something else wins only if it has more itself.
        if best.is_none_or(|(b, _)| score > b) {
            best = Some((score, e));
        }
    };
    look(&body);
    body.each(&mut look);
    let (_, mut found) = best?;
    // Websites that say where the article is mostly are right, and it can be in several parts.
    let mut said = Vec::new();
    body.each(&mut |e| {
        if e.name == "article" || e.get("itemprop") == Some("articleBody") {
            said.push(e);
        }
    });
    let holds = |outer: &Element, inner: &Element| {
        let mut is_in = false;
        outer.each(&mut |e| is_in |= std::ptr::eq(e, inner));
        is_in
    };
    if let Some(outer) = said
        .into_iter()
        .rev()
        .find(|e| holds(e, found) && length(e) < 3.0 * length(found).max(1.0))
    {
        found = outer;
    }
    if length(found) < SHORTEST as f64 {
        return None;
    }
    let mut found = found.clone();
    whole(&mut found, &base);
    Some(found.inside())
}

/// Give all links and pictures their whole addresses, as nobody knows later where they were.
fn whole(e: &mut Element, base: &str) {
    for (name, value) in &mut e.attributes {
        if matches!(
            name.as_str(),
            "href" | "src" | "data-src" | "data-original" | "data-lazy-src"
        ) && let Some(url) = address::join(base, value)
        {
            *value = url;
        }
    }
    for node in &mut e.children {
        if let Node::Element(inner) = node {
            whole(inner, base);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_article() {
        let long = "This is a sentence with some words in it. ".repeat(5);
        let page = format!(
            "<html><head><title>x</title></head><body class='has-sidebar'><nav>{long}{long}{long}</nav>\
             <div class='wrap'><article><h1>Title</h1><div class='text'><p>{long}</p><p>{long}<a href='/b'>b</a><img src='c.png'></p>\
             <div class='share-buttons'>Share</div></div></article><div id='comments'><p>{long}</p><p>{long}</p><p>{long}</p></div></div>\
             <footer>{long}</footer><script>x</script></body></html>"
        );
        let found = article(&page, "https://a.org/x/y").unwrap();
        assert!(found.starts_with("<h1>Title</h1>"), "{found}");
        assert!(
            found.contains("href=\"https://a.org/b\"")
                && found.contains("src=\"https://a.org/x/c.png\"")
        );
        assert!(!found.contains("Share") && !found.contains("<script"));
        assert_eq!(found.matches("This is").count(), 10);
    }

    #[test]
    fn no_article() {
        assert_eq!(article("<p>Short</p>", "https://a.org/"), None);
        // A page that only leads to others
        let links = "<li><a href='/x'>Another article with a long title</a></li>".repeat(50);
        assert_eq!(
            article(&format!("<body><ul>{links}</ul></body>"), "https://a.org/"),
            None
        );
        assert_eq!(article("", "https://a.org/"), None);
    }
}
