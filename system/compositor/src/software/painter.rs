//! Draws what the cameras see, in their order, and only what has changed since the last time.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use bevy::asset::AssetId;
use bevy::camera::{ClearColorConfig, RenderTarget};
use bevy::ecs::entity::EntityHashMap;
use bevy::ecs::system::SystemState;
use bevy::math::Affine2;
use bevy::prelude::*;
use bevy::window::RequestRedraw;
use byo_raster::{
    Capture, IRect, Item, Look, Options, Paper, Pixmap, Region, Surfaces, blur, changes, flip,
    paint, reduce,
};
use wgpu_types::{Extent3d, TextureDimension, TextureFormat};

use super::Software;
use super::areas::Areas;
use super::collect::{Kept, Parts, Placed, Target, collect};
#[cfg(feature = "gpu")]
use super::gpu::Pages;
use super::output::Outputs;
use super::pictures::{Pictures, bytes, unmultiplied};
use super::present::Windows;
use crate::buffer::software::{Sources, convert};
use crate::gpu::{Screenshot, ScreenshotCaptured};
use crate::render::detail::{Drawing, Raster};
use crate::render::group::ShadowBlur;
use crate::render::layer::LayerRender;
use crate::render::mirror::Mirror;
use crate::render::skip::{Last, NeedsFrame, wake_after};
use crate::screens::{self, MainCamera, Shows};
use crate::style::theme;
use crate::wake::Waker;

/// The time between two frames, as no display says when it is ready for the next one
const FRAME: Duration = Duration::from_micros(16_667);

/// The same for e-ink, which takes at least that long to show something
const PAPER_FRAME: Duration = Duration::from_millis(120);

/// A screen with 256 colors gets others at most that often, as all is drawn twice for that.
const PALETTE: Duration = Duration::from_millis(700);

/// How many pictures of letters may be gone before they are looked for
const MOST_KEPT: usize = 4096;

/// What a camera has drawn
#[derive(Default)]
struct Canvas {
    items: Vec<Item>,
    clear: u32,
    size: UVec2,
    /// Only if it isn't what others use, which is in the surfaces then
    pixels: Option<Pixmap>,
    /// The picture that others use: its number, and which of these pixels become one there, if it has others
    image: Option<(u64, Option<Reduction>)>,
    /// How opaque each pixel of that is, if it has a shadow
    alpha: Vec<u8>,
    /// Where it is opaque, in pixels of the picture
    covers: Vec<Rect>,
    /// What was drawn just now, in pixels of this
    damage: Region,
    /// The part of that which was only moved, and how far
    moved: Option<(Region, IVec2)>,
}

/// Where the first pixel begins, how many become one, and the size of the result
type Reduction = (Vec2, f32, UVec2);

/// Which parts of pictures are new in this frame, where 1 is all of it
type News = HashMap<u64, Vec<Rect>>;

pub struct Painter {
    last: Last,
    parts: Option<SystemState<Parts<'static, 'static>>>,
    pictures: Pictures,
    kept: Kept,
    sources: Sources,
    surfaces: Surfaces,
    canvases: EntityHashMap<Canvas>,
    shadows: EntityHashMap<ShadowBlur>,
    mirrors: EntityHashMap<(Entity, Vec2, f32, UVec2, Vec<URect>)>,
    windows: Windows,
    /// The picture of all screens with the colors that these have, for those who get copies of it
    paper: Option<(Paper, Pixmap)>,
    areas: Areas,
    /// Everything with only one color, and how many pixels it has, for a screen with 256 colors
    solid: HashMap<u32, i64>,
    /// All is put into the colors of the screen again, not only what is new.
    is_other: bool,
    /// When it was last asked which colors a screen with 256 of them should have
    asked: Option<Instant>,
    /// Another frame is needed then, even if nothing changes.
    later: Option<Instant>,
    is_eink: bool,
    options: Options,
    /// When the last frame was drawn
    drawn: Option<Instant>,
    /// It wasn't time for a frame yet.
    is_owed: bool,
}

impl Painter {
    pub fn new(software: &Software) -> Self {
        let paper = software.paper.map(Paper::new);
        let threads = std::thread::available_parallelism();
        Self {
            last: Last::default(),
            parts: None,
            pictures: Pictures::default(),
            kept: Kept::default(),
            sources: Sources::default(),
            surfaces: Surfaces::default(),
            canvases: EntityHashMap::default(),
            shadows: EntityHashMap::default(),
            mirrors: EntityHashMap::default(),
            windows: Windows::default(),
            options: Options {
                clear: 0,
                is_smooth: paper.as_ref().is_none_or(Paper::is_smooth),
                threads: threads.map_or(1, |t| t.get().min(8)),
            },
            paper: paper.map(|paper| (paper, Pixmap::new(UVec2::ZERO))),
            areas: Areas::default(),
            solid: HashMap::new(),
            is_other: false,
            asked: None,
            later: None,
            is_eink: software.is_eink,
            drawn: None,
            is_owed: false,
        }
    }

