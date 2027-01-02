//! Tabs that are dragged to another place, or away.

use std::io;

use byo::protocol::Prop;

use super::{FAR, Ghost, OUT, TYPE, Tabs, client, px, seat_of};
use byo_kit::mirror;

use crate::bars::{Answer, Out, frame, get};
use crate::state::{Daemon, number};

impl Tabs {
    /// A tab that is pressed moves with the pointer.
    pub(super) fn follow(&mut self, out: Out, id: &str, props: &[Prop]) -> io::Result<()> {
        let Some(view) = self.views.get_mut(id) else {
            return Ok(());
        };
        let is_vertical = view.is_vertical();
        let can_leave = view.is("detachable");
        let Some(held) = view.held.as_mut() else {
            return Ok(());
        };
        let place = |name| get(props, name).and_then(number);
        let (Some(x), Some(y)) = (place("client-x"), place("client-y")) else {
            return Ok(());
        };
        held.card.at = (x, y);
        if held.is_dragged {
            return Ok(());
        }
        let (mut along, mut across) = (x - held.from.0, y - held.from.1);
        // Lines that go down turn the bar.
        if is_vertical != mirror::is_turned(props) {
            std::mem::swap(&mut along, &mut across);
        }
        if can_leave && across.abs() > OUT {
            held.is_moving = true;
            held.is_dragged = true;
            (view.slides, view.gap) = (true, None);
            return self.drag(out, id, props);
        }
        held.by = match !is_vertical && mirror::is_rtl(props) {
            true => -along,
            false => along,
        };
        let begins = !held.is_moving && along.abs() > FAR;
        held.is_moving |= begins;
        if !held.is_moving {
            return Ok(());
        }
        frame(out, |em| {
            if begins {
                return view.draw_bar(em);
            }
            for (at, tab) in view.list().iter().enumerate() {
                let shift = [px(view.axis(), view.shift(at))];
                em.patch("view", &view.part(&format!("i-{}", tab.name)), &shift)?;
            }
            view.draw_glider(em)
        })
    }

    /// A tab has left the bar. It becomes a small picture of its window at the pointer, and the others close the gap.
    pub(super) fn drag(&mut self, out: Out, id: &str, props: &[Prop]) -> io::Result<()> {
        let Some(view) = self.views.get(id) else {
            return Ok(());
        };
        let mut drag = vec![
            Prop::val("types", TYPE),
            Prop::val("actions", "move"),
            // Nobody else could do anything with it.
            Prop::val("hold", "none"),
        ];
        for name in ["seat", "pointer-id"] {
            drag.extend(get(props, name).map(|v| Prop::val(name, v.to_owned())));
        }
        frame(out, |em| {
            view.draw_bar(em)?;
            em.upsert_with("drag", &view.part("drag"), &drag, |em| {
                view.draw_dragged(em, true)
            })
        })
    }

    /// A tab was let go somewhere, or someone has pressed Escape.
    pub(super) fn end_drag(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        id: &str,
        is_taken: bool,
    ) -> io::Result<()> {
        let Some(view) = self.views.get_mut(id) else {
            return Ok(());
        };
        let held = view.held.take();
        let there = held.and_then(|h| Some((view.index(&h.tab)?, h)));
        let (at, held) = match there {
            Some((at, held)) if !held.card.is_dropped => (at, held),
            _ => {
                return frame(out, |em| {
                    em.destroy("drag", &view.part("drag"))?;
                    view.draw_bar(em)
                });
            }
        };
        // With the escape key, it wasn't released.
        let (end, seat) = (held.end, held.seat);
        let is_home = end.is_none();
        let mut card = held.card;
        card.at = end.unwrap_or(card.at);
        // It is on its way back, and needs its place then.
        view.gap = is_home.then_some(at);
        view.slides = true;
        if !(is_home && view.is_folders) {
            view.ghost = Some(Ghost {
                tab: held.tab.clone(),
                card: card.clone(),
                step: held.step,
                is_home,
            });
        } else {
            view.gap = None;
        }
        frame(&mut *out, |em| {
            em.destroy("drag", &view.part("drag"))?;
            view.draw_bar(em)?;
            view.draw_ghost(em, true)
        })?;
        let Some((x, y)) = end.filter(|_| !is_taken) else {
            return Ok(());
        };
        // Nobody wants it, so it gets a window, which comes out of the picture.
        let look = card.look(view.small()).seen_from(card.at);
        let Some(tab) = view.tab(&held.tab) else {
            return Ok(());
        };
        let mut place = vec![px("x", x), px("y", y)];
        place.extend(seat);
        // The app says it at the window, however long that takes.
        let token = byo_kit::opening::new_token().filter(|_| look.is_picture);
        let token = token.map(|t| Prop::val("token", t));
        place.extend(token.clone());
        let seq = daemon.next_seq("detach");
        frame(out, |em| {
            if look.is_picture {
                let ((x, y), (width, height)) = (look.at, look.size);
                let mut opens = vec![
                    Prop::val("client", client(id).to_owned()),
                    Prop::val("from", format!("{x:.0} {y:.0} {width:.0} {height:.0}")),
                ];
                opens.extend(token);
                em.message("opens", "windows:manager", &opens)?;
            }
            em.event("detach", seq, &tab.id, &place)
        })
    }

