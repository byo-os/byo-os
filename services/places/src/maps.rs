//! The maps, and what is on them.

use std::collections::HashMap;

use byo::Prop;
use byo_kit::opening;
use byo_kit::out::{flag, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has};
use byo_map::geo::{Area, Place};
use byo_map::hands::{self, STILL};
use byo_map::locate::Found;
use byo_map::map::{Change, Map};
use byo_map::sources::COPYRIGHT;

use super::{Drag, Places, Shown, ids};
use crate::choice::Choice;
use crate::colors::Palette;
use crate::marks::{self, Kind, Mark};
use crate::view::{Common, Heard, View};

/// How far the arrow keys move a pin
const STEP: f64 = 10.0;
/// From here on, a search is for what is around
const NEAR: f64 = 5.0;

impl Places {
    // -- maps -------------------------------------------------------------------------------------

    pub(super) fn make_map(&mut self, key: &str, props: &[Prop]) {
        let number = self.next_number();
        let ids = ids(number);
        let map = Map::new(
            self.out.clone(),
            &ids.of("root"),
            &ids,
            self.workers.loader(number),
            self.workers.painters(number),
            self.requests.clone(),
            byo_map::saved::start(&Default::default()),
        );
        let mut view = View::new(ids, map);
        view.learn(props, &self.common);
        let shown = Shown {
            number,
            view,
            has_begun: false,
            is_there: false,
            drag: None,
        };
        self.maps.insert(key.to_owned(), shown);
        self.share();
        self.draw_lines(key);
    }

    pub(super) fn drop_map(&mut self, key: &str) {
        self.locating.retain(|(k, _)| k != key);
        if let Some(mut shown) = self.maps.remove(key) {
            shown.view.map.close();
            self.share();
        }
        if key.starts_with('@') {
            self.marks.retain(|_, m| m.map != key);
        }
    }

    /// All of them together take as much memory as one.
    pub(super) fn share(&mut self) {
        let share = 1.0 / self.maps.len().max(1) as f64;
        for shown in self.maps.values_mut() {
            shown.view.map.use_share(share);
        }
    }

    /// All views of a map, as they are now
    pub(super) fn map_content(&mut self, key: &str) -> Vec<u8> {
        let mut page = Page::new(());
        let Some(shown) = self.maps.get_mut(key) else {
            return Vec::new();
        };
        shown.is_there = true;
        let (root, props) = (shown.view.id("root"), shown.view.root());
        let own = match key.starts_with('@') {
            true => self.marks.get_mut(key),
            false => None,
        };
        let palette = palette(&shown.view, &self.common);
        let position = own.as_ref().map(|m| position(&shown.view, m));
        page.put_with("view", &root, &props, |page| {
            shown
                .view
                .window(&self.common, page, |page| match own.zip(position) {
                    Some((mark, position)) => {
                        mark.sent.clone_from(&position);
                        mark.draw(position, &palette, page);
                    }
                    None => page.slot("_", |_| ()),
                });
        });
        page.commands
    }

    /// What an app says about a `map-view`
    pub(super) fn expand_map(&mut self, seq: u64, object: &str, props: &[Prop]) {
        match self.maps.get_mut(object) {
            Some(shown) => shown.view.learn(props, &self.common),
            None => self.make_map(object, props),
        }
        let content = self.map_content(object);
        self.out
            .batch(|em| em.expanded_with(seq, |em| em.raw(&content)));
        // Colors can be others on a dark map.
        self.draw_lines(object);
        self.redraw_pins(object);
        if let Some(shown) = self.maps.get_mut(object) {
            shown.view.refresh();
        }
    }

    /// The compositor is about to show it.
    pub(super) fn draw_map(&mut self, key: &str) {
        let Some(shown) = self.maps.get_mut(key) else {
            return;
        };
        if !std::mem::replace(&mut shown.has_begun, true) {
            self.workers.begin(shown.number, &mut shown.view.map);
        }
        let places: Vec<Place> = match shown.view.shows_all() {
            true => {
                let on_it = self.marks.values().filter(|m| m.map == key);
                on_it.flat_map(Mark::places).collect()
            }
            false => Vec::new(),
        };
        let mut page = Page::new(());
        if shown.view.draw(&self.common, &places, &mut page) {
            move_marks(key, &shown.view, &mut self.marks, &mut page);
        }
        page.send(&self.out);
        shown.view.map.sent();
        let rested = shown.view.rested();
        if let Some(props) = rested.filter(|_| !key.starts_with('@')) {
            self.emit("move", key, &props);
        }
    }

