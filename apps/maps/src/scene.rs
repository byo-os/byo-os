//! The map itself, which is drawn on the GPU.

use byo_kit::tr_now;
use std::io;

use byo::Prop;
use byo_kit::icons::Picture;
use byo_kit::page::Page;

use super::{CLOSEST, INSTEAD, Maps, SETTINGS};
use crate::consent::Service;
use crate::gpu::Shot;
use crate::labels::Wanted as WantedLabels;
use crate::loader::{Content, Kind, News, Server};
use crate::paint::{Look as Drawing, Part};
use crate::painters::Painted;
use crate::solid::Scene;
use crate::stage::{Drawn, Stage};
use crate::style::Points;
use crate::{cache, canvas, draw, skyline, stage, tiles, web};

impl Maps {
    /// Everything that moves with the map
    pub(super) fn draw_map(&mut self) {
        let size = self.mover.size;
        if size.0 < 1.0 || size.1 < 1.0 {
            return;
        }
        let most = self.mover.most as u8;
        let mut page = Page::new(());
        if self.stage.is_on() {
            // Without a picture, there is nothing that they could be in front of.
            if self.stage.shown().is_some() {
                self.draw_front(&mut page);
            }
        } else {
            self.canvas.draw(&self.mover.camera, size, most, &mut page);
            self.draw_skyline(most, &mut page);
            self.draw_front(&mut page);
        }
        page.send(&self.out);
        // Otherwise, the next frame is for what is new.
        if self.stage.is_on() && !self.waits {
            self.want_scene();
        }
        self.forget_pictures();
        if self.knows_server() {
            let wanted = tiles::seen(&self.mover.goal(), size, 0.0, most);
            self.want(wanted.into_iter().map(tiles::Tile::wrapped).collect());
        }
        if self.mover.goes_on() && !self.stage.is_drawing() {
            self.ask_frame();
        }
    }

    /// Whatever is in front of the map and moves with it
    pub(super) fn draw_front(&mut self, page: &mut Page) {
        self.draw_labels(page);
        let pins = draw::pins(&self.pins_now());
        self.pins.update("pins", pins, page);
        let over = draw::over(self);
        self.over.update("over", over, page);
        let compass = draw::compass(self);
        self.compass.update("compass", compass, page);
    }

    /// Have us told when the next one is.
    pub(super) fn ask_frame(&mut self) {
        if self.waits {
            return;
        }
        self.waits = true;
        self.requests += 1;
        let (seq, none) = (self.requests, [] as [Prop; 0]);
        self.out.batch(|em| em.request("frame", seq, "map", &none));
    }

    /// Those that take too much memory
    pub(super) fn forget_pictures(&mut self) {
        let is_classic = self.is_classic();
        for (tile, part) in self.stage.forget() {
            match is_classic {
                true => self.loader.forget(tile),
                false => self.painters.forget(tile, part),
            }
        }
        for (tile, part, image) in self.canvas.forget() {
            match is_classic {
                true => self.loader.forget(tile),
                false => self.painters.forget(tile, part),
            }
            if let Some(image) = image {
                self.out.lock().forget(image);
            }
        }
    }

    /// Find out what the compositor can use. With the answer, the GPU is prepared.
    pub(super) fn use_stage(&mut self, stage: Stage) {
        self.stage = stage;
        if self.stage.waits() {
            self.requests += 1;
            let (seq, none) = (self.requests, [] as [Prop; 0]);
            self.out
                .batch(|em| em.request("buffer-formats", seq, "map", &none));
        }
    }

    pub(super) fn want_scene(&mut self) {
        let has_houses = !self.is_classic() && self.settings.is("buildings");
        let shot = Shot {
            camera: self.mover.camera,
            size: self.mover.size,
            scale: self.scale,
            theme: self.theme(),
            accent: self.accent,
            has_heights: has_houses && self.settings.is("buildings-3d"),
            is_slanted: !self.mover.has_motion,
            ground: Vec::new(),
            walls: Vec::new(),
            version: 0,
        };
        self.stage.want(shot, self.mover.most as u8, has_houses);
    }

