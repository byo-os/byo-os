//! One map that someone sees: what moves it, what draws it, and which tiles it needs.
//!
//! It draws itself into views of its program, and whatever that puts in front of it has to be in the same batch:
//!
//! ```ignore
//! let mut page = Page::new(());
//! if map.draw(&mut page) {
//!     // pins and so on, for `map.view()`
//! }
//! page.send(&out);
//! map.sent();
//! ```

use std::cell::Cell;
use std::io;
use std::rc::Rc;

use byo::Prop;
use byo_kit::icons::Picture;
use byo_kit::out::{Image, SharedOut};
use byo_kit::page::Page;
use byo_kit::props::has;
use byo_kit::{tr_later, tr_now};

use crate::canvas::Canvas;
use crate::drawings::{Drawing, Drawings};
use crate::geo::{Camera, Point};
use crate::gpu::Shot;
use crate::handover::Formats;
use crate::ids::Ids;
use crate::labels::{Labels, Wanted as WantedLabels};
use crate::loader::{Content, Kind, Loader, News, Server};
use crate::motion::Mover;
use crate::paint::{Look, Part};
use crate::painters::{Painted, Painters};
use crate::skyline::{self, Skyline};
use crate::solid::Scene;
use crate::sources::Sources;
use crate::stage::{self, Stage};
use crate::style::{Points, Theme};
use crate::tiles::{self, Tile};

pub const INSTEAD: &str =
    tr_later!("The standard map isn’t available, so the classic map is shown");
/// The color of a route until we know the one that people have chosen
const ACCENT: [u8; 3] = [0x3b, 0x82, 0xf6];

/// What the map should be like
#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    /// Made of pictures from a server, and not drawn here
    pub is_classic: bool,
    pub theme: Theme,
    pub has_names: bool,
    pub points: Points,
    pub has_houses: bool,
    /// Whether they have walls, if there are any
    pub has_walls: bool,
    /// That of a route
    pub accent: [u8; 3],
    /// Nobody is asked before this is known, as it could be the wrong one.
    pub sources: Option<Sources>,
    /// The languages that names should be in, the best first
    pub languages: Vec<String>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            is_classic: false,
            theme: Theme::default(),
            has_names: true,
            points: Points::Few,
            has_houses: true,
            has_walls: true,
            accent: ACCENT,
            sources: None,
            languages: Vec::new(),
        }
    }
}

/// What has to be drawn again after something has changed
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
pub enum Change {
    Nothing,
    /// The map, and what is in front of it
    Map,
    /// Also what is around it, such as who has made it
    All,
    /// Only what is in front of it, into the page that was given. After that is sent, [`Map::ask_frame`] goes on.
    Front,
}

/// The numbers of requests, which several maps have to share
pub type Requests = Rc<Cell<u64>>;

pub struct Map {
    out: SharedOut,
    /// The view that it is in
    view: String,
    pub mover: Mover,
    pub canvas: Canvas,
    pub skyline: Skyline,
    /// The same with a GPU, instead of both
    pub stage: Stage,
    pub labels: Labels,
    pub drawings: Drawings,
    pub loader: Loader,
    pub painters: Painters,
    options: Options,
    /// The number of the tiles that are wanted now, and that of the pictures made from them
    pub generation: u64,
    pub drawing: u64,
    /// How many pixels of the screen one is
    scale: f64,
    /// The usual map can't be reached, so the classic one is shown.
    falls_back: bool,
    /// What is wrong with the map
    pub trouble: String,
    requests: Requests,
    /// It was asked when the next frame is.
    frame: Option<u64>,
    formats: Option<u64>,
    /// Pictures that aren't needed once the page is sent
    gone: Vec<Image>,
}

impl Map {
    /// `view` is the one that it is in, which has to be as large as [`Map::resize`] says.
    pub fn new(
        out: SharedOut,
        view: &str,
        ids: &Ids,
        loader: Loader,
        painters: Painters,
        requests: Requests,
        camera: Camera,
    ) -> Self {
        Self {
            out,
            view: view.to_owned(),
            mover: Mover::new(camera),
            canvas: Canvas::new(ids.clone()),
            skyline: Skyline::idle(ids.clone()),
            stage: Stage::off(ids.clone()),
            labels: Labels::new(ids.clone()),
            drawings: Drawings::new(ids.clone()),
            loader,
            painters,
            options: Options::default(),
            generation: 0,
            drawing: 0,
            scale: 1.0,
            falls_back: false,
            trouble: String::new(),
            requests,
            frame: None,
            formats: None,
            gone: Vec::new(),
        }
    }