    /// A tab is back in the bar, or the app has done nothing with one that was let go, so it goes back now.
    pub(super) fn on_flown(&mut self, out: Out, id: &str) -> io::Result<()> {
        let Some(view) = self.views.get_mut(id) else {
            return Ok(());
        };
        let Some(mut ghost) = view.ghost.take() else {
            return Ok(());
        };
        if ghost.is_home || view.is_folders {
            (view.gap, view.slides) = (None, false);
            frame(&mut *out, |em| {
                view.destroy_ghost(em)?;
                view.draw_bar(em)
            })?;
        } else {
            view.gap = view.index(&ghost.tab);
            view.slides = true;
            ghost.is_home = true;
            view.ghost = Some(ghost);
            frame(&mut *out, |em| {
                view.draw_bar(em)?;
                view.draw_ghost(em, false)
            })?;
        }
        // Another window may still have space for it.
        let others = self.views.iter_mut().filter(|(other, view)| {
            *other != id && client(other) == client(id) && view.away().is_none()
        });
        for (_, view) in others.filter(|(_, view)| view.gap.is_some()) {
            (view.gap, view.slides) = (None, true);
            frame(&mut *out, |em| view.draw_bar(em))?;
        }
        Ok(())
    }

    /// Something is dragged over a bar. Returns whether it can go there.
    pub(super) fn on_drag(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        kind: &str,
        (id, part): (&str, &str),
        props: &[Prop],
    ) -> io::Result<Answer> {
        let drag = get(props, "drag").and_then(|d| self.owner_of(d));
        // It can be one of ours, and still be from another app.
        let Some((from, _)) = drag.filter(|(from, _)| client(from) == client(id)) else {
            return Ok(false.into());
        };
        let held = self.views.get(&from).and_then(|view| {
            let held = view.held.as_ref()?;
            let is_pinned = view.tab(&held.tab).is_some_and(|t| t.is("pinned"));
            let group = view.get("group").to_owned();
            Some((held.tab.clone(), group, held.step, is_pinned))
        });
        let Some((name, group, step, is_pinned)) = held else {
            return Ok(false.into());
        };
        let Some(view) = self.views.get_mut(id) else {
            return Ok(false.into());
        };
        let is_here = from == id;
        if !is_here && (!view.is("detachable") || view.get("group") != group) {
            return Ok(false.into());
        }
        let gap = (kind != "dragleave").then(|| {
            // Those that are pinned stay together.
            let pinned = view.tabs.iter().filter(|t| t.is("pinned")).count();
            let gap = view.gap_at(part, step, props);
            if is_pinned {
                gap.min(pinned)
            } else {
                gap.max(pinned)
            }
        });
        let is_drop = kind == "drop";
        let at = view.index(&name);
        let old = std::mem::replace(&mut view.gap, gap);
        if old != view.gap && !(is_drop && is_here) {
            (view.room, view.slides) = (step, true);
            frame(&mut *out, |em| view.draw_bar(em))?;
        }
        if !is_drop {
            self.turn_card(&mut *out, &from)?;
        }
        let Some(gap) = gap else {
            return Ok(true.into());
        };
        if is_drop {
            let seat = seat_of(props);
            match at.filter(|_| is_here) {
                // Without it, those after it are one place earlier.
                Some(at) => {
                    let to = if gap > at { gap - 1 } else { gap };
                    if let Some(view) = self.views.get_mut(id) {
                        view.gap = None;
                        if let Some(held) = &mut view.held {
                            held.card.is_dropped = true;
                        }
                    }
                    self.put(out, daemon, id, &name, to, seat)?;
                }
                None => {
                    let mut props =
                        vec![Prop::val("tab", name), Prop::val("index", gap.to_string())];
                    props.extend(seat);
                    let seq = daemon.next_seq("attach");
                    frame(out, |em| em.event("attach", seq, id, &props))?;
                }
            }
        }
        Ok(Answer {
            handled: true,
            captures: false,
            action: Some("move"),
        })
    }

    /// What is dragged is a tab over a bar, and a picture elsewhere.
    pub(super) fn turn_card(&mut self, out: Out, from: &str) -> io::Result<()> {
        let is_over = self
            .views
            .iter()
            .any(|(id, view)| client(id) == client(from) && view.gap.is_some());
        let Some(view) = self.views.get_mut(from) else {
            return Ok(());
        };
        match &mut view.held {
            Some(held) if held.is_dragged && held.card.is_over != is_over => {
                held.card.is_over = is_over;
                frame(out, |em| view.draw_dragged(em, false))
            }
            _ => Ok(()),
        }
    }
}
