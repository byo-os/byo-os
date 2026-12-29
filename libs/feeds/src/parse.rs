//! RSS 0.9x and 2.0, RDF and Atom, with what podcasts add to them

use std::collections::HashSet;

use jiff::Timestamp;

use crate::markup::{self, Element, Node, xml};
use crate::{
    Chapter, Enclosure, Episode, Feed, Funding, Item, LONGEST_TEXT, MOST_ITEMS, MOST_PARTS, Person,
    Transcript, address, chapters, dates, json, media,
};

/// Read a feed, whatever kind it is. `kind` is the `Content-Type` of the server or an empty string, and `url` where the feed
/// was, for addresses that are only a part of one. If it isn't a feed, there is none.
pub fn parse(data: &[u8], kind: &str, url: &str) -> Option<Feed> {
    let text = markup::text_of(data, kind);
    let start = text.trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    let mut feed = match start.starts_with('{') {
        true => json::parse(start, url)?,
        false => of_xml(start, url)?,
    };
    finish(&mut feed);
    Some(feed)
}

fn of_xml(text: &str, url: &str) -> Option<Feed> {
    let head = &text[..text.floor_char_boundary(64 << 10)];
    // A page can have megabytes, and all of it would be read for nothing.
    let is_one = |name: &str| {
        let mut at = head.match_indices(name).map(|(at, _)| &head[..at]);
        at.any(|before| before.ends_with('<') || before.ends_with(':'))
    };
    if !["rss", "RSS", "feed", "RDF", "channel"]
        .into_iter()
        .any(is_one)
    {
        return None;
    }
    let root = xml(text);
    let top = root.elements().find(|e| {
        matches!(
            e.name.as_str(),
            "rss" | "rdf:rdf" | "channel" | "atom:feed" | "feed"
        )
    })?;
    match top.name.as_str() {
        "atom:feed" => Some(atom(top, url, "atom:")),
        "feed" => Some(atom(top, url, "")),
        "channel" => Some(rss(top, None, url)),
        _ => Some(rss(top.child("channel")?, Some(top), url)),
    }
}

/// What all of them have in common
fn finish(feed: &mut Feed) {
    feed.items.retain(|i| {
        !i.title.is_empty() || !i.html().is_empty() || !i.url.is_empty() || !i.enclosures.is_empty()
    });
    let mut known = HashSet::new();
    for item in &mut feed.items {
        if item.id.is_empty() {
            let file = item.enclosures.first().map(|e| e.url.clone());
            item.id = match (item.url.is_empty(), file) {
                (false, _) => item.url.clone(),
                (true, Some(file)) => file,
                (true, None) => {
                    let time = item.time().map(|t| t.as_second()).unwrap_or_default();
                    format!("{time} {}", item.title)
                }
            };
        }
        item.id
            .truncate(item.id.floor_char_boundary(crate::LONGEST_LINE));
        // Some feeds give the same to all of them.
        if known.contains(&item.id) && !item.url.is_empty() {
            item.id = format!("{} {}", item.id, item.url);
        }
        if !known.insert(item.id.clone()) {
            item.id.clear();
        }
        // Many give it twice.
        if item.content == item.summary {
            item.content.clear();
        }
    }
    feed.items.retain(|i| !i.id.is_empty());
    feed.is_podcast = feed.items.iter().any(|i| i.media().is_some());
}

/// What an address in an element means
struct Place<'a> {
    base: &'a str,
}

impl Place<'_> {
    fn link(&self, to: &str) -> Option<String> {
        let to = to.trim();
        (!to.is_empty())
            .then(|| address::join(self.base, to))
            .flatten()
    }
}

fn line(element: &Element, name: &str) -> String {
    let text = element.text_of(name).unwrap_or_default();
    markup::line(&text)
}

/// The first of these that says something
fn first(element: &Element, names: &[&str]) -> String {
    let mut found = names.iter().map(|n| line(element, n));
    found.find(|t| !t.is_empty()).unwrap_or_default()
}

/// HTML, or text with HTML in it, which is what most feeds mean by it
fn html(element: &Element) -> String {
    let mut text = element.html();
    text.truncate(text.floor_char_boundary(LONGEST_TEXT));
    let trimmed = text.trim();
    if trimmed.len() < text.len() {
        trimmed.to_owned()
    } else {
        text
    }
}

