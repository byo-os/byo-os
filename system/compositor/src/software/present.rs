//! Puts what was drawn into the windows, and only what of it is new.

use std::collections::{HashMap, VecDeque};
use std::num::NonZeroU32;
use std::sync::Arc;

use bevy::camera::RenderTarget;
use bevy::ecs::entity::EntityHashMap;
use bevy::prelude::*;
use bevy::window::{
    PrimaryWindow, RawHandleWrapper, ThreadLockedRawWindowHandleWrapper, WindowRef,
};
use byo_raster::{IRect, Paper, Pixmap, Region, Screen, reduce};
#[cfg(feature = "windows")]
use softbuffer::{Context, Surface};

use super::output::{Fill, Format, Memory, Output, Outputs};
use crate::pointer::Pointer;
use crate::screens::{Shows, ShowsPart, to_content, turned_size};

type Handle = ThreadLockedRawWindowHandleWrapper;

/// How many frames old a buffer of a window can be at most, so that only what has changed since then is copied into it
const MOST_AGE: usize = 4;

/// With more rectangles than this, one around all of them is less work.
const MOST_RECTS: usize = 16;

pub struct Windows {
    all: EntityHashMap<Presented>,
    paper: Option<Paper>,
    /// Another way to get to a window won't work, either.
    failed: HashMap<Entity, UVec2>,
}

struct Presented {
    /// The window, if it is one of another system. Otherwise, it is among the [`Outputs`].
    surface: Option<Surface<Handle, Handle>>,
    /// What is in the window
    pixels: Pixmap,
    /// What it shows of the picture
    parts: Vec<ShowsPart>,
    /// What was new in the last frames, and in the last one first
    news: VecDeque<Region>,
    /// The pointer that was drawn into the last frame
    pointer: Option<(Arc<Pointer>, IVec2)>,
}

impl Windows {
    pub fn new(paper: Option<Screen>) -> Self {
        Self {
            all: EntityHashMap::default(),
            paper: paper.map(Paper::new),
            failed: HashMap::new(),
        }
    }

    /// Show `picture`, of which `damage` is new, or `paper`, which is the same in the colors of the screen. With `is_all`,
    /// the window gets everything again, as its system may have forgotten it.
    pub fn present(
        &mut self,
        world: &mut World,
        picture: &Pixmap,
        paper: Option<&Pixmap>,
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
                    None => continue,
                    Some(handle) => match open(handle) {
                        Ok(surface) => Some(surface),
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
            let colors = self.paper.as_ref();
            let new = shown.update(size, parts, picture, paper.zip(colors), damage);
            let is_all = is_all || own.as_ref().is_some_and(|o| o.is_lost());
            if new.is_empty() && !is_all {
                continue;
            }
            if let Err(e) = shown.show(own.map(|o| &mut **o), new, is_all) {
                warn!("can't show a frame: {e}");
                // It is made again with the next one.
                self.all.remove(&entity);
            }
        }
        world.insert_non_send(outputs);
    }

    /// Show the pointer where it is now, on screens that have it in their picture, and everything on those that have lost it.
    pub fn refresh(&mut self, outputs: &mut Outputs) {
        for (entity, output) in &mut outputs.0 {
            if let Some(shown) = self.all.get_mut(entity)
                && (output.is_lost() || !same_pointer(&shown.pointer, &output.pointer()))
                && output.is_ready() != Some(false)
                && let Err(e) = shown.show(Some(&mut **output), Region::default(), false)
            {
                warn!("can't show the pointer: {e}");
                self.all.remove(entity);
            }
        }
    }
}

fn same_pointer(a: &Option<(Arc<Pointer>, IVec2)>, b: &Option<(Arc<Pointer>, IVec2)>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a.1 == b.1 && Arc::ptr_eq(&a.0, &b.0),
        (None, None) => true,
        _ => false,
    }
}

fn open(handle: &RawHandleWrapper) -> Result<Surface<Handle, Handle>, softbuffer::SoftBufferError> {
    // SAFETY: This is the main thread, as the system that draws isn't used elsewhere.
    let handles = unsafe { [handle.get_handle(), handle.get_handle()] };
    let [display, window] = handles;
    let context = Context::new(display)?;
    Surface::new(&context, window)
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
    IRect::around(min + corner, max + corner).intersect(&all)
}