    pub(super) fn changed(&mut self, key: &str, change: Change) {
        if matches!(change, Change::Map | Change::All)
            && let Some(shown) = self.maps.get_mut(key)
        {
            shown.view.refresh();
        }
    }

    /// Something that counts for all maps is different.
    pub(super) fn use_common(&mut self) {
        for shown in self.maps.values_mut() {
            let props = shown.view.props().to_vec();
            shown.view.learn(&props, &self.common);
            shown.view.refresh();
        }
        for key in self.maps.keys().cloned().collect::<Vec<_>>() {
            self.draw_lines(&key);
            self.redraw_pins(&key);
        }
    }

    pub(super) fn map_area(&self, key: &str) -> Option<Area> {
        let mover = &self.maps.get(key)?.view.map.mover;
        let (from, to) = mover.corners();
        let camera = mover.seen();
        let size = mover.size;
        let place = |at| camera.to_world(at, size).place();
        let area = Area {
            from: place((from.0, to.1)),
            to: place((to.0, from.1)),
        };
        // All of the world, or across the date line, says nothing.
        let is_part = size.0 >= 1.0 && camera.zoom >= NEAR && area.from.lon < area.to.lon;
        is_part.then_some(area)
    }

    pub(super) fn fit_map(&mut self, key: &str, places: &[Place]) {
        if let Some(shown) = self.maps.get_mut(key) {
            shown.view.fit(places, byo_map::geo::AROUND_AREA);
        }
    }

    // -- where the computer is --------------------------------------------------------------------

    /// Someone wants to see that on a map. It is only chosen, and told to an app, if they want that, too.
    pub(super) fn locate(&mut self, key: &str, is_chosen: bool) {
        let Some(shown) = self.maps.get_mut(key) else {
            return;
        };
        shown.view.is_locating = true;
        shown.view.refresh();
        if self.locating.is_empty() {
            self.workers.locate();
        }
        self.locating.retain(|(k, _)| k != key);
        self.locating.push((key.to_owned(), is_chosen));
    }

    pub(super) fn located(&mut self, found: Result<Found, String>) {
        for (key, is_chosen) in std::mem::take(&mut self.locating) {
            let Some(shown) = self.maps.get_mut(&key) else {
                continue;
            };
            shown.view.is_locating = false;
            let chooser = key.strip_prefix('@').and_then(|n| n.parse::<u64>().ok());
            match &found {
                Ok(found) => {
                    shown.view.here = Some(*found);
                    shown.view.come_close(found.place);
                    if let Some(number) = chooser.filter(|_| is_chosen) {
                        self.chosen_on_map(number, found.place, None);
                    }
                }
                Err(text) => {
                    shown.view.refresh();
                    match chooser {
                        Some(number) => self.note(number, text),
                        None => tracing::info!("nobody knows where this computer is: {text}"),
                    }
                }
            }
        }
    }

    // -- what is on them --------------------------------------------------------------------------

    /// Lines and areas
    pub(super) fn draw_lines(&mut self, key: &str) {
        let Some(shown) = self.maps.get_mut(key) else {
            return;
        };
        let mut lines: Vec<&Mark> = self.marks.values().filter(|m| m.map == key).collect();
        lines.sort_by_key(|m| (m.kind == Kind::Line, m.number));
        let palette = palette(&shown.view, &self.common);
        let all = lines.iter().filter_map(|m| m.drawing(&palette)).collect();
        shown.view.set_drawings(all);
    }

    pub(super) fn redraw_pins(&mut self, key: &str) {
        let pins = self.marks.iter().filter(|(_, m)| m.map == key);
        let pins = pins.filter(|(_, m)| m.kind == Kind::Pin);
        for id in pins.map(|(id, _)| id.clone()).collect::<Vec<_>>() {
            self.redraw_mark(&id);
        }
    }

    pub(super) fn redraw_mark(&mut self, id: &str) {
        let Some(mark) = self.marks.get_mut(id) else {
            return;
        };
        let Some(shown) = self.maps.get(&mark.map).filter(|s| s.is_there) else {
            return;
        };
        let position = position(&shown.view, mark);
        mark.sent.clone_from(&position);
        let palette = palette(&shown.view, &self.common);
        self.out.page(|page| mark.draw(position, &palette, page));
    }

