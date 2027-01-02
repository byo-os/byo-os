//! Following a route, and what else is done with places.

use byo_kit::out::val;
use byo_kit::tr;

use super::{ASTRAY, Asked, CLOSE, Maps, VAGUE, from_here};
use crate::follow::Position;
use crate::geo::{Camera, Place, Wanted};
use crate::search::Spot;
use crate::{geo, locate, search, web};

impl Maps {
    pub(super) fn follow(&mut self) -> bool {
        if self.is_following {
            self.stop_following();
            return true;
        }
        if self.route().is_none_or(|r| r.steps.is_empty()) {
            return false;
        }
        self.results = None;
        self.asks_end = None;
        self.is_following = true;
        self.show_side();
        self.position = None;
        self.note.clear();
        (self.locate)(locate::Wanted::Follow);
        self.go_to_step(self.selected.unwrap_or(0));
        self.page(|page| page.focus("map", ""));
        true
    }

    pub(super) fn stop_following(&mut self) {
        if std::mem::take(&mut self.is_following) {
            (self.locate)(locate::Wanted::Stop);
            self.position = None;
            self.note.clear();
            // They could be those of another route that never came.
            self.drop_wish();
            self.asked = None;
            self.ends = self.went.iter().cloned().map(Some).collect();
            self.draw();
        }
    }

    pub(super) fn go_to_step(&mut self, i: usize) {
        let Some(place) = self.steps().get(i).map(|s| s.place) else {
            return;
        };
        self.selected = Some(i);
        let zoom = self.map.mover.camera.zoom.max(CLOSE);
        self.map.mover.look_at(Camera::at(place, zoom));
        self.draw();
    }

    /// To the next one or the one before, by hand
    pub(super) fn turn_page(&mut self, is_next: bool) -> bool {
        let Some((i, _)) = self.step().filter(|_| self.is_following) else {
            return false;
        };
        match is_next {
            true => self.go_to_step(i + 1),
            false => self.go_to_step(i.saturating_sub(1)),
        }
        true
    }

    /// The system says where the computer is while someone follows a route.
    pub(super) fn moved(&mut self, found: Result<locate::Found, String>) {
        if !self.is_following {
            return;
        }
        match found {
            Ok(found) => {
                // If someone looks at something else, the map stays there.
                let can_see = |place: Place| self.map.mover.shows(place.point());
                let goes_along =
                    found.accuracy <= VAGUE && self.here.is_none_or(|h| can_see(h.place));
                self.here = Some(found);
                self.arrived(found);
                if goes_along {
                    let zoom = self.map.mover.camera.zoom.max(CLOSE);
                    self.map.mover.look_at(Camera::at(found.place, zoom));
                }
            }
            Err(why) => {
                tracing::info!("no position to follow: {why}");
                self.note = tr!(
                    "Your location isn’t available. Use Next and Back to go through the steps."
                )
                .into();
            }
        }
        self.draw();
    }

    /// Whether that is too far from the route to say what comes next
    pub(super) fn is_astray(&self, position: &Position) -> bool {
        let accuracy = self.here.map_or(0.0, |h| h.accuracy);
        position.away > ASTRAY.max(2.0 * accuracy)
    }

    /// Someone is here on the route now. A step that they look at stays until another one comes next.
    pub(super) fn arrived(&mut self, found: locate::Found) {
        if found.accuracy > VAGUE {
            self.position = None;
            self.note = tr!("Your location is only approximate").into();
            return;
        }
        let last = self.position;
        let along = last.map(|p| p.along);
        let way = self.way.as_ref();
        self.position = way.and_then(|w| w.locate(found.place, along));
        self.note.clear();
        let Some(now) = self.position else {
            return;
        };
        if self.is_astray(&now) {
            self.note = tr!("You’re off the route").into();
            return;
        }
        if last.is_none_or(|l| l.next != now.next) {
            self.selected = Some(now.next);
        }
    }

    /// Another route from where they are, through the stops that are still to come
    pub(super) fn again(&mut self) -> bool {
        let Some(here) = self.here.filter(|_| self.is_following) else {
            return false;
        };
        let leg = match (self.position, self.route()) {
            (Some(at), Some(route)) => route.steps.get(at.next).map(|s| s.leg),
            _ => self.step().map(|(_, s)| s.leg),
        };
        let rest = self.went.iter().skip(leg.unwrap_or(0) + 1).cloned();
        let ends = std::iter::once(from_here(here.place)).chain(rest);
        self.ends = ends.map(Some).collect();
        self.find_route();
        true
    }

    /// Back to where one was before. Returns whether there was something.
    pub(super) fn back(&mut self) -> bool {
        self.drop_wish();
        if self.is_following {
            self.stop_following();
            return true;
        }
        let is_open = self.results.is_some() || self.chosen.is_some() || self.is_routing;
        if !is_open && self.note.is_empty() {
            return false;
        }
        if self.results.take().is_none() {
            self.chosen = None;
            self.is_routing = false;
            self.ends = vec![None, None];
            self.forget_routes();
        }
        self.clear_results();
        true
    }

    /// Back to the map, whatever there is
    pub(super) fn leave(&mut self) {
        while self.back() {}
    }

