//! What others have sent to be drawn: only some types and props are possible, and what moves by itself is worked out here.

use std::collections::HashMap;

use byo::parser::parse;
use byo::{Command, Prop};
use byo_kit::out::{flag, val};
use byo_kit::plain;
use byo_kit::props::get;
use jiff::Timestamp;
use jiff::tz::TimeZone;

/// What is longer isn't read at all.
pub const LONGEST: usize = 512 * 1024;
const MOST_ENTRIES: usize = 200;
/// In one entry
const MOST_NODES: usize = 400;
const DEEPEST: usize = 24;
const LONGEST_TEXT: usize = 4000;
/// In pixels for one side
const LARGEST_PICTURE: f64 = 600.0;

/// An object that someone wants to have drawn
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Node {
    pub kind: String,
    pub id: String,
    pub props: Vec<Prop>,
    pub children: Vec<Node>,
}

/// What there is from a time on
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Entry {
    pub at: i64,
    /// For the frame
    pub class: String,
    /// What the frame opens if it is pressed
    pub open: String,
    /// An icon that there is already, for the icon of an app. What is in `nodes` is only shown without it.
    pub name: String,
    /// What is behind that if apps are on tiles
    pub background: String,
    /// How much is new in an app, for its badge
    pub badge: String,
    pub nodes: Vec<Node>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Timeline {
    /// By time
    pub entries: Vec<Entry>,
}

/// What something does if it is pressed
#[derive(Debug, Clone, PartialEq)]
pub enum Does {
    /// The provider is told.
    Action {
        action: String,
        value: String,
    },
    Open(String),
}

/// An object as the compositor and other daemons know it
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Element {
    pub kind: &'static str,
    pub id: String,
    pub props: Vec<Prop>,
    pub children: Vec<Element>,
}

/// What an `entry` can have
const ENTRY: [&str; 6] = ["at", "class", "open", "name", "background", "badge"];

/// The types that there are, and the props that each of them can have
const TYPES: [(&str, &[&str]); 14] = [
    (
        "view",
        &[
            "class", "action", "value", "open", "hidden", "enter", "exit", "tooltip",
        ],
    ),
    ("text", &["content", "class", "spans", "hidden"]),
    ("icon", &["name", "size", "class", "accent", "hidden"]),
    (
        "button",
        &[
            "label", "icon", "sign", "variant", "size", "tone", "disabled", "pressed", "class",
            "action", "value", "open", "hidden",
        ],
    ),
    (
        "switch",
        &["label", "checked", "disabled", "class", "action", "hidden"],
    ),
    (
        "checkbox",
        &["label", "checked", "disabled", "class", "action", "hidden"],
    ),
    (
        "slider",
        &[
            "label", "min", "max", "step", "value", "plain", "disabled", "class", "action",
            "hidden",
        ],
    ),
    (
        "progress-bar",
        &[
            "label", "detail", "value", "max", "state", "class", "hidden",
        ],
    ),
    (
        "thumbnail",
        &["path", "size", "width", "height", "fill", "class", "hidden"],
    ),
    (
        "time",
        &[
            "format", "zone", "until", "since", "style", "class", "hidden",
        ],
    ),
    ("dial", &["period", "zone", "from", "class", "hidden"]),
    ("gauge", &["since", "until", "class", "bar", "hidden"]),
    (
        "picture",
        &[
            "svg", "png", "width", "height", "class", "hidden", "action", "value", "open",
        ],
    ),
    ("line", &["class"]),
];

/// Classes that could show what is someone else's, or leave the widget
fn is_allowed(class: &str) -> bool {
    let plain = class.rsplit(':').next().unwrap_or(class);
    let is_in_brackets = class.contains("[");
    !(plain == "fixed"
        || plain.starts_with("backdrop-")
        || (is_in_brackets && (class.contains('$') || class.contains("url("))))
}

fn classes(text: &str) -> String {
    let all = text.split_whitespace().filter(|c| is_allowed(c));
    all.collect::<Vec<_>>().join(" ")
}

fn local_id(id: &str) -> Option<&str> {
    (!id.is_empty() && !id.contains(':') && !id.starts_with('_')).then_some(id)
}

struct Reader {
    commands: std::vec::IntoIter<Command>,
    left: usize,
}

impl Reader {
    /// All up to the next `}`
    fn nodes(&mut self, path: &str, depth: usize) -> Result<Vec<Node>, String> {
        if depth > DEEPEST {
            return Err("it is too deep".into());
        }
        let mut all: Vec<Node> = Vec::new();
        // Of something that isn't known
        let mut is_skipped = false;
        loop {
            match self.commands.next() {
                None | Some(Command::Pop) => return Ok(all),
                Some(Command::Upsert { kind, id, props }) => {
                    self.left = self.left.checked_sub(1).ok_or("it has too many objects")?;
                    let known = TYPES.iter().find(|(name, _)| *name == &*kind);
                    let is_entry = depth == 0 && kind == "entry";
                    is_skipped = known.is_none() && !is_entry;
                    if is_skipped {
                        tracing::debug!("widgets can't have a {kind}");
                        continue;
                    }
                    // The same place has the same ID in the next entry, so that it can move there.
                    let id = local_id(&id)
                        .map_or_else(|| format!("{path}-{}", all.len()), str::to_owned);
                    let allowed: &[&str] = known.map_or(&ENTRY, |k| k.1);
                    let props = props.into_iter().filter(|p| allowed.contains(&p.key()));
                    all.push(Node {
                        kind: kind.to_string(),
                        id,
                        props: props.filter_map(clean).collect(),
                        children: Vec::new(),
                    });
                }
                Some(Command::Push { slot: None }) => {
                    let path = all.last().map_or(path, |n| n.id.as_str()).to_owned();
                    let children = self.nodes(&path, depth + 1)?;
                    if let Some(last) = all.last_mut().filter(|_| !is_skipped) {
                        last.children = children;
                    }
                }
                Some(other) => return Err(format!("only “+” is possible, not {other:?}")),
            }
        }
    }
}

fn clean(prop: Prop) -> Option<Prop> {
    let Prop::Value { key, value } = &prop else {
        return matches!(prop, Prop::Boolean { .. }).then_some(prop);
    };
    let value = match &**key {
        "class" | "bar" | "enter" | "exit" => classes(value),
        "content" | "label" | "detail" | "tooltip" => plain::lines(value, LONGEST_TEXT),
        // These are drawn here, or are words that say what to do.
        "svg" | "png" => value.to_string(),
        // Nobody can show what is someone else's.
        _ if value.contains('$') => return None,
        _ => plain::line(value, LONGEST_TEXT),
    };
    Some(val(key, value))
}

/// What would be left out
pub fn check(text: &str) -> Result<(), String> {
    let all = Timeline::read(text)?;
    if all.entries.is_empty() {
        return Err("there is nothing in it".into());
    }
    for command in parse(text).map_err(|e| e.to_string())? {
        let Command::Upsert { kind, id, props } = command else {
            continue;
        };
        let known = TYPES.iter().find(|(name, _)| *name == &*kind);
        let known = match known {
            Some((_, props)) => props,
            None if kind == "entry" => &ENTRY[..],
            None => return Err(format!("there is no {kind} in widgets")),
        };
        if let Some(prop) = props.iter().find(|p| !known.contains(&p.key())) {
            return Err(format!("{kind} {id} can't have {}", prop.key()));
        }
        let class = get(&props, "class").unwrap_or_default();
        if let Some(class) = class.split_whitespace().find(|c| !is_allowed(c)) {
            return Err(format!("{kind} {id} can't have the class {class}"));
        }
    }
    Ok(())
}

impl Timeline {
    /// `+entry e at=… { … }` for each time, or only what there is always
    pub fn read(text: &str) -> Result<Self, String> {
        if text.len() > LONGEST {
            return Err("it is too long".into());
        }
        let commands = parse(text).map_err(|e| e.to_string())?;
        let mut reader = Reader {
            commands: commands.into_iter(),
            left: MOST_ENTRIES * 8,
        };
        reader.left = reader.left.max(MOST_NODES * 8);
        let nodes = reader.nodes("n", 0)?;
        if reader.commands.next().is_some() {
            return Err("there is one “}” too many".into());
        }
        let is_plain = nodes.iter().all(|n| n.kind != "entry");
        let mut entries: Vec<Entry> = match is_plain {
            true if nodes.is_empty() => Vec::new(),
            true => vec![Entry {
                nodes,
                ..Entry::default()
            }],
            false => {
                let entries = nodes.into_iter().filter(|n| n.kind == "entry");
                let entries = entries.take(MOST_ENTRIES).map(|n| {
                    let text = |name| get(&n.props, name).unwrap_or_default().to_owned();
                    Entry {
                        at: text("at").parse().unwrap_or(0),
                        class: text("class"),
                        open: text("open"),
                        name: text("name"),
                        background: text("background"),
                        badge: text("badge"),
                        nodes: n.children,
                    }
                });
                entries.collect()
            }
        };
        entries.sort_by_key(|e| e.at);
        Ok(Self { entries })
    }

    /// What is to be shown now
    pub fn now(&self, now: i64) -> Option<&Entry> {
        let current = self.entries.iter().rev().find(|e| e.at <= now);
        current.or(self.entries.first())
    }

    /// When there is something else
    pub fn next(&self, now: i64) -> Option<i64> {
        self.entries.iter().map(|e| e.at).find(|at| *at > now)
    }
}

/// Everything that is needed to work out what an entry looks like at a time
pub struct Lower<'a> {
    /// At the start of all IDs
    pub prefix: &'a str,
    pub now: i64,
    /// What the hands of clocks are turned from
    pub base: i64,
    /// Icons are drawn for 128 pixels, and everything in them is as much smaller as they are.
    pub scale: f64,
    /// It is on something dark, whatever the colors of everything else are.
    pub is_dark: bool,
    /// An icon can't have icons of apps in it, which could be itself.
    pub is_icon: bool,
    /// Gives an image for a drawing or a picture, and how large it is.
    pub image: &'a mut dyn FnMut(&str, bool, (f64, f64)) -> Option<Prop>,
    pub does: HashMap<String, Does>,
    /// When it has to be worked out again
    pub next: Option<i64>,
}

