//! `navigation-view`: a sidebar next to some content, or only one of the two. People can change how wide
//! the sidebar is, and close it. See “Navigation” in `CONTROLS.md`.

use std::collections::HashMap;
use std::io;

use byo::protocol::Prop;

use crate::bars::{Answer, Em, Out};
use crate::forms::{class, frame, text};
use crate::state::{Daemon, expansion_prefix, number};

/// How wide it is if nobody says it
const USUAL: f64 = 240.0;

/// How long the content takes to get to its new place, in milliseconds, and after which time nobody sees
/// what is in a closed one any more
const MOVES: &str = "motion-safe:transition-all duration-200 ease-out";
const GONE: u64 = 260;

/// On both sides of the line, so that one doesn't have to hit it exactly
const GRIP: f64 = 6.0;

/// If someone makes it this much narrower than it can be, it closes.
const SHUT: f64 = 0.6;

/// Our `setting` objects, which have a number after this
const SETTING: &str = "sides_-set-";

/// What there is to see
#[derive(Clone, Copy, PartialEq)]
enum Panes {
    /// Both from 672 px, otherwise what `showing` says
    Auto,
    Both,
    Sidebar,
    Content,
}

struct Drag {
    /// Where the pointer was, and how wide it was then
    from: f64,
    width: f64,
    was_collapsed: bool,
    has_moved: bool,
}

struct Side {
    prefix: String,
    props: HashMap<String, String>,
    is_collapsed: bool,
    /// It has been closed for a while, so nothing in it may get the focus.
    is_gone: bool,
    /// The next change is one that people should see happening.
    moves: bool,
    drag: Option<Drag>,
    /// What someone has made of it
    width: Option<f64>,
    /// How wide all of it is, if that is known
    total: f64,
}

/// The width of all with a name, which is kept in the settings
struct Saved {
    setting: String,
    width: Option<f64>,
}

#[derive(Default)]
pub struct Sidebars {
    sides: HashMap<String, Side>,
    /// By the start of the IDs of their parts
    prefixes: HashMap<String, String>,
    saved: HashMap<String, Saved>,
}

fn get<'a>(props: &'a [Prop], name: &str) -> Option<&'a str> {
    props.iter().find_map(|p| match p {
        Prop::Value { key, value } if key == name => Some(value.as_ref()),
        _ => None,
    })
}

fn local(id: &str) -> &str {
    id.rsplit(':').next().unwrap_or(id)
}

impl Side {
    fn get(&self, name: &str) -> &str {
        self.props.get(name).map_or("", String::as_str)
    }

    fn is(&self, name: &str) -> bool {
        self.props.get(name).is_some_and(|v| v != "false")
    }

    fn part(&self, name: &str) -> String {
        format!("{}-{name}", self.prefix)
    }

    fn panes(&self) -> Panes {
        match self.get("panes") {
            "both" => Panes::Both,
            "sidebar" => Panes::Sidebar,
            "content" => Panes::Content,
            _ => Panes::Auto,
        }
    }

    fn is_right(&self) -> bool {
        self.get("side") == "right"
    }

    fn is_resizable(&self) -> bool {
        self.props.get("resizable").is_none_or(|v| v != "false")
    }

    fn length(&self, name: &str) -> Option<f64> {
        let value = self.props.get(name).and_then(|v| number(v));
        value.filter(|v| *v > 0.0)
    }

    fn usual(&self) -> f64 {
        self.length("sidebar-width").unwrap_or(USUAL)
    }

    /// Between which widths someone can choose
    fn limits(&self) -> (f64, f64) {
        let usual = self.usual();
        let least = self.length("min-sidebar-width").unwrap_or(usual * 0.7);
        let most = self.length("max-sidebar-width").unwrap_or(usual * 1.8);
        // The content needs some space, too.
        let most = match self.total > 0.0 {
            true => most.min((self.total * 0.6).max(usual)),
            false => most,
        };
        (least, most.max(least))
    }

    fn width(&self) -> f64 {
        let (least, most) = self.limits();
        let width = self.width.map_or(self.usual(), |w| w.clamp(least, most));
        width.round()
    }

