//! Websites and documents on phones, where the platform has an engine, and no program may bring another one: WebKit on iOS, and
//! WebView on Android. See “Websites” in `platforms/WIDGETS.md`. Documents of others are cleaned here, as for Ladybird.

use std::collections::HashMap;

use byo::pipes::Io;
use byo::protocol::RequestKind;
use byo::{Command, Prop};
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::{Page, Part, Parts};
use byo_kit::props::{get, has};

use crate::html;

/// What the platform can do with a page. Everything else, such as copying, it has in menus of its own.
const MESSAGES: [&str; 7] = [
    "load", "reload", "again", "stop", "back", "forward", "close",
];

/// What people may open. Apps may not be allowed to read files.
const SCHEMES: [&str; 4] = ["http:", "https:", "about:", "data:"];

#[derive(Debug, Clone, Default, PartialEq)]
struct Settings {
    url: String,
    html: Option<String>,
    is_untrusted: bool,
    has_remote: bool,
    is_private: bool,
    scope: String,
    class: String,
    layout: Vec<Prop>,
    events: Vec<String>,
}

fn is_on(props: &[Prop], name: &str) -> bool {
    has(props, name) && get(props, name) != Some("false")
}

impl Settings {
    fn parse(props: &[Prop]) -> Self {
        let text = |name| get(props, name).unwrap_or_default().to_owned();
        let layout = ["width", "height", "order"].into_iter();
        let events = get(props, "events").unwrap_or_default().split([',', ' ']);
        Self {
            url: text("url"),
            html: get(props, "html").map(str::to_owned),
            is_untrusted: is_on(props, "untrusted"),
            has_remote: is_on(props, "remote-content"),
            is_private: is_on(props, "private"),
            scope: text("scope"),
            class: text("class"),
            layout: layout
                .filter_map(|name| Some(val(name, get(props, name)?)))
                .collect(),
            events: events.map(str::to_owned).collect(),
        }
    }

    /// Whether it is the same page, which only looks different
    fn has_same_page(&self, other: &Self) -> bool {
        let page = |s: &Self| (s.url.clone(), s.html.clone(), s.is_untrusted, s.has_remote);
        page(self) == page(other) && self.is_private == other.is_private
    }
}

/// What the platform gets
#[derive(Debug, Clone, Default, PartialEq)]
struct Source {
    url: String,
    html: Option<String>,
}

struct View {
    /// Objects of it are called after that.
    number: u64,
    settings: Settings,
    source: Source,
    /// Counts what was opened, so that the same page can be opened again, and nobody is told about the one before
    opened: u64,
    /// The last thing that the page has to do, and how many there were
    wish: (u64, &'static str),
    /// Pictures that were left out, until the app knows it
    blocked: usize,
    /// There is something to see, so what the app has put there isn't needed any more.
    is_shown: bool,
    parts: Parts,
}

impl View {
    fn id(&self, part: &str) -> String {
        format!("w{}-{part}", self.number)
    }

    fn open(&mut self) {
        let settings = &self.settings;
        self.blocked = 0;
        self.source = match &settings.html {
            Some(text) if settings.is_untrusted => {
                let clean = html::clean(text, settings.has_remote);
                self.blocked = clean.blocked;
                Source {
                    url: String::new(),
                    html: Some(clean.html),
                }
            }
            Some(text) => Source {
                url: String::new(),
                html: Some(text.clone()),
            },
            None => Source {
                url: settings.url.clone(),
                html: None,
            },
        };
        if !self.source.url.is_empty() && !may_open(&self.source.url) {
            tracing::warn!("only websites can be opened, and not files");
            self.source.url.clear();
        }
        self.opened += 1;
        self.is_shown = false;
    }

    fn root(&self) -> Vec<Prop> {
        let class = format!("relative overflow-clip {}", self.settings.class);
        let mut props = vec![val("class", class)];
        props.extend_from_slice(&self.settings.layout);
        props
    }

    fn page(&self) -> Vec<Prop> {
        let settings = &self.settings;
        let mut props = vec![
            val("widget", "web"),
            val("class", "absolute inset-0"),
            val("opened", self.opened.to_string()),
        ];
        match &self.source.html {
            Some(html) => props.push(val("html", &**html)),
            None => props.push(val("url", &*self.source.url)),
        }
        // Documents of others can't do anything, and those of apps don't keep anything.
        let is_document = self.source.html.is_some();
        props.extend((!settings.is_untrusted).then(|| flag("scripts")));
        props.extend((!settings.is_untrusted || settings.has_remote).then(|| flag("network")));
        props.extend((is_document || settings.is_private).then(|| flag("private")));
        props.extend((!settings.scope.is_empty()).then(|| val("scope", &*settings.scope)));
        let (count, what) = self.wish;
        props.extend((count > 0).then(|| val("do", format!("{count} {what}"))));
        props
    }