/// Numbers in `[12px]` as much larger or smaller
fn scaled(class: &str, scale: f64) -> String {
    let mut out = String::new();
    for token in class.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        let Some((start, rest)) = token.split_once('[') else {
            out.push_str(token);
            continue;
        };
        let number = rest.strip_suffix("px]").and_then(|n| n.parse::<f64>().ok());
        match number {
            Some(number) => out.push_str(&format!("{start}[{:.2}px]", number * scale)),
            None => out.push_str(token),
        }
    }
    out
}

/// Colors for text on something dark
fn on_dark(class: &str) -> String {
    let of = |token: &str| match token {
        "text-fg" => "text-white".to_owned(),
        "text-fg-muted" => "text-white/70".to_owned(),
        "text-fg-faint" => "text-white/50".to_owned(),
        "bg-control" | "bg-hover" => "bg-white/15".to_owned(),
        other => other.to_owned(),
    };
    class
        .split_whitespace()
        .map(of)
        .collect::<Vec<_>>()
        .join(" ")
}

fn number(props: &[Prop], name: &str) -> Option<i64> {
    byo_kit::props::number(props, name).map(|n| n as i64)
}

fn zone(props: &[Prop]) -> TimeZone {
    get(props, "zone")
        .and_then(|z| TimeZone::get(z).ok())
        .unwrap_or_else(TimeZone::system)
}