    pub(super) fn learn_stage(&mut self, news: stage::News) {
        match news {
            stage::News::Failed(error) => self.stop_stage(&error),
            // It may be late.
            _ if !self.stage.is_on() => {}
            stage::News::Ready => {
                self.mover.can_turn = true;
                self.draw();
            }
            stage::News::Drawn(drawn) => self.show_drawn(&drawn),
        }
    }

    /// What is in front of it changes together with it.
    pub(super) fn show_drawn(&mut self, drawn: &Drawn) {
        let mut page = Page::new(());
        self.stage.show(drawn, &mut page);
        self.draw_front(&mut page);
        page.send(&self.out);
        self.ask_frame();
    }

    /// Go on without a GPU.
    pub(super) fn stop_stage(&mut self, error: &str) {
        if !self.stage.is_on() {
            return;
        }
        tracing::info!("the map is drawn without a GPU: {error}");
        let mut page = Page::new(());
        self.stage.stop(&mut page);
        page.send(&self.out);
        self.mover.flatten();
        self.painters.forget_all();
        if self.is_classic() {
            self.loader.forget_all();
        }
        self.use_server();
        self.draw();
    }

    /// Houses with walls. The flat ones are shown wherever there are none yet.
    pub(super) fn draw_skyline(&mut self, most: u8, page: &mut Page) {
        let (camera, size) = (self.mover.camera, self.mover.size);
        let has_walls = self.settings.is("buildings") && self.settings.is("buildings-3d");
        let scene = Scene {
            camera,
            size,
            middle: self.mover.middle(),
            scale: self.scale,
            theme: self.theme(),
            is_slanted: !self.mover.has_motion,
        };
        let job = match has_walls && !self.is_classic() {
            true => skyline::Job::new(scene, most, |tile| self.painters.get(tile)),
            false => None,
        };
        self.skyline.want(job);
        let covers_all = self.skyline.draw(&camera, size, page);
        self.canvas.hide_flat(covers_all, page);
    }

    pub(super) fn draw_labels(&mut self, page: &mut Page) {
        if self.is_classic() {
            return self.labels.clear(page);
        }
        let wanted = WantedLabels {
            theme: self.theme(),
            names: self.settings.is("labels"),
            points: Points::by_name(self.settings.get("points")),
            is_still: !self.mover.has_motion,
        };
        let (camera, size) = self.view();
        let most = self.mover.most as u8;
        let data = |tile| self.painters.get(tile);
        self.labels.draw(&camera, size, most, wanted, data, page);
    }

    /// Have these loaded, and drawn if they aren't pictures already.
    pub(super) fn want(&self, tiles: Vec<tiles::Tile>) {
        if self.is_classic() {
            return self.loader.want(tiles);
        }
        let mut sources = Vec::new();
        for source in tiles.iter().map(|t| t.source()) {
            if !sources.contains(&source) {
                sources.push(source);
            }
        }
        for gone in self.painters.want(tiles) {
            self.loader.forget(gone);
        }
        self.loader.want(sources);
    }

    /// Get the map from where the settings say, and have it look like they say.
    pub(super) fn use_server(&mut self) {
        if !self.knows_server() {
            return;
        }
        let (is_classic, theme) = (self.is_classic(), self.theme());
        let most = if is_classic {
            self.classic_most
        } else {
            CLOSEST
        };
        if most != self.mover.most {
            self.mover.most = most;
            self.mover.resize(self.mover.size);
        }
        let has_houses = !is_classic && self.settings.is("buildings");
        self.canvas.show_houses(has_houses);
        let houses = match self.stage.is_on() {
            true => Part::Walls,
            false => Part::Houses,
        };
        self.painters.show_houses(has_houses.then_some(houses));
        let server = match is_classic {
            true => Server {
                url: self.server.clone(),
                kind: Kind::Pictures {
                    is_dark: theme.is_dark,
                },
            },
            false => Server {
                url: self.shapes_server.clone(),
                kind: Kind::Shapes {
                    languages: web::own_languages(&self.language),
                },
            },
        };
        let generation = self.loader.use_server(server);
        let is_other = generation != self.generation;
        if is_other {
            self.generation = generation;
            self.painters.clear();
            self.labels.refresh();
            self.trouble.clear();
        }
        let drawing = self.painters.use_look(Drawing {
            theme,
            scale: self.scale as f32,
        });
        let is_redrawn = drawing != self.drawing && !is_classic;
        self.drawing = drawing;
        let images = match (is_other, is_redrawn) {
            (true, _) => {
                self.stage.clear();
                self.canvas.clear()
            }
            (false, true) => {
                self.stage.clear_unseen();
                self.canvas.clear_unseen()
            }
            (false, false) => return,
        };
        self.draw_map();
        for image in images {
            self.out.lock().forget(image);
        }
    }