    /// The parts that change, and what they look like
    fn looks(&self) -> Vec<(&'static str, Vec<Prop>)> {
        let panes = self.panes();
        let width = self.width();
        let now = if self.is_collapsed { 0.0 } else { width };
        let moves = if self.moves { MOVES } else { "" };
        // What is in it doesn't get narrower while it closes. It moves out of sight at its side.
        let (end, line) = match self.is_right() {
            true => ("justify-start", "border-l"),
            false => ("justify-end", "border-r"),
        };
        let shows_content = self.get("showing") == "content";
        let row = "flex-row h-full overflow-clip";
        let side = match (panes, shows_content) {
            (Panes::Auto, true) => format!("hidden @2xl:flex @2xl:w-[{now}px]"),
            (Panes::Auto, false) => format!("flex w-full @2xl:w-[{now}px]"),
            (Panes::Both, _) => format!("flex w-[{now}px]"),
            (Panes::Sidebar, _) => "flex w-full".to_owned(),
            (Panes::Content, _) => "hidden".to_owned(),
        };
        let is_gone = self.is_collapsed && self.is_gone;
        let inner = match (panes, is_gone) {
            (Panes::Auto, false) => {
                format!("flex w-full @2xl:w-[{width}px] @2xl:{line} border-line")
            }
            (Panes::Auto, true) => "flex w-full @2xl:hidden".to_owned(),
            (Panes::Both, false) => format!("flex w-[{width}px] {line} border-line-faint"),
            (Panes::Both, true) => "hidden".to_owned(),
            _ => "flex w-full".to_owned(),
        };
        let content = match (panes, shows_content) {
            (Panes::Auto, false) => "hidden @2xl:flex @2xl:flex-1",
            (Panes::Sidebar, _) => "hidden",
            _ => "flex flex-1",
        };
        let mut content = vec![class(format!("{content} h-full min-w-0 flex-col"))];
        // The buttons of the window are over the sidebar, if it is there.
        if panes != Panes::Auto {
            let corners = match (panes, self.is_collapsed, self.is_right()) {
                (Panes::Both, false, false) => "0 inherit inherit inherit",
                (Panes::Both, false, true) => "inherit 0 inherit inherit",
                _ => "inherit",
            };
            content.push(Prop::val("safe-corners", corners));
        }
        // While someone holds it, it stays, even if they have just closed the sidebar with it.
        let has_grip = self.is_resizable() && (!self.is_collapsed || self.drag.is_some());
        let grip = match (panes, has_grip) {
            (Panes::Auto, true) => "hidden @2xl:flex",
            (Panes::Both, true) => "flex",
            _ => "hidden",
        };
        let at = if self.is_right() { "right" } else { "left" };
        let from = width - GRIP / 2.0;
        let grip = format!("absolute top-0 {at}-[{from}px] w-[{GRIP}px] h-full {grip} {moves}");
        vec![
            (
                "side",
                vec![class(format!("{side} {row} shrink-0 {end} {moves}"))],
            ),
            (
                "inner",
                vec![class(format!("{inner} h-full shrink-0 flex-col"))],
            ),
            ("content", content),
            ("grip", vec![class(grip)]),
        ]
    }

    fn patch(&self, em: &mut Em) -> io::Result<()> {
        let mut looks = self.looks().into_iter();
        looks.try_for_each(|(part, props)| em.patch("view", &self.part(part), &props))
    }

    fn draw(&self, em: &mut Em) -> io::Result<()> {
        let looks: HashMap<_, _> = self.looks().into_iter().collect();
        let look = |name: &str| looks.get(name).cloned().unwrap_or_default();
        let around = match self.panes() {
            Panes::Auto => "@container",
            _ => "",
        };
        let root = [
            class(format!(
                "{around} relative flex flex-row {}",
                self.get("class")
            )),
            Prop::val("events", "resize"),
        ];
        em.upsert_with("view", &self.part("root"), &root, |em| {
            if self.is_right() {
                self.draw_content(em, &look("content"))?;
            }
            em.upsert_with("view", &self.part("side"), &look("side"), |em| {
                em.upsert_with("view", &self.part("inner"), &look("inner"), |em| {
                    em.slot_push("sidebar")?;
                    em.pop()
                })
            })?;
            if !self.is_right() {
                self.draw_content(em, &look("content"))?;
            }
            let mut grip = look("grip");
            grip.push(Prop::val("cursor", "col-resize"));
            let events = "pointerdown, pointermove, pointerup, dblclick";
            grip.push(Prop::val("events", events));
            em.upsert("view", &self.part("grip"), &grip)
        })
    }

    fn draw_content(&self, em: &mut Em, look: &[Prop]) -> io::Result<()> {
        em.upsert_with("view", &self.part("content"), look, |em| {
            if self.panes() == Panes::Auto {
                let look = "w-full h-safe-top-or-toolbar-sm px-safe-top-or-2 shrink-0 flex-row \
                            items-center gap-group @2xl:hidden";
                em.upsert_with("view", &self.part("bar"), &[class(look)], |em| {
                    let props = [
                        Prop::val("icon", "sf:arrow.left fd:go-previous"),
                        Prop::val("label", "Back"),
                        Prop::val("variant", "bubble"),
                    ];
                    em.upsert("button", &self.part("back"), &props)?;
                    let look = "text-sm font-semibold text-fg whitespace-nowrap";
                    text(em, &self.part("title"), self.get("title"), look)
                })?;
            }
            let rest = [
                class("w-full flex-1 min-h-0 flex-col"),
                Prop::val("safe-area", "inherit"),
            ];
            em.upsert_with("view", &self.part("rest"), &rest, |em| {
                em.slot_push("_")?;
                em.pop()
            })
        })
    }