fn number<T: std::str::FromStr>(element: &Element, name: &str) -> Option<T> {
    element.text_of(name)?.parse().ok()
}

fn is_yes(text: &str) -> bool {
    matches!(
        text.to_ascii_lowercase().as_str(),
        "yes" | "true" | "explicit"
    )
}

fn time(element: &Element, names: &[&str]) -> Option<Timestamp> {
    names
        .iter()
        .find_map(|n| dates::parse(&element.text_of(n)?))
}

fn person(text: &str) -> String {
    // `ana@example.org (Ana)`, as RSS wants it
    let name = match text.split_once('(') {
        Some((mail, name)) if mail.contains('@') => name.trim_end_matches(')').trim(),
        _ => text,
    };
    name.to_owned()
}

fn rss(channel: &Element, root: Option<&Element>, url: &str) -> Feed {
    let own = Place { base: url };
    // `atom:link` isn't the website, but often before it.
    let home = channel
        .all("link")
        .map(|l| l.text())
        .find_map(|l| own.link(&l));
    let home = home.or_else(|| own.link(channel.child("link")?.get("href")?));
    let home = home.unwrap_or_default();
    let place = Place {
        base: if home.is_empty() { url } else { &home },
    };
    // With RDF, and some old ones, they are next to the channel.
    let inside = channel.all("item");
    let beside = root.into_iter().flat_map(|r| r.all("item"));
    let items = inside
        .chain(beside)
        .take(MOST_ITEMS)
        .map(|i| rss_item(i, &place));
    let small = channel
        .child("image")
        .and_then(|i| place.link(&i.text_of("url")?));
    let small = small.or_else(|| {
        let image = root?.child("image")?;
        place.link(&image.text_of("url")?)
    });
    let mut feed = Feed {
        title: first(channel, &["title", "itunes:title", "dc:title"]),
        description: first(
            channel,
            &[
                "description",
                "itunes:summary",
                "itunes:subtitle",
                "dc:description",
            ],
        ),
        address: links(channel, "atom:link", &own, "self").unwrap_or_default(),
        moved: channel
            .text_of("itunes:new-feed-url")
            .and_then(|u| own.link(&u)),
        icon: small.clone(),
        author: person(&first(
            channel,
            &[
                "itunes:author",
                "dc:creator",
                "managingeditor",
                "dc:publisher",
            ],
        )),
        language: first(channel, &["language", "dc:language"]).to_ascii_lowercase(),
        is_serial: channel
            .text_of("itunes:type")
            .is_some_and(|t| t.eq_ignore_ascii_case("serial")),
        wait: wait(channel),
        next: links(channel, "atom:link", &own, "next"),
        items: items.collect(),
        home: home.clone(),
        ..Feed::default()
    };
    podcast(channel, &mut feed, &place);
    feed.image = feed.image.or(small);
    feed
}

/// What a podcast says about itself, also in Atom
fn podcast(channel: &Element, feed: &mut Feed, place: &Place) {
    feed.image = channel
        .all("itunes:image")
        .find_map(|i| place.link(i.get("href")?));
    feed.is_explicit = channel
        .text_of("itunes:explicit")
        .is_some_and(|t| is_yes(&t));
    feed.guid = line(channel, "podcast:guid");
    feed.medium = line(channel, "podcast:medium").to_ascii_lowercase();
    feed.people = people(channel, place);
    let mut categories = Vec::new();
    for category in channel.all("itunes:category") {
        let Some(name) = category.value("text") else {
            continue;
        };
        let more: Vec<_> = category
            .all("itunes:category")
            .filter_map(|c| c.value("text"))
            .collect();
        match more.is_empty() {
            true => categories.push(name.to_owned()),
            false => categories.extend(more.iter().map(|m| format!("{name}/{m}"))),
        }
    }
    categories.extend(names(channel, "category"));
    categories.extend(names(channel, "atom:category"));
    categories.truncate(MOST_PARTS);
    feed.categories = categories;
    let funding = channel.all("podcast:funding").filter_map(|f| {
        Some(Funding {
            url: place.link(f.get("url")?)?,
            text: markup::line(&f.text()),
        })
    });
    feed.funding = funding.take(MOST_PARTS).collect();
}

