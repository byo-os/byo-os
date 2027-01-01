//! What was copied before, and how long that stays. Nothing here is written anywhere or drawn.

pub use byo::mime::is_secret;
use byo::mime::{self, TEXT};
use byo_clipboard::look::{Content, MOST_TEXT};
use byo_clipboard::row::{Kind, Row, one_line};
use byo_clipboard::settings::Settings;
use byo_kit::find::simplify;
use byo_kit::icons::Picture;
use byo_kit::uri;
use byo_kit::{tr, trn};

/// How much of a text can be searched
const SEARCHED: usize = 20_000;

/// More in one line can't be seen.
const TITLE: usize = 200;

pub const URIS: &str = "text/uri-list";
pub const COLOR: &str = "application/x-color";

/// Which types to ask for of those that there are. Pictures of text and files aren't worth the memory.
pub fn wanted(types: &[String], has_pictures: bool) -> Vec<String> {
    let choose = |wanted: &str| mime::choose(types, wanted).map(str::to_owned);
    let mut all: Vec<_> = [URIS, COLOR, TEXT, "text/html", "text/rtf"]
        .into_iter()
        .filter_map(choose)
        .collect();
    let has_more = [URIS, TEXT].iter().any(|k| choose(k).is_some());
    if has_pictures && !has_more {
        let pixels = |k: &&String| !mime::is_same(k, mime::PIXELS);
        let pictures: Vec<_> = types.iter().filter(pixels).cloned().collect();
        let wanted = "image/png,image/jpeg,image/webp,image/svg+xml,image/gif,image/bmp,image/tiff";
        all.extend(mime::choose(&pictures, wanted).map(str::to_owned));
    }
    all
}

/// The same thing in one type
#[derive(Debug, Clone, PartialEq)]
pub struct Form {
    pub kind: String,
    pub data: Vec<u8>,
}

/// Where something is from
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Source {
    pub app: String,
    /// The ID of its `application` object
    pub icon: String,
}

pub struct Entry {
    pub id: u64,
    pub kind: Kind,
    pub forms: Vec<Form>,
    pub source: Source,
    /// In seconds since 1970
    pub time: i64,
    pub is_pinned: bool,
    /// The start of it, in one line, and what can be found
    title: String,
    searched: String,
    /// The size of a picture, and a small one of it, once that was made
    pub sides: (u32, u32),
    pub small: Option<Picture>,
}

fn as_text(data: &[u8]) -> String {
    String::from_utf8_lossy(data).into_owned()
}

/// `#rrggbb` for what is a color as text
fn color_of(text: &str) -> Option<String> {
    let digits = text.trim().strip_prefix('#')?;
    if !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let long = match digits.len() {
        3 => digits.chars().flat_map(|c| [c, c]).collect(),
        6 | 8 => digits[..6].to_owned(),
        _ => return None,
    };
    Some(format!("#{}", long.to_lowercase()))
}

/// Four numbers of 16 bits: red, green, blue and how opaque it is
fn color_from(data: &[u8]) -> Option<String> {
    let parts = data.as_chunks::<2>().0;
    let [r, g, b, _] = parts else {
        return None;
    };
    let [r, g, b] = [r, g, b].map(|p| u16::from_ne_bytes(*p) >> 8);
    Some(format!("#{r:02x}{g:02x}{b:02x}"))
}

fn is_link(text: &str) -> bool {
    let text = text.trim();
    let starts = ["http://", "https://", "mailto:", "magnet:?", "ftp://"];
    let is_one = !text.contains(char::is_whitespace) && text.len() < 4000;
    let small = text.get(..8).unwrap_or(text).to_lowercase();
    is_one
        && starts
            .iter()
            .any(|s| small.starts_with(s) && text.len() > s.len())
}

