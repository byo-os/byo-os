use std::cell::RefCell;

use byo_kit::web::{Fetch, Reply, Request, Trouble};

use crate::*;

const HOME: &str = "https://a.org/feed.xml";

fn read(text: &str) -> Feed {
    parse(text.as_bytes(), "", HOME).unwrap()
}

#[test]
fn rss() {
    let feed = read(
        r#"<?xml version="1.0"?>
        <rss version="2.0" xmlns:content="http://purl.org/rss/1.0/modules/content/" xmlns:atom="http://www.w3.org/2005/Atom"
          xmlns:dc="http://purl.org/dc/elements/1.1/">
        <channel><atom:link href="/feed.xml" rel="self"/><title>Ana &amp;amp; Ben</title><link>https://a.org/blog/</link>
        <description><![CDATA[All <b>news</b>]]></description><ttl>90</ttl><image><url>/i.png</url></image>
        <item><title>One</title><link>one?a=1&amp;b=2</link><guid isPermaLink="false">1</guid>
          <description>Short</description><content:encoded><![CDATA[<p>Long</p>]]></content:encoded>
          <pubDate>Mon, 28 Dec 2026 10:00:00 GMT</pubDate><dc:creator>Ana</dc:creator><category>x</category></item>
        <item><description>&lt;p&gt;No title&lt;/p&gt;</description><guid>https://a.org/two</guid></item>
        <item></item>
        </channel></rss>"#,
    );
    assert_eq!(
        (feed.title.as_str(), feed.description.as_str()),
        ("Ana & Ben", "All news")
    );
    assert_eq!(
        (feed.home.as_str(), feed.address.as_str()),
        ("https://a.org/blog/", HOME)
    );
    assert_eq!(
        (feed.wait, feed.icon.as_deref()),
        (Some(90), Some("https://a.org/i.png"))
    );
    assert!(feed.items.len() == 2 && !feed.is_podcast);
    let one = &feed.items[0];
    assert_eq!(
        (one.id.as_str(), one.url.as_str()),
        ("1", "https://a.org/blog/one?a=1&b=2")
    );
    assert_eq!(
        (one.html(), one.summary.as_str(), one.author.as_str()),
        ("<p>Long</p>", "Short", "Ana")
    );
    assert_eq!(one.published, "2026-12-28T10:00:00Z".parse().ok());
    let two = &feed.items[1];
    assert_eq!(
        (two.url.as_str(), two.html()),
        ("https://a.org/two", "<p>No title</p>")
    );
    assert_eq!(two.excerpt(100), "No title");
}

#[test]
fn podcast() {
    let feed = read(
        r#"<rss xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd" xmlns:podcast="https://podcastindex.org/namespace/1.0"
          xmlns:psc="http://podlove.org/simple-chapters"><channel>
        <title>Talk</title><itunes:image href="https://a.org/large.jpg"/><itunes:explicit>true</itunes:explicit>
        <itunes:type>serial</itunes:type><itunes:new-feed-url>https://b.org/feed</itunes:new-feed-url>
        <itunes:category text="Society &amp; Culture"><itunes:category text="Documentary"/></itunes:category>
        <itunes:category text="News"/><podcast:guid>g</podcast:guid><podcast:funding url="https://a.org/give">Give</podcast:funding>
        <item><title>Ep. 1</title><enclosure url="https://c.org/1.mp3?x=1" length="123" type="audio/mpeg"/>
          <itunes:duration>1:00:01</itunes:duration><itunes:season>2</itunes:season><itunes:episode>3</itunes:episode>
          <itunes:episodeType>bonus</itunes:episodeType><itunes:image href="/1.jpg"/>
          <podcast:chapters url="/1.json" type="application/json+chapters"/>
          <podcast:transcript url="/1.html" type="text/html"/><podcast:transcript url="/1.srt" type="application/srt" language="EN"/>
          <podcast:person role="Guest" img="/b.jpg">Ben</podcast:person>
          <psc:chapters><psc:chapter start="00:01:00" title="B"/><psc:chapter start="0" title="A"/></psc:chapters></item>
        <item><title>Ep. 2</title><enclosure url="https://c.org/2.m4a" length="0" type=""/></item>
        </channel></rss>"#,
    );
    assert!(feed.is_podcast && feed.is_explicit && feed.is_serial);
    assert_eq!(feed.categories, ["Society & Culture/Documentary", "News"]);
    assert_eq!(
        (feed.moved.as_deref(), feed.guid.as_str()),
        (Some("https://b.org/feed"), "g")
    );
    assert_eq!(
        (feed.funding[0].text.as_str(), feed.image.as_deref()),
        ("Give", Some("https://a.org/large.jpg"))
    );
    let one = &feed.items[0];
    assert_eq!(
        (one.duration, one.season, one.episode, one.kind),
        (Some(3601), Some(2), Some(3), Episode::Bonus)
    );
    assert_eq!(one.id, "https://c.org/1.mp3?x=1");
    assert_eq!(
        (one.media().unwrap().size, one.image.as_deref()),
        (Some(123), Some("https://a.org/1.jpg"))
    );
    assert_eq!(one.chapters_at.as_deref(), Some("https://a.org/1.json"));
    assert_eq!(
        one.chapters
            .iter()
            .map(|c| c.title.as_str())
            .collect::<String>(),
        "AB"
    );
    let transcript = one.transcript().unwrap();
    assert_eq!(
        (transcript.mime.as_str(), transcript.language.as_str()),
        ("application/x-subrip", "en")
    );
    assert_eq!(
        (one.people[0].name.as_str(), one.people[0].role.as_str()),
        ("Ben", "guest")
    );
    let two = feed.items[1].media().unwrap();
    assert_eq!((two.mime.as_str(), two.size), ("audio/mp4", None));
}

