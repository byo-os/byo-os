//! Lists of feeds as other programs write and read them: <http://opml.org/spec2.opml>

use crate::address;
use crate::entities::escape;
use crate::markup::{self, Element, xml};

const MOST: usize = 10_000;
const DEEPEST: usize = 8;

/// A feed in such a list
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outline {
    pub title: String,
    /// The feed
    pub url: String,
    /// The website, if it is known
    pub home: String,
    /// The folder that it is in, or an empty string. One in another is `News/Local`.
    pub folder: String,
}

/// The feeds in a file. If it isn't such a list, there is none.
pub fn parse(data: &[u8]) -> Option<Vec<Outline>> {
    let root = xml(&markup::text_of(data, ""));
    let body = root.find("opml")?.find("body")?;
    let mut list = Vec::new();
    add(body, "", 0, &mut list);
    Some(list)
}

fn add(element: &Element, folder: &str, depth: usize, list: &mut Vec<Outline>) {
    for outline in element.all("outline") {
        if list.len() >= MOST {
            return;
        }
        let title = outline.value("title").or(outline.value("text"));
        // It isn't HTML, as titles in feeds can be.
        let title: Vec<_> = title.unwrap_or_default().split_whitespace().collect();
        let title = title.join(" ");
        match outline.value("xmlurl").and_then(address::typed) {
            Some(url) => {
                let home = outline
                    .value("htmlurl")
                    .and_then(|h| address::join(&url, h));
                let is_new = list.iter().all(|o| o.url != url);
                if is_new {
                    list.push(Outline {
                        title,
                        home: home.unwrap_or_default(),
                        // Some write it as `category="/News/Local"`.
                        folder: match (folder, outline.value("category")) {
                            ("", Some(c)) if c.starts_with('/') => c
                                .split(',')
                                .next()
                                .unwrap_or_default()
                                .trim_matches('/')
                                .to_owned(),
                            _ => folder.to_owned(),
                        },
                        url,
                    });
                }
                add(outline, folder, depth + 1, list);
            }
            None if depth < DEEPEST => {
                let name = title.replace('/', "-");
                let inside = match (folder, name.as_str()) {
                    ("", name) => name.to_owned(),
                    (_, "") => folder.to_owned(),
                    _ => format!("{folder}/{name}"),
                };
                add(outline, &inside, depth + 1, list);
            }
            None => {}
        }
    }
}

/// Such a file, with the folders in the order in which they are first in the list
pub fn write(title: &str, list: &[Outline]) -> String {
    let mut folders: Vec<&str> = Vec::new();
    for outline in list {
        if !folders.contains(&outline.folder.as_str()) {
            folders.push(&outline.folder);
        }
    }
    let mut out = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<opml version=\"2.0\">\n  <head>\n    <title>{}</title>\n  </head>\n  <body>\n",
        escape(title)
    );
    for folder in folders {
        let parts: Vec<_> = folder.split('/').filter(|p| !p.is_empty()).collect();
        for (i, part) in parts.iter().enumerate() {
            let space = "  ".repeat(i + 2);
            out += &format!(
                "{space}<outline text=\"{0}\" title=\"{0}\">\n",
                attribute(part)
            );
        }
        let space = "  ".repeat(parts.len() + 2);
        for outline in list.iter().filter(|o| o.folder == folder) {
            let name = if outline.title.is_empty() {
                &outline.url
            } else {
                &outline.title
            };
            out += &format!(
                "{space}<outline type=\"rss\" text=\"{0}\" title=\"{0}\" xmlUrl=\"{1}\"",
                attribute(name),
                attribute(&outline.url)
            );
            if !outline.home.is_empty() {
                out += &format!(" htmlUrl=\"{}\"", attribute(&outline.home));
            }
            out += "/>\n";
        }
        for i in (0..parts.len()).rev() {
            out += &format!("{}</outline>\n", "  ".repeat(i + 2));
        }
    }
    out + "  </body>\n</opml>\n"
}

/// XML can't have control characters, not even written as numbers.
fn attribute(text: &str) -> String {
    let text: String = text.chars().filter(|c| !c.is_control()).collect();
    escape(&text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_and_back() {
        let one = |title: &str, folder: &str| Outline {
            title: title.into(),
            url: format!("https://{}.org/feed?a=1&b=2", title.len()),
            home: format!("https://{}.org/", title.len()),
            folder: folder.into(),
        };
        let list = vec![
            one("A \"b\" & <c>", ""),
            one("Two", "News"),
            one("Three", "News/Local"),
            one("Seven77", "News"),
        ];
        let mut read = parse(write("Mine", &list).as_bytes()).unwrap();
        // Those of a folder are together.
        read.sort_by_key(|o| list.iter().position(|l| l.url == o.url));
        assert_eq!(read, list);
    }

    #[test]
    fn those_of_others() {
        let text = r#"<opml><body><outline text="News"><outline text="A" xmlUrl="feed://a.org/rss" htmlUrl="http://a.org">
            </outline><outline text="A again" xmlUrl="https://a.org/rss"/><outline text="B" xmlurl='b.org/x?a&b'></outline></outline>
            <outline text="Bad" xmlUrl="file:///etc/passwd"/><outline text="C" xmlUrl="https://c.org/" category="/Tech/Web,/x"/>"#;
        let list = parse(text.as_bytes()).unwrap();
        let all: Vec<_> = list
            .iter()
            .map(|o| (o.title.as_str(), o.url.as_str(), o.folder.as_str()))
            .collect();
        assert_eq!(
            all,
            [
                ("A", "https://a.org/rss", "News"),
                ("B", "https://b.org/x?a&b", "News"),
                ("C", "https://c.org/", "Tech/Web"),
            ]
        );
        assert_eq!(parse(b"<html><body></body></html>"), None);
        assert_eq!(parse(b""), None);
    }
}