    /// The same for other colors or another way to draw, without forgetting what doesn't depend on that
    pub fn changed(self, software: &Software) -> Self {
        Self {
            pictures: self.pictures,
            sources: self.sources,
            windows: self.windows,
            drawn: self.drawn,
            ..Self::new(software)
        }
    }

    /// What the main camera has drawn
    #[cfg(test)]
    pub fn picture(&self, main: Entity) -> Option<&Pixmap> {
        self.canvases.get(&main)?.pixels.as_ref()
    }

    /// The same with the colors of the screen, if it has few
    #[cfg(test)]
    pub fn shown(&self) -> Option<&Pixmap> {
        self.paper.as_ref().map(|(_, shown)| shown)
    }
}

/// Last system: draw a frame, if one is needed.
pub fn draw(world: &mut World) {
    let Some(mut painter) = world.remove_non_send::<Painter>() else {
        return;
    };
    painter.update(world);
    world.insert_non_send(painter);
}

impl Painter {
    fn update(&mut self, world: &mut World) {
        self.notice(world);
        #[cfg(feature = "gpu")]
        let pages = world.get_resource::<Pages>().cloned();
        #[cfg(feature = "gpu")]
        for (image, pixels) in pages.iter().flat_map(Pages::take) {
            self.pictures.found(image, pixels);
        }
        let needs_frame = self.last.needs_frame(world);
        #[cfg(feature = "gpu")]
        if needs_frame && let Some(pages) = &pages {
            pages.set_due();
        }
        if self.later.is_some_and(|later| later <= Instant::now()) {
            (self.later, self.is_owed) = (None, true);
        }
        let is_ready = world.get_non_send::<Outputs>().and_then(|o| o.are_ready());
        let pause = match self.is_eink {
            true => PAPER_FRAME,
            false => FRAME,
        };
        let early = self
            .drawn
            .map(|drawn| pause.saturating_sub(drawn.elapsed()));
        let early = early.filter(|early| !early.is_zero());
        // These screens have a clock of their own, and whoever has them waits for it.
        let has_clock = is_ready.is_some() || has_gpu(world);
        let early = early.filter(|_| !has_clock || self.is_eink);
        if needs_frame && is_ready == Some(false) {
            self.is_owed = true;
        }
        if !(needs_frame || self.is_owed) || is_ready == Some(false) {
            if let Some(mut outputs) = world.get_non_send_mut::<Outputs>() {
                let paper = self.paper.as_ref().map(|(paper, _)| paper);
                self.windows.refresh(&mut outputs, paper);
            }
            // Something that moves without being seen would update as often as it can.
            if let Some(early) = early
                && !self.is_eink
                && is_moving(world)
            {
                std::thread::sleep(early);
            }
            return;
        }
        match (early, self.is_eink) {
            (Some(early), false) => std::thread::sleep(early),
            (Some(early), true) => {
                // Input is still handled, and all that changes until then is shown at once.
                if !self.is_owed {
                    self.is_owed = true;
                    if let Some(waker) = world.get_resource::<Waker>() {
                        wake_after(waker, early);
                    }
                }
                return;
            }
            (None, _) => {}
        }
        self.is_owed = false;
        self.drawn = Some(Instant::now());
        self.frame(world);
    }

    /// Images are new, others or gone.
    fn notice(&mut self, world: &World) {
        let Some(events) = world.get_resource::<Messages<AssetEvent<Image>>>() else {
            return;
        };
        let mut gone = HashSet::new();
        for event in events.iter_current_update_messages() {
            match event {
                AssetEvent::Added { id } | AssetEvent::Modified { id } => {
                    self.pictures.is_other(*id)
                }
                AssetEvent::Removed { id } => {
                    gone.insert(*id);
                    if let Some(number) = self.pictures.is_gone(*id) {
                        self.surfaces.remove(&number);
                    }
                }
                _ => {}
            }
        }
        if !gone.is_empty() {
            self.kept.forget(|image| gone.contains(&image));
        }
    }

