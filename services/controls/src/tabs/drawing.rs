//! What a view with tabs looks like.

use std::io;

use byo::protocol::Prop;

use super::{
    BETWEEN, COVER, Card, DRIFT, FLIES, GAP, GLIDES, HOME, LIFTS, Look, MOVES, PINNED, ROUND,
    SLIDES, Tab, View, WAITS, class, hidden, icon, px, tab_width, text,
};
use crate::bars::{Em, Out, frame};
use crate::keys;
use crate::signs::Sign;
use crate::state::number;
use crate::toolbar::{SOLID, bubble_skins};
use byo_kit::tr;

impl View {
    pub(super) fn root_props(&self) -> [Prop; 2] {
        let direction = match self.is_vertical() {
            true => "flex-row",
            false => "flex-col",
        };
        let look = format!("flex {direction} {}", self.get("class"));
        [class(look), Prop::val("events", "keydown")]
    }

    /// With `has_slots`, it is for an expansion. Later, only the rest of it can be changed.
    pub(super) fn draw(&self, em: &mut Em, has_slots: bool) -> io::Result<()> {
        self.draw_bar(em)?;
        let is_below = self.has_bar() && !self.is_vertical();
        let mut body = vec![
            // What makes the corners of the pictures round has the same color.
            class(match self.is_open {
                true => {
                    "relative flex-1 min-w-0 min-h-0 self-stretch flex-col bg-surface rounded-concentric"
                }
                false => "relative flex-1 min-w-0 min-h-0 self-stretch flex-col",
            }),
            Prop::val("events", "resize"),
            // The bar is what is next to the buttons of the window then.
            Prop::val(
                "safe-area",
                if is_below {
                    "0 inherit inherit"
                } else {
                    "inherit"
                },
            ),
            Prop::val(
                "safe-corners",
                if is_below {
                    "0 0 inherit inherit"
                } else {
                    "inherit"
                },
            ),
        ];
        // A page that is almost as large as it would stick out at the round corners of the window.
        if self.is_open && self.flight.is_on {
            body.push(Prop::val("clip-corners", "true"));
        }
        em.upsert_with("view", &self.part("body"), &body, |em| {
            em.upsert_with("view", &self.part("pages"), &self.pages_props(), |em| {
                let grid = match self.is_open {
                    true => vec![
                        class("relative w-full shrink-0"),
                        px("height", self.extent()),
                    ],
                    false => vec![class("w-full flex-1 min-h-0 flex-col")],
                };
                em.upsert_with("view", &self.part("grid"), &grid, |em| {
                    if !has_slots {
                        return Ok(());
                    }
                    em.slot_push("_")?;
                    em.pop()
                })
            })?;
            em.upsert_with("view", &self.part("shared"), &self.shared_props(), |em| {
                if !has_slots {
                    return Ok(());
                }
                em.slot_push("content")?;
                em.pop()
            })?;
            // Pictures scroll below it, and it is above a page that gets smaller.
            let space = if is_below { "pt-1" } else { "pt-safe-offset-5" };
            let mut look = format!(
                "absolute left-0 right-0 top-0 flex-row justify-center px-6 pb-1 bg-surface \
                 rounded-concentric {space}"
            );
            if !self.is_folders {
                look += &format!(" transition-opacity duration-150 {}", self.fades());
            }
            let look = match self.is_open {
                true => look,
                false => format!("hidden {}", self.fades()),
            };
            let search = [class(look), Prop::val("events", "resize")];
            em.upsert_with("view", &self.part("search"), &search, |em| {
                if !self.is_open {
                    return Ok(());
                }
                self.draw_field(em)?;
                self.draw_button(em, "add")
            })
        })
    }

    /// Where shared content would come from. It can't be seen until then.
    pub(super) fn aim_shared(&self, out: Out) -> io::Result<()> {
        if !self.is("shared") || self.is_folders || !self.stays_open() || self.flight.is_on {
            return Ok(());
        }
        frame(out, |em| {
            em.patch("view", &self.part("shared"), &self.shared_props())
        })
    }

