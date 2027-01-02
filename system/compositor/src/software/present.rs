//! Puts what was drawn into the windows, and only what of it is new.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use bevy::camera::RenderTarget;
use bevy::ecs::entity::EntityHashMap;
use bevy::prelude::*;
use bevy::window::{PrimaryWindow, RawHandleWrapper, WindowRef};
use byo_raster::{IRect, Paper, Pixmap, Region, enlarge_smoothly, reduce};

use super::output::{Format, Memory, Output, Outputs};
use super::store::{fits, layout, number, palette, screen_of};
use super::surface::Surface;
use crate::access::look::Colors;
use crate::pointer::Pointer;
use crate::screens::{Shows, ShowsPart, to_content, turned_size};

/// How many frames old a buffer of a window can be at most, so that only what has changed since then is copied into it
const MOST_AGE: usize = 4;

/// With more rectangles than this, one around all of them is less work.
const MOST_RECTS: usize = 16;

#[derive(Default)]
pub struct Windows {
    all: EntityHashMap<Presented>,
    /// Another way to get to a window won't work, either.
    failed: HashMap<Entity, UVec2>,
}

struct Presented {
    /// The window, if it is one of another system. Otherwise, it is among the [`Outputs`].
    surface: Option<Box<dyn Output>>,
    /// What is in the window
    pixels: Pixmap,
    /// What it shows of the picture
    parts: Vec<ShowsPart>,
    /// What was new in the last frames, and in the last one first
    news: VecDeque<Region>,
    /// The pointer that was drawn into the last frame
    pointer: Option<(Arc<Pointer>, IVec2)>,
    /// What the last frame was in
    format: Format,
    /// The palette that the screen has
    colors: Option<Vec<u32>>,
    /// What makes pictures with its colors, if not all screens have the same ones
    own: Option<Paper>,
}

impl Windows {
    /// Show `picture`, of which `damage` is new, or `paper`, which is the same in the colors of the screen. With `is_all`,
    /// the window gets everything again, as its system may have forgotten it.
    pub fn present(
        &mut self,
        world: &mut World,
        picture: &Pixmap,
        paper: Option<(&Pixmap, &Paper)>,
        damage: &Region,
        is_all: bool,
    ) {
        let mut shows = world.query::<(&RenderTarget, &Shows)>();
        let mut parts: EntityHashMap<Vec<ShowsPart>> = EntityHashMap::default();
        for (target, shows) in shows.iter(world) {
            if let RenderTarget::Window(WindowRef::Entity(window)) = target {
                parts.insert(*window, shows.parts.clone());
            }
        }
        let has_plane = !parts.is_empty();
        let mut outputs = world.remove_non_send::<Outputs>().unwrap_or_default();
        let mut windows = world.query::<(
            Entity,
            &Window,
            Option<&RawHandleWrapper>,
            Has<PrimaryWindow>,
        )>();
        self.all
            .retain(|window, _| windows.get(world, *window).is_ok());
        outputs.0.retain(|w, _| windows.get(world, *w).is_ok());
        for (entity, window, handle, is_primary) in windows.iter(world) {
            let size = window.physical_size();
            let whole = || ShowsPart {
                at: URect::from_corners(UVec2::ZERO, size),
                offset: Vec2::ZERO,
                ratio: 1.0,
                most: 0.0,
                turned: None,
                is_smooth: false,
                colors: None,
            };
            let parts = match parts.remove(&entity) {
                Some(parts) => parts,
                None if is_primary && !has_plane => vec![whole()],
                None => continue,
            };
            if size.min_element() == 0 || self.failed.get(&entity) == Some(&size) {
                continue;
            }
            let own = outputs.0.get_mut(&entity);
            if !self.all.contains_key(&entity) {
                let surface = match handle {
                    _ if own.is_some() => None,
                    _ if let Some(page) = page(world, entity) => Some(page),
                    None => continue,
                    Some(handle) => match Surface::new(handle) {
                        Ok(surface) => Some(Box::new(surface) as Box<dyn Output>),
                        Err(e) => {
                            error!("can't draw into a window: {e}");
                            self.failed.insert(entity, size);
                            continue;
                        }
                    },
                };
                self.all.insert(entity, Presented::new(surface));
            }
            let Some(shown) = self.all.get_mut(&entity) else {
                continue;
            };
            let format = own.as_ref().map_or_else(Format::default, |o| o.format());
            shown.choose_paper(format, paper.map(|(_, paper)| paper));
            let new = shown.update(size, parts, picture, paper, damage);
            let is_all = is_all || own.as_ref().is_some_and(|o| o.is_lost());
            if new.is_empty() && !is_all {
                continue;
            }
            if let Err(e) = shown.show(own.map(|o| &mut **o), new, is_all, paper.map(|p| p.1)) {
                warn!("can't show a frame: {e}");
                // It is made again with the next one.
                self.all.remove(&entity);
            }
        }
        world.insert_non_send(outputs);
    }

