//! Searching, places and routes.

use super::{Asked, CLOSE, Maps, STOPS, Shelf, Wish, from_here};
use crate::follow::Way;
use crate::geo;
use crate::geo::{Area, Camera, Place, Wanted};
use crate::search::{Question, Spot};
use byo_kit::tr;

impl Maps {
    pub(super) fn ask(&mut self, asked: Asked, url: String, note: &str) {
        let id = self.map.number();
        self.asked = Some((id, asked));
        note.clone_into(&mut self.note);
        if self.web.send(Question { id, url }).is_err() {
            self.asked = None;
            self.note = tr!("The request can’t be sent").into();
        }
        self.draw();
    }

    /// Whether the note is about something that will be there soon
    pub(super) fn is_busy(&self) -> bool {
        !self.note.is_empty() && (self.asked.is_some() || self.is_locating)
    }

    pub(super) fn view_area(&self) -> Option<Area> {
        let size = self.map.mover.size;
        let corner = |at| self.map.mover.camera.to_world(at, size).place();
        let (from, to) = self.map.mover.corners();
        let area = Area {
            from: corner((from.0, to.1)),
            to: corner((to.0, from.1)),
        };
        // All of the world, or across the date line, says nothing.
        (area.from.lon < area.to.lon && self.map.mover.camera.zoom > 4.0).then_some(area)
    }

    /// Something that was typed, which can also be coordinates or a link
    pub(super) fn search(&mut self, text: &str, end: Option<usize>) {
        let text = text.trim();
        if text.is_empty() {
            return self.clear_results();
        }
        let known = match geo::read_link(text) {
            Some(Wanted::Search(text)) => return self.search(&text, end),
            Some(Wanted::At(place, _)) => Some(place),
            None => geo::read_place(text),
        };
        if let Some(place) = known {
            // Nobody has to be asked for that.
            self.drop_wish();
            self.asked = None;
            self.chosen = None;
            self.asks_end = end;
            return self.found(vec![Spot::at(place)]);
        }
        let text = text.to_owned();
        self.wants(Wish::Search { text, end });
    }

    pub(super) fn clear_results(&mut self) {
        self.results = None;
        self.asks_end = None;
        self.asked = None;
        self.note.clear();
        self.selected = None;
        self.draw();
    }

    pub(super) fn found(&mut self, spots: Vec<Spot>) {
        self.selected = None;
        self.note.clear();
        if let [one] = &spots[..] {
            let one = one.clone();
            // It was looked for, so it is kept, as others are.
            self.results = Some(spots);
            return self.choose(one);
        }
        if spots.is_empty() {
            self.results = None;
            self.note = tr!("No results").into();
            return self.draw();
        }
        self.raise();
        let places: Vec<Place> = spots.iter().map(|s| s.place).collect();
        self.results = Some(spots);
        if let Some(area) = Area::around(&places) {
            self.show(area);
        }
        self.draw();
    }

    pub(super) fn show(&mut self, area: Area) {
        self.map.mover.show(area, CLOSE + 1.0);
    }

    pub(super) fn show_spot(&mut self, spot: &Spot) {
        match spot.area {
            Some(area) => self.show(area),
            None => {
                let zoom = self.map.mover.camera.zoom.max(CLOSE);
                self.map.mover.look_at(Camera::at(spot.place, zoom));
            }
        }
    }

    /// One of the results, or of those that were kept
    pub(super) fn choose(&mut self, spot: Spot) {
        if self.results.is_some() || self.asks_end.is_some() || self.shelf == Shelf::Recent {
            self.saved.add_recent(&spot);
            self.store();
        }
        if let Some(end) = self.asks_end.take() {
            self.results = None;
            self.selected = None;
            self.show_spot(&spot);
            if let Some(place) = self.ends.get_mut(end) {
                *place = Some(spot);
            }
            return self.find_route();
        }
        self.show_side();
        self.show_spot(&spot);
        self.chosen = Some(spot);
        // The others are still on the map, but not in the list.
        self.results = None;
        self.selected = None;
        self.note.clear();
        self.draw();
    }

    /// All places of the route that are known, or none if it has no start or no destination yet
    pub(super) fn stops(&self) -> Vec<Spot> {
        match &self.ends[..] {
            [Some(_), .., Some(_)] => self.ends.iter().flatten().cloned().collect(),
            _ => Vec::new(),
        }
    }