    /// The views that it is made of, with all that is shown now. They belong into its view, before what is in front of it.
    pub fn window(&self, page: &mut Page) {
        self.stage.window(page);
        self.canvas.window(&self.skyline, page);
        self.drawings.window(page);
        self.labels.window(page);
    }

    pub fn options(&self) -> &Options {
        &self.options
    }

    /// Whether the map is made of pictures from a server, and not drawn here
    pub fn is_classic(&self) -> bool {
        self.falls_back || self.options.is_classic
    }

    pub fn has_houses(&self) -> bool {
        !self.is_classic() && self.options.has_houses
    }

    /// Who has made the map
    pub fn credit(&self) -> String {
        let credit = |sources: &Sources| sources.credit(self.is_classic()).to_owned();
        match &self.options.sources {
            Some(sources) => credit(sources),
            None => credit(&Sources::default()),
        }
    }

    /// How many pixels of the screen one is
    pub fn scale(&self) -> f64 {
        self.scale
    }

    /// The camera for what is on the screen, and how large the window is there. With a GPU, it is a bit behind.
    pub fn view(&self) -> (Camera, (f64, f64)) {
        let now = (self.mover.camera, self.mover.size);
        self.stage.shown().unwrap_or(now)
    }

    /// What it may keep in memory, from 0 to 1, as there can be other maps
    pub fn use_share(&mut self, share: f64) {
        self.canvas.use_share(share);
        self.stage.use_share(share);
    }

    /// A route, which has the color that people have chosen for everything
    pub fn set_line(&mut self, line: Vec<Point>) {
        self.stage.set_route(line.clone());
        self.canvas.set_line(line);
    }

    /// Lines and areas, the first ones below the others. Returns whether they are other ones.
    pub fn set_drawings(&mut self, all: Vec<Drawing>) -> bool {
        let is_new = self.drawings.set(all.clone());
        if is_new {
            self.stage.set_drawings(all);
        }
        is_new
    }

    // -- Drawing ----------------------------------------------------------------

    /// Everything that moves with the map. Returns whether what is in front of it has to be drawn, too.
    pub fn draw(&mut self, page: &mut Page) -> bool {
        let size = self.mover.size;
        if size.0 < 1.0 || size.1 < 1.0 {
            return false;
        }
        if self.stage.is_on() {
            // Without a picture, there is nothing that they could be in front of.
            let is_shown = self.stage.shown().is_some();
            if is_shown {
                self.draw_labels(page);
            }
            return is_shown;
        }
        let most = self.mover.most as u8;
        self.canvas.draw(&self.mover.camera, size, most, page);
        self.draw_skyline(most, page);
        let rests = !self.mover.goes_on() && !self.mover.is_held();
        let (camera, scale) = (&self.mover.camera, self.scale);
        let old = self
            .drawings
            .draw(camera, size, scale, rests, &self.out, page);
        self.gone.extend(old);
        self.draw_labels(page);
        true
    }

    /// The page of [`Map::draw`] was sent, so go on with what comes next.
    pub fn sent(&mut self) {
        for image in self.gone.drain(..) {
            self.out.lock().forget(image);
        }
        let size = self.mover.size;
        if size.0 < 1.0 || size.1 < 1.0 {
            return;
        }
        // Otherwise, the next frame is for what is new.
        if self.stage.is_on() && self.waits().is_none() {
            self.want_scene();
        }
        self.forget_pictures();
        if self.options.sources.is_some() {
            let most = self.mover.most as u8;
            let wanted = tiles::seen(&self.mover.goal(), size, 0.0, most);
            self.want(wanted.into_iter().map(Tile::wrapped).collect());
        }
        if self.mover.goes_on() && !self.stage.is_drawing() {
            self.ask_frame();
        }
    }

    /// Whether it was asked when the next frame is, with the number of that
    pub fn waits(&self) -> Option<u64> {
        self.frame
    }

    /// A number that no other request has
    pub fn number(&self) -> u64 {
        let number = self.requests.get() + 1;
        self.requests.set(number);
        number
    }

    fn request(&self, kind: &str) -> u64 {
        let seq = self.number();
        let none = [] as [Prop; 0];
        self.out
            .batch(|em| em.request(kind, seq, &self.view, &none));
        seq
    }

    /// Have us told when the next one is.
    pub fn ask_frame(&mut self) {
        if self.waits().is_none() {
            self.frame = Some(self.request("frame"));
        }
    }

    /// Whether this was the answer, so the map has to be drawn. `time` is in microseconds.
    pub fn learn_frame(&mut self, seq: u64, time: Option<f64>) -> bool {
        if self.frame != Some(seq) {
            return false;
        }
        self.frame = None;
        self.mover.frame(time.map(|t| t / 1e6));
        true
    }