    /// What the pages are in, which scrolls in the overview
    pub(super) fn pages_props(&self) -> Vec<Prop> {
        let look = "w-full flex-1 min-h-0 flex-col";
        if !self.is_open {
            return vec![hidden(self.is("shared"), look)];
        }
        let mut props = vec![
            class(format!("{look} overflow-y-scroll")),
            Prop::val("events", "scroll"),
        ];
        // Something is on its way to a place that shouldn't move.
        if self.flight.is_on {
            props.push(px("scroll-y", self.scrolled()));
        }
        props
    }

    /// The tab whose picture the shared content comes from or goes to
    pub(super) fn aim(&self) -> &str {
        let flight = &self.flight;
        let on_way = flight.whole.as_ref().or(flight.tabs.last());
        if let Some(name) = on_way.filter(|_| flight.is_on) {
            return name;
        }
        let mut hovered = self.hover.iter().filter_map(|h| h.strip_prefix("c-"));
        let hovered = hovered.next().and_then(|name| self.tab(name));
        let first = || match self.query.is_empty() {
            true => None,
            false => self.pictured().first().copied(),
        };
        hovered
            .or_else(first)
            .map_or(self.active(), |t| t.name.as_str())
    }

    /// Shared content becomes the picture of its tab, and fades then, as that is something else.
    pub(super) fn shared_props(&self) -> Vec<Prop> {
        let is_shared = self.is("shared");
        if !is_shared || !self.is_open || self.is_folders {
            let is_hidden = !is_shared || self.is_open;
            return vec![hidden(is_hidden, "w-full flex-1 min-h-0 flex-col")];
        }
        let mut props = vec![
            px("start", 0.0),
            px("top", 0.0),
            px("width", self.size.0),
            px("height", self.size.1),
        ];
        let fades = match self.stays_open() {
            true => "120ms ease-out 160ms",
            false => "80ms ease-out",
        };
        props.push(match self.flight.is_on {
            true => class(match self.stays_open() {
                true => "absolute flex-col pointer-events-none opacity-0",
                false => "absolute flex-col pointer-events-none opacity-100",
            }),
            false => class("hidden opacity-0"),
        });
        if self.flight.is_on {
            let moves = format!(
                "translate-start {FLIES}, translate-y {FLIES}, scale {FLIES}, opacity {fades}"
            );
            props.push(Prop::val("transition", moves));
        }
        if self.stays_open() {
            props.extend(self.shrunk(self.aim(), self.scrolled()));
        }
        props
    }

    pub(super) fn draw_field(&self, em: &mut Em) -> io::Result<()> {
        let props = [
            Prop::val("placeholder", tr!("Search tabs")),
            Prop::val("purpose", "search"),
            Prop::val("events", "input,change"),
            class("max-w-80"),
        ];
        em.upsert("text-field", &self.part("find"), &props)
    }

    pub(super) fn draw_bar(&self, em: &mut Em) -> io::Result<()> {
        let is_vertical = self.is_vertical();
        let width = number(self.get("sidebar-width")).unwrap_or(200.0);
        let look = match is_vertical {
            true => format!(
                "w-[{width}px] self-stretch shrink-0 flex-col gap-1 px-2 pb-2 pt-safe-or-2 \
                 skin-document-tab-bar skin-document-tab-bar-side"
            ),
            false => {
                // With bubbles, it goes on with the toolbar next to it, whatever that has behind it.
                let skin = if self.is_bubble() {
                    ""
                } else {
                    "skin-document-tab-bar"
                };
                // Its tabs are in the overview then. At the side, it isn't in the way.
                let fades = match (self.is_folders, self.stays_open()) {
                    (true, _) => "",
                    (_, true) => "transition-opacity duration-150 opacity-0 pointer-events-none",
                    _ => "transition-opacity duration-150 opacity-100",
                };
                format!(
                    "w-full h-safe-top-or-document-bar shrink-0 flex-row items-center gap-1 \
                     px-safe-top-or-2 {skin} {fades}"
                )
            }
        };
        let look = [hidden(!self.has_bar(), &look)];
        em.upsert_with("view", &self.part("bar"), &look, |em| {
            let look = match is_vertical {
                true => "w-full flex-1 min-h-0 flex-col gap-1 overflow-y-scroll",
                false => "flex-1 min-w-0 h-document-tab flex-row gap-1 overflow-x-scroll",
            };
            // It cuts off what is around a tab, so this is around all of them.
            let ring = match (self.has_focus && !self.is_directed, self.is_bubble()) {
                (true, true) => "rounded-full skin-focus-ring",
                (true, false) => "rounded-lg skin-focus-ring",
                _ => "",
            };
            let mut props = vec![
                class(format!("{look} {ring}")),
                Prop::val("events", "dragover,keydown,focus,blur,resize"),
            ];
            if is_vertical || !self.stays_open() {
                props.extend(keys::focusable(true));
            }
            em.upsert_with("view", &self.part("tabs"), &props, |em| {
                self.draw_glider(em)?;
                let mut tabs = self.list().into_iter().enumerate();
                tabs.try_for_each(|(at, tab)| self.draw_item(em, at, tab))
            })?;
            let look = [class("flex-row shrink-0 items-center gap-1")];
            em.upsert_with("view", &self.part("more"), &look, |em| {
                self.draw_button(em, "new")?;
                self.draw_button(em, "all")
            })
        })
    }