    fn frame(&mut self, world: &mut World) {
        let started = Instant::now();
        self.change_colors();
        // If there is a GPU, it does that, as only it can read all of them.
        if !has_gpu(world) {
            convert(world, &mut self.sources, &mut self.pictures);
        }
        self.kept
            .clean(MOST_KEPT, |entity| world.get_entity(entity).is_ok());
        let is_direct = world.resource::<Software>().is_direct;
        let mut cameras = self.cameras(world);
        let main = cameras.iter().find(|c| c.is_main).map(|c| c.entity);
        let targets = cameras.iter().map(|c| (c.entity, c.target)).collect();
        let mut found = self.find(world, &targets, main);
        if is_direct {
            // The others are part of the picture of the main one. Only what is tilted has its own.
            cameras.retain(|c| !c.is_layer || found.contains_key(&c.entity));
        }
        self.canvases
            .retain(|camera, _| cameras.iter().any(|c| c.entity == *camera));
        let collected = started.elapsed();

        let mut blurs: HashMap<u64, Vec<(Entity, ShadowBlur)>> = HashMap::new();
        let mut shadows = world.query::<(Entity, &ShadowBlur)>();
        for (entity, blur) in shadows.iter(world) {
            let content = self.pictures.id(blur.content.id());
            blurs
                .entry(content)
                .or_default()
                .push((entity, blur.clone()));
        }
        self.shadows
            .retain(|entity, _| world.get_entity(*entity).is_ok());
        let mut mirrors: EntityHashMap<Vec<(Entity, Shown)>> = EntityHashMap::default();
        let mut all = world.query::<(Entity, &Mirror)>();
        for (entity, mirror) in all.iter(world) {
            if let (Some(camera), Some(shown)) = (mirror.camera(), Shown::of(mirror)) {
                mirrors.entry(camera).or_default().push((entity, shown));
            }
        }
        self.mirrors
            .retain(|entity, _| all.get(world, *entity).is_ok());

        let mut news = News::new();
        let mut is_late = false;
        let mut pixels = 0;
        for (i, camera) in cameras.iter().enumerate() {
            let items = found.remove(&camera.entity).unwrap_or_default();
            self.paint(camera, items, &blurs, &mut news);
            pixels += self
                .canvases
                .get(&camera.entity)
                .map_or(0, |c| c.damage.area());
            for (mirror, shown) in mirrors.remove(&camera.entity).into_iter().flatten() {
                let later = cameras[i + 1..].iter().map(|c| c.entity);
                is_late |= self.show(camera.entity, mirror, shown, later, &mut found);
            }
        }
        if is_late {
            // Who shows it was drawn before, or didn't know that there is something.
            world.resource::<NeedsFrame>().set();
            if let Some(waker) = world.get_resource::<Waker>() {
                waker.wake();
            }
        }
        let painted = started.elapsed();
        if let Some(main) = main {
            self.present(world, main);
            self.look_for_colors(world, main);
        }
        self.take_screenshots(world, main);
        self.copy(world, main);
        self.ask(world);
        crate::frame::answer_now(world);
        debug!(
            "{pixels} pixels: found after {collected:?}, drawn after {painted:?}, shown after {:?}",
            started.elapsed()
        );
    }

    /// Have the GPU give us the pictures that only it has.
    #[cfg(feature = "gpu")]
    fn ask(&mut self, world: &mut World) {
        let missing = std::mem::take(&mut self.pictures.missing);
        let Some(pages) = world
            .get_resource::<Pages>()
            .filter(|_| !missing.is_empty())
        else {
            return;
        };
        let pages = pages.clone();
        // These are made here.
        let mut mirrors = world.query::<&Mirror>();
        let own: HashSet<_> = mirrors.iter(world).map(|m| m.image.id()).collect();
        pages.ask(missing.into_iter().filter(|image| !own.contains(image)));
        pages.set_due();
    }

    #[cfg(not(feature = "gpu"))]
    fn ask(&mut self, _: &mut World) {}