    pub(super) fn answer(&mut self, answer: search::Answer) {
        let Some((_, asked)) = self.asked.take_if(|(id, _)| *id == answer.id) else {
            return;
        };
        let broken = tr!("The server sent an invalid response");
        let result = answer.result.and_then(|data| {
            match asked {
                Asked::Search(end) => {
                    let spots = search::read_places(&data).ok_or(broken)?;
                    self.asks_end = end;
                    self.found(spots);
                }
                Asked::What(place) => {
                    let spot = search::read_reverse(&data).unwrap_or_else(|| Spot::at(place));
                    // What was found can be a whole street, but someone wants to know about this.
                    let spot = Spot {
                        place,
                        area: None,
                        ..spot
                    };
                    self.note.clear();
                    self.show_side();
                    self.chosen = Some(spot);
                    self.draw();
                }
                Asked::Route => {
                    self.routes = web::read_routes(&data)?;
                    self.went.clone_from(&self.asks_about);
                    self.note.clear();
                    self.pick(0);
                }
            }
            Ok(())
        });
        if let Err(text) = result {
            self.note = text;
            self.draw();
        }
    }

    pub(super) fn located(&mut self, found: Result<locate::Found, String>) {
        self.is_locating = false;
        match found {
            Ok(found) => {
                self.note.clear();
                self.here = Some(found);
                let zoom = self.map.mover.camera.zoom.max(CLOSE - 1.0);
                self.map.mover.look_at(Camera::at(found.place, zoom));
                if self.is_routing && self.ends[0].is_none() {
                    self.set_end(0, from_here(found.place));
                }
            }
            Err(text) => self.note = text,
        }
        self.draw();
    }

    pub(super) fn favorite(&mut self) -> bool {
        let Some(spot) = self.chosen.clone() else {
            return false;
        };
        match self.saved.favorite(spot.place) {
            Some(i) => drop(self.saved.favorites.remove(i)),
            None => self.saved.favorites.push(spot),
        }
        self.store();
        self.draw();
        true
    }

    pub(super) fn rename(&mut self, name: &str) {
        let name = name.trim();
        let Some(spot) = self.chosen.as_mut().filter(|_| !name.is_empty()) else {
            return;
        };
        name.clone_into(&mut spot.name);
        if let Some(i) = self.saved.favorite(spot.place) {
            name.clone_into(&mut self.saved.favorites[i].name);
            self.store();
        }
        self.draw();
    }

    pub(super) fn store(&mut self) {
        let camera = self.map.mover.seen();
        self.saved.last = Some((camera.place(), camera.zoom));
        let Some(path) = &self.path else {
            return;
        };
        if let Err(e) = self.saved.store(path) {
            tracing::error!("can't write to {}: {e}", path.display());
            self.note = tr!("Your places can’t be saved").into();
        }
    }

    pub(super) fn copy(&mut self, text: String, seat: &str) {
        let mut props = vec![val("types", "text/plain;charset=utf-8,text/plain")];
        props.extend((!seat.is_empty()).then(|| val("seat", seat)));
        self.copied = Some(text);
        self.out
            .batch(|em| em.upsert("clipboard", "copied", &props));
    }

    /// The place that is chosen, with a link that opens everywhere. Returns whether there is one.
    pub(super) fn share(&self, seat: &str) -> bool {
        let is_some = self.chosen.is_some();
        self.chosen.iter().for_each(|s| self.share_spot(s, seat));
        is_some
    }

    pub(super) fn share_spot(&self, spot: &Spot, seat: &str) {
        // Without an address, it is where it is.
        let detail = match spot.detail.is_empty() {
            true => spot.place.label(),
            false => spot.detail.clone(),
        };
        let text = match detail == spot.name {
            true => detail,
            false => format!("{}\n{detail}", spot.name),
        };
        let mut props = vec![
            val("parent", "w"),
            val("title", &*spot.name),
            val("text", text),
            val("url", spot.place.web_link(self.map.mover.camera.zoom)),
        ];
        props.extend((!seat.is_empty()).then(|| val("seat", seat)));
        self.page(|page| page.put("share", "share", &props));
    }

    pub(super) fn open_link(&mut self, url: &str) -> bool {
        let Some(opener) = self.opener.clone() else {
            return false;
        };
        let (seq, url) = (self.map.number(), [val("url", url)]);
        self.out.batch(|em| em.request("open", seq, &opener, &url));
        true
    }

    /// A `geo:` link that someone has opened, or something to search for
    pub(super) fn open(&mut self, text: &str) {
        self.leave();
        self.show_side();
        match geo::read_link(text) {
            Some(Wanted::At(place, zoom)) => {
                self.chosen = Some(Spot::at(place));
                self.map
                    .mover
                    .look_at(Camera::at(place, zoom.unwrap_or(CLOSE)));
                self.draw();
            }
            Some(Wanted::Search(text)) => self.search_for(&text),
            None => self.search_for(text),
        }
    }

    /// It should be in the field, too, as if someone had typed it there.
    pub(super) fn search_for(&mut self, text: &str) {
        self.typed = Some(text.trim().to_owned());
        self.draw();
        self.search(text, None);
    }
}