    /// Show the pointer where it is now, on screens that have it in their picture, and everything on those that have lost it.
    pub fn refresh(&mut self, outputs: &mut Outputs, paper: Option<&Paper>) {
        for (entity, output) in &mut outputs.0 {
            if let Some(shown) = self.all.get_mut(entity)
                && (output.is_lost() || !same_pointer(&shown.pointer, &output.pointer()))
                && output.is_ready() != Some(false)
                && let Err(e) = shown.show(Some(&mut **output), Region::default(), false, paper)
            {
                warn!("can't show the pointer: {e}");
                self.all.remove(entity);
            }
        }
    }
}

/// If there is a GPU, it shows the picture of a window.
fn page(world: &World, window: Entity) -> Option<Box<dyn Output>> {
    #[cfg(feature = "gpu")]
    return (world.get_resource::<super::gpu::Pages>()).map(|pages| pages.page(window));
    #[cfg(not(feature = "gpu"))]
    return {
        let _ = (world, window);
        None
    };
}

fn same_pointer(a: &Option<(Arc<Pointer>, IVec2)>, b: &Option<(Arc<Pointer>, IVec2)>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a.1 == b.1 && Arc::ptr_eq(&a.0, &b.0),
        (None, None) => true,
        _ => false,
    }
}

/// What of a part of a window is new, if `damage` of the picture is
fn place(part: &ShowsPart, damage: &IRect) -> IRect {
    let corner = part.at.min.as_vec2();
    let size = part.at.size().as_vec2();
    let turn = part.turned.as_ref().map_or(0, |t| t.turn);
    let content = turned_size(size, turn);
    let corners = [
        Vec2::new(damage.x0 as f32, damage.y0 as f32),
        Vec2::new(damage.x1 as f32, damage.y1 as f32),
    ];
    // Turning it further until it is all around is the way back.
    let back = (4 - turn % 4) % 4;
    let corners = corners.map(|at| to_content((at - part.offset) / part.ratio, content, back));
    let at = part.at.as_irect();
    let all = IRect::new(at.min.x, at.min.y, at.max.x, at.max.y);
    let (min, max) = (corners[0].min(corners[1]), corners[0].max(corners[1]));
    // The pixels next to it have some of its color, too.
    let more = if part.is_smooth {
        1.0 / part.ratio
    } else {
        0.0
    };
    let (min, max) = (min - more, max + more);
    IRect::around(min + corner, max + corner).intersect(&all)
}