    /// The bubble of the active tab, which is behind all of them, and glides from one to the other
    pub(super) fn draw_glider(&self, em: &mut Em) -> io::Result<()> {
        if !self.is_bubble() {
            return Ok(());
        }
        let (tabs, name) = (self.list(), self.active());
        let at = tabs.iter().position(|t| t.name == name);
        let Some(at) = at.filter(|_| self.has_glider()) else {
            return em.upsert("view", &self.part("glider"), &[class("hidden")]);
        };
        let held = self.sliding();
        let is_held = held.is_some_and(|h| h.tab == name);
        let shift = self.shift(at);
        let time = match (held, self.glides) {
            // It is where the pointer is.
            _ if is_held => None,
            (Some(_), _) => Some(SLIDES),
            _ if self.slides => Some(SLIDES),
            (_, true) => Some(GLIDES),
            _ => None,
        };
        let skins = bubble_skins("document-tab-bubble", false, self.is(SOLID));
        let faint = match self.is_away(name) {
            true => "opacity-0",
            false => "",
        };
        let look = format!("absolute h-document-tab pointer-events-none {skins} {faint}");
        let is_vertical = self.is_vertical();
        let mut props = match is_vertical {
            // As far down as it is high, for each tab before it
            true => vec![
                class(format!("{look} start-0 w-full translate-y-[{}%]", at * 100)),
                px("top", at as f64 * GAP + shift),
            ],
            false => {
                let pinned = tabs.iter().filter(|t| t.is("pinned")).count();
                let others = tab_width(self.strip, pinned, tabs.len() - pinned);
                let width = |tab: &Tab| if tab.is("pinned") { PINNED } else { others };
                let before: f64 = tabs[..at].iter().map(|&t| width(t) + GAP).sum();
                vec![
                    class(format!("{look} top-0")),
                    px("start", before + shift),
                    px("width", width(tabs[at])),
                ]
            }
        };
        if let Some(time) = time {
            let moves = match is_vertical {
                true => format!("top {time}, translate-y {time}"),
                false => format!("start {time}, width {time}"),
            };
            props.push(Prop::val("transition", moves));
        }
        em.upsert("view", &self.part("glider"), &props)
    }

    /// Whether it is known where the bubble belongs. Until then, the tab has it itself.
    pub(super) fn has_glider(&self) -> bool {
        self.is_bubble() && (self.is_vertical() || self.strip > 0.0)
    }