#[test]
fn atom() {
    let feed = read(
        r#"<feed xmlns="http://www.w3.org/2005/Atom" xml:base="https://b.org/x/" xml:lang="de"><title type="html">A &amp;lt; B</title>
        <link rel="self" href="feed"/><link href="/"/><author><name>Ana</name></author><logo>logo.png</logo>
        <entry><id>tag:1</id><title>One</title><link rel="enclosure" href="1.ogg" type="audio/ogg" length="5"/>
          <link href="one"/><updated>2026-12-28T10:00:00Z</updated><summary>a &lt; b</summary>
          <content type="xhtml"><div xmlns="http://www.w3.org/1999/xhtml"><p>x &amp; <i>y</i></p></div></content></entry>
        <entry><id>tag:2</id><content type="html">&lt;p&gt;z&lt;/p&gt;</content><author><name>Ben</name></author>
          <category term="t" label="Things"/></entry></feed>"#,
    );
    assert_eq!(
        (feed.title.as_str(), feed.home.as_str()),
        ("A < B", "https://b.org/")
    );
    assert_eq!(
        (feed.address.as_str(), feed.language.as_str()),
        ("https://b.org/x/feed", "de")
    );
    assert_eq!(feed.image.as_deref(), Some("https://b.org/x/logo.png"));
    let [one, two] = &feed.items[..] else {
        panic!()
    };
    assert_eq!(
        (one.url.as_str(), one.content.as_str()),
        ("https://b.org/x/one", "<p>x &amp; <i>y</i></p>")
    );
    assert_eq!(
        (one.summary.as_str(), one.author.as_str()),
        ("a &lt; b", "Ana")
    );
    assert_eq!(one.media().unwrap().url, "https://b.org/x/1.ogg");
    assert_eq!(
        (two.html(), two.author.as_str(), two.categories[0].as_str()),
        ("<p>z</p>", "Ben", "Things")
    );
}

#[test]
fn rdf_and_json() {
    let feed = read(
        r#"<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns="http://purl.org/rss/1.0/" xmlns:dc="http://purl.org/dc/elements/1.1/">
        <channel rdf:about="x"><title>Old</title><link>https://a.org/</link></channel>
        <item rdf:about="https://a.org/1"><title>One</title><link>https://a.org/1</link><dc:date>2026-12-28</dc:date></item></rdf:RDF>"#,
    );
    assert_eq!((feed.title.as_str(), feed.items.len()), ("Old", 1));
    assert_eq!(feed.items[0].published, "2026-12-28T00:00:00Z".parse().ok());

    let feed = read(
        r#"{"version":"https://jsonfeed.org/version/1.1","title":"J","home_page_url":"https://a.org/","authors":[{"name":"Ana"}],
        "items":[{"id":5,"url":"/five","content_text":"a < b\n\nc","date_published":"2026-12-28T10:00:00Z",
          "attachments":[{"url":"/5.mp3","mime_type":"audio/mpeg","size_in_bytes":9,"duration_in_seconds":61}]},{"id":"6"}]}"#,
    );
    assert_eq!(
        (feed.title.as_str(), feed.author.as_str(), feed.items.len()),
        ("J", "Ana", 1)
    );
    let five = &feed.items[0];
    assert_eq!(
        (five.id.as_str(), five.url.as_str(), five.duration),
        ("5", "https://a.org/five", Some(61))
    );
    assert_eq!(five.html(), "<p>a &lt; b</p><p>c</p>");
}