    pub(super) fn expand_mark(&mut self, seq: u64, object: &str, kind: Kind, props: &[Prop]) {
        let number = match self.marks.get(object).filter(|m| m.kind == kind) {
            Some(mark) => mark.number,
            None => {
                let number = self.next_number();
                self.marks
                    .insert(object.to_owned(), Mark::new(number, kind));
                number
            }
        };
        let Some(mark) = self.marks.get_mut(object) else {
            return;
        };
        debug_assert_eq!(mark.number, number);
        let old = std::mem::take(&mut mark.map);
        mark.learn(props);
        let map = mark.map.clone();
        let (position, palette) = match self.maps.get(&map) {
            Some(shown) => (
                position(&shown.view, mark),
                palette(&shown.view, &self.common),
            ),
            None => (vec![flag("hidden")], self.common.palette),
        };
        let mut page = Page::new(());
        mark.sent.clone_from(&position);
        mark.draw(position, &palette, &mut page);
        self.out
            .batch(|em| em.expanded_with(seq, |em| em.raw(&page.commands)));
        if matches!(kind, Kind::Line | Kind::Area) {
            self.draw_lines(&map);
            if old != map {
                self.draw_lines(&old);
            }
        }
        if let Some(shown) = self.maps.get_mut(&map)
            && shown.view.shows_all()
        {
            shown.view.refresh();
        }
    }

    /// The pin of a chooser, and the circle around it
    pub(super) fn put_pin(&mut self, key: &str, choice: &Choice, is_far: bool) {
        let circle = format!("{key}-circle");
        let Some(place) = choice.place else {
            if let Some(mark) = self.marks.remove(key)
                && self.maps.get(key).is_some_and(|s| s.is_there)
            {
                self.out.page(|page| page.remove("view", &mark.id("root")));
            }
            self.marks.remove(&circle);
            return self.draw_lines(key);
        };
        let mut props = marks::said(place);
        props.push(val("in", key));
        let mut around = props.clone();
        props.extend([val("color", "red"), flag("draggable"), flag("selected")]);
        around.push(val("color", "accent"));
        around.extend(choice.radius.map(|r| val("radius", r.to_string())));
        let is_new = !self.marks.contains_key(key);
        for (id, kind, props) in [(key, Kind::Pin, props), (&circle, Kind::Area, around)] {
            let number = self.next_number();
            let mark = self.marks.entry(id.to_owned());
            let mark = mark.or_insert_with(|| Mark::new(number, kind));
            mark.learn(&props);
            mark.place = Some(place);
        }
        self.draw_lines(key);
        if is_far && let Some(shown) = self.maps.get_mut(key) {
            match choice.radius {
                Some(radius) => {
                    let circle = byo_map::drawings::circle(place, radius);
                    let places: Vec<Place> = circle.into_iter().map(|p| p.place()).collect();
                    shown.view.fit(&places, 24.0);
                }
                None => shown.view.come_close(place),
            }
        }
        match is_new {
            false => self.redraw_mark(key),
            true => self.add_pin(key),
        }
    }

    pub(super) fn add_pin(&mut self, key: &str) {
        let shown = self.maps.get(key).filter(|s| s.is_there);
        let Some((shown, mark)) = shown.zip(self.marks.get_mut(key)) else {
            return;
        };
        let position = position(&shown.view, mark);
        mark.sent.clone_from(&position);
        let palette = palette(&shown.view, &self.common);
        let around = shown.view.id("marks");
        self.out.page(|page| {
            page.patch_with("view", &around, |page| mark.draw(position, &palette, page));
        });
    }

    /// The pin there, the last one first, as it is on top
    pub(super) fn pin_at(
        &self,
        key: &str,
        at: (f64, f64),
        is_wanted: impl Fn(&Mark) -> bool,
    ) -> Option<String> {
        let view = &self.maps.get(key)?.view;
        let hits = self.marks.iter().filter(|(_, m)| {
            let is_pin = m.map == key && m.kind == Kind::Pin && !m.is_disabled();
            is_pin && is_wanted(m) && m.place.is_some_and(|p| m.hits(view.at(p), at))
        });
        let top = hits.max_by_key(|(_, m)| m.number);
        top.map(|(id, _)| id.clone())
    }