impl Entry {
    /// What someone has copied, unless there is nothing in it
    pub fn new(mut forms: Vec<Form>, source: Source, time: i64) -> Option<Self> {
        forms.retain(|f| !f.data.is_empty());
        let get = |kind: &str| forms.iter().find(|f| mime::is_same(&f.kind, kind));
        let has_files = |f: &&Form| !uri::to_paths(&as_text(&f.data)).is_empty();
        let text = get(TEXT).map(|f| as_text(&f.data));
        let text = text.filter(|t| !t.trim().is_empty());
        let kind = if get(URIS).filter(has_files).is_some() {
            Kind::Files
        } else if get(COLOR).is_some_and(|f| color_from(&f.data).is_some()) {
            Kind::Color
        } else if let Some(text) = &text {
            match text {
                text if color_of(text).is_some() => Kind::Color,
                text if is_link(text) => Kind::Link,
                _ => Kind::Text,
            }
        } else if forms.iter().any(|f| f.kind.starts_with("image/")) {
            Kind::Picture
        } else {
            return None;
        };
        let mut entry = Self {
            id: 0,
            kind,
            forms,
            source,
            time,
            is_pinned: false,
            title: String::new(),
            searched: String::new(),
            sides: (0, 0),
            small: None,
        };
        entry.title = entry.line();
        let text: String = entry.text().chars().take(SEARCHED).collect();
        entry.searched = simplify(&format!("{text}\n{}", entry.source.app));
        Some(entry)
    }

    pub fn form(&self, kind: &str) -> Option<&Form> {
        self.forms.iter().find(|f| mime::is_same(&f.kind, kind))
    }

    pub fn picture(&self) -> Option<&Form> {
        self.forms.iter().find(|f| f.kind.starts_with("image/"))
    }

    /// As text only. For files, these are their paths.
    pub fn text(&self) -> String {
        if self.kind == Kind::Files {
            let list = self.form(URIS).map(|f| as_text(&f.data));
            let paths = uri::to_paths(&list.unwrap_or_default());
            let paths = paths.iter().map(|p| one_line(&p.to_string_lossy()));
            return paths.collect::<Vec<_>>().join("\n");
        }
        if let Some(text) = self.form(TEXT) {
            return as_text(&text.data);
        }
        match self.kind {
            Kind::Color => self.color().unwrap_or_default(),
            _ => String::new(),
        }
    }

    fn color(&self) -> Option<String> {
        let own = self.form(COLOR).and_then(|f| color_from(&f.data));
        own.or_else(|| color_of(&as_text(&self.form(TEXT)?.data)))
    }

    pub fn bytes(&self) -> u64 {
        self.forms.iter().map(|f| f.data.len() as u64).sum()
    }

    fn title(&self) -> String {
        match self.sides {
            (width, height) if width > 0 => tr!("Image, {width} × {height}", width, height),
            // They have words of ours in them.
            _ if matches!(self.kind, Kind::Picture | Kind::Files) => self.line(),
            _ => self.title.clone(),
        }
    }

    fn line(&self) -> String {
        let line = |text: &str| {
            let text: String = text.trim().chars().take(TITLE).collect();
            let words: Vec<_> = text.split_whitespace().collect();
            words.join(" ")
        };
        match self.kind {
            Kind::Color => self.color().unwrap_or_default(),
            Kind::Picture => tr!("Image").to_owned(),
            Kind::Files => {
                let text = self.text();
                let mut names = text.lines().map(|p| p.trim_end_matches('/'));
                let first = names.next().unwrap_or_default();
                let first = line(first.rsplit('/').next().unwrap_or(first));
                match names.count() {
                    0 => first,
                    more => trn!(
                        "{name} and {count} more",
                        "{name} and {count} more",
                        more,
                        name = first
                    ),
                }
            }
            Kind::Text | Kind::Link => line(&self.text()),
        }
    }

    pub fn row(&self) -> Row {
        let is_rich = ["text/html", "text/rtf"]
            .iter()
            .any(|k| self.form(k).is_some());
        Row {
            id: self.id,
            kind: self.kind,
            title: self.title(),
            app: self.source.app.clone(),
            icon: self.source.icon.clone(),
            time: self.time,
            bytes: self.bytes(),
            is_pinned: self.is_pinned,
            is_rich: is_rich && self.form(TEXT).is_some(),
        }
    }