    /// The cameras that draw something, in the order in which they do it
    fn cameras(&mut self, world: &mut World) -> Vec<Seen> {
        let clear = world
            .get_resource::<ClearColor>()
            .map_or(Color::BLACK, |c| c.0);
        let mut layers = world.query::<&LayerRender>();
        let layers: HashSet<Entity> = layers.iter(world).map(|l| l.camera).collect();
        let mut cameras = world.query_filtered::<(
            Entity,
            &Camera,
            Option<&RenderTarget>,
            Option<&Drawing>,
            Option<(&Projection, &GlobalTransform)>,
            Has<MainCamera>,
        ), Without<Shows>>();
        let mut found = Vec::new();
        for (entity, camera, target, drawing, space, is_main) in cameras.iter(world) {
            if !camera.is_active {
                continue;
            }
            let image = match target {
                Some(RenderTarget::Image(image)) => Some(image.handle.id()),
                _ => None,
            };
            let info = camera.computed.target_info.as_ref();
            let drawing = drawing.filter(|d| d.drawn.size != UVec2::ZERO);
            let size = match drawing {
                Some(drawing) => drawing.drawn.size,
                None => info.map_or(UVec2::ZERO, |i| i.physical_size),
            };
            if size.min_element() == 0 {
                continue;
            }
            let space = space.filter(|(p, _)| is_main && matches!(p, Projection::Perspective(_)));
            let space = space.map(|(projection, place)| {
                let focus = projection.get_clip_from_view().y_axis.y * size.y as f32 / 2.0;
                (place.to_matrix().inverse(), focus)
            });
            let clear = match camera.clear_color {
                ClearColorConfig::Custom(color) => color,
                ClearColorConfig::Default if is_main => clear,
                _ => Color::NONE,
            };
            let clear = clear.to_linear().to_vec4();
            let clear = byo_raster::encode((clear.truncate() * clear.w).extend(clear.w));
            found.push(Seen {
                entity,
                order: camera.order,
                is_main,
                is_layer: layers.contains(&entity),
                // What is behind everything is never the desktop of someone else.
                clear: if is_main { clear | 0xff00_0000 } else { clear },
                image: image.filter(|_| !is_main),
                target: Target {
                    raster: drawing.map_or_else(Raster::default, |d| d.drawn),
                    size,
                    is_reduced: drawing.is_some_and(|d| d.reduction().is_some()),
                    space,
                },
                reduction: (drawing.filter(|_| !is_main))
                    .and_then(|d| d.reduction().map(|(at, ratio)| (at, ratio, d.image.size))),
            });
        }
        found.sort_by_key(|c| (c.order, c.entity));
        found
    }

    fn find(
        &mut self,
        world: &mut World,
        targets: &EntityHashMap<Target>,
        main: Option<Entity>,
    ) -> EntityHashMap<Vec<Placed>> {
        let software = world.resource::<Software>().clone();
        let state = self.parts.get_or_insert_with(|| SystemState::new(world));
        let parts = match state.get(world) {
            Ok(parts) => parts,
            Err(e) => {
                warn!("can't find what to draw: {e}");
                return EntityHashMap::default();
            }
        };
        let (pictures, kept) = (&mut self.pictures, &mut self.kept);
        collect(&parts, targets, main, &software, pictures, kept)
    }

