//! A `navigation-view` that the platform draws: it moves the pages and the edge of the sidebar, and we say which page it is
//! and how wide the sidebar may be. See “Sidebars” in `platforms/WIDGETS.md`.

use super::*;

/// What the platform has of it
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Parts {
    pub all: bool,
    pub tabs: bool,
}

impl Parts {
    pub fn new(native: &Native) -> Self {
        Self {
            all: native.has("navigation-view"),
            tabs: native.has("tab-bar"),
        }
    }
}

impl Side {
    /// What kind of object all of it is in
    pub fn root_kind(&self) -> &'static str {
        match self.native.all {
            true => "native",
            false => "view",
        }
    }

    /// The parts that there are then, and what they have. Our layout is only what it starts with, until the platform says
    /// where the pages are.
    pub fn native_looks(&self) -> Vec<(&'static str, Vec<Prop>)> {
        let page = self.page();
        let own = self.get("class");
        let over = "absolute left-0 top-0 w-full h-full flex flex-col";
        let (side, content) = match page {
            Some(_) => (over.to_owned(), over.to_owned()),
            None => {
                let width = self.width();
                let shown = if self.is_collapsed { "hidden" } else { "flex" };
                (
                    format!("{shown} flex-col shrink-0 h-full w-[{width}px]"),
                    "flex flex-col flex-1 min-w-0 h-full".to_owned(),
                )
            }
        };
        let direction = match self.is_right() {
            true => "flex-row-reverse",
            false => "flex-row",
        };
        let mut root = vec![
            class(format!("relative flex {direction} {own}")),
            Prop::val("widget", "navigation-view"),
            Prop::val("events", "resize, keydown, auxclick"),
            Prop::val(
                "shows",
                match page {
                    None => "both",
                    Some(Page::Side) => "sidebar",
                    Some(Page::Content) => "content",
                },
            ),
        ];
        let (least, most) = self.limits();
        for (name, width) in [
            ("sidebar-width", self.width()),
            ("min-sidebar-width", least.round()),
            ("max-sidebar-width", most.round()),
        ] {
            root.push(Prop::val(name, width.to_string()));
        }
        for (name, is_so) in [
            ("can-go-back", self.can_go_back()),
            ("collapsed", self.is_collapsed),
            ("collapsible", self.is("collapsible")),
            (
                "resizable",
                self.is_resizable() && self.length("content-width").is_none(),
            ),
        ] {
            root.push(match is_so {
                true => Prop::flag(name),
                false => Prop::remove(name),
            });
        }
        for (name, value) in [
            ("title", self.get("title")),
            ("sidebar-title", self.get("sidebar-title")),
            ("side", if self.is_right() { "right" } else { "" }),
            (
                "first",
                match self.first() {
                    Page::Side => "",
                    Page::Content => "content",
                },
            ),
        ] {
            root.push(match value {
                "" => Prop::remove(name),
                value => Prop::val(name, value.to_owned()),
            });
        }
        vec![
            ("root", root),
            ("side", vec![class(side), Prop::val("slot", "sidebar")]),
            (
                "content",
                vec![class(content), Prop::val("slot", "content")],
            ),
        ]
    }

    /// The two pages with what the app has in them
    pub fn draw_native(&self, em: &mut Em, look: impl Fn(&str) -> Vec<Prop>) -> io::Result<()> {
        for (part, slot) in [("side", "sidebar"), ("content", "_")] {
            em.upsert_with("view", &self.part(part), &look(part), |em| {
                em.slot_push(slot)?;
                em.pop()
            })?;
        }
        match &self.tabs {
            Some(tabs) => tabs.draw(em, &self.prefix, self.native.tabs),
            None => Ok(()),
        }
    }
}

impl Sidebars {
    /// Others may draw them from now on.
    pub fn set_native(&mut self, native: &Native) {
        self.native = Parts::new(native);
    }

    pub fn is_empty(&self) -> bool {
        self.sides.is_empty()
    }

    /// What someone has done with one of the platform. Returns `None` if it is about something else.
    pub(super) fn on_native(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        kind: &str,
        (id, part): &(String, String),
        props: &[Prop],
    ) -> io::Result<Option<Answer>> {
        let side = self.sides.get_mut(id);
        let Some(side) = side.filter(|s| s.native.all && part == "root") else {
            return Ok(None);
        };
        match kind {
            // One sees the other page already.
            "back" if side.can_go_back() => {
                let before = side.page();
                self.has_left = true;
                if side.go_inside() {
                    self.show_turn(out, id, before)?;
                    return Ok(Some(true.into()));
                }
                side.is_ahead = true;
                frame(out, |em| {
                    side.patch(em)?;
                    side.arm_slide(em)?;
                    tell_back(em, daemon, id, props)
                })?;
            }
            "change" => {
                if let Some(width) = get(props, "sidebar-width").and_then(number) {
                    let (least, most) = side.limits();
                    side.width = Some(width.clamp(least, most).round());
                    frame(&mut *out, |em| side.patch(em))?;
                    self.save(out, id)?;
                } else if let Some(is_collapsed) = get(props, "collapsed").map(|v| v != "false") {
                    side.is_collapsed = is_collapsed;
                    frame(out, |em| {
                        side.patch(em)?;
                        tell(em, daemon, id, side, props)
                    })?;
                }
            }
            _ => return Ok(None),
        }
        Ok(Some(true.into()))
    }
}