/// What is left of a part of a window below the others that are on top of it
fn uncovered(rect: IRect, above: &[ShowsPart]) -> Vec<IRect> {
    let mut all = vec![rect];
    for part in above {
        let at = part.at.as_irect();
        let hole = IRect::new(at.min.x, at.min.y, at.max.x, at.max.y);
        let without = |from: IRect| {
            let hole = hole.intersect(&from);
            let parts = match hole.is_empty() {
                true => vec![from],
                false => vec![
                    IRect::new(from.x0, from.y0, from.x1, hole.y0),
                    IRect::new(from.x0, hole.y0, hole.x0, hole.y1),
                    IRect::new(hole.x1, hole.y0, from.x1, hole.y1),
                    IRect::new(from.x0, hole.y1, from.x1, from.y1),
                ],
            };
            parts.into_iter().filter(|p| !p.is_empty())
        };
        all = all.into_iter().flat_map(without).collect();
    }
    all
}

/// Give pixels their other colors. `origin` is where the first one is in the picture, and `ratio` how far the next one is.
fn recolor(pixels: &mut Pixmap, colors: &Colors, rect: IRect, origin: Vec2, ratio: f32) {
    // Most pixels are like the one before them.
    let mut last = (0, false, 0);
    for y in rect.y0..rect.y1 {
        let at_y = origin.y + (y as f32 + 0.5) * ratio;
        let spared = colors
            .spared
            .iter()
            .filter(|r| r.min.y <= at_y && at_y < r.max.y);
        let spared: Vec<_> = spared.map(|r| (r.min.x, r.max.x)).collect();
        let row = &mut pixels.row_mut(y as u32)[rect.x0 as usize..rect.x1 as usize];
        for (pixel, x) in row.iter_mut().zip(rect.x0..) {
            let at_x = origin.x + (x as f32 + 0.5) * ratio;
            let is_spared = spared.iter().any(|(from, to)| *from <= at_x && at_x < *to);
            if last.0 != *pixel || last.1 != is_spared || last.2 == 0 {
                let matrix = if is_spared {
                    colors.spared_are
                } else {
                    colors.all
                };
                let [b, g, r, a] = pixel.to_le_bytes();
                let [r, g, b] = matrix.apply([r, g, b].map(|c| f32::from(c) / 255.0));
                let [b, g, r] = [b, g, r].map(|c| (c.min(1.0) * 255.0 + 0.5) as u8);
                last = (*pixel, is_spared, u32::from_le_bytes([b, g, r, a]));
            }
            *pixel = last.2;
        }
    }
}

/// [`reduce`], or the other way around
fn scale(part: &ShowsPart, from: &Pixmap, offset: Vec2, result: &mut Pixmap, to: IRect) {
    match part.is_smooth && part.ratio < 1.0 {
        true => enlarge_smoothly(from, offset, part.ratio, result, to),
        false => reduce(from, offset, part.ratio, result, to),
    }
    if let Some(colors) = &part.colors {
        recolor(result, colors, to, offset, part.ratio);
    }
}

impl Presented {
    fn new(surface: Option<Box<dyn Output>>) -> Self {
        Self {
            surface,
            pixels: Pixmap::new(UVec2::ZERO),
            parts: Vec::new(),
            news: VecDeque::new(),
            pointer: None,
            format: Format::default(),
            colors: None,
            own: None,
        }
    }

    /// Decide who makes pictures with the colors of the screen: `all` does that for all of them, if they have the same.
    fn choose_paper(&mut self, format: Format, all: Option<&Paper>) {
        if self.format != format {
            self.format = format;
            self.colors = None;
            // Everything has other colors now.
            self.parts.clear();
        }
        let wanted = screen_of(format).filter(|_| !all.is_some_and(|all| fits(format, all)));
        if self.own.as_ref().map(Paper::screen) != wanted {
            self.own = wanted.map(Paper::new);
            self.parts.clear();
        }
    }