    fn parts(&self) -> Vec<Part> {
        let still = (!self.is_shown).then(|| {
            Part::new("view", self.id("still"), |id, page| {
                let class = "absolute inset-0 flex flex-col";
                page.view(id, class, |page| page.slot("_", |_| ()));
            })
        });
        let has_page = self.source.html.is_some() || !self.source.url.is_empty();
        let web = has_page.then(|| {
            let props = self.page();
            Part::new("native", self.id("page"), |id, page| {
                page.put("native", id, &props);
            })
        });
        web.into_iter().chain(still).collect()
    }

    fn wants(&self, event: &str) -> bool {
        self.settings.events.iter().any(|e| e == event)
    }
}

fn may_open(url: &str) -> bool {
    let start = url.get(..8.min(url.len())).unwrap_or_default();
    let start = start.to_ascii_lowercase();
    SCHEMES.iter().any(|s| start.starts_with(s))
}

struct Pages {
    out: SharedOut,
    /// By the ID of the `web-view`
    views: HashMap<String, View>,
    next: u64,
    sequences: HashMap<&'static str, u64>,
}

impl Pages {
    fn new(out: SharedOut) -> Self {
        out.batch(|em| {
            em.claim("web-view")?;
            let messages = MESSAGES.map(|name| format!("web-view?{name}"));
            em.handle_many(&messages.each_ref().map(String::as_str))
        });
        Self {
            out,
            views: HashMap::new(),
            next: 0,
            sequences: HashMap::new(),
        }
    }

    fn tell(&mut self, id: &str, kind: &'static str, props: &[Prop]) {
        let next = self.sequences.entry(kind).or_default();
        let seq = *next;
        *next += 1;
        self.out.batch(|em| em.event(kind, seq, id, props));
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Request {
                kind: RequestKind::Expand,
                seq,
                targets,
                props,
            } => {
                let id = targets.first().map(|t| t.to_string()).unwrap_or_default();
                self.expand(seq, id, &props);
            }
            Command::Request { kind, seq, .. } => self
                .out
                .batch(|em| em.response(kind.as_str(), seq, &[val("error", "unhandled")])),
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                self.out
                    .batch(|em| em.ack(kind.as_str(), seq, &[val("handled", "true")]));
                self.hear(kind.as_str(), &id, &props);
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } => self.message(kind.as_str(), &target, &props),
            Command::Destroy { id, .. } => drop(self.views.remove(id.as_ref())),
            _ => {}
        }
    }

    fn expand(&mut self, seq: u64, id: String, props: &[Prop]) {
        let settings = Settings::parse(props);
        let view = match self.views.entry(id.clone()) {
            std::collections::hash_map::Entry::Occupied(known) => {
                let view = known.into_mut();
                let is_same = view.settings.has_same_page(&settings);
                view.settings = settings;
                if !is_same {
                    view.open();
                }
                view
            }
            std::collections::hash_map::Entry::Vacant(new) => {
                self.next += 1;
                let view = new.insert(View {
                    number: self.next,
                    settings,
                    source: Source::default(),
                    opened: 0,
                    wish: (0, ""),
                    blocked: 0,
                    is_shown: false,
                    parts: Parts::default(),
                });
                view.open();
                view
            }
        };
        let (root, parts) = (view.id("root"), view.parts());
        // They are in there now, so only what changes later has to be sent.
        view.parts = Parts::default();
        view.parts.update(&root, parts.clone(), &mut Page::new(()));
        let mut page = Page::new(());
        page.put_with("view", &root, &view.root(), |page| {
            parts.into_iter().for_each(|part| part.draw(page));
        });
        let blocked = std::mem::take(&mut view.blocked);
        let wants = blocked > 0 && view.wants("blocked");
        self.out
            .batch(|em| em.expanded_with(seq, |em| em.raw(&page.commands)));
        if wants {
            self.tell(&id, "blocked", &[val("pictures", blocked.to_string())]);
        }
    }

    fn update(&mut self, id: &str) {
        if let Some(view) = self.views.get_mut(id) {
            let (root, parts) = (view.id("root"), view.parts());
            let mut page = Page::new(());
            view.parts.update(&root, parts, &mut page);
            page.send(&self.out);
        }
    }

    fn message(&mut self, kind: &str, id: &str, props: &[Prop]) {
        if kind == "close" {
            // The platform doesn't say whether someone has typed something there.
            return self.tell(&id.to_owned(), "close", &[]);
        }
        let Some(view) = self.views.get_mut(id) else {
            return;
        };
        match MESSAGES.iter().find(|name| **name == kind) {
            Some(&"load") => {
                view.settings.url = get(props, "url").unwrap_or_default().to_owned();
                view.settings.html = None;
                view.open();
            }
            Some(&"again") => view.open(),
            Some(what) => view.wish = (view.wish.0 + 1, what),
            None => return,
        }
        self.update(id);
    }

    /// What the platform says about a page
    fn hear(&mut self, kind: &str, part: &str, props: &[Prop]) {
        let own = byo_kit::objects::local(part);
        let found = self.views.iter().find(|(_, v)| v.id("page") == own);
        let Some(id) = found.map(|(id, _)| id.clone()) else {
            return;
        };
        let view = self.views.get_mut(&id).expect("it was found");
        if get(props, "opened") != Some(view.opened.to_string().as_str()) {
            return;
        }
        match kind {
            "page" => {
                let error = get(props, "error");
                let is_shown = !is_on(props, "loading") && error.is_none();
                let is_new = is_shown && !view.is_shown;
                view.is_shown |= is_shown;
                let is_document = view.source.html.is_some();
                let mut state: Vec<Prop> = Vec::new();
                for name in ["url", "title"] {
                    // Where a document is from is nothing that says anything.
                    let value = get(props, name).filter(|_| !is_document || name == "title");
                    let value = byo_kit::plain::line(value.unwrap_or_default(), 4096);
                    state.push(val(name, value));
                }
                state.extend(error.map(|_| val("error", "failed")));
                for name in ["loading", "back", "forward"] {
                    state.extend(is_on(props, name).then(|| flag(name)));
                }
                let wants = view.wants("state");
                if is_new {
                    self.update(&id);
                }
                if wants {
                    self.tell(&id, "state", &state);
                }
            }
            "link" => {
                let url = get(props, "url").unwrap_or_default();
                let (url, reason) = match &view.source.html {
                    Some(_) if view.settings.is_untrusted => (html::link_of(url), "document"),
                    Some(_) => (html::own_link_of(url), "document"),
                    None => {
                        let url = byo_kit::plain::line(url, 4096);
                        let is_window = get(props, "reason") == Some("window");
                        (Some(url), if is_window { "window" } else { "scope" })
                    }
                };
                if let Some(url) = url.filter(|_| view.wants("link")) {
                    self.tell(&id, "link", &[val("url", url), val("reason", reason)]);
                }
            }
            _ => {}
        }
    }
}

