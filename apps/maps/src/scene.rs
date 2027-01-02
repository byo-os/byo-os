//! The map itself, which [`Map`](byo_map::map::Map) draws, with what the settings say about it.

use byo_kit::page::Page;
use byo_map::loader::News;
use byo_map::map::{Change, Options};
use byo_map::style::Points;
use byo_map::{cache, stage};

use super::{Maps, defaults};
use crate::consent::Service;
use crate::{draw, search};

impl Maps {
    /// Everything that moves with the map
    pub(super) fn draw_map(&mut self) {
        let mut page = Page::new(());
        if self.map.draw(&mut page) {
            self.draw_front(&mut page);
        }
        page.send(&self.out);
        self.map.sent();
    }

    /// Whatever of ours is in front of the map and moves with it
    fn draw_front(&mut self, page: &mut Page) {
        let pins = draw::pins(&self.pins_now());
        self.pins.update("pins", pins, page);
        let over = draw::over(self);
        self.over.update("over", over, page);
        let compass = draw::compass(self);
        self.compass.update("compass", compass, page);
    }

    pub(super) fn changed(&mut self, change: Change) {
        match change {
            Change::Nothing | Change::Front => {}
            Change::Map => self.draw_map(),
            Change::All => self.draw(),
        }
    }

    pub(super) fn learn(&mut self, news: News) {
        let change = self.map.learn(news);
        self.changed(change);
    }

    pub(super) fn learn_stage(&mut self, news: stage::News) {
        let mut page = Page::new(());
        let change = self.map.learn_stage(news, &mut page);
        if change == Change::Front {
            // What is in front of it changes together with it.
            self.draw_front(&mut page);
            page.send(&self.out);
            self.map.ask_frame();
        }
        self.changed(change);
    }

    fn options(&self) -> Options {
        let usual = Options::default();
        Options {
            is_classic: self.settings.get("style") == "classic",
            theme: self.theme(),
            has_names: self.settings.is("labels"),
            points: Points::by_name(self.settings.get("points")),
            has_houses: self.settings.is("buildings"),
            has_walls: self.settings.is("buildings-3d"),
            accent: self.accent.unwrap_or(usual.accent),
            sources: self.knows_server().then(|| self.sources.clone()),
            languages: search::own_languages(&self.language),
        }
    }

    pub(super) fn use_options(&mut self) {
        let change = self.map.use_options(self.options());
        self.changed(change);
    }

    pub(super) fn set(&mut self, key: &str, value: &str) {
        self.waits_for.retain(|k| *k != key);
        self.learn_setting(key, value);
        let services = [Service::Search, Service::Routes];
        let service = services
            .into_iter()
            .find(|s| key == s.key() || key == s.server_key());
        if let Some(service) = service {
            self.offer(service);
        }
        // It may be allowed now, or for another server than that in the question.
        if self.wish.is_some() && (service.is_some() || self.consent.is_none()) {
            self.go_on();
        }
    }

    fn learn_setting(&mut self, key: &str, value: &str) {
        // Whoever changes these wants to see that, also if it didn't work before.
        if matches!(key, "style" | "vector-tiles") {
            self.map.try_again();
        }
        if !self.sources.learn(key, value) {
            match key {
                "style" | "points" | "labels" | "buildings" | "buildings-3d" | "dark-map" => {}
                "routes" => value.clone_into(&mut self.route_server),
                "wheel" => self.hands.wheel_zooms = value == "zoom",
                "units" => self.is_imperial = value == "imperial",
                "cache-size" => {
                    let most = value.parse::<u64>().unwrap_or(500).max(50);
                    // The tests don't have one.
                    if self.path.is_some() {
                        std::thread::spawn(move || cache::prune(&cache::folder(), most << 20));
                    }
                }
                _ => return,
            }
        }
        self.use_options();
        self.draw();
    }

    /// There are no settings.
    pub(super) fn use_defaults(&mut self) {
        for (key, value) in defaults() {
            if self.waits_for.contains(&key) {
                self.set(key, value);
            }
        }
        for key in [Service::Search.key(), Service::Routes.key(), "style"] {
            let value = self.settings.get(key).to_owned();
            self.set(key, &value);
        }
    }

    /// Whether the settings may still say something that matters
    pub(super) fn waits(&self) -> bool {
        !self.waits_for.is_empty()
    }
}