    /// Someone has chosen a pin, or nothing.
    pub(super) fn select(&mut self, key: &str, pin: Option<&str>) {
        if key.starts_with('@') {
            return;
        }
        let pins = self.marks.iter_mut().filter(|(_, m)| m.map == key);
        let mut changed = Vec::new();
        for (id, mark) in pins {
            let is_selected = pin == Some(id);
            if mark.kind == Kind::Pin && mark.is_selected != is_selected {
                mark.is_selected = is_selected;
                changed.push(id.clone());
            }
        }
        changed.iter().for_each(|id| self.redraw_mark(id));
        if let Some(id) = pin {
            self.emit("select", id, &[]);
        }
    }

    /// A pin was put somewhere else.
    pub(super) fn put_mark(&mut self, id: &str, place: Place, is_over: bool) {
        let Some(mark) = self.marks.get_mut(id) else {
            return;
        };
        mark.place = Some(place);
        if let Some(number) = id.strip_prefix('@').and_then(|n| n.parse().ok()) {
            if let Some(circle) = self.marks.get_mut(&format!("{id}-circle")) {
                circle.place = Some(place);
            }
            self.draw_lines(id);
            if is_over {
                return self.chosen_on_map(number, place, None);
            }
        } else if is_over {
            self.emit("change", id, &marks::said(place));
        }
        self.redraw_mark(id);
    }

    // -- what people do ---------------------------------------------------------------------------

    /// Returns whether it was handled, and whether the pointer stays with it.
    pub(super) fn map_event(
        &mut self,
        number: u64,
        part: &str,
        kind: &str,
        props: &[Prop],
    ) -> (bool, bool) {
        let now = self.began.elapsed().as_secs_f64();
        let Some((key, _)) = self.map_by_number(number) else {
            return (false, false);
        };
        if part == "root"
            && let Some(done) = self.drag_event(&key, kind, props)
        {
            return done;
        }
        let Some(shown) = self.maps.get_mut(&key) else {
            return (false, false);
        };
        let heard = shown.view.event(part, kind, props, now);
        match heard {
            Heard::Nothing => {
                // So that one can also put a pin somewhere without a pointer.
                let is_press = matches!(get(props, "key"), Some("Enter" | " "));
                if kind != "keydown" || !is_press || part != "root" {
                    return (false, false);
                }
                let at = shown.view.map.mover.middle();
                self.click(&key, at, 0, props);
            }
            Heard::Handled if matches!(kind, "focus" | "blur") => {
                let (id, root) = (shown.view.id("root"), shown.view.root());
                self.out.page(|page| page.put("view", &id, &root));
            }
            Heard::Handled => {}
            Heard::Held => return (true, true),
            Heard::Clicked(at) => self.click(&key, at, 0, props),
            Heard::Menu(at) => self.click(&key, at, 2, props),
            Heard::Locate => self.locate(&key, false),
            Heard::Credit => self.open_credit(props),
        }
        (true, false)
    }

    /// Moving a pin. `None` if it is about the map.
    pub(super) fn drag_event(
        &mut self,
        key: &str,
        kind: &str,
        props: &[Prop],
    ) -> Option<(bool, bool)> {
        let at = hands::point(props);
        if kind == "pointerdown" {
            if get(props, "button").is_some_and(|b| b != "0") {
                return None;
            }
            let id = self.pin_at(key, at, Mark::can_drag)?;
            let from = self.marks.get(&id)?.place;
            let shown = self.maps.get_mut(key)?;
            let tip = shown.view.at(from?);
            shown.drag = Some(Drag {
                mark: id,
                from,
                by: (tip.0 - at.0, tip.1 - at.1),
                start: at,
                has_moved: false,
            });
            return Some((true, true));
        }
        let shown = self.maps.get_mut(key)?;
        let drag = shown.drag.as_mut()?;
        let id = drag.mark.clone();
        let place = |view: &View, drag: &Drag| view.place((at.0 + drag.by.0, at.1 + drag.by.1));
        match kind {
            "pointermove" => {
                let far = (at.0 - drag.start.0).hypot(at.1 - drag.start.1);
                drag.has_moved |= far >= STILL;
                if drag.has_moved {
                    let place = place(&shown.view, drag);
                    self.put_mark(&id, place, false);
                }
            }
            "pointerup" => {
                let drag = shown.drag.take()?;
                match drag.has_moved {
                    true => {
                        let place = place(&shown.view, &drag);
                        self.put_mark(&id, place, true);
                    }
                    false => self.select(key, Some(&id)),
                }
            }
            "pointercancel" => {
                let drag = shown.drag.take()?;
                if let Some(from) = drag.from.filter(|_| drag.has_moved) {
                    self.put_mark(&id, from, false);
                }
            }
            _ => return None,
        }
        Some((true, false))
    }