impl Presented {
    fn new(surface: Option<Surface<Handle, Handle>>) -> Self {
        Self {
            surface,
            pixels: Pixmap::new(UVec2::ZERO),
            parts: Vec::new(),
            news: VecDeque::new(),
            pointer: None,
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
        for part in &self.parts.clone() {
            let whole = [all];
            let damage = if is_other { &whole[..] } else { damage.rects() };
            for damage in damage {
                let to = place(part, damage);
                if to.is_empty() {
                    continue;
                }
                let corner = part.at.min.as_vec2();
                let turn = part.turned.as_ref().map_or(0, |t| t.turn % 4);
                let is_exact = (part.ratio - 1.0).abs() < 1e-4;
                let (from, rest) = match paper {
                    Some((paper, _)) if is_exact => (paper, None),
                    Some((_, paper)) => (picture, Some(paper)),
                    None => (picture, None),
                };
                if turn == 0 && rest.is_none() {
                    let offset = part.offset - corner * part.ratio;
                    reduce(from, offset, part.ratio, &mut self.pixels, to);
                } else {
                    self.turn(part, turn, from, rest, to);
                }
                new.add(to);
            }
        }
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
        reduce(from, part.offset, part.ratio, &mut all, needed);
        if let Some(paper) = paper {
            let mut shown = Pixmap::new(content);
            paper.show(&all, &mut shown, needed);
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

    /// Show what is `new` in the window, or in `output`, if it isn't one of another system.
    fn show(
        &mut self,
        output: Option<&mut (dyn Output + 'static)>,
        mut new: Region,
        is_all: bool,
    ) -> Result<(), String> {
        let output = match (output, &mut self.surface) {
            (Some(output), _) => output,
            (None, Some(surface)) => surface,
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
        let format = output.format();
        let (pixels, news, pointer) = (&self.pixels, &self.news, &self.pointer);
        let mut row = Vec::new();
        output.show(pixels.size(), &mut |memory: Memory| {
            let Memory { bytes, stride, age } = memory;
            let mut old = Region::default();
            match age {
                0 => old.add(all),
                age if age > news.len() => old.add(all),
                age => (news.iter().take(age)).for_each(|news| old.add_all(news)),
            }
            for part in old.rects() {
                for y in part.y0..part.y1 {
                    let columns = part.x0 as usize..part.x1 as usize;
                    row.clear();
                    row.extend_from_slice(&pixels.row(y as u32)[columns]);
                    if let Some((pointer, at)) = pointer {
                        pointer.draw_row(&mut row, IVec2::new(part.x0, y), *at);
                    }
                    let start = y as usize * stride;
                    store(
                        &row,
                        part.x0 as usize,
                        format,
                        &mut bytes[start..start + stride],
                    );
                }
            }
            let mut damage = match is_all || age == 0 {
                true => Region::from(all),
                false => news.front().cloned().unwrap_or_default(),
            };
            damage.simplify(MOST_RECTS);
            damage.rects().to_vec()
        })
    }
}

/// Write pixels into a row in memory, from column `x` on.
fn store(pixels: &[u32], x: usize, format: Format, to: &mut [u8]) {
    match format {
        Format::Xrgb8888 => {
            let to = to[x * 4..].as_chunks_mut::<4>().0;
            for (to, pixel) in to.iter_mut().zip(pixels) {
                *to = (pixel & 0x00ff_ffff).to_le_bytes();
            }
        }
        // The others come with the color modes.
        _ => {}
    }
}

impl Output for Surface<Handle, Handle> {
    fn show(&mut self, size: UVec2, fill: &mut Fill) -> Result<(), String> {
        let (Some(width), Some(height)) = (NonZeroU32::new(size.x), NonZeroU32::new(size.y)) else {
            return Ok(());
        };
        self.resize(width, height).map_err(|e| e.to_string())?;
        let mut buffer = self.buffer_mut().map_err(|e| e.to_string())?;
        let age = usize::from(buffer.age());
        // SAFETY: Each pixel is four bytes, and any bytes are a pixel.
        let (_, bytes, _) = unsafe { buffer.align_to_mut::<u8>() };
        let stride = size.x as usize * 4;
        let damage = fill(Memory { bytes, stride, age });
        let rect = |r: &IRect| {
            Some(softbuffer::Rect {
                x: r.x0 as u32,
                y: r.y0 as u32,
                width: NonZeroU32::new(r.width() as u32)?,
                height: NonZeroU32::new(r.height() as u32)?,
            })
        };
        let damage: Vec<_> = damage.iter().filter_map(rect).collect();
        buffer
            .present_with_damage(&damage)
            .map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screens::Turned;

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
                .show(Some(&mut output), Region::from(rect), false)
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