pub fn run(io: Io, _args: Vec<String>) -> i32 {
    let mut pages = Pages::new(SharedOut::new(io.output));
    byo_kit::input::read_from(io.input, |commands| {
        commands.into_iter().for_each(|c| pages.command(c));
    });
    0
}

#[cfg(test)]
mod tests {
    use byo::parser::parse;
    use byo_kit::out::test_out;

    use super::*;

    fn pages() -> (Pages, impl Fn(&mut Pages, &str) -> String) {
        let (out, take) = test_out();
        let pages = Pages::new(out);
        let send = move |pages: &mut Pages, commands: &str| {
            for command in parse(commands).unwrap() {
                pages.command(command);
            }
            take()
        };
        (pages, send)
    }

    #[test]
    fn mails_are_cleaned_and_their_links_only_told() {
        let (mut pages, send) = pages();
        let html =
            "<a href='https://b.org/'>x</a><script>y</script><img src='https://b.org/p.png'>";
        let out = send(
            &mut pages,
            &format!(
                "?expand 0 mail:v kind=web-view untrusted html=\"{html}\" events=\"state,link,blocked\" class=\"flex-1\""
            ),
        );
        assert!(
            out.contains("widget=web") && !out.contains("script"),
            "{out}"
        );
        assert!(!out.contains("network") && out.contains("private"), "{out}");
        assert!(out.contains("!blocked 0 mail:v pictures=1"), "{out}");

        let link = format!("{}{}", html::LINK, byo_kit::uri::encode(b"https://b.org/"));
        let out = send(
            &mut pages,
            &format!("!link 0 webview:w1-page opened=1 url=\"{link}\""),
        );
        assert!(
            out.contains("!link 0 mail:v") && out.contains("b.org/"),
            "{out}"
        );
        // Something else than a link of ours was never in there.
        let out = send(
            &mut pages,
            "!link 1 webview:w1-page opened=1 url=\"file:///etc/passwd\"",
        );
        assert!(!out.contains("!link"), "{out}");

        let out = send(
            &mut pages,
            "!page 0 webview:w1-page opened=1 url=about:blank",
        );
        assert!(
            out.contains("-view w1-still") && out.contains("!state 0 mail:v"),
            "{out}"
        );
        assert!(!out.contains("about:blank"), "{out}");
    }

    #[test]
    fn websites_can_go_back_and_files_are_never_opened() {
        let (mut pages, send) = pages();
        let view = "?expand 0 a:v kind=web-view events=state url=";
        let out = send(&mut pages, &format!("{view}\"https://a.org/\""));
        assert!(out.contains("scripts") && out.contains("opened=1"), "{out}");
        let out = send(&mut pages, ".back a:v");
        assert!(out.contains("do=\"1 back\""), "{out}");
        // The same page isn't opened again, just because something else has changed.
        let out = send(
            &mut pages,
            &format!("{view}\"https://a.org/\" class=\"p-2\""),
        );
        assert!(out.contains("opened=1"), "{out}");
        let out = send(&mut pages, ".load a:v url=\"File:///etc/passwd\"");
        assert!(
            out.contains("-native w1-page") && !out.contains("passwd"),
            "{out}"
        );
        // News of a page that isn't there any more
        let out = send(&mut pages, "!page 0 webview:w1-page opened=1 title=Old");
        assert!(!out.contains("!state"), "{out}");
    }
}