    pub(super) fn draw_button(&self, em: &mut Em, part: &str) -> io::Result<()> {
        let (flag, sign) = match part {
            "new" | "add" => ("new", Sign::Plus),
            _ => ("overview", Sign::Grid),
        };
        let is_hovered = self.hover.contains(part);
        let is_bubble = self.is_bubble();
        let skins = match (is_bubble, is_hovered) {
            (true, _) => bubble_skins("bubble", false, self.is(SOLID)),
            (_, true) => "skin-document-tab-button skin-document-tab-button-hover".to_owned(),
            _ => "skin-document-tab-button".to_owned(),
        };
        // In the overview, it is at the end of the row with the search field.
        let place = match part {
            "add" => "absolute end-6 bottom-1",
            _ => "relative",
        };
        let look = format!(
            "{place} w-document-tab h-document-tab shrink-0 items-center justify-center {skins}"
        );
        let props = [
            hidden(!self.is(flag), &look),
            Prop::val("events", "pointerdown,pointerenter,pointerleave"),
        ];
        em.upsert_with("view", &self.part(part), &props, |em| {
            if is_bubble {
                let state = if is_hovered { "skin-bubble-hover" } else { "" };
                let look = format!("absolute inset-0 pointer-events-none skin-bubble-back {state}");
                em.upsert("view", &self.part(&format!("back{part}")), &[class(look)])?;
            }
            sign.draw(em, true, |name| {
                self.part(&format!("{}{name}{part}", sign.name()))
            })
        })
    }

    /// A small button in a tab. The rest of the tab stays where it is if this isn't seen. It has one
    /// of two signs.
    pub(super) fn draw_small(
        &self,
        em: &mut Em,
        part: &str,
        signs: (Sign, Sign),
        is_second: bool,
        (is_there, is_seen): (bool, bool),
    ) -> io::Result<()> {
        let back = if self.hover.contains(part) {
            "skin-document-tab-sign-hover"
        } else {
            ""
        };
        let round = if self.is_bubble() { "rounded-full" } else { "" };
        let faint = if is_seen { "" } else { "opacity-0" };
        let look = format!(
            "w-5 h-5 shrink-0 items-center justify-center skin-document-tab-sign {round} {back} {faint}"
        );
        let props = [
            hidden(!is_there, &look),
            Prop::val("events", "pointerdown,pointerenter,pointerleave"),
        ];
        em.upsert_with("view", &self.part(part), &props, |em| {
            for (sign, is_it) in [(signs.0, !is_second), (signs.1, is_second)] {
                sign.draw(em, is_it, |name| {
                    self.part(&format!("{}{name}{part}", sign.name()))
                })?;
            }
            Ok(())
        })
    }

    /// The icon of a tab. `start` is that of the IDs.
    pub(super) fn draw_icon(&self, em: &mut Em, start: &str, tab: &Tab) -> io::Result<()> {
        let part = |name: &str| self.part(&format!("{start}{name}-{}", tab.name));
        let (image, name) = (tab.get("image"), tab.get("icon"));
        // What is pinned has nothing else.
        let is_there = tab.is("pinned") || !image.is_empty() || !name.is_empty();
        let faint = match tab.is("loading") && self.is_faint {
            true => "opacity-30 motion-reduce:opacity-60",
            // All are as strong in the overview.
            false if start.is_empty() && self.active() != tab.name => "opacity-65",
            false => "opacity-100",
        };
        let look = format!("w-4 h-4 shrink-0 transition-opacity duration-500 {faint}");
        em.upsert_with("view", &part("k"), &[hidden(!is_there, &look)], |em| {
            let mut props = vec![hidden(image.is_empty(), "w-4 h-4 rounded-sm")];
            if !image.is_empty() {
                props.push(Prop::val("background-image", image.to_owned()));
            }
            em.upsert("view", &part("g"), &props)?;
            let name = if name.is_empty() {
                "sf:doc fd:text-x-generic"
            } else {
                name
            };
            let look = if image.is_empty() { "" } else { "hidden" };
            icon(em, &part("j"), name, "16", look)
        })
    }