    fn paint(
        &mut self,
        camera: &Seen,
        placed: Vec<Placed>,
        blurs: &HashMap<u64, Vec<(Entity, ShadowBlur)>>,
        news: &mut News,
    ) {
        let image = camera.image.map(|image| self.pictures.id(image));
        let mut items = self.finish(camera, placed, news);
        let mut clear = camera.clear;
        if let Some((paper, _)) = &self.paper {
            let color = byo_raster::decode(clear);
            let surface = theme::current().color("surface").unwrap_or(Color::BLACK);
            let surface = surface.to_linear().to_vec4();
            for (color, count) in paper.tidy(&mut items, color, surface) {
                *self.solid.entry(color).or_default() += count;
            }
            if color.w >= 1.0 {
                clear = byo_raster::encode(paper.solid(color));
            }
        }
        let canvas = self.canvases.entry(camera.entity).or_default();
        let size = camera.target.size;
        let image = image.map(|id| (id, camera.reduction));
        // What others use is where they look for it.
        let old = match image {
            Some((id, None)) => self.surfaces.remove(&id),
            _ => canvas.pixels.take(),
        };
        let all = IRect::new(0, 0, size.x as i32, size.y as i32);
        let is_same = (canvas.size, canvas.clear) == (size, clear);
        let is_known = is_same && canvas.image == image;
        let mut is_new = false;
        let old = old.filter(|p| p.size() == size);
        let mut pixels = match old {
            Some(pixels) if is_known => pixels,
            _ => {
                is_new = true;
                Pixmap::new(size)
            }
        };
        let mut damage = Region::default();
        let mut moved = Region::default();
        let mut shift = None;
        if is_new {
            damage.add(all);
        } else {
            let change = changes(&canvas.items, &items, all, self.options.is_smooth);
            if let Some((region, by)) = &change.shift {
                pixels.shift(region, *by);
                moved = region.clone();
                shift = change.shift.clone();
            }
            moved.add_all(&flip(&change.flips, &mut pixels));
            damage = change.damage;
        }
        let options = Options {
            clear,
            ..self.options
        };
        let started = Instant::now();
        let mut drawn = paint(&items, &damage, &mut pixels, &mut self.surfaces, &options);
        trace!(
            "{}: {} pixels of {size} moved or inverted, {} new and {} drawn in {:?}, {} items",
            camera.entity,
            moved.area(),
            damage.area(),
            drawn.area(),
            started.elapsed(),
            items.len()
        );
        if let Some((to, _)) = &mut shift {
            to.remove_all(&drawn);
        }
        drawn.add_all(&moved.cut(&all));
        canvas.covers = covers(&items);
        (canvas.items, canvas.clear, canvas.size) = (items, clear, size);
        (canvas.damage, canvas.moved, canvas.image) = (drawn, shift, image);
        let Some((id, reduction)) = image else {
            canvas.pixels = Some(pixels);
            return;
        };
        let mut parts: Vec<IRect> = canvas.damage.rects().to_vec();
        if let Some((offset, ratio, size)) = reduction {
            let mut small = self.surfaces.remove(&id);
            let whole = IRect::new(0, 0, size.x as i32, size.y as i32);
            if is_new || small.as_ref().is_none_or(|s| s.size() != size) {
                small = Some(Pixmap::new(size));
                parts = vec![whole];
            } else {
                let place = |at: IVec2| (at.as_vec2() - offset) / ratio;
                let parts = parts.iter_mut();
                parts.for_each(|p| {
                    let (min, max) = (place(IVec2::new(p.x0, p.y0)), place(IVec2::new(p.x1, p.y1)));
                    *p = IRect::around(min, max).intersect(&whole);
                });
            }
            let mut small = small.unwrap_or_else(|| Pixmap::new(size));
            for part in &parts {
                reduce(&pixels, offset, ratio, &mut small, *part);
            }
            for cover in &mut canvas.covers {
                let place = |at: Vec2| (at - offset) / ratio;
                *cover = Rect::from_corners(place(cover.min), place(cover.max));
            }
            canvas.pixels = Some(pixels);
            pixels = small;
        }
        if !parts.is_empty() {
            let size = pixels.size().as_vec2();
            let share = |p: &IRect| {
                let (min, max) = (IVec2::new(p.x0, p.y0), IVec2::new(p.x1, p.y1));
                Rect::from_corners(min.as_vec2() / size, max.as_vec2() / size)
            };
            news.insert(id, parts.iter().map(share).collect());
        }
        let Some(blurs) = blurs.get(&id) else {
            canvas.alpha = Vec::new();
            self.surfaces.insert(id, pixels);
            return;
        };
        // A shadow is only another one if what is there has other edges, not if it looks different inside.
        let edges = other_edges(&mut canvas.alpha, &pixels, &parts);
        let changed = parts.iter().fold(IRect::EMPTY, |all, p| all.union(p));
        for (entity, shadow) in blurs {
            // Bloom has the colors of it.
            let edges = if shadow.is_glow { changed } else { edges };
            let number = self.pictures.id(shadow.image.id());
            let is_known =
                self.shadows.get(entity) == Some(shadow) && self.surfaces.contains_key(&number);
            if is_known && edges.is_empty() {
                continue;
            }
            let region = shadow.region;
            let part = IRect::around(region.min, region.max);
            let new = blur(&pixels, part, shadow.blur, false);
            self.surfaces.insert(number, new);
            self.shadows.insert(*entity, shadow.clone());
            let new = match is_known {
                true => {
                    let by = Vec2::splat(shadow.blur * 3.0 + 1.0);
                    let (min, max) = (
                        IVec2::new(edges.x0, edges.y0),
                        IVec2::new(edges.x1, edges.y1),
                    );
                    let (min, max) = (min.as_vec2() - by, max.as_vec2() + by);
                    let place = |at: Vec2| (at - region.min) / region.size();
                    Rect::from_corners(place(min), place(max))
                }
                false => Rect::new(0.0, 0.0, 1.0, 1.0),
            };
            news.entry(number).or_default().push(new);
        }
        self.surfaces.insert(id, pixels);
    }