    pub(super) fn learn(&mut self, news: News) {
        match news {
            News::Tile {
                tile,
                generation,
                content,
            } => {
                if generation != self.generation {
                    return;
                }
                match content {
                    Some(Content::Picture(picture)) => {
                        self.learn_picture(tile, Part::Ground, Some(picture));
                    }
                    Some(Content::Shapes(shapes)) => {
                        self.painters.put(tile, shapes);
                        self.labels.refresh();
                        self.draw_map();
                    }
                    None if self.is_classic() => self.learn_picture(tile, Part::Ground, None),
                    None => {}
                }
            }
            News::Trouble {
                text,
                generation,
                is_lasting,
            } => {
                if generation != self.generation {
                    return;
                }
                let gives_up = is_lasting && !self.is_classic();
                if gives_up {
                    self.falls_back = true;
                    self.use_server();
                }
                let is_instead = gives_up || self.falls_back && text.is_empty();
                self.trouble = if is_instead { tr_now!(INSTEAD) } else { text }.to_owned();
                self.draw();
            }
        }
    }

    pub(super) fn learn_painted(&mut self, painted: Painted) {
        if painted.generation != self.drawing || self.is_classic() {
            return;
        }
        match painted.walls {
            Some(walls) if self.stage.is_on() => {
                self.stage.put_houses(painted.tile, walls);
                self.draw_map();
            }
            Some(_) => {}
            None => self.learn_picture(painted.tile, painted.part, painted.picture),
        }
    }

    pub(super) fn learn_skyline(&mut self, picture: io::Result<skyline::Picture>) {
        self.skyline.learn(picture);
        // Otherwise, the next frame shows it.
        if !self.waits {
            self.draw_map();
        }
    }

    pub(super) fn learn_picture(
        &mut self,
        tile: tiles::Tile,
        part: Part,
        picture: Option<Picture>,
    ) {
        if self.stage.is_on() {
            self.stage.put_picture(tile, picture);
            return self.draw_map();
        }
        let image = picture.map(|p| (self.out.lock().upload(&p), p.rgba.len()));
        let old = self.canvas.put(tile, part, image);
        self.draw_map();
        if let Some(old) = old {
            self.out.lock().forget(old);
        }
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

    pub(super) fn learn_setting(&mut self, key: &str, value: &str) {
        match key {
            // Whoever changes these wants to see that, also if it didn't work before.
            "style" => self.falls_back = false,
            "vector-tiles" => {
                self.falls_back = false;
                value.clone_into(&mut self.shapes_server);
            }
            "vector-tiles-credit" => value.clone_into(&mut self.shapes_credit),
            "points" | "labels" | "buildings" | "buildings-3d" => {}
            "tiles" => value.clone_into(&mut self.server),
            "tiles-credit" => value.clone_into(&mut self.credit),
            "tiles-max-zoom" => {
                let most = value.parse::<f64>().ok().filter(|z| z.is_finite());
                let highest = f64::from(canvas::LEVELS - 1);
                self.classic_most = most.unwrap_or(19.0).round().clamp(1.0, highest);
            }
            "search" => value.clone_into(&mut self.search_server),
            "routes" => value.clone_into(&mut self.route_server),
            "dark-map" => value.clone_into(&mut self.dark),
            "wheel" => self.wheel_zooms = value == "zoom",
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
        self.use_server();
        self.draw();
    }

    /// There are no settings.
    pub(super) fn use_defaults(&mut self) {
        for (key, value) in SETTINGS {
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