    pub fn content(&self) -> Content {
        let text = self.text();
        let shown: String = text.chars().take(MOST_TEXT).collect();
        Content {
            is_cut: shown.len() < text.len(),
            text: shown,
            width: self.sides.0,
            height: self.sides.1,
        }
    }

    /// Whether it is the same thing. Styles don't matter, as some programs give each copy another ID in them.
    fn is_same(&self, other: &Self) -> bool {
        fn what(entry: &Entry) -> Option<&[u8]> {
            let form = match entry.kind {
                Kind::Picture => entry.picture(),
                Kind::Files => entry.form(URIS),
                _ => entry.form(TEXT),
            };
            form.map(|f| &*f.data)
        }
        self.kind == other.kind
            && match self.kind {
                Kind::Color => self.title == other.title,
                _ => what(self) == what(other),
            }
    }

    /// What is offered if someone chooses it
    pub fn offered(&self, is_plain: bool) -> Vec<Form> {
        let text = self.text();
        if is_plain && !text.is_empty() {
            return vec![Form {
                kind: TEXT.to_owned(),
                data: text.into_bytes(),
            }];
        }
        let mut forms = self.forms.clone();
        if self.form(TEXT).is_none() && !text.is_empty() {
            forms.push(Form {
                kind: TEXT.to_owned(),
                data: text.into_bytes(),
            });
        }
        // The one with the most in it comes first.
        let plain = |f: &Form| mime::is_text(&f.kind);
        forms.sort_by_key(plain);
        forms
    }
}

/// The newest one comes first.
#[derive(Default)]
pub struct History {
    entries: Vec<Entry>,
    next: u64,
}

impl History {
    /// Returns the ID that it has now. If it was there already, it comes to the front, and what was old about it
    /// is forgotten, except that someone has pinned it.
    pub fn add(&mut self, mut entry: Entry) -> u64 {
        let old = self.entries.iter().position(|e| e.is_same(&entry));
        if let Some(old) = old.map(|i| self.entries.remove(i)) {
            entry.id = old.id;
            entry.is_pinned |= old.is_pinned;
            if entry.small.is_none() {
                entry.small = old.small;
                entry.sides = old.sides;
            }
        } else if entry.id == 0 || self.get(entry.id).is_some() {
            self.next += 1;
            entry.id = self.next;
        }
        self.next = self.next.max(entry.id);
        let id = entry.id;
        // Those from a disk come in any order.
        let at = self.entries.partition_point(|e| e.time > entry.time);
        self.entries.insert(at, entry);
        id
    }