    /// Say what is new in what each group shows, and where what is behind glass is taken.
    fn finish(&mut self, camera: &Seen, placed: Vec<Placed>, news: &News) -> Vec<Item> {
        let mut captured: HashSet<AssetId<Image>> = HashSet::new();
        let mut items = Vec::with_capacity(placed.len());
        let raster = &camera.target.raster;
        // Glass sees what there was before the first one of its level.
        let mut captures: Vec<(usize, Item)> = Vec::new();
        for i in 0..placed.len() {
            let Some(first) = placed[i].backdrop.as_ref() else {
                continue;
            };
            if captured.contains(&first.image.id()) {
                continue;
            }
            for other in &placed[i..] {
                let Some(backdrop) = other.backdrop.as_ref().filter(|b| b.level == first.level)
                else {
                    continue;
                };
                if !captured.insert(backdrop.image.id()) {
                    continue;
                }
                let region = raster.local(backdrop.region);
                let part = IRect::of_middles(region.min, region.max);
                let to = backdrop.images().map(|(image, sigma, _)| {
                    (self.pictures.id(image.id()), sigma * raster.density)
                });
                let capture = Capture { to: to.collect() };
                let key = (self.pictures.id(backdrop.image.id()), u32::MAX);
                captures.push((i, Item::capture(key, part, capture)));
            }
        }
        let mut captures = captures.into_iter().peekable();
        for (i, placed) in placed.into_iter().enumerate() {
            while let Some((_, capture)) = captures.next_if(|(at, _)| *at == i) {
                items.push(capture);
            }
            let mut item = placed.item;
            let bounds = item.bounds();
            let place = item.place;
            if let Look::Group(group) = &mut item.look {
                let mut add = |id: u64, min: Vec2, size: Vec2| {
                    for part in news.get(&id).into_iter().flatten() {
                        let (from, to) = (min + part.min * size, min + part.max * size);
                        let (from, to) = group.place_of(from, to);
                        let new = around(place, from, to).intersect(&bounds);
                        if !new.is_empty() {
                            item.news.push(new);
                        }
                    }
                };
                if let Some((id, min, size)) = group.content {
                    add(id, min, size);
                }
                if let Some(shadow) = &group.shadow {
                    add(shadow.image, shadow.at.0, shadow.at.1);
                }
                if let Some((id, min, size)) = group.content
                    && group.tilt.is_none()
                    && let Some(pixels) = self.surfaces.get(&id)
                {
                    let canvases = self.canvases.values();
                    let mut canvases = canvases.filter(|c| c.image.is_some_and(|i| i.0 == id));
                    let scale = size / pixels.size().as_vec2();
                    let covers = canvases.next().map(|c| &c.covers);
                    let covers = covers.into_iter().flatten();
                    let covers = covers.map(|c| (min + c.min * scale, min + c.max * scale));
                    group.opaque.0 = covers.collect();
                }
            }
            items.push(item);
        }
        items
    }

    /// Make a picture of a view for another one that shows it. Returns whether that can't show it in this frame.
    fn show(
        &mut self,
        camera: Entity,
        mirror: Entity,
        shown: Shown,
        later: impl Iterator<Item = Entity>,
        found: &mut EntityHashMap<Vec<Placed>>,
    ) -> bool {
        let Some(canvas) = self.canvases.get(&camera) else {
            return false;
        };
        let now = (camera, shown.offset, shown.ratio, shown.size, shown.parts);
        let old = self.pictures.made(shown.image).cloned();
        let is_known = self.mirrors.get(&mirror) == Some(&now) && old.is_some();
        if is_known && canvas.damage.is_empty() {
            return false;
        }
        let pixels = match canvas.image {
            Some((id, None)) => self.surfaces.get(&id),
            _ => canvas.pixels.as_ref(),
        };
        let Some(pixels) = pixels else {
            return false;
        };
        let mut new = Pixmap::new(shown.size);
        for part in &now.4 {
            let part = part.as_irect();
            let part = IRect::new(part.min.x, part.min.y, part.max.x, part.max.y);
            reduce(pixels, shown.offset, shown.ratio, &mut new, part);
        }
        new.pixels.iter_mut().for_each(|p| *p = unmultiplied(*p));
        self.mirrors.insert(mirror, now);
        self.pictures.make(shown.image, new, false);
        let (Some((old, _)), Some((new, _))) = (old, self.pictures.made(shown.image)) else {
            return true;
        };
        let mut is_shown = false;
        for camera in later {
            for placed in found.get_mut(&camera).into_iter().flatten() {
                if let Look::Picture(picture) = &mut placed.item.look
                    && std::sync::Arc::ptr_eq(&picture.image, &old)
                    && old.size() == new.size()
                {
                    picture.image = new.clone();
                    is_shown = true;
                }
            }
        }
        !is_shown
    }