    /// Open or close it, so that one sees where it goes.
    fn collapse(&mut self, is_collapsed: bool) {
        self.is_collapsed = is_collapsed;
        self.is_gone = false;
        self.moves = true;
    }

    /// Wait until it can't be seen any more, or don't.
    fn arm(&self, em: &mut Em) -> io::Result<()> {
        let timer = self.part("gone");
        match self.is_collapsed && !self.is_gone {
            true => em.upsert("timer", &timer, &[Prop::val("delay", GONE.to_string())]),
            false => em.destroy("timer", &timer),
        }
    }
}

impl Sidebars {
    pub fn is_ours(kind: &str) -> bool {
        kind == "navigation-view"
    }

    pub fn expand(
        &mut self,
        out: Out,
        seq: u64,
        id: &str,
        props: HashMap<String, String>,
    ) -> io::Result<()> {
        let name = props.get("name").cloned().unwrap_or_default();
        if !name.is_empty() && !self.saved.contains_key(&name) {
            let setting = format!("{SETTING}{}", self.saved.len());
            let props = [
                Prop::val("domain", "sidebars"),
                Prop::val("key", name.clone()),
                Prop::val("default", ""),
            ];
            frame(out, |em| em.upsert("setting", &setting, &props))?;
            let saved = Saved {
                setting,
                width: None,
            };
            self.saved.insert(name.clone(), saved);
        }
        let is_closed = props.get("collapsed").is_some_and(|v| v != "false");
        let is_new = !self.sides.contains_key(id);
        let side = self.sides.entry(id.to_owned()).or_insert_with(|| Side {
            prefix: expansion_prefix(id),
            props: HashMap::new(),
            is_collapsed: is_closed,
            is_gone: is_closed,
            moves: false,
            drag: None,
            width: self.saved.get(&name).and_then(|s| s.width),
            total: 0.0,
        });
        // The app only decides about it when it says something new.
        let was_told = side.is("collapsed");
        let changes = !is_new && was_told != is_closed && side.is_collapsed != is_closed;
        if side.get("name") != name {
            side.width = self.saved.get(&name).and_then(|s| s.width);
        }
        side.props = props;
        if changes {
            side.collapse(is_closed);
        }
        self.prefixes.insert(side.prefix.clone(), id.to_owned());
        let side = &self.sides[id];
        frame(out, |em| {
            let mut inside = Em::new(Vec::new());
            side.draw(&mut inside)?;
            em.expanded_with(seq, |em| em.raw(&inside.into_inner()))?;
            match changes {
                true => side.arm(em),
                false => Ok(()),
            }
        })
    }

    /// The view that a part of an expansion belongs to, and which part that is
    pub fn owner_of(&self, part: &str) -> Option<(String, String)> {
        let (prefix, part) = local(part).rsplit_once('-')?;
        let owner = self.prefixes.get(prefix)?;
        let is_ours = matches!(part, "root" | "grip" | "back" | "gone");
        is_ours.then(|| (owner.clone(), part.to_owned()))
    }

    /// Whether this is one of our `setting` objects
    pub fn is_setting(id: &str) -> bool {
        local(id).starts_with(SETTING)
    }

    /// The settings say how wide those with a name were.
    pub fn on_setting(&mut self, out: Out, id: &str, props: &[Prop]) -> io::Result<bool> {
        let mut all = self.saved.iter_mut();
        let Some((name, saved)) = all.find(|(_, s)| s.setting == local(id)) else {
            return Ok(false);
        };
        saved.width = get(props, "value").and_then(number);
        let (name, width) = (name.clone(), saved.width);
        self.show_width(out, &name, width)?;
        Ok(true)
    }

    /// All with this name are as wide as each other, except for one that is being changed.
    fn show_width(&mut self, out: Out, name: &str, width: Option<f64>) -> io::Result<()> {
        let all = self.sides.values_mut();
        let all = all.filter(|s| s.get("name") == name && s.width != width && s.drag.is_none());
        frame(out, |em| {
            for side in all {
                side.width = width;
                side.moves = false;
                side.patch(em)?;
            }
            Ok(())
        })
    }