    pub fn get(&self, id: u64) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id == id)
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut Entry> {
        self.entries.iter_mut().find(|e| e.id == id)
    }

    pub fn all(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter()
    }

    pub fn count(&self) -> usize {
        self.entries.len()
    }

    /// Someone has made use of it, so it comes first.
    pub fn touch(&mut self, id: u64, now: i64) {
        if let Some(at) = self.entries.iter().position(|e| e.id == id) {
            let mut entry = self.entries.remove(at);
            entry.time = now;
            self.entries.insert(0, entry);
        }
    }

    /// Returns whether it was there.
    pub fn remove(&mut self, id: u64) -> bool {
        let count = self.entries.len();
        self.entries.retain(|e| e.id != id);
        self.entries.len() < count
    }

    /// Returns the IDs of those that are gone.
    pub fn clear(&mut self, with_pinned: bool) -> Vec<u64> {
        self.drop_those(|e| with_pinned || !e.is_pinned)
    }

    fn drop_those(&mut self, is_gone: impl Fn(&Entry) -> bool) -> Vec<u64> {
        let gone = self.entries.iter().filter(|e| is_gone(e)).map(|e| e.id);
        let gone: Vec<_> = gone.collect();
        self.entries.retain(|e| !gone.contains(&e.id));
        gone
    }

    /// Forget what is too old, or too much. What is pinned stays, but its size counts. Returns the IDs of those
    /// that are gone.
    pub fn limit(&mut self, settings: &Settings, now: i64) -> Vec<u64> {
        let oldest = match settings.days {
            0 => i64::MIN,
            days => now - i64::from(days) * 86400,
        };
        let most = u64::from(settings.total) * 1_000_000;
        let pinned = self.entries.iter().filter(|e| e.is_pinned);
        let mut bytes: u64 = pinned.map(Entry::bytes).sum();
        let mut count = 0;
        let mut gone = Vec::new();
        for entry in self.entries.iter().filter(|e| !e.is_pinned) {
            count += 1;
            bytes += entry.bytes();
            if count > settings.count || bytes > most || entry.time < oldest {
                // A smaller one after it can still fit.
                bytes -= entry.bytes();
                count -= 1;
                gone.push(entry.id);
            }
        }
        self.entries.retain(|e| !gone.contains(&e.id));
        gone
    }

    /// When the next one is too old
    pub fn next_end(&self, settings: &Settings) -> Option<i64> {
        let ages = self.entries.iter().filter(|e| !e.is_pinned).map(|e| e.time);
        let first = ages.min().filter(|_| settings.days > 0)?;
        Some(first + i64::from(settings.days) * 86400)
    }

    /// Those with all words of a text in them, or of one kind. What is pinned comes first.
    pub fn find(&self, text: &str, kind: Option<Kind>) -> Vec<&Entry> {
        let text = simplify(text);
        let words: Vec<_> = text.split_whitespace().collect();
        let is_it = |e: &&Entry| {
            kind.is_none_or(|k| k == e.kind) && words.iter().all(|w| e.searched.contains(w))
        };
        let mut found: Vec<_> = self.entries.iter().filter(is_it).collect();
        found.sort_by_key(|e| !e.is_pinned);
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form(kind: &str, data: impl Into<Vec<u8>>) -> Form {
        Form {
            kind: kind.to_owned(),
            data: data.into(),
        }
    }

    fn text(text: &str, time: i64) -> Entry {
        let source = Source {
            app: "Café".into(),
            icon: String::new(),
        };
        Entry::new(vec![form("text/plain", text)], source, time).unwrap()
    }

    fn titles(history: &History, find: &str) -> Vec<String> {
        history.find(find, None).iter().map(|e| e.title()).collect()
    }

    #[test]
    fn kinds() {
        let kind =
            |forms: Vec<Form>| Entry::new(forms, Source::default(), 0).map(|e| (e.kind, e.title()));
        let of = |text: &str| kind(vec![form("UTF8_STRING", text)]);
        let is = |kind, title: &str| Some((kind, title.to_owned()));
        assert_eq!(of("  a\n\tb "), is(Kind::Text, "a b"));
        assert_eq!(of(" \n"), None);
        assert_eq!(of("HTTPS://x.org/ä"), is(Kind::Link, "HTTPS://x.org/ä"));
        assert_eq!(of("https://x.org and so on").unwrap().0, Kind::Text);
        assert_eq!(of("#FA0"), is(Kind::Color, "#ffaa00"));
        assert_eq!(of("#hello").unwrap().0, Kind::Text);
        let color: Vec<u8> = [0xffff_u16, 0x8000, 0, 0xffff]
            .iter()
            .flat_map(|n| n.to_ne_bytes())
            .collect();
        assert_eq!(kind(vec![form(COLOR, color)]), is(Kind::Color, "#ff8000"));
        assert_eq!(kind(vec![form(COLOR, "abc")]), None);
        let files = "file:///a/b%20c.png\r\nfile:///d/\r\n";
        assert_eq!(
            kind(vec![form("text/plain", "x"), form(URIS, files)]),
            is(Kind::Files, "b c.png and 1 more")
        );
        assert_eq!(
            kind(vec![
                form(URIS, "https://x.org"),
                form("text/plain", "https://x.org")
            ])
            .unwrap()
            .0,
            Kind::Link
        );
        let picture = vec![form("text/html", "<img>"), form("image/png", "x")];
        assert_eq!(kind(picture), is(Kind::Picture, "Image"));
        assert_eq!(kind(vec![form("text/html", "<b>")]), None);
    }

    #[test]
    fn secrets() {
        assert!(is_secret(&["text/plain", "x-kde-passwordManagerHint"]));
        assert!(is_secret(&["org.nspasteboard.ConcealedType"]));
        assert!(is_secret(&["org.nspasteboard.TransientType"]));
        assert!(!is_secret(&["text/plain", "text/html"]));
    }

    #[test]
    fn what_is_asked_for() {
        let wanted = |types: &[&str], has_pictures| {
            let types: Vec<_> = types.iter().map(|t| (*t).to_owned()).collect();
            wanted(&types, has_pictures)
        };
        let sheet = ["text/html", "image/png", "STRING", "text/plain"];
        assert_eq!(wanted(&sheet, true), ["text/plain", "text/html"]);
        let photo = [
            "image/vnd.byo.pixels",
            "image/webp",
            "image/png",
            "text/html",
        ];
        assert_eq!(wanted(&photo, true), ["text/html", "image/png"]);
        assert_eq!(wanted(&photo, false), ["text/html"]);
        assert_eq!(wanted(&["video/mp4"], true), [""; 0]);
    }

    #[test]
    fn the_same_again_comes_to_the_front() {
        let mut history = History::default();
        let first = history.add(text("a", 1));
        history.get_mut(first).unwrap().is_pinned = true;
        history.add(text("b", 2));
        assert_eq!(history.add(text("a", 3)), first);
        assert_eq!(history.count(), 2);
        assert!(history.get(first).unwrap().is_pinned);
        assert_eq!(history.all().next().unwrap().id, first);
        // One from a disk goes to where it was.
        let mut old = text("c", 0);
        old.id = 99;
        assert_eq!(history.add(old), 99);
        assert_eq!(history.all().last().unwrap().id, 99);
        assert_eq!(history.add(text("d", 4)), 100);
    }

    #[test]
    fn limits() {
        let mut history = History::default();
        for i in 0..5 {
            history.add(text(&format!("{i}"), i * 86400));
        }
        history.get_mut(1).unwrap().is_pinned = true;
        let mut settings = Settings {
            count: 3,
            days: 0,
            ..Settings::default()
        };
        assert_eq!(history.limit(&settings, 0), [2]);
        settings.days = 1;
        assert_eq!(history.next_end(&settings), Some(3 * 86400));
        assert_eq!(history.limit(&settings, 4 * 86400), [3]);
        // One that is too large for what is left doesn't take others with it.
        settings.total = 1;
        settings.days = 0;
        history.add(text(&"x".repeat(1_000_000), 5 * 86400));
        assert_eq!(history.limit(&settings, 5 * 86400).len(), 1);
        assert_eq!(titles(&history, ""), ["0", "4", "3"]);
        assert_eq!(history.clear(false).len(), 2);
        assert_eq!(history.clear(true), [1]);
    }

    #[test]
    fn finding() {
        let mut history = History::default();
        let first = history.add(text("Grüße aus Köln", 1));
        history.add(text("Rechnung", 2));
        assert_eq!(titles(&history, "koln gruß"), ["Grüße aus Köln"]);
        assert_eq!(titles(&history, "cafe").len(), 2);
        assert_eq!(titles(&history, "nothing").len(), 0);
        assert!(history.find("", Some(Kind::Link)).is_empty());
        history.get_mut(first).unwrap().is_pinned = true;
        assert_eq!(titles(&history, "")[0], "Grüße aus Köln");
    }

    #[test]
    fn what_is_pasted() {
        let forms = vec![form("text/plain", "a"), form("text/html", "<b>a</b>")];
        let entry = Entry::new(forms, Source::default(), 0).unwrap();
        assert!(entry.row().is_rich);
        let kinds = |plain| {
            let all = entry.offered(plain);
            all.into_iter().map(|f| f.kind).collect::<Vec<_>>()
        };
        assert_eq!(kinds(false), ["text/html", "text/plain"]);
        assert_eq!(kinds(true), [TEXT]);
        let files = vec![form(URIS, "file:///a%20b\r\n")];
        let entry = Entry::new(files, Source::default(), 0).unwrap();
        assert_eq!(entry.offered(true)[0].data, b"/a b");
        assert_eq!(entry.offered(false).len(), 2);
    }
}