    /// Returns which pixels of the window are new.
    fn update(
        &mut self,
        size: UVec2,
        parts: Vec<ShowsPart>,
        picture: &Pixmap,
        paper: Option<(&Pixmap, &Paper)>,
        damage: &Region,
    ) -> Region {
        let mut new = Region::default();
        let is_other = self.pixels.size() != size || self.parts != parts;
        if is_other {
            self.pixels = Pixmap::new(size);
            self.parts = parts;
            self.news.clear();
            new.add(self.pixels.rect());
        }
        let all = picture.rect();
        let own = self.own.take();
        let parts = self.parts.clone();
        for (i, part) in parts.iter().enumerate() {
            let whole = [all];
            let damage = if is_other { &whole[..] } else { damage.rects() };
            for damage in damage {
                let to = place(part, damage);
                let areas = uncovered(to, &parts[i + 1..]);
                let corner = part.at.min.as_vec2();
                let turn = part.turned.as_ref().map_or(0, |t| t.turn % 4);
                // Each pixel of it is a square of whole ones here, so there are no colors between them.
                let squares = 1.0 / part.ratio;
                let is_as_is = part.colors.is_none() && !part.is_smooth;
                let is_exact =
                    is_as_is && squares > 0.99 && (squares - squares.round()).abs() < 1e-3;
                let (from, rest) = match paper {
                    _ if own.is_some() => (picture, own.as_ref()),
                    Some((paper, _)) if is_exact => (paper, None),
                    Some((_, paper)) => (picture, Some(paper)),
                    None => (picture, None),
                };
                for to in areas.into_iter().filter(|to| !to.is_empty()) {
                    if turn == 0 && rest.is_none() {
                        let offset = part.offset - corner * part.ratio;
                        scale(part, from, offset, &mut self.pixels, to);
                    } else {
                        self.turn(part, turn, from, rest, to);
                    }
                    new.add(to);
                }
            }
        }
        self.own = own;
        new
    }

    /// The same for a screen that is turned, or whose colors are only found after it was made smaller
    fn turn(
        &mut self,
        part: &ShowsPart,
        turn: u8,
        from: &Pixmap,
        paper: Option<&Paper>,
        to: IRect,
    ) {
        let size = part.at.size().as_vec2();
        let content = turned_size(size, turn).as_uvec2();
        let corner = part.at.min.as_ivec2();
        let corners = [IVec2::new(to.x0, to.y0), IVec2::new(to.x1, to.y1)];
        let [a, b] = corners.map(|at| to_content((at - corner).as_vec2(), size, turn));
        let (min, max) = (a.min(b), a.max(b));
        let needed = IRect::new(min.x as i32, min.y as i32, max.x as i32, max.y as i32);
        let mut all = Pixmap::new(content);
        scale(part, from, part.offset, &mut all, needed);
        if let Some(paper) = paper {
            let mut shown = Pixmap::new(content);
            paper.show(&all, &mut shown, needed, &[]);
            all = shown;
        }
        for y in to.y0..to.y1 {
            let row = &mut self.pixels.row_mut(y as u32)[to.x0 as usize..to.x1 as usize];
            for (pixel, x) in row.iter_mut().zip(to.x0..) {
                let at = (IVec2::new(x, y) - corner).as_vec2() + 0.5;
                let at = to_content(at, size, turn);
                *pixel = all.get(at.x as i32, at.y as i32).unwrap_or(0);
            }
        }
    }