    pub(super) fn draw_item(&self, em: &mut Em, at: usize, tab: &Tab) -> io::Result<()> {
        let part = |name: &str| format!("{name}-{}", tab.name);
        let is_vertical = self.is_vertical();
        let is_active = self.active() == tab.name;
        let is_hovered = ["i", "x", "s"]
            .iter()
            .any(|p| self.hover.contains(&part(p)));
        let is_pinned = tab.is("pinned");
        let is_small = is_pinned && !is_vertical;
        let held = self.sliding();
        let is_held = held.is_some_and(|h| h.tab == tab.name);
        let size = match (is_vertical, is_small) {
            (true, _) => "w-full h-document-tab shrink-0 ps-side-item pe-1",
            (_, true) => "w-9 h-document-tab shrink-0 justify-center",
            _ => "flex-1 min-w-28 max-w-60 h-document-tab ps-document-tab pe-1",
        };
        let skins = match (self.is_bubble(), is_active, is_hovered) {
            (true, true, _) if !self.has_glider() => {
                bubble_skins("document-tab-bubble", false, self.is(SOLID))
            }
            (true, false, true) => {
                "skin-document-tab-bubble-item skin-document-tab-bubble-hover".to_owned()
            }
            (true, ..) => "skin-document-tab-bubble-item".to_owned(),
            (_, true, _) => "skin-document-tab skin-document-tab-selected".to_owned(),
            (_, _, true) => "skin-document-tab skin-document-tab-hover".to_owned(),
            _ => "skin-document-tab".to_owned(),
        };
        let more = match held {
            _ if self.is_away(&tab.name) => "opacity-0",
            _ if self.is_folders && held.is_none() => "",
            // The others make space for it.
            Some(_) if !is_held => "transition-transform duration-150",
            None if self.slides => "transition-transform duration-150 ease-out",
            _ => "",
        };
        let look = format!("relative flex-row items-center gap-2 {size} {skins} {more}");
        let shift = self.shift(at);
        let events = "pointerdown,pointermove,pointerup,lostpointercapture,pointerenter,\
                      pointerleave,dragover";
        let props = [
            class(look),
            Prop::val("events", events),
            px(self.axis(), shift),
        ];
        em.upsert_with("view", &self.part(&part("i")), &props, |em| {
            self.draw_icon(em, "", tab)?;
            let look = [hidden(is_small, "flex-1 min-w-0")];
            em.upsert_with("view", &self.part(&part("b")), &look, |em| {
                let color = if is_active {
                    "text-fg"
                } else {
                    "text-fg-muted light:text-fg/75 contrast-more:text-fg"
                };
                let look = format!("text-xs truncate w-full {color}");
                text(em, &self.part(&part("n")), tab.get("label"), &look)
            })?;
            let is_muted = tab.get("sound") == "muted";
            let signs = (Sign::Playing, Sign::Muted);
            let has_sound = !tab.get("sound").is_empty() && !is_small;
            self.draw_small(em, &part("s"), signs, is_muted, (has_sound, true))?;
            // A dot says that there is something that isn't saved.
            let is_dot = tab.is("edited") && !is_hovered;
            let signs = (Sign::Cross, Sign::Dot);
            let is_seen = is_active || is_hovered || is_dot;
            let can_close = !is_pinned && !tab.is("fixed");
            self.draw_small(
                em,
                &part("x"),
                signs,
                is_dot,
                (can_close || is_dot, is_seen),
            )
        })
    }