    fn present(&mut self, world: &mut World, main: Entity) {
        let Some(canvas) = self.canvases.get_mut(&main) else {
            return;
        };
        let Some(pixels) = &canvas.pixels else {
            return;
        };
        if let Some((paper, shown)) = &mut self.paper {
            if shown.size() != pixels.size() {
                *shown = Pixmap::new(pixels.size());
                canvas.moved = None;
                canvas.damage = Region::default();
                canvas.damage.add(pixels.rect());
            }
            let items = std::mem::take(&mut canvas.items);
            let groups: HashMap<u64, &[Item]> = (self.canvases.iter())
                .filter_map(|(_, c)| Some((c.image?.0, c.items.as_slice())))
                .collect();
            let inside = |id: u64| groups.get(&id).copied();
            let now = Instant::now();
            let other = self.areas.find(&items, &inside, shown.rect(), paper, now);
            let Some(canvas) = self.canvases.get_mut(&main) else {
                return;
            };
            canvas.items = items;
            canvas.damage.add_all(&other);
            let mut moved = canvas.moved.take();
            if std::mem::take(&mut self.is_other) {
                canvas.damage.add(shown.rect());
                moved = None;
            }
            let Some(pixels) = &canvas.pixels else {
                return;
            };
            let mut changed = Region::default();
            if let Some((to, by)) = moved {
                // Its dots are there already, and only have to be moved, too.
                let to = self.areas.moved(&to, by);
                shown.shift(&to, by);
                canvas.damage.remove_all(&to);
                trace!("{} pixels moved with their dots", to.area());
                changed = to;
            }
            for part in canvas.damage.rects() {
                changed.add(paper.show(pixels, shown, *part, self.areas.all()));
            }
            canvas.damage = changed;
        }
        if let Some(later) = self.areas.later {
            self.wake_at(world, later);
        }
        let Some((canvas, pixels)) = self
            .canvases
            .get(&main)
            .and_then(|canvas| Some((canvas, canvas.pixels.as_ref()?)))
        else {
            return;
        };
        let is_late = self.last.is_corrected();
        // Smaller pictures have to be made of the one with all colors.
        let paper = self.paper.as_ref().map(|(paper, shown)| (shown, paper));
        self.windows
            .present(world, pixels, paper, &canvas.damage, is_late);
    }

    /// Draw another frame then, whatever happens.
    fn wake_at(&mut self, world: &World, time: Instant) {
        if self.later.is_some_and(|later| later <= time) {
            return;
        }
        self.later = Some(time);
        if let Some(waker) = world.get_resource::<Waker>() {
            wake_after(waker, time.saturating_duration_since(Instant::now()));
        }
    }

    /// What is on the screen now has nothing with the colors that are to be replaced, so this is the time for that.
    fn change_colors(&mut self) {
        self.solid.clear();
        let palette = self.paper.as_mut().and_then(|(p, _)| p.palette_mut());
        let Some(palette) = palette.filter(|p| p.is_changing()) else {
            return;
        };
        if self.is_other {
            // They are only left out from this frame on.
            return;
        }
        let new = palette.replace();
        debug!("{} of 256 colors are others", new.len());
        self.areas.forget();
        self.is_other = true;
    }

    /// Find out whether a screen with 256 colors should have others, now that all is drawn.
    fn look_for_colors(&mut self, world: &World, main: Entity) {
        let Some(palette) = self.paper.as_mut().and_then(|(p, _)| p.palette_mut()) else {
            return;
        };
        let now = Instant::now();
        if palette.is_changing() {
            self.wake_at(world, now);
            return;
        }
        if let Some(next) = self.asked.map(|asked| asked + PALETTE)
            && next > now
        {
            self.wake_at(world, next);
            return;
        }
        let pixels = self.canvases.get(&main).and_then(|c| c.pixels.as_ref());
        let is_new = pixels.is_some_and(|pixels| palette.retire(pixels, &self.solid));
        if is_new {
            self.asked = Some(now);
            self.areas.forget();
            self.is_other = true;
            self.wake_at(world, now);
        }
    }

    /// The pixels of an image that something was drawn into
    fn find_pixels(&self, image: Option<AssetId<Image>>, main: Option<Entity>) -> Option<&Pixmap> {
        let canvas = main.and_then(|m| self.canvases.get(&m));
        let own = match &self.paper {
            Some((_, shown)) => Some(shown),
            None => canvas.and_then(|c| c.pixels.as_ref()),
        };
        let Some(image) = image else {
            return own;
        };
        let id = self.pictures.known(image);
        id.and_then(|id| self.surfaces.get(&id))
            .or_else(|| self.pictures.made(image).map(|(pixels, _)| &**pixels))
    }

    fn take_screenshots(&mut self, world: &mut World, main: Option<Entity>) {
        let mut asked = world.query::<(Entity, &Screenshot)>();
        let asked: Vec<_> = asked.iter(world).map(|(e, s)| (e, s.0.clone())).collect();
        if asked.is_empty() {
            return;
        }
        let plane = plane(world);
        for (entity, target) in asked {
            let image = match &target {
                RenderTarget::Image(image) => Some(image.handle.id()),
                _ => None,
            };
            let pixels = self.find_pixels(image.filter(|i| Some(*i) != plane), main);
            let none = Pixmap::new(UVec2::ONE);
            let pixels = pixels.unwrap_or(&none);
            let size = Extent3d {
                width: pixels.size().x,
                height: pixels.size().y,
                depth_or_array_layers: 1,
            };
            let image = Image::new(
                size,
                TextureDimension::D2,
                bytes(&pixels.pixels),
                TextureFormat::Rgba8UnormSrgb,
                default(),
            );
            world.trigger(ScreenshotCaptured { entity, image });
            world.despawn(entity);
        }
        if let Some(waker) = world.get_resource::<Waker>() {
            waker.wake();
        }
    }