    pub(super) fn forget_routes(&mut self) {
        self.routes.clear();
        self.way = None;
        self.position = None;
        self.selected = None;
        self.set_line(Vec::new());
    }

    pub(super) fn set_line(&mut self, line: Vec<geo::Point>) {
        self.map.set_line(line);
    }

    pub(super) fn find_route(&mut self) {
        // While someone follows it, they need the old one until there is another.
        if !self.is_following {
            self.forget_routes();
        }
        self.asked = None;
        self.note.clear();
        match self.stops().is_empty() {
            true => self.drop_wish(),
            false => self.wants(Wish::Route),
        }
        self.draw();
    }

    /// Show one of the ways to get there.
    pub(super) fn pick(&mut self, i: usize) {
        let Some(route) = self.routes.get(i) else {
            return;
        };
        let line = route.line.iter().map(|p| p.point()).collect();
        let area = Area::around(&route.line);
        self.way = Some(Way::new(route));
        self.set_line(line);
        self.picked = i;
        self.position = None;
        self.selected = None;
        match (self.is_following, self.here) {
            (true, Some(here)) => self.arrived(here),
            (true, None) => self.go_to_step(0),
            (false, _) => {
                if let Some(area) = area {
                    self.show(area);
                }
            }
        }
        self.draw();
    }

    /// With what is known about it already
    pub(super) fn begin_route(&mut self) {
        if self.is_routing {
            return;
        }
        self.is_routing = true;
        self.show_side();
        self.drop_wish();
        self.results = None;
        self.asks_end = None;
        self.asked = None;
        self.selected = None;
        let here = self.here.map(|h| from_here(h.place));
        self.ends = vec![here, self.chosen.take()];
    }

    pub(super) fn set_end(&mut self, end: usize, spot: Spot) {
        self.begin_route();
        self.asks_end = None;
        self.results = None;
        if let Some(place) = self.ends.get_mut(end) {
            *place = Some(spot);
        }
        self.find_route();
    }

    /// Change which places there are. It only has to be asked again if that makes a difference.
    pub(super) fn change_ends(&mut self, change: impl FnOnce(&mut Vec<Option<Spot>>)) {
        let old = self.stops();
        change(&mut self.ends);
        // What was looked for may be for another one now.
        self.results = None;
        self.asks_end = None;
        if matches!(self.asked, Some((_, Asked::Search(Some(_))))) {
            self.asked = None;
            self.note.clear();
        }
        match self.stops() == old {
            true => self.draw(),
            false => self.find_route(),
        }
    }

    pub(super) fn new_end_id(&mut self) -> usize {
        self.last_end_id += 1;
        self.last_end_id - 1
    }

    /// Which of the places in the panel something is about, such as `stop-2`
    pub(super) fn end_of(&self, id: &str) -> Option<usize> {
        let id: usize = id.rsplit_once('-')?.1.parse().ok()?;
        self.end_ids.iter().position(|i| *i == id)
    }

    pub(super) fn drop_end(&mut self, at: usize) -> bool {
        let can = self.ends.len() > 2;
        if can {
            self.end_ids.remove(at);
            self.change_ends(|ends| drop(ends.remove(at)));
        }
        can
    }

    /// The places in the order that someone has put them into
    pub(super) fn reorder_ends(&mut self, order: &str) -> bool {
        let order: Vec<usize> = order.lines().filter_map(|id| self.end_of(id)).collect();
        let mut all = order.clone();
        all.sort_unstable();
        let is_all = all.into_iter().eq(0..self.ends.len());
        if is_all {
            self.end_ids = order.iter().map(|at| self.end_ids[*at]).collect();
            self.change_ends(|ends| *ends = order.iter().map(|at| ends[*at].clone()).collect());
        }
        is_all
    }

    pub(super) fn can_add_stop(&self) -> bool {
        self.is_routing && !self.is_following && self.ends.len() < STOPS
    }

    /// Another stop before the destination
    pub(super) fn add_stop(&mut self, spot: Option<Spot>) -> bool {
        if !self.can_add_stop() {
            return false;
        }
        let id = self.new_end_id();
        self.end_ids.insert(self.ends.len() - 1, id);
        self.change_ends(|ends| ends.insert(ends.len() - 1, spot));
        true
    }
}