    /// What is there instead of a tab that has left the bar. `start` is that of its IDs, and `from` what it looks like
    /// at first.
    pub(super) fn draw_card(
        &self,
        em: &mut Em,
        start: &str,
        tab: &Tab,
        (card, look): (&Card, Look),
        from: Option<Look>,
        more: Vec<Prop>,
    ) -> io::Result<()> {
        let part = |name: &str| self.part(&format!("{start}{name}"));
        let is_bubble = self.is_bubble();
        // Something in it, which can be seen if this is a picture, or if it isn't
        let fades = |classes: &str, is_it: fn(Look) -> bool| {
            let opacity = |look| {
                if is_it(look) {
                    "opacity-100"
                } else {
                    "opacity-0"
                }
            };
            let mut props = Vec::new();
            if !self.is_folders {
                props.push(Prop::val("transition", format!("opacity {SLIDES}")));
                props.extend(from.map(|from| Prop::val("enter", opacity(from))));
            }
            props.push(class(format!(
                "absolute pointer-events-none {classes} {}",
                opacity(look)
            )));
            props
        };
        let mut props = vec![
            class("absolute left-0 top-0 pointer-events-none dir-auto"),
            px("translate-x", look.at.0),
            px("translate-y", look.at.1),
            px("width", look.size.0),
            px("height", look.size.1),
        ];
        if !self.is_folders {
            let moves = format!(
                "translate-x {LIFTS}, translate-y {LIFTS}, width {LIFTS}, height {LIFTS}, \
                 opacity {LIFTS}"
            );
            props.push(Prop::val("transition", moves));
            props.extend(from.map(Look::enter));
        }
        props.extend(more);
        em.upsert_with("view", &part(""), &props, |em| {
            // A bubble becomes a window. Other tabs only grow.
            let back = "inset-0 skin-document-tab-dragged";
            let back = match is_bubble {
                true => fades(back, |look| look.is_picture),
                false => fades(back, |_| true),
            };
            em.upsert_with("view", &part("back"), &back, |em| {
                let page = match self.is("shared") {
                    true => self.part("shared"),
                    false => tab.part("clip"),
                };
                let look = "bg-surface rounded-b-concentric";
                let mut props = fades(look, |look| look.is_picture);
                props.extend([
                    // Not on its border
                    px("left", 1.0),
                    px("right", 1.0),
                    px("bottom", 1.0),
                    px("top", card.size.1),
                    Prop::val("background-image", format!("$view({page})")),
                ]);
                em.upsert("view", &part("page"), &props)
            })?;
            if is_bubble {
                let look = "left-0 top-0 skin-document-tab-bubble-dragged";
                let mut props = fades(look, |look| !look.is_picture);
                props.extend([px("width", card.size.0), px("height", card.size.1)]);
                em.upsert("view", &part("tab"), &props)?;
            }
            let row = [
                class("absolute left-0 top-0 w-full flex-row items-center gap-2 px-document-tab"),
                px("height", card.size.1),
            ];
            em.upsert_with("view", &part("row"), &row, |em| {
                self.draw_icon(em, start, tab)?;
                em.upsert_with("view", &part("name"), &[class("flex-1 min-w-0")], |em| {
                    let look = "text-xs truncate w-full text-fg";
                    text(em, &part("text"), tab.get("label"), look)
                })
            })
        })
    }

    /// What follows the pointer. `is_new` if the tab has just left the bar.
    pub(super) fn draw_dragged(&self, em: &mut Em, is_new: bool) -> io::Result<()> {
        let held = self.held.as_ref().filter(|h| h.is_dragged);
        let Some((held, tab)) = held.and_then(|h| Some((h, self.tab(&h.tab)?))) else {
            return Ok(());
        };
        let look = held.card.look(self.small());
        // Exactly where the tab was
        let from = is_new.then(|| held.card.look(None));
        self.draw_card(em, "card", tab, (&held.card, look), from, Vec::new())
    }

    /// A tab that was let go. `is_new` if it was still at the pointer until now.
    pub(super) fn draw_ghost(&self, em: &mut Em, is_new: bool) -> io::Result<()> {
        let ghost = self.ghost.as_ref();
        let Some((ghost, tab)) = ghost.and_then(|g| Some((g, self.tab(&g.tab)?))) else {
            return Ok(());
        };
        let card = &ghost.card;
        let there = card.look(self.small()).seen_from(card.at);
        let mut more = vec![Prop::val("order", "800000")];
        let (look, from, delay) = match ghost.is_home {
            true => (card.at_home(), is_new.then_some(there), HOME),
            false => {
                // The window comes out of it.
                more.push(Prop::val("exit", "opacity-0"));
                (there, None, WAITS)
            }
        };
        self.draw_card(em, "ghost", tab, (card, look), from, more)?;
        em.upsert("timer", &self.part("flown"), &[Prop::val("delay", delay)])
    }

    pub(super) fn destroy_ghost(&self, em: &mut Em) -> io::Result<()> {
        em.destroy("timer", &self.part("flown"))?;
        em.destroy("view", &self.part("ghost"))
    }