    /// For those who have a `virtual-screen` or a `screen-copy`
    fn copy(&mut self, world: &mut World, main: Option<Entity>) {
        let plane = plane(world);
        let damage = main.and_then(|m| self.canvases.get(&m)).map(|c| &c.damage);
        let damage = damage.into_iter().flat_map(Region::rects);
        let part = |p: &IRect| URect::new(p.x0 as u32, p.y0 as u32, p.x1 as u32, p.y1 as u32);
        let damage: Vec<URect> = damage.map(part).collect();
        screens::copy_now(world, &damage, |image| {
            let image = Some(image).filter(|i| Some(*i) != plane);
            let pixels = self.find_pixels(image, main)?;
            Some((&pixels.pixels, pixels.size()))
        });
    }
}

/// Whether there is a GPU that only shows what is drawn here
fn has_gpu(world: &World) -> bool {
    #[cfg(feature = "gpu")]
    return world.contains_resource::<Pages>();
    #[cfg(not(feature = "gpu"))]
    return {
        let _ = world;
        false
    };
}

fn plane(world: &World) -> Option<AssetId<Image>> {
    let screens = world.get_resource::<screens::Screens>()?;
    screens.plane().map(|p| p.image.id())
}

fn is_moving(world: &World) -> bool {
    let redraws = world.get_resource::<Messages<RequestRedraw>>();
    redraws.is_some_and(|m| m.iter_current_update_messages().next().is_some())
}

/// A camera that draws something
struct Seen {
    entity: Entity,
    order: isize,
    is_main: bool,
    is_layer: bool,
    clear: u32,
    /// What it draws into, if others use that
    image: Option<AssetId<Image>>,
    target: Target,
    reduction: Option<Reduction>,
}

/// What of a drawing a view shows
struct Shown {
    image: AssetId<Image>,
    offset: Vec2,
    ratio: f32,
    size: UVec2,
    parts: Vec<URect>,
}

impl Shown {
    fn of(mirror: &Mirror) -> Option<Self> {
        let (offset, ratio, size, parts) = mirror.reduction()?;
        Some(Self {
            image: mirror.image.id(),
            offset,
            ratio,
            size,
            parts: parts.to_vec(),
        })
    }
}

fn around(place: Affine2, min: Vec2, max: Vec2) -> IRect {
    let corners = [min, Vec2::new(max.x, min.y), max, Vec2::new(min.x, max.y)];
    let corners = corners.map(|p| place.transform_point2(p));
    let least = corners.into_iter().reduce(Vec2::min).unwrap_or_default();
    let most = corners.into_iter().reduce(Vec2::max).unwrap_or_default();
    IRect::around(least, most)
}

/// Where nobody can see through what is drawn. Only the largest parts are worth it.
fn covers(items: &[Item]) -> Vec<Rect> {
    const MOST: usize = 6;
    let mut all: Vec<IRect> = items.iter().flat_map(Item::covers).collect();
    all.retain(|r| r.area() >= 4096);
    all.sort_by_key(|r| std::cmp::Reverse(r.area()));
    let mut found: Vec<IRect> = Vec::new();
    for rect in all {
        if found.len() < MOST && !found.iter().any(|f| f.contains(&rect)) {
            found.push(rect);
        }
    }
    let rect = |r: IRect| Rect::new(r.x0 as f32, r.y0 as f32, r.x1 as f32, r.y1 as f32);
    found.into_iter().map(rect).collect()
}

/// Remember how opaque each pixel is, and say where that is different now.
fn other_edges(alpha: &mut Vec<u8>, pixels: &Pixmap, parts: &[IRect]) -> IRect {
    let of = |p: &u32| (p >> 24) as u8;
    if alpha.len() != pixels.pixels.len() {
        *alpha = pixels.pixels.iter().map(of).collect();
        return pixels.rect();
    }
    let width = pixels.size().x as usize;
    let mut other = IRect::EMPTY;
    for part in parts {
        for y in part.y0..part.y1 {
            let columns = part.x0 as usize..part.x1 as usize;
            let new = &pixels.row(y as u32)[columns.clone()];
            let start = y as usize * width;
            let old = &mut alpha[start + columns.start..start + columns.end];
            let mut ends: Option<(i32, i32)> = None;
            for ((old, new), x) in old.iter_mut().zip(new).zip(part.x0..) {
                let new = of(new);
                if std::mem::replace(old, new) != new {
                    ends = Some((ends.map_or(x, |e| e.0), x + 1));
                }
            }
            if let Some((x0, x1)) = ends {
                other = other.union(&IRect::new(x0, y, x1, y + 1));
            }
        }
    }
    other
}