    fn save(&mut self, out: Out, id: &str) -> io::Result<()> {
        let Some(side) = self.sides.get(id) else {
            return Ok(());
        };
        let (name, width) = (side.get("name").to_owned(), side.width);
        let Some(saved) = self.saved.get_mut(&name) else {
            return Ok(());
        };
        saved.width = width;
        frame(&mut *out, |em| match width {
            Some(width) => {
                let value = Prop::val("value", width.round().to_string());
                em.message("set", &saved.setting, &[value])
            }
            None => em.message("unset", &saved.setting, &[]),
        })?;
        self.show_width(out, &name, width)
    }

    /// Open it, or close it: `.toggle`, or a button that `toggles` it
    pub fn toggle(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        id: &str,
        props: &[Prop],
    ) -> io::Result<()> {
        let Some(side) = self.sides.get_mut(id) else {
            return Ok(());
        };
        side.collapse(!side.is_collapsed);
        frame(out, |em| {
            side.patch(em)?;
            side.arm(em)?;
            tell(em, daemon, id, side, props)
        })
    }

    pub fn on_event(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        kind: &str,
        (id, part): &(String, String),
        props: &[Prop],
    ) -> io::Result<Answer> {
        let Some(side) = self.sides.get_mut(id) else {
            return Ok(false.into());
        };
        let seat = || get(props, "seat").map(|s| Prop::val("seat", s.to_owned()));
        let at = || get(props, "client-x").and_then(number).unwrap_or(0.0);
        match (kind, part.as_str()) {
            ("press", "back") => {
                let seq = daemon.next_seq("back");
                frame(out, |em| em.event("back", seq, id, seat().as_slice()))?;
            }
            ("resize", "root") => {
                let before = side.width();
                side.total = get(props, "width").and_then(number).unwrap_or(0.0);
                if side.width() != before {
                    side.moves = false;
                    frame(out, |em| side.patch(em))?;
                }
            }
            ("fire", "gone") => {
                side.is_gone = side.is_collapsed;
                side.moves = false;
                frame(out, |em| side.patch(em))?;
            }
            ("pointerdown", "grip") if get(props, "button").unwrap_or("0") == "0" => {
                side.drag = Some(Drag {
                    from: at(),
                    width: side.width(),
                    was_collapsed: side.is_collapsed,
                    has_moved: false,
                });
                return Ok(Answer {
                    handled: true,
                    captures: true,
                    action: None,
                });
            }
            ("pointermove", "grip") => {
                let Some(drag) = &mut side.drag else {
                    return Ok(false.into());
                };
                let by = at() - drag.from;
                // A press alone changes nothing.
                if by == 0.0 && !drag.has_moved {
                    return Ok(true.into());
                }
                drag.has_moved = true;
                let is_right = side.props.get("side").is_some_and(|s| s == "right");
                let wanted = drag.width + if is_right { -by } else { by };
                let (least, most) = side.limits();
                let is_shut = side.is("collapsible") && wanted < least * SHUT;
                let is_other = is_shut != side.is_collapsed;
                match is_other {
                    true => side.collapse(is_shut),
                    false => side.moves = false,
                }
                if !is_shut {
                    side.width = Some(wanted.clamp(least, most).round());
                }
                frame(out, |em| {
                    side.patch(em)?;
                    if is_other { side.arm(em) } else { Ok(()) }
                })?;
            }
            ("pointerup" | "lostpointercapture", "grip") => {
                let Some(drag) = side.drag.take() else {
                    return Ok(false.into());
                };
                if side.is_collapsed != drag.was_collapsed {
                    // It opens again as it was.
                    side.width = Some(drag.width);
                    frame(&mut *out, |em| tell(em, daemon, id, side, props))?;
                } else if drag.has_moved {
                    self.save(out, id)?;
                }
            }
            ("dblclick", "grip") => {
                side.drag = None;
                side.width = None;
                side.moves = true;
                frame(&mut *out, |em| side.patch(em))?;
                self.save(out, id)?;
            }
            _ => return Ok(false.into()),
        }
        Ok(true.into())
    }

    /// Returns whether it was one of ours.
    pub fn destroy(&mut self, out: Out, id: &str) -> io::Result<bool> {
        let Some(side) = self.sides.remove(id) else {
            return Ok(false);
        };
        self.prefixes.remove(&side.prefix);
        if side.is_collapsed && !side.is_gone {
            frame(out, |em| em.destroy("timer", &side.part("gone")))?;
        }
        Ok(true)
    }
}

/// Tell the app that someone has opened or closed it.
fn tell(em: &mut Em, daemon: &mut Daemon, id: &str, side: &Side, props: &[Prop]) -> io::Result<()> {
    let mut change = vec![Prop::val("collapsed", side.is_collapsed.to_string())];
    change.extend(get(props, "seat").map(|s| Prop::val("seat", s.to_owned())));
    em.event("change", daemon.next_seq("change"), id, &change)
}