/// Categories of RSS have their name as text, those of Atom as an attribute.
fn names(element: &Element, name: &str) -> Vec<String> {
    let one = |c: &Element| match c.value("label").or(c.value("term")) {
        Some(name) => markup::line(name),
        None => markup::line(&c.text()),
    };
    let mut list: Vec<_> = element
        .all(name)
        .map(one)
        .filter(|c| !c.is_empty())
        .take(MOST_PARTS)
        .collect();
    list.dedup();
    list
}

/// How long one should wait, in minutes
fn wait(channel: &Element) -> Option<u32> {
    if let Some(minutes) = number::<u32>(channel, "ttl") {
        return Some(minutes);
    }
    let period = match channel
        .text_of("sy:updateperiod")?
        .to_ascii_lowercase()
        .as_str()
    {
        "hourly" => 60,
        "daily" => 1440,
        "weekly" => 10_080,
        "monthly" => 43_200,
        "yearly" => 525_600,
        _ => return None,
    };
    let times = number::<u32>(channel, "sy:updatefrequency")
        .unwrap_or(1)
        .max(1);
    Some(period / times)
}

fn rss_item(item: &Element, place: &Place) -> Item {
    let guid = item.child("guid");
    let id = guid.map(|g| g.text().trim().to_owned()).unwrap_or_default();
    let id = match id.is_empty() {
        true => item.value("rdf:about").unwrap_or_default().to_owned(),
        false => id,
    };
    let is_link = guid.is_some_and(|g| g.get("ispermalink") != Some("false"));
    let url = item
        .all("link")
        .map(|l| l.text())
        .find_map(|l| place.link(&l));
    let url = url
        .or_else(|| place.link(item.child("link")?.get("href")?))
        .or_else(|| links(item, "atom:link", place, "alternate"))
        .or_else(|| {
            (is_link && id.starts_with("http"))
                .then(|| place.link(&id))
                .flatten()
        });
    let of = |name: &str| item.child(name).map(html).unwrap_or_default();
    let mut content = of("content:encoded");
    let mut summary = of("description");
    if summary.is_empty() {
        summary = [
            "itunes:summary",
            "itunes:subtitle",
            "dc:description",
            "atom:summary",
        ]
        .into_iter()
        .map(of)
        .find(|t| !t.is_empty())
        .unwrap_or_default();
    }
    if content.is_empty() {
        content = item
            .child("atom:content")
            .map(atom_text)
            .unwrap_or_default();
    }
    let mut new = Item {
        id,
        title: first(item, &["title", "itunes:title", "dc:title", "media:title"]),
        url: url.unwrap_or_default(),
        author: person(&first(item, &["dc:creator", "author", "itunes:author"])),
        published: time(
            item,
            &[
                "pubdate",
                "dc:date",
                "dcterms:issued",
                "atom:published",
                "published",
            ],
        ),
        updated: time(item, &["atom:updated", "dcterms:modified"]),
        summary,
        content,
        categories: names(item, "category"),
        ..Item::default()
    };
    let enclosures = item.all("enclosure").filter_map(|e| {
        let url = place.link(e.get("url")?)?;
        Some(Enclosure {
            mime: media::mime(e.get("type").unwrap_or_default(), &url),
            size: e
                .get("length")
                .and_then(|l| l.trim().parse().ok())
                .filter(|s| *s > 0),
            title: String::new(),
            url,
        })
    });
    new.enclosures = enclosures.take(MOST_PARTS).collect();
    episode(item, &mut new, place);
    new
}

