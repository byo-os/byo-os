//! Puts what was drawn into the windows, and only what of it is new.

use std::collections::{HashMap, VecDeque};
use std::num::NonZeroU32;

use bevy::camera::RenderTarget;
use bevy::ecs::entity::EntityHashMap;
use bevy::prelude::*;
use bevy::window::{
    PrimaryWindow, RawHandleWrapper, ThreadLockedRawWindowHandleWrapper, WindowRef,
};
use byo_raster::{IRect, Paper, Pixmap, Region, Screen, reduce};
use softbuffer::{Context, Surface};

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
    surface: Surface<Handle, Handle>,
    /// What is in the window
    pixels: Pixmap,
    /// What it shows of the picture
    parts: Vec<ShowsPart>,
    /// What was new in the last frames, and in the last one first
    news: VecDeque<Region>,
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
        let mut windows = world.query::<(Entity, &Window, &RawHandleWrapper, Has<PrimaryWindow>)>();
        self.all
            .retain(|window, _| windows.get(world, *window).is_ok());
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
            if !self.all.contains_key(&entity) {
                match open(handle) {
                    Ok(surface) => {
                        let new = Presented {
                            surface,
                            pixels: Pixmap::new(UVec2::ZERO),
                            parts: Vec::new(),
                            news: VecDeque::new(),
                        };
                        self.all.insert(entity, new);
                    }
                    Err(e) => {
                        error!("can't draw into a window: {e}");
                        self.failed.insert(entity, size);
                        continue;
                    }
                }
            }
            let Some(shown) = self.all.get_mut(&entity) else {
                continue;
            };
            let own = self.paper.as_ref();
            let new = shown.update(size, parts, picture, paper.zip(own), damage);
            if new.is_empty() && !is_all {
                continue;
            }
            if let Err(e) = shown.show(new, is_all) {
                warn!("can't show a frame: {e}");
                // It is made again with the next one.
                self.all.remove(&entity);
            }
        }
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

    fn show(&mut self, new: Region, is_all: bool) -> Result<(), softbuffer::SoftBufferError> {
        let size = self.pixels.size();
        let (Some(width), Some(height)) = (NonZeroU32::new(size.x), NonZeroU32::new(size.y)) else {
            return Ok(());
        };
        self.surface.resize(width, height)?;
        let mut buffer = self.surface.buffer_mut()?;
        self.news.push_front(new);
        self.news.truncate(MOST_AGE);
        let age = usize::from(buffer.age());
        let all = self.pixels.rect();
        let mut old = Region::default();
        match age {
            0 => old.add(all),
            age if age > self.news.len() => old.add(all),
            age => (self.news.iter().take(age)).for_each(|news| old.add_all(news)),
        }
        for part in old.rects() {
            for y in part.y0..part.y1 {
                let columns = part.x0 as usize..part.x1 as usize;
                let from = &self.pixels.row(y as u32)[columns.clone()];
                let start = y as usize * size.x as usize;
                let to = &mut buffer[start + columns.start..start + columns.end];
                for (to, from) in to.iter_mut().zip(from) {
                    *to = from & 0x00ff_ffff;
                }
            }
        }
        let mut damage = match is_all || age == 0 {
            true => {
                let mut whole = Region::default();
                whole.add(all);
                whole
            }
            false => self.news.front().cloned().unwrap_or_default(),
        };
        damage.simplify(MOST_RECTS);
        let rect = |r: &IRect| {
            Some(softbuffer::Rect {
                x: r.x0 as u32,
                y: r.y0 as u32,
                width: NonZeroU32::new(r.width() as u32)?,
                height: NonZeroU32::new(r.height() as u32)?,
            })
        };
        let damage: Vec<_> = damage.rects().iter().filter_map(rect).collect();
        buffer.present_with_damage(&damage)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screens::Turned;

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