    /// Those that take too much memory
    fn forget_pictures(&mut self) {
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
    pub fn use_stage(&mut self, stage: Stage) {
        self.stage = stage;
        if !self.drawings.all().is_empty() {
            self.stage.set_drawings(self.drawings.all().to_vec());
        }
        if self.stage.waits() {
            self.formats = Some(self.request("buffer-formats"));
        }
        // It needs other houses.
        self.refresh();
    }

    pub fn learn_formats(&mut self, seq: u64, props: &[Prop]) -> bool {
        let is_own = self.formats == Some(seq);
        if is_own {
            self.formats = None;
            self.stage.begin(Formats::read(props));
        }
        is_own
    }

    fn want_scene(&mut self) {
        let has_houses = self.has_houses();
        let shot = Shot {
            camera: self.mover.camera,
            size: self.mover.size,
            scale: self.scale,
            theme: self.options.theme,
            accent: self.options.accent,
            has_heights: has_houses && self.options.has_walls,
            is_slanted: !self.mover.has_motion,
            ground: Vec::new(),
            walls: Vec::new(),
            version: 0,
        };
        self.stage.want(shot, self.mover.most as u8, has_houses);
    }

    /// Houses with walls. The flat ones are shown wherever there are none yet.
    fn draw_skyline(&mut self, most: u8, page: &mut Page) {
        let (camera, size) = (self.mover.camera, self.mover.size);
        let scene = Scene {
            camera,
            size,
            middle: self.mover.middle(),
            scale: self.scale,
            theme: self.options.theme,
            is_slanted: !self.mover.has_motion,
        };
        let job = match self.has_houses() && self.options.has_walls {
            true => skyline::Job::new(scene, most, |tile| self.painters.get(tile)),
            false => None,
        };
        self.skyline.want(job);
        let covers_all = self.skyline.draw(&camera, size, page);
        self.canvas.hide_flat(covers_all, page);
    }

    fn draw_labels(&mut self, page: &mut Page) {
        if self.is_classic() {
            return self.labels.clear(page);
        }
        let wanted = WantedLabels {
            theme: self.options.theme,
            names: self.options.has_names,
            points: self.options.points,
            is_still: !self.mover.has_motion,
        };
        let (camera, size) = self.view();
        let most = self.mover.most as u8;
        let data = |tile| self.painters.get(tile);
        self.labels.draw(&camera, size, most, wanted, data, page);
    }

    /// Have these loaded, and drawn if they aren't pictures already.
    fn want(&self, tiles: Vec<Tile>) {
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

    // -- What has changed -------------------------------------------------------

    /// Nobody can see it. What it has stays.
    pub fn rest(&mut self) {
        self.loader.want(Vec::new());
        self.painters.want(Vec::new());
    }

    /// How large it is, and how many pixels of the screen one is
    pub fn resize(&mut self, size: (f64, f64), scale: Option<f64>) {
        self.mover.resize(size);
        let scale = scale.filter(|s| (0.25..=8.0).contains(s));
        if let Some(scale) = scale.filter(|s| *s != self.scale) {
            self.scale = scale;
            self.refresh();
        }
    }

    pub fn use_options(&mut self, options: Options) -> Change {
        if options == self.options {
            return Change::Nothing;
        }
        self.options = options;
        self.refresh();
        Change::Map
    }

    /// Someone has just chosen where the map is from, and wants to see that, also if it didn't work before.
    pub fn try_again(&mut self) {
        if std::mem::take(&mut self.falls_back) {
            self.refresh();
        }
    }

    /// Get the map from where the options say, and have it look like they say.
    fn refresh(&mut self) {
        let Some(sources) = &self.options.sources else {
            return;
        };
        let (is_classic, theme) = (self.is_classic(), self.options.theme);
        let most = sources.closest(is_classic);
        if most != self.mover.most {
            self.mover.most = most;
            self.mover.resize(self.mover.size);
        }
        let server = match is_classic {
            true => Server {
                url: sources.pictures.clone(),
                kind: Kind::Pictures {
                    is_dark: theme.is_dark,
                },
            },
            false => Server {
                url: sources.shapes.clone(),
                kind: Kind::Shapes {
                    languages: self.options.languages.clone(),
                },
            },
        };
        let has_houses = self.has_houses();
        self.canvas.show_houses(has_houses);
        let houses = match self.stage.is_on() {
            true => Part::Walls,
            false => Part::Houses,
        };
        self.painters.show_houses(has_houses.then_some(houses));
        let generation = self.loader.use_server(server);
        let is_other = generation != self.generation;
        if is_other {
            self.generation = generation;
            self.painters.clear();
            self.labels.refresh();
            self.trouble.clear();
        }
        let drawing = self.painters.use_look(Look {
            theme,
            scale: self.scale as f32,
        });
        let is_redrawn = drawing != self.drawing && !is_classic;
        self.drawing = drawing;
        if is_other {
            self.stage.clear();
            self.gone.extend(self.canvas.clear());
        } else if is_redrawn {
            self.stage.clear_unseen();
            self.gone.extend(self.canvas.clear_unseen());
        }
    }

    pub fn learn(&mut self, news: News) -> Change {
        match news {
            News::Tile { generation, .. } | News::Trouble { generation, .. }
                if generation != self.generation =>
            {
                Change::Nothing
            }
            News::Tile { tile, content, .. } => match content {
                Some(Content::Picture(picture)) => {
                    self.learn_picture(tile, Part::Ground, Some(picture));
                    Change::Map
                }
                Some(Content::Shapes(shapes)) => {
                    self.painters.put(tile, shapes);
                    self.labels.refresh();
                    Change::Map
                }
                None if self.is_classic() => {
                    self.learn_picture(tile, Part::Ground, None);
                    Change::Map
                }
                None => Change::Nothing,
            },
            News::Trouble {
                text, is_lasting, ..
            } => {
                let gives_up = is_lasting && !self.is_classic();
                if gives_up {
                    self.falls_back = true;
                    self.refresh();
                }
                let is_instead = gives_up || self.falls_back && text.is_empty();
                self.trouble = if is_instead { tr_now!(INSTEAD) } else { text }.to_owned();
                Change::All
            }
        }
    }

    pub fn learn_painted(&mut self, painted: Painted) -> Change {
        if painted.generation != self.drawing || self.is_classic() {
            return Change::Nothing;
        }
        match painted.walls {
            Some(walls) if self.stage.is_on() => self.stage.put_houses(painted.tile, walls),
            Some(_) => return Change::Nothing,
            // Flat houses, from before there was a GPU. They aren't the ground.
            None if self.stage.is_on() && painted.part == Part::Houses => return Change::Nothing,
            None => self.learn_picture(painted.tile, painted.part, painted.picture),
        }
        Change::Map
    }

    fn learn_picture(&mut self, tile: Tile, part: Part, picture: Option<Picture>) {
        if self.stage.is_on() {
            return self.stage.put_picture(tile, picture);
        }
        let image = picture.map(|p| (self.out.lock().upload(&p), p.rgba.len()));
        let old = self.canvas.put(tile, part, image);
        self.gone.extend(old);
    }

    pub fn learn_skyline(&mut self, picture: io::Result<skyline::Picture>) -> Change {
        self.skyline.learn(picture);
        // Otherwise, the next frame shows it.
        match self.waits().is_some() {
            true => Change::Nothing,
            false => Change::Map,
        }
    }

    /// A new picture is put into `page`, and what is in front of it has to be as well.
    pub fn learn_stage(&mut self, news: stage::News, page: &mut Page) -> Change {
        match news {
            stage::News::Failed(error) => self.stop_stage(&error),
            // It may be late.
            _ if !self.stage.is_on() => Change::Nothing,
            stage::News::Ready => {
                self.mover.allow_turning();
                Change::All
            }
            stage::News::Drawn(drawn) => {
                self.stage.show(&drawn, page);
                let old = self.drawings.clear(page);
                self.gone.extend(old);
                self.draw_labels(page);
                Change::Front
            }
        }
    }

    /// Go on without a GPU.
    fn stop_stage(&mut self, error: &str) -> Change {
        if !self.stage.is_on() {
            return Change::Nothing;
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
        self.refresh();
        Change::All
    }

    /// The compositor has read a `buffer`, or couldn't. `None` if it isn't one of this map.
    pub fn release(&mut self, target: &str, props: &[Prop]) -> Option<Change> {
        let is_wrong = has(props, "error");
        if target == self.stage.buffer() {
            if let Err(error) = self.stage.release(props) {
                return Some(self.stop_stage(&error));
            }
        } else if target == self.skyline.buffer() {
            // The flat ones may be needed again.
            self.skyline.release(props);
        } else {
            return None;
        }
        Some(match is_wrong {
            true => Change::Map,
            false => Change::Nothing,
        })
    }

    /// Whatever it has in memory of the compositor isn't needed any more, as its view is gone.
    pub fn close(&mut self) {
        let mut page = Page::new(());
        self.stage.stop(&mut page);
        self.skyline.want(None);
        let (camera, size) = (self.mover.camera, self.mover.size);
        self.skyline.draw(&camera, size, &mut page);
        // The views go with the one around them.
        let gone = self.drawings.clear(&mut page);
        self.gone.extend(gone);
        self.gone.extend(self.canvas.clear());
        page.send(&self.out);
        for image in self.gone.drain(..) {
            self.out.lock().forget(image);
        }
    }
}