/// What podcasts and Media RSS add to an item, also in Atom
fn episode(item: &Element, new: &mut Item, place: &Place) {
    let duration = item.text_of("itunes:duration");
    new.duration = duration.and_then(|d| dates::duration(&d)).or(new.duration);
    new.season = number(item, "itunes:season").or_else(|| number(item, "podcast:season"));
    new.episode = number(item, "itunes:episode").or_else(|| number(item, "podcast:episode"));
    new.kind = match line(item, "itunes:episodetype")
        .to_ascii_lowercase()
        .as_str()
    {
        "trailer" => Episode::Trailer,
        "bonus" => Episode::Bonus,
        _ => Episode::Full,
    };
    new.is_explicit = item.text_of("itunes:explicit").is_some_and(|t| is_yes(&t));
    new.people = people(item, place);
    new.chapters_at = item
        .all("podcast:chapters")
        .find_map(|c| place.link(c.get("url")?));
    let transcripts = item.all("podcast:transcript").filter_map(|t| {
        let url = place.link(t.get("url")?)?;
        let mime = match media::mime(t.get("type").unwrap_or_default(), &url) {
            srt if matches!(
                srt.as_str(),
                "application/srt" | "text/srt" | "application/x-srt"
            ) =>
            {
                "application/x-subrip".into()
            }
            mime => mime,
        };
        Some(Transcript {
            mime,
            language: t.value("language").unwrap_or_default().to_ascii_lowercase(),
            is_captions: t.get("rel") == Some("captions"),
            url,
        })
    });
    new.transcripts = transcripts.take(MOST_PARTS).collect();
    let marks = item
        .child("psc:chapters")
        .into_iter()
        .flat_map(|c| c.all("psc:chapter"));
    let marks = marks.filter_map(|c| {
        Some(Chapter {
            start: chapters::time(c.get("start")?)?,
            title: markup::line(c.get("title").unwrap_or_default()),
            url: c.get("href").and_then(|u| place.link(u)),
            image: c.get("image").and_then(|u| place.link(u)),
            ..Chapter::default()
        })
    });
    new.chapters = chapters::tidy(marks.collect());

    // The parts of Media RSS can be in groups.
    let groups = item.all("media:group").collect::<Vec<_>>();
    let holders: Vec<&Element> = std::iter::once(item)
        .chain(groups)
        .take(MOST_PARTS)
        .collect();
    let own = item
        .all("itunes:image")
        .find_map(|i| place.link(i.get("href")?));
    let small = holders.iter().find_map(|h| {
        let small = h
            .all("media:thumbnail")
            .find_map(|t| place.link(t.get("url")?));
        small.or_else(|| {
            h.all("media:content").find_map(|c| {
                c.all("media:thumbnail")
                    .find_map(|t| place.link(t.get("url")?))
            })
        })
    });
    for content in holders
        .iter()
        .flat_map(|h| h.all("media:content"))
        .take(MOST_PARTS)
    {
        let Some(url) = content.get("url").and_then(|u| place.link(u)) else {
            continue;
        };
        let mut mime = media::mime(content.get("type").unwrap_or_default(), &url);
        if mime.is_empty() && content.get("medium") == Some("image") {
            mime = "image/*".into();
        }
        // Without a type, it is mostly a page with a player.
        let is_new = !mime.is_empty() && new.enclosures.iter().all(|e| e.url != url);
        if is_new && new.enclosures.len() < MOST_PARTS {
            new.enclosures.push(Enclosure {
                size: content.get("filesize").and_then(|l| l.trim().parse().ok()),
                title: line(content, "media:title"),
                mime,
                url,
            });
        }
        let seconds = content.get("duration").and_then(dates::duration);
        new.duration = new.duration.or(seconds);
    }
    let picture = || {
        new.enclosures
            .iter()
            .find(|e| e.is_image())
            .map(|e| e.url.clone())
    };
    let link = item.child("image").and_then(|i| {
        let address = i.text_of("url").unwrap_or_else(|| i.text());
        place.link(&address)
    });
    new.image = own.or(small).or_else(picture).or(link);
    if new.summary.is_empty() {
        let text = holders.iter().find_map(|h| h.child("media:description"));
        new.summary = text.map(html).unwrap_or_default().replace('\n', "<br>");
    }
}

fn people(element: &Element, place: &Place) -> Vec<Person> {
    let all = element.all("podcast:person").map(|p| Person {
        name: markup::line(&p.text()),
        role: p.value("role").unwrap_or("host").to_ascii_lowercase(),
        image: p.get("img").and_then(|u| place.link(u)),
        url: p.get("href").and_then(|u| place.link(u)),
    });
    all.filter(|p| !p.name.is_empty())
        .take(MOST_PARTS)
        .collect()
}

/// The address of the first link of a kind. Without one, it is `alternate`.
fn links(element: &Element, name: &str, place: &Place, rel: &str) -> Option<String> {
    let mut all = element
        .all(name)
        .filter(|l| l.value("rel").unwrap_or("alternate") == rel);
    all.find_map(|l| place.link(l.get("href")?))
}