/// How long until the next multiple of `step`, on the clock of a zone
fn until_next(now: i64, offset: i64, step: i64) -> i64 {
    now + step - (now + offset).rem_euclid(step)
}

/// Seconds as on a timer: `1:02:03` or `2:03`
fn left(seconds: i64) -> String {
    byo_kit::formats::clock(seconds.max(0) as u64)
}

/// Seconds in a few words: `2 h 5 min`
fn words(seconds: i64) -> String {
    let minutes = (seconds.max(0) + 59) / 60;
    match (minutes / 1440, minutes / 60 % 24, minutes % 60) {
        (0, 0, m) => format!("{m} min"),
        (0, h, 0) => format!("{h} h"),
        (0, h, m) => format!("{h} h {m} min"),
        (1, 0, _) => "1 day".to_owned(),
        (1, h, _) => format!("1 day {h} h"),
        (d, ..) => format!("{d} days"),
    }
}

impl Lower<'_> {
    fn again(&mut self, at: i64) {
        self.next = Some(self.next.map_or(at, |n| n.min(at)));
    }

    /// The text of a `time`
    fn time(&mut self, props: &[Prop]) -> String {
        let is_words = get(props, "style") == Some("words");
        let pair = match (number(props, "until"), number(props, "since")) {
            (Some(until), _) => Some(until - self.now),
            (None, Some(since)) => Some(self.now - since),
            _ => None,
        };
        if let Some(seconds) = pair {
            let is_over = seconds <= 0 && number(props, "until").is_some();
            if !is_over {
                let step = if is_words { 60 } else { 1 };
                self.again(self.now + step);
            }
            return if is_words {
                words(seconds)
            } else {
                left(seconds)
            };
        }
        let zone = zone(props);
        let format = get(props, "format").unwrap_or("%H:%M");
        let time = Timestamp::from_second(self.now).unwrap_or_default();
        let has_seconds = ["%S", "%T", "%s", "%c", "%r"]
            .iter()
            .any(|s| format.contains(s));
        let time = time.to_zoned(zone);
        let offset = i64::from(time.offset().seconds());
        self.again(until_next(
            self.now,
            offset,
            if has_seconds { 1 } else { 60 },
        ));
        let format = byo_kit::formats::shown(format);
        let text = jiff::fmt::strtime::format(&format, &time);
        plain::line(&text.unwrap_or_default().to_string(), 200)
    }

    /// How far a `dial` is turned, in degrees
    fn angle(&mut self, props: &[Prop]) -> f64 {
        let period = number(props, "period").unwrap_or(60).clamp(1, 366 * 86400);
        let offset = match number(props, "from") {
            Some(from) => -from,
            None => {
                let time = Timestamp::from_second(self.now).unwrap_or_default();
                i64::from(zone(props).to_offset(time).seconds())
            }
        };
        // So often that one sees it move, and no more
        let step = (period / 360).clamp(1, 600);
        self.again(until_next(self.now, offset, step));
        // It doesn't go back at the end of a turn, so it can have a transition.
        let begin = (self.base + offset).div_euclid(period) * period;
        let turned = (self.now + offset - begin).div_euclid(step) * step;
        turned as f64 * 360.0 / period as f64
    }

    fn class(&self, class: &str) -> String {
        let class = match self.scale == 1.0 {
            true => class.to_owned(),
            false => scaled(class, self.scale),
        };
        if self.is_dark { on_dark(&class) } else { class }
    }

    pub fn nodes(&mut self, nodes: &[Node]) -> Vec<Element> {
        nodes.iter().filter_map(|n| self.node(n)).collect()
    }

    fn node(&mut self, node: &Node) -> Option<Element> {
        let id = format!("{}{}", self.prefix, node.id);
        let text = |name| get(&node.props, name).unwrap_or_default();
        let action = text("action");
        let does = match (action, text("open")) {
            ("", "") => None,
            ("", address) => Some(Does::Open(address.to_owned())),
            (action, _) => Some(Does::Action {
                action: action.to_owned(),
                value: text("value").to_owned(),
            }),
        };
        let class = self.class(text("class"));
        let is_hidden = node.props.iter().any(|p| p.key() == "hidden");
        let mut props: Vec<Prop> = Vec::new();
        let mut children = Vec::new();
        let own = |names: &[&str]| -> Vec<Prop> {
            let own = node.props.iter().filter(|p| names.contains(&p.key()));
            own.cloned().collect()
        };
        let kind = match node.kind.as_str() {
            "view" => {
                props = own(&["enter", "exit", "tooltip"]);
                props.push(val("class", class));
                children = self.nodes(&node.children);
                "view"
            }
            "line" => {
                let class = format!("h-px w-full shrink-0 bg-line-faint {class}");
                props.push(val("class", class));
                "view"
            }
            "text" => {
                props = own(&["content", "spans"]);
                props.push(val("class", class));
                "text"
            }
            "time" => {
                props.push(val("content", self.time(&node.props)));
                props.push(val("class", class));
                "text"
            }
            "dial" => {
                let angle = self.angle(&node.props);
                props.push(val("class", format!("{class} rotate-[{angle:.1}deg]")));
                children = self.nodes(&node.children);
                "view"
            }
            "gauge" => {
                let (since, until) = (number(&node.props, "since")?, number(&node.props, "until")?);
                let whole = (until - since).max(1);
                let share = ((self.now - since) as f64 / whole as f64).clamp(0.0, 1.0);
                if self.now < until {
                    self.again(self.now + (whole / 200).clamp(1, 600));
                }
                let class = format!("overflow-clip rounded-full {class}");
                props.push(val("class", class));
                let bar = match text("bar") {
                    "" => "bg-accent".to_owned(),
                    bar => self.class(bar),
                };
                let class = format!("h-full rounded-full {bar}");
                children.push(Element {
                    kind: "view",
                    id: format!("{id}-bar"),
                    props: vec![
                        val("width", format!("{:.2}%", share * 100.0)),
                        val("class", class),
                    ],
                    children: Vec::new(),
                });
                "view"
            }
            "picture" => {
                let side = |name| {
                    let side = byo_kit::props::number(&node.props, name).unwrap_or(32.0);
                    side.clamp(1.0, LARGEST_PICTURE) * self.scale
                };
                let (width, height) = (side("width"), side("height"));
                let (data, is_svg) = match text("svg") {
                    "" => (text("png"), false),
                    svg => (svg, true),
                };
                props.extend((self.image)(data, is_svg, (width, height)));
                props.push(val("width", format!("{width:.1}")));
                props.push(val("height", format!("{height:.1}")));
                props.push(val("class", format!("shrink-0 {class}")));
                "view"
            }
            "icon" => {
                let names = text("name").split_whitespace();
                let names = names.filter(|n| !self.is_icon || !n.starts_with("app:"));
                props.push(val("name", names.collect::<Vec<_>>().join(" ")));
                let size = number(&node.props, "size").unwrap_or(16) as f64 * self.scale;
                props.push(val("size", size.round().clamp(8.0, 512.0).to_string()));
                props.extend(own(&["accent"]));
                // A symbol in several colors gets white parts then, too, where its blue would be hard to see.
                let ink = match class.split_whitespace().any(|c| c == "text-white") {
                    true => " inside-fg-white",
                    false => "",
                };
                props.push(val("class", format!("{class}{ink}")));
                "icon"
            }
            other => {
                let (kind, known) = TYPES.iter().find(|(name, _)| *name == other)?;
                let only_here = ["action", "open", "class", "hidden"];
                let is_button = *kind == "button";
                let names = known
                    .iter()
                    .filter(|n| !only_here.contains(n) && !(is_button && **n == "value"));
                props = own(&names.copied().collect::<Vec<_>>());
                if !class.is_empty() {
                    props.push(val("class", class));
                }
                kind
            }
        };
        if let Some(does) = does.filter(|_| !self.is_icon) {
            if kind == "view" {
                props.push(val("events", "click"));
                props.push(val("cursor", "pointer"));
            }
            self.does.insert(id.clone(), does);
        }
        props.extend(is_hidden.then(|| flag("hidden")));
        Some(Element {
            kind,
            id,
            props,
            children,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lower(text: &str, now: i64, f: impl FnOnce(&mut Lower)) -> (Vec<Element>, Option<i64>) {
        let timeline = Timeline::read(text).unwrap();
        let mut lower = Lower {
            prefix: "w1-",
            now,
            base: now,
            scale: 1.0,
            is_dark: false,
            is_icon: false,
            image: &mut |_, _, _| Some(val("background-image", "$img(1)")),
            does: HashMap::new(),
            next: None,
        };
        f(&mut lower);
        let nodes = lower.nodes(&timeline.now(now).unwrap().nodes);
        (nodes, lower.next)
    }

    fn prop<'a>(element: &'a Element, name: &str) -> &'a str {
        get(&element.props, name).unwrap_or_default()
    }

    #[test]
    fn what_isnt_allowed_is_left_out() {
        let text = "+view a class=\"p-2 fixed bg-[url(x)] text-[$view(b)]\" events=keydown background-image=\"$view(b)\" {
            +text notes:secret content=Hi
            +tty t { +text inside content=x }
            +buffer b path=/etc/passwd
            +icon i name=\"$img(1)\"
        }";
        let nodes = Timeline::read(text).unwrap().entries.remove(0).nodes;
        assert_eq!(nodes[0].props, [val("class", "p-2")]);
        let kinds: Vec<_> = nodes[0]
            .children
            .iter()
            .map(|n| (&*n.kind, &*n.id))
            .collect();
        assert_eq!(kinds, [("text", "a-0"), ("icon", "i")]);
        assert!(nodes[0].children[1].props.is_empty());
        for wrong in [
            "-view a",
            "#claim view",
            "+view a }",
            "?expand 0 a",
            "@view a hidden",
            "+view",
        ] {
            assert!(Timeline::read(wrong).is_err(), "{wrong}");
        }
        let deep = "+view a {".repeat(100) + &"}".repeat(100);
        assert!(Timeline::read(&deep).is_err());
        assert!(Timeline::read(&"+view _ ".repeat(5000)).is_err());
    }

    #[test]
    fn entries_follow_each_other() {
        let all = Timeline::read(
            "+entry b at=200 { +text t content=two } +entry a at=100 class=p-0 { +text t content=one }",
        )
        .unwrap();
        let text = |now| prop_of(&all.now(now).unwrap().nodes[0]).to_owned();
        fn prop_of(node: &Node) -> &str {
            get(&node.props, "content").unwrap()
        }
        assert_eq!(text(50), "one");
        assert_eq!(text(150), "one");
        assert_eq!(text(200), "two");
        assert_eq!(
            (all.next(50), all.next(100), all.next(200)),
            (Some(100), Some(200), None)
        );
        assert_eq!(Timeline::read("").unwrap().now(0), None);
    }

    #[test]
    fn clocks_go_on() {
        let clock = "+time t format=\"%H:%M\" zone=UTC +time s format=\"%H:%M:%S\" zone=UTC";
        let (nodes, next) = lower(clock, 3_725, |_| ());
        assert_eq!(prop(&nodes[0], "content"), "01:02");
        assert_eq!(prop(&nodes[1], "content"), "01:02:05");
        assert_eq!(next, Some(3_726));
        let (_, next) = lower("+time t format=\"%H:%M\" zone=UTC", 3_725, |_| ());
        assert_eq!(next, Some(3_780));
        // The time in Nepal is 45 minutes off.
        let (nodes, next) = lower("+time t format=\"%H:%M\" zone=Asia/Kathmandu", 0, |_| ());
        assert_eq!(prop(&nodes[0], "content"), "05:30");
        assert_eq!(next, Some(60));
    }

    #[test]
    fn what_is_left() {
        let (nodes, next) = lower(
            "+time t until=1100 +time u until=8200 style=words",
            1000,
            |_| (),
        );
        assert_eq!(prop(&nodes[0], "content"), "1:40");
        assert_eq!(prop(&nodes[1], "content"), "2 h");
        assert_eq!(next, Some(1001));
        // It is over, and nothing changes any more.
        let (nodes, next) = lower("+time t until=900", 1000, |_| ());
        assert_eq!((prop(&nodes[0], "content"), next), ("0:00", None));
        assert_eq!(
            prop(&lower("+time t since=900", 1000, |_| ()).0[0], "content"),
            "1:40"
        );
    }

    #[test]
    fn hands_never_go_back() {
        let angle = |now, base| {
            let hand = "+dial h period=3600 zone=UTC class=w-1";
            let (nodes, _) = lower(hand, now, |l| l.base = base);
            prop(&nodes[0], "class").to_owned()
        };
        assert_eq!(angle(1800, 0), "w-1 rotate-[180.0deg]");
        assert_eq!(angle(1805, 0), "w-1 rotate-[180.0deg]");
        assert_eq!(angle(3600, 0), "w-1 rotate-[360.0deg]");
        assert_eq!(angle(3600, 3600), "w-1 rotate-[0.0deg]");
    }

    #[test]
    fn smaller_ones_are_drawn_sharp() {
        let text = "+view a class=\"w-[64px] h-4 from-[#ff0000] -mt-[1px]\" open=app:x { +icon i name=\"app:me sf:star\" size=64 }";
        let (nodes, _) = lower(text, 0, |l| {
            l.scale = 0.5;
            l.is_icon = true;
        });
        assert_eq!(
            prop(&nodes[0], "class"),
            "w-[32.00px] h-4 from-[#ff0000] -mt-[0.50px]"
        );
        assert_eq!(prop(&nodes[0], "events"), "");
        let icon = &nodes[0].children[0];
        assert_eq!((prop(icon, "name"), prop(icon, "size")), ("sf:star", "32"));
    }

    #[test]
    fn what_is_pressed() {
        let text = "+view a action=go value=3 +button b label=B open=https://x.org +switch s action=on checked=true +slider v action=volume value=3";
        let timeline = Timeline::read(text).unwrap();
        let mut lower = Lower {
            prefix: "s2-",
            now: 0,
            base: 0,
            scale: 1.0,
            is_dark: false,
            is_icon: false,
            image: &mut |_, _, _| None,
            does: HashMap::new(),
            next: None,
        };
        let nodes = lower.nodes(&timeline.entries[0].nodes);
        assert_eq!(prop(&nodes[0], "events"), "click");
        assert_eq!(prop(&nodes[1], "events"), "");
        assert_eq!(prop(&nodes[3], "value"), "3");
        assert!(
            nodes
                .iter()
                .all(|n| prop(n, "action").is_empty() && prop(n, "open").is_empty())
        );
        assert_eq!(lower.does["s2-b"], Does::Open("https://x.org".into()));
        let action = Does::Action {
            action: "go".into(),
            value: "3".into(),
        };
        assert_eq!(lower.does["s2-a"], action);
    }

    #[test]
    fn colors_on_something_dark() {
        let text = "+text t content=a class=\"text-fg-muted text-sm\"";
        let (nodes, _) = lower(text, 0, |l| l.is_dark = true);
        assert_eq!(prop(&nodes[0], "class"), "text-white/70 text-sm");
    }
}