    /// Someone has clicked there, with this button.
    pub(super) fn click(&mut self, key: &str, at: (f64, f64), button: u8, props: &[Prop]) {
        let pin = match button {
            0 => self.pin_at(key, at, |_| true),
            _ => None,
        };
        if pin.is_some() {
            return self.select(key, pin.as_deref());
        }
        let Some(shown) = self.maps.get(key) else {
            return;
        };
        let (place, name) = (shown.view.place(at), shown.view.name_at(at));
        if let Some(number) = key.strip_prefix('@').and_then(|n| n.parse().ok()) {
            if button == 0 {
                let (place, name) = name.map_or((place, None), |(n, p)| (p, Some(n)));
                self.chosen_on_map(number, place, name);
            }
            return;
        }
        self.select(key, None);
        let mut told = marks::said(place);
        told.extend([
            val("x", format!("{:.1}", at.0)),
            val("y", format!("{:.1}", at.1)),
            val("button", button.to_string()),
        ]);
        told.extend(name.map(|(name, _)| val("name", name)));
        // For a menu there, and for what opens out of it
        for name in ["client-x", "client-y", "seat"] {
            told.extend(get(props, name).map(|value| val(name, value)));
        }
        self.emit("click", key, &told);
    }

    pub(super) fn open_credit(&self, event: &[Prop]) {
        let Some(opener) = &self.opener else {
            return;
        };
        let mut props = vec![val("url", COPYRIGHT)];
        props.extend(opening::asked_by(event));
        self.request("open", opener, &props);
    }

    pub(super) fn mark_event(&mut self, number: u64, kind: &str, props: &[Prop]) -> bool {
        let found = self.marks.iter_mut().find(|(_, m)| m.number == number);
        let Some((id, mark)) = found.map(|(id, mark)| (id.clone(), mark)) else {
            return false;
        };
        let key = mark.map.clone();
        if matches!(kind, "focus" | "blur") {
            mark.has_focus = kind == "focus" && !has(props, "directional");
            self.redraw_mark(&id);
            return true;
        }
        if kind != "keydown" {
            return false;
        }
        let by = match get(props, "key") {
            Some("Enter" | " ") => {
                self.select(&key, Some(&id));
                return true;
            }
            Some("ArrowLeft") => (-STEP, 0.0),
            Some("ArrowRight") => (STEP, 0.0),
            Some("ArrowUp") => (0.0, -STEP),
            Some("ArrowDown") => (0.0, STEP),
            _ => return false,
        };
        let (Some(shown), Some(place)) = (self.maps.get(&key), mark.place) else {
            return false;
        };
        if !mark.can_drag() {
            return false;
        }
        let at = shown.view.at(place);
        let place = shown.view.place((at.0 + by.0, at.1 + by.1));
        self.put_mark(&id, place, true);
        true
    }
}

/// With the colors for a dark map, if it is one
fn palette(view: &View, common: &Common) -> Palette {
    Palette {
        is_dark: view.is_dark(common),
        ..common.palette
    }
}

fn position(view: &View, mark: &Mark) -> Vec<Prop> {
    let size = view.size();
    let at = mark.place.filter(|_| size.0 >= 1.0).map(|p| view.at(p));
    mark.position(at, size)
}

/// Have pins and so on where their place is now.
pub(super) fn move_marks(
    key: &str,
    view: &View,
    marks: &mut HashMap<String, Mark>,
    page: &mut Page,
) {
    for mark in marks.values_mut().filter(|m| m.map == key) {
        if matches!(mark.kind, Kind::Line | Kind::Area) {
            continue;
        }
        let position = position(view, mark);
        if position != mark.sent {
            page.patch("view", &mark.id("root"), &position);
            mark.sent = position;
        }
    }
}