    /// Show what is `new` in the window, or in `output`, if it isn't one of another system. `paper` is what has made the picture
    /// for all screens.
    fn show(
        &mut self,
        output: Option<&mut (dyn Output + 'static)>,
        mut new: Region,
        is_all: bool,
        paper: Option<&Paper>,
    ) -> Result<(), String> {
        let output = match (output, &mut self.surface) {
            (Some(output), _) => output,
            (None, Some(surface)) => &mut **surface,
            (None, None) => return Err("there is nothing to draw into".to_owned()),
        };
        let all = self.pixels.rect();
        let pointer = output.pointer();
        if !same_pointer(&self.pointer, &pointer) {
            for (pointer, at) in self.pointer.iter().chain(&pointer) {
                new.add(pointer.rect(*at).intersect(&all));
            }
        }
        self.pointer = pointer;
        self.news.push_front(new);
        self.news.truncate(MOST_AGE);

        let format = self.format;
        let paper = self.own.as_ref().or(paper);
        let colors = palette(format, paper);
        if let Some(new) = &colors
            && (output.is_lost() || self.colors != colors)
        {
            // Nothing that is shown has any of those that are different, see `Palette` of `byo-raster`.
            output.set_palette(0, new)?;
        }
        self.colors = colors;
        let colors = self.colors.as_deref().unwrap_or_default();

        // It is in the picture only until that is in the memory.
        let under = self.pointer.as_ref().map(|(pointer, at)| {
            let rect = pointer.rect(*at).intersect(&all);
            let columns = rect.x0 as usize..rect.x1 as usize;
            let rows = rect.y0..rect.y1;
            let rows = rows.map(|y| {
                let row = &mut self.pixels.row_mut(y as u32)[columns.clone()];
                let old = row.to_vec();
                pointer.draw_row(row, IVec2::new(rect.x0, y), *at);
                old
            });
            (rect, rows.collect::<Vec<_>>())
        });
        let (pixels, news) = (&self.pixels, &self.news);
        let result = output.show(pixels.size(), &mut |memory: Memory| {
            let Memory { bytes, stride, age } = memory;
            let mut old = Region::default();
            match age {
                0 => old.add(all),
                age if age > news.len() => old.add(all),
                age => (news.iter().take(age)).for_each(|news| old.add_all(news)),
            }
            let layout = layout(format, stride);
            for part in old.rects() {
                layout.write(pixels, *part, bytes, |c| number(c, format, paper, colors));
            }
            let mut damage = match is_all || age == 0 {
                true => Region::from(all),
                false => news.front().cloned().unwrap_or_default(),
            };
            damage.simplify(MOST_RECTS);
            damage.rects().to_vec()
        });
        if let Some((rect, rows)) = under {
            for (y, old) in (rect.y0..rect.y1).zip(rows) {
                let columns = rect.x0 as usize..rect.x1 as usize;
                self.pixels.row_mut(y as u32)[columns].copy_from_slice(&old);
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screens::Turned;
    use crate::software::output::Fill;

    /// A screen with two buffers
    #[derive(Default)]
    struct Twice {
        buffers: [Vec<u8>; 2],
        shown: usize,
        frames: usize,
        pointer: Option<(Arc<Pointer>, IVec2)>,
        damage: Vec<IRect>,
    }

    impl Output for Twice {
        fn show(&mut self, size: UVec2, fill: &mut Fill) -> Result<(), String> {
            let next = 1 - self.shown;
            // Each row has some more bytes than it needs.
            let stride = size.x as usize * 4 + 8;
            let bytes = &mut self.buffers[next];
            bytes.resize(stride * size.y as usize, 0);
            let age = if self.frames < 2 { 0 } else { 2 };
            self.damage = fill(Memory { bytes, stride, age });
            (self.shown, self.frames) = (next, self.frames + 1);
            Ok(())
        }

        fn pointer(&self) -> Option<(Arc<Pointer>, IVec2)> {
            self.pointer.clone()
        }
    }

    impl Twice {
        fn seen(&self, size: UVec2) -> Vec<u32> {
            let rows = self.buffers[self.shown].chunks(size.x as usize * 4 + 8);
            let pixels = rows.flat_map(|row| &row.as_chunks::<4>().0[..size.x as usize]);
            pixels.map(|p| u32::from_le_bytes(*p)).collect()
        }
    }

    #[test]
    fn both_buffers_get_what_has_changed() {
        let size = UVec2::new(8, 6);
        let mut shown = Presented::new(None);
        shown.pixels = Pixmap::new(size);
        let mut output = Twice::default();
        let pointer = Arc::new(Pointer {
            size: UVec2::new(2, 2),
            hotspot: UVec2::ZERO,
            pixels: vec![255; 16],
        });
        for step in 0..40_i32 {
            let at = IVec2::new(step * 5 % 7, step * 3 % 5);
            let rect = IRect::new(at.x, at.y, at.x + 1, at.y + 1);
            shown.pixels.row_mut(at.y as u32)[at.x as usize] = step as u32 + 1;
            // It comes, moves, rests, and goes, also partly off the screen.
            output.pointer = (step % 11 > 3).then(|| (pointer.clone(), IVec2::splat(step / 2 % 9)));
            let old = output.pointer.clone();
            shown
                .show(Some(&mut output), Region::from(rect), false, None)
                .unwrap();
            let mut wanted = shown.pixels.clone();
            if let Some((_, at)) = old {
                for (x, y) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let (x, y) = (at.x + x, at.y + y);
                    if x < 8 && y < 6 {
                        wanted.row_mut(y as u32)[x as usize] = 0x00ff_ffff;
                    }
                }
            }
            assert_eq!(output.seen(size), wanted.pixels, "{step}");
            if step > 1 {
                assert!(output.damage.iter().map(IRect::area).sum::<i64>() < 48);
            }
        }
    }

    /// Also the dots that colors are mixed with are as large as all other pixels then.
    #[test]
    fn larger_pixels_are_squares_of_one_color() {
        let paper = Paper::new(byo_raster::Screen::Mono);
        let picture = Pixmap::from_pixels(UVec2::new(6, 5), vec![0xff80_8080; 30]);
        let mut dots = Pixmap::new(picture.size());
        paper.show(&picture, &mut dots, picture.rect(), &[]);
        for zoom in 2..=4 {
            let size = picture.size() * zoom;
            let part = ShowsPart {
                at: URect::from_corners(UVec2::ZERO, size),
                offset: Vec2::ZERO,
                ratio: 1.0 / zoom as f32,
                most: 0.0,
                turned: None,
                is_smooth: false,
                colors: None,
            };
            let mut shown = Presented::new(None);
            let paper = Some((&dots, &paper));
            let new = shown.update(size, vec![part], &picture, paper, &Region::default());
            assert_eq!(new.rects(), [shown.pixels.rect()]);
            for (i, pixel) in shown.pixels.pixels.iter().enumerate() {
                let (x, y) = (i as u32 % size.x / zoom, i as u32 / size.x / zoom);
                assert_eq!(*pixel, dots.row(y)[x as usize], "{zoom}: {x}, {y}");
            }
        }
    }

    #[test]
    fn turned_screens_show_the_same() {
        let content = UVec2::new(5, 3);
        let pixels = (0..15).map(|i| 0xff00_0000 | i).collect();
        let picture = Pixmap::from_pixels(content, pixels);
        for turn in 0..4 {
            let size = turned_size(content.as_vec2(), turn).as_uvec2();
            let part = ShowsPart {
                at: URect::from_corners(UVec2::new(2, 1), UVec2::new(2, 1) + size),
                offset: Vec2::ZERO,
                ratio: 1.0,
                most: 0.0,
                turned: (turn > 0).then_some(Turned { turn, going: None }),
                is_smooth: false,
                colors: None,
            };
            // One pixel of the picture is one of the window.
            let mut seen = Vec::new();
            for y in 0..3 {
                for x in 0..5 {
                    let to = place(&part, &IRect::new(x, y, x + 1, y + 1));
                    assert_eq!(to.area(), 1, "{turn}: {x}, {y}");
                    let at = IVec2::new(to.x0, to.y0) - IVec2::new(2, 1);
                    let back = to_content(at.as_vec2() + 0.5, size.as_vec2(), turn);
                    assert_eq!(back.as_ivec2(), IVec2::new(x, y), "{turn}");
                    seen.push(at.to_array());
                }
            }
            seen.sort_unstable();
            seen.dedup();
            assert_eq!(seen.len(), picture.pixels.len());
        }
    }
}