/// The text of Atom says what it is.
fn atom_text(element: &Element) -> String {
    let kind = element.value("type").unwrap_or("text").to_ascii_lowercase();
    let mut text = match kind.as_str() {
        "xhtml" | "application/xhtml+xml" => {
            // It is in a `div` that isn't a part of it.
            let mut all = element
                .children
                .iter()
                .filter(|n| !matches!(n, Node::Text(t) if t.trim().is_empty()));
            match (all.next(), all.next()) {
                (Some(Node::Element(e)), None) if e.name == "div" => e.inside(),
                _ => element.inside(),
            }
        }
        "html" | "text/html" => element.html(),
        "text" | "text/plain" => {
            let text = element.html();
            // Many say nothing, and have HTML in it.
            match text.contains("</") || text.contains("/>") || text.contains("<br") {
                true => text,
                false => crate::entities::escape(&text),
            }
        }
        // Other things, such as pictures in base64
        _ => String::new(),
    };
    text.truncate(text.floor_char_boundary(LONGEST_TEXT));
    text.trim().to_owned()
}

fn atom(top: &Element, url: &str, prefix: &str) -> Feed {
    let name = |n: &str| format!("{prefix}{n}");
    let own = Place { base: url };
    let base = top
        .get("xml:base")
        .and_then(|b| own.link(b))
        .unwrap_or_else(|| url.to_owned());
    let place = Place { base: &base };
    let link = name("link");
    let home = links(top, &link, &place, "alternate").unwrap_or_default();
    let picture = |n: &str| place.link(&top.text_of(&name(n))?);
    let mut feed = Feed {
        title: line(top, &name("title")),
        description: line(top, &name("subtitle")),
        address: links(top, &link, &place, "self").unwrap_or_default(),
        icon: picture("icon"),
        author: authors(top, prefix),
        language: top
            .value("xml:lang")
            .unwrap_or_default()
            .to_ascii_lowercase(),
        wait: wait(top),
        next: links(top, &link, &place, "next"),
        items: top
            .all(&name("entry"))
            .take(MOST_ITEMS)
            .map(|e| atom_item(e, &place, prefix))
            .collect(),
        home,
        ..Feed::default()
    };
    podcast(top, &mut feed, &place);
    feed.image = feed.image.or_else(|| picture("logo"));
    for item in &mut feed.items {
        if item.author.is_empty() {
            item.author.clone_from(&feed.author);
        }
    }
    feed
}

fn authors(element: &Element, prefix: &str) -> String {
    let name = format!("{prefix}name");
    let all = format!("{prefix}author");
    let mut names: Vec<_> = element
        .all(&all)
        .map(|a| line(a, &name))
        .filter(|n| !n.is_empty())
        .take(MOST_PARTS)
        .collect();
    names.dedup();
    names.join(", ")
}

fn atom_item(entry: &Element, place: &Place, prefix: &str) -> Item {
    let name = |n: &str| format!("{prefix}{n}");
    let base = entry.get("xml:base").and_then(|b| place.link(b));
    let place = &Place {
        base: base.as_deref().unwrap_or(place.base),
    };
    let link = name("link");
    let text = |n: &str| entry.child(&name(n)).map(atom_text).unwrap_or_default();
    let title = entry
        .child(&name("title"))
        .map(|t| t.html())
        .unwrap_or_default();
    let content = text("content");
    // It can be somewhere else, too.
    let elsewhere = || place.link(entry.child(&name("content"))?.get("src")?);
    let mut new = Item {
        id: entry.text_of(&name("id")).unwrap_or_default(),
        title: markup::line(&title),
        url: links(entry, &link, place, "alternate")
            .or_else(elsewhere)
            .unwrap_or_default(),
        author: authors(entry, prefix),
        published: time(entry, &[&name("published"), &name("issued"), "dc:date"]),
        updated: time(entry, &[&name("updated"), &name("modified")]),
        summary: text("summary"),
        content,
        categories: names(entry, &name("category")),
        ..Item::default()
    };
    let enclosures = entry
        .all(&link)
        .filter(|l| l.get("rel") == Some("enclosure"))
        .filter_map(|l| {
            let url = place.link(l.get("href")?)?;
            Some(Enclosure {
                mime: media::mime(l.get("type").unwrap_or_default(), &url),
                size: l
                    .get("length")
                    .and_then(|l| l.trim().parse().ok())
                    .filter(|s| *s > 0),
                title: markup::line(l.get("title").unwrap_or_default()),
                url,
            })
        });
    new.enclosures = enclosures.take(MOST_PARTS).collect();
    episode(entry, &mut new, place);
    new
}