#[test]
fn broken_ones() {
    // Nothing is closed, there are HTML and `&` where they shouldn't be, prefixes are unknown, and the end is missing.
    let feed = read(
        "\n\n<rss><channel><title>A & B</title><item><title>One</title><description><p>x<br>y &nbsp;</description>\
         <itunes:duration>61</itunes:duration></item><item><title>Two</title><link>https://a.org/2</li",
    );
    assert_eq!(feed.title, "A & B");
    assert_eq!((feed.items.len(), feed.items[0].duration), (2, Some(61)));
    assert_eq!(feed.items[0].excerpt(9), "x y");
    // All have the same ID, and some are there twice.
    let item = |url: &str| format!("<item><guid>1</guid><title>x</title><link>{url}</link></item>");
    let text = format!(
        "<rss><channel>{}{}{}</channel></rss>",
        item("https://a.org/1"),
        item("https://a.org/2"),
        item("https://a.org/2")
    );
    assert_eq!(read(&text).items.len(), 2);
    for nothing in [
        "",
        "Hello",
        "<html><body>feed</body></html>",
        "{}",
        "[1]",
        "<?xml version='1.0'?><opml/>",
        "<rss/>",
        "\u{0}",
    ] {
        assert!(parse(nothing.as_bytes(), "", HOME).is_none(), "{nothing}");
    }
    let many = format!(
        "<rss><channel>{}</channel></rss>",
        "<item><title>x</title><link>/x</link><guid>_</guid></item>".repeat(50)
    );
    assert_eq!(read(&many).items.len(), 2);
}

struct Web {
    pages: Vec<(&'static str, Reply)>,
    asked: RefCell<Vec<String>>,
}

impl Fetch for Web {
    fn get(&self, request: &Request) -> Result<Reply, Trouble> {
        self.asked
            .borrow_mut()
            .push(format!("{} {}", request.url, request.etag));
        let found = self.pages.iter().find(|(url, _)| *url == request.url);
        let Some((url, reply)) = found else {
            return Ok(Reply::of(404, &[], b""));
        };
        if !request.etag.is_empty() && reply.header("etag") == Some(&request.etag) {
            return Ok(Reply::of(304, &[], b""));
        }
        let mut reply = reply.clone();
        reply.url = (*url).to_owned();
        Ok(reply)
    }
}

const RSS: &[u8] = b"<rss><channel><title>T</title><item><title>x</title></item></channel></rss>";

fn web(pages: Vec<(&'static str, Reply)>) -> Web {
    Web {
        pages,
        asked: RefCell::default(),
    }
}

#[test]
fn only_what_is_new() {
    let web = web(vec![(
        "https://a.org/rss",
        Reply::of(200, &[("etag", "\"1\"")], RSS),
    )]);
    let ask = Ask::new("byo-test/1");
    let Ok(Answer::New(news)) = fetch::get(&web, "a.org/rss", &Known::default(), &ask) else {
        panic!()
    };
    assert_eq!(
        (news.feed.title.as_str(), news.known.etag.as_str()),
        ("T", "\"1\"")
    );
    assert_eq!(
        fetch::get(&web, &news.url, &news.known, &ask),
        Ok(Answer::Same)
    );
    assert_eq!(
        fetch::get(&web, "a.org/no", &news.known, &ask),
        Err(Problem::Status(404))
    );
    assert_eq!(
        fetch::get(&web, "nothing", &news.known, &ask),
        Err(Problem::NoAddress)
    );
    assert_eq!(web.asked.borrow().len(), 3);
}

#[test]
fn finding_feeds() {
    let page = b"<html><head><base href='/blog/'><link rel=alternate type='application/rss+xml' title='News &amp; more' href='rss'>\
        <link rel='alternate' type='text/html' href='/de'></head></html>";
    let web = web(vec![
        ("https://a.org", Reply::of(200, &[], page)),
        (
            "https://b.org",
            Reply::of(
                200,
                &[],
                b"<a href='/x/feed/'>Feed</a><a href='/feedback'>x</a>",
            ),
        ),
        ("https://c.org", Reply::of(200, &[], b"<p>Hello</p>")),
        ("https://c.org/rss.xml", Reply::of(200, &[], RSS)),
        ("https://d.org", Reply::of(200, &[], b"<p>Hello</p>")),
        ("https://e.org", Reply::of(410, &[], b"")),
        (
            "https://f.org",
            Reply::of(429, &[("retry-after", "120")], b""),
        ),
    ]);
    let ask = Ask::new("byo-test/1");
    let find = |typed: &str| fetch::find(&web, typed, &ask);
    let link = |url: &str, title: &str| {
        Ok(Found::Links(vec![Link {
            url: url.into(),
            title: title.into(),
        }]))
    };
    assert_eq!(find("a.org"), link("https://a.org/blog/rss", "News & more"));
    assert_eq!(find("b.org"), link("https://b.org/x/feed/", "Feed"));
    assert!(matches!(find("c.org"), Ok(Found::Feed(news)) if news.url == "https://c.org/rss.xml"));
    assert_eq!(find("d.org"), Err(Problem::NoFeed));
    assert_eq!(find("e.org"), Err(Problem::Gone));
    assert_eq!(find("f.org"), Err(Problem::Wait(120)));
}

#[test]
fn icons_of_websites() {
    let page = "<link rel='icon' sizes='16x16' href='/16.png'><link rel='icon' type='image/svg+xml' href='/i.svg'>\
        <link rel='apple-touch-icon' href='/180.png'>";
    assert_eq!(
        find::icon(page, "https://a.org/x").as_deref(),
        Some("https://a.org/180.png")
    );
    assert_eq!(
        find::icon("", "https://a.org/x").as_deref(),
        Some("https://a.org/favicon.ico")
    );
}