    pub(super) fn axis(&self) -> &'static str {
        match self.is_vertical() {
            true => "translate-y",
            false => "translate-start",
        }
    }

    /// The page of a tab, which is a picture of itself in the overview
    pub(super) fn draw_page(&self, em: &mut Em, tab: &Tab, has_slots: bool) -> io::Result<()> {
        let part = |name: &str| self.part(&format!("{name}-{}", tab.name));
        let (wide, high) = self.picture();
        let mut cover = vec![class(format!("hidden {}", self.shown(false)))];
        let mut line = format!("hidden {}", self.shown(false));
        let mut fades = None;
        if self.is_open {
            let is_active = self.active() == tab.name;
            let is_hovered = self.hover.contains(&format!("c-{}", tab.name));
            // Not a ring, which would be behind the whole picture, too, as this has no background.
            let border = match (is_active, is_hovered) {
                (true, _) => "border-[3px] border-accent",
                (_, true) => "border-[3px] border-line-strong",
                _ => "border border-line-strong",
            };
            // A page has no frame. It comes when the picture is almost in its place.
            let is_picture = self.flight.whole.as_ref() != Some(&tab.name);
            let shown = self.shown(is_picture);
            if self.flies(&tab.name) && !self.is("shared") {
                fades = Some(Prop::val(
                    "transition",
                    match is_picture {
                        true => "opacity 120ms ease-out 160ms",
                        false => "opacity 80ms ease-out",
                    },
                ));
            }
            // Only rectangles can be cut off. So something in the color of the background is on the
            // corners, and the line above that.
            let look = format!(
                "absolute border-[{COVER}px] border-surface rounded-[{}px] pointer-events-none {shown}",
                ROUND + COVER
            );
            cover = vec![
                class(look),
                px("start", -COVER),
                px("top", -COVER),
                px("width", wide + 2.0 * COVER),
                px("height", high + 2.0 * COVER),
            ];
            line = format!(
                "absolute inset-0 rounded-[{ROUND}px] pointer-events-none {border} {shown}"
            );
        }
        cover.extend(fades.clone());
        let line: Vec<Prop> = [class(line)].into_iter().chain(fades).collect();
        let clip = self.clip_props(tab);
        let page = [class("w-full flex-1 min-h-0 flex-col")];
        em.upsert_with("view", &tab.part("root"), &self.cell_props(tab), |em| {
            em.upsert_with("view", &tab.part("around"), &self.around_props(tab), |em| {
                em.upsert_with("view", &tab.part("clip"), &clip, |em| {
                    em.upsert_with("view", &tab.part("page"), &page, |em| {
                        if !has_slots {
                            return Ok(());
                        }
                        em.slot_push("_")?;
                        em.pop()
                    })
                })?;
                em.upsert("view", &part("w"), &cover)?;
                em.upsert("view", &part("l"), &line)?;
                // What is in it can't be used while it is so small.
                let front = [
                    hidden(!self.is_open, "absolute inset-0"),
                    Prop::val("events", "pointerdown,pointerenter,pointerleave"),
                ];
                em.upsert("view", &part("c"), &front)
            })?;
            em.upsert_with("view", &part("t"), &self.title_props(tab), |em| {
                self.draw_icon(em, "o", tab)?;
                em.upsert_with("view", &part("u"), &[class("flex-1 min-w-0")], |em| {
                    let look = "text-xs truncate w-full text-fg";
                    text(em, &part("v"), tab.get("label"), look)
                })?;
                let can_close = !tab.is("fixed") && !tab.is("pinned");
                let signs = (Sign::Cross, Sign::Dot);
                self.draw_small(
                    em,
                    &format!("y-{}", tab.name),
                    signs,
                    false,
                    (can_close, true),
                )
            })
        })
    }

    /// Without a word about it if nothing moves
    pub(super) fn shown(&self, is_shown: bool) -> &'static str {
        match (self.is_folders, is_shown) {
            (true, _) => "",
            (_, true) => "opacity-100",
            _ => "opacity-0",
        }
    }

    /// Whether a page is or becomes a picture together with the others, instead of coming from where all of
    /// the page was
    pub(super) fn is_among_others(&self, tab: &Tab) -> bool {
        let is_whole = match self.is_open {
            true => self.flies(&tab.name),
            false => self.active() == tab.name,
        };
        !is_whole || self.is("shared")
    }

    /// A picture with its title, or the whole page. All pictures are at the top left, and moved from there, so
    /// that nothing has to be laid out again.
    pub(super) fn cell_props(&self, tab: &Tab) -> Vec<Prop> {
        let is_whole = self.active() == tab.name;
        if !self.is_open {
            let shown = self.shown(!self.is_among_others(tab));
            return vec![class(match is_whole {
                true => format!("w-full flex-1 min-h-0 flex-col {shown}"),
                false => format!("hidden {shown}"),
            })];
        }
        let shown = self.shown(self.stays_open() || !self.is_among_others(tab));
        let look = match self.is_found(tab) {
            true => "absolute start-0 top-0 flex-col gap-2",
            false => "hidden",
        };
        let (x, y) = self.place(&tab.name);
        let mut props = vec![
            class(format!("{look} {shown}")),
            px("width", self.picture().0),
            px("translate-start", x),
            px("translate-y", y),
        ];
        if self.flies(&tab.name) {
            // Above the others
            props.push(Prop::val("order", "1"));
        }
        if !self.is_folders {
            let moves = match self.flight.is_on || self.flight.is_still {
                true => String::new(),
                false => format!(", translate-start {MOVES}, translate-y {MOVES}"),
            };
            let moves = format!("opacity 180ms ease-out{moves}");
            props.push(Prop::val("transition", moves));
        }
        props
    }

    /// Pictures come from a bit further down, unless they were the whole page.
    pub(super) fn drift(&self, tab: &Tab) -> Vec<Prop> {
        if self.is_folders {
            return Vec::new();
        }
        let is_away = !self.is_open && self.is_among_others(tab);
        let mut props = vec![px("translate-y", if is_away { DRIFT } else { 0.0 })];
        if self.is_open {
            let moves = format!("translate-y {MOVES}, opacity 180ms ease-out");
            props.push(Prop::val("transition", moves));
        }
        props
    }

    pub(super) fn around_props(&self, tab: &Tab) -> Vec<Prop> {
        let mut props = match self.is_open {
            true => vec![
                class("relative w-full shrink-0"),
                px("height", self.picture().1),
            ],
            false => vec![class("w-full flex-1 min-h-0 flex-col")],
        };
        props.extend(self.drift(tab));
        props
    }

    pub(super) fn title_props(&self, tab: &Tab) -> Vec<Prop> {
        let look = "w-full h-5 shrink-0 flex-row items-center gap-1.5 px-1";
        let is_whole = self.flight.whole.as_ref() == Some(&tab.name);
        let shown = self.shown(self.is_open && !is_whole);
        let look = if self.is_open { look } else { "hidden" };
        let mut props = vec![class(format!("{look} {shown}"))];
        props.extend(self.drift(tab));
        props
    }

    /// What cuts off a page. In the overview, it always has the size of the page, and is where the overview was
    /// when it opened. From there, it is scaled around its middle.
    pub(super) fn clip_props(&self, tab: &Tab) -> Vec<Prop> {
        if !self.is_open {
            return vec![class("w-full flex-1 min-h-0 flex-col")];
        }
        if self.is("shared") {
            return vec![class("absolute inset-0 flex-col overflow-clip bg-surface")];
        }
        let ((width, height), base) = (self.size, self.flight.base);
        let (x, y) = self.place(&tab.name);
        let mut props = vec![
            class("absolute flex-col overflow-clip bg-surface pointer-events-none"),
            px("width", width),
            px("height", height),
            px("start", -x),
            px("top", base - y),
        ];
        if self.flight.whole.as_ref() == Some(&tab.name) {
            props.extend([
                px("translate-start", 0.0),
                px("translate-y", self.scrolled() - base),
                Prop::val("scale", "1"),
            ]);
        } else {
            props.extend(self.shrunk(&tab.name, base));
        }
        if self.flies(&tab.name) && !self.is_folders {
            let moves = format!(
                "translate-start {FLIES}, translate-y {FLIES}, scale {FLIES}, opacity 120ms ease-out"
            );
            props.push(Prop::val("transition", moves));
        }
        // It comes out of the button for a new tab, which is at the top, at the end. This only matters the first time.
        if self.flight.fresh.as_ref() == Some(&tab.name) && !self.is_folders {
            let x = width / 2.0 - 2.0 * BETWEEN;
            let y = self.flight.search / 2.0 + self.scrolled() - base - height / 2.0;
            props.push(Prop::val(
                "enter",
                format!("translate-start-[{x:.0}px] translate-y-[{y:.0}px] scale-[0.04] opacity-0"),
            ));
        }
        props
    }
}
