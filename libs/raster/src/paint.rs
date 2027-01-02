//! Draws what there is, in the pixels that need it.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use glam::{Affine2, Mat2, Vec2, Vec3, Vec4, vec2, vec3};

use crate::behind::{Behind, behind, blur_parts};
use crate::color::{Light, inverted};
use crate::group::Drawn;
use crate::item::{Clip, Item, Look};
use crate::pixmap::Pixmap;
use crate::region::{IRect, Region};
use crate::scale::Scaled;
use crate::shape::{Around, Glyphs, Hard, Mask, Picture, RoundBox, Shade};
use crate::stamp::{self, Row, Stamp};

/// Pictures that groups and glass use, by their number
pub type Surfaces = HashMap<u64, Pixmap>;

#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// What is behind everything
    pub clear: u32,
    /// Edges and letters are smooth. Without it, each pixel is either in something or not, for screens that only have black
    /// and white.
    pub is_smooth: bool,
    /// As many threads may draw at once.
    pub threads: usize,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            clear: 0,
            is_smooth: true,
            threads: 1,
        }
    }
}

/// Another thread only makes sense for this many pixels, counting each as often as it is drawn.
const LEAST_FOR_THREAD: i64 = 60_000;

/// With more parts, something is drawn although it is covered.
const MOST_PARTS: usize = 48;

/// Draw the pixels in `damage`. Returns which ones were drawn: these are more if there is glass, as that is only right as a
/// whole.
pub fn paint(
    items: &[Item],
    damage: &Region,
    target: &mut Pixmap,
    surfaces: &mut Surfaces,
    options: &Options,
) -> Region {
    let all = target.rect();
    let mut damage = damage.cut(&all);
    let behind = behind(items);
    grow(&behind, &mut damage, &all);
    if damage.is_empty() {
        return damage;
    }
    let (seen, clear) = exposed(items, &behind, &damage);
    for part in clear.rects() {
        for y in part.y0..part.y1 {
            target.row_mut(y as u32)[part.x0 as usize..part.x1 as usize].fill(options.clear);
        }
    }
    let mut start = 0;
    while start < items.len() {
        let captures = |item: &Item| matches!(item.look, Look::Capture(_));
        let end = items[start..].iter().position(captures);
        let end = end.map_or(items.len(), |count| start + count);
        draw(
            &items[start..end],
            &seen[start..end],
            target,
            surfaces,
            options,
        );
        if let Some(item) = items.get(end)
            && let Look::Capture(capture) = &item.look
            && !seen[end].is_empty()
        {
            let behind = behind.iter().find(|(at, _)| *at == end);
            if let Some((_, behind)) = behind {
                let shown = &behind.shown;
                for (id, sigma) in &capture.to {
                    let new = blur_parts(target, item.bounds(), *sigma, shown, options.threads);
                    surfaces.insert(*id, new);
                }
            }
        }
        start = end + 1;
    }
    damage
}

/// Draw these, which are [`Change::flips`](crate::Change::flips), again where they were drawn before, or for the first time.
/// Returns where that is.
pub fn flip(flips: &[Item], target: &mut Pixmap) -> Region {
    let all = target.rect();
    let mut drawn = Region::default();
    for item in flips {
        let at = item.place.translation;
        for part in item.drawn().cut(&all).rects() {
            drawn.add(*part);
            for y in part.y0..part.y1 {
                let row = &mut target.row_mut(y as u32)[part.x0 as usize..part.x1 as usize];
                let Look::Edges(edges) = &item.look else {
                    row.iter_mut().for_each(|p| *p = inverted(*p, false));
                    continue;
                };
                for (pixel, x) in row.iter_mut().zip(part.x0..) {
                    if edges.inverts(vec2(x as f32 + 0.5, y as f32 + 0.5) - at) {
                        *pixel = inverted(*pixel, false);
                    }
                }
            }
        }
    }
    drawn
}

/// What is behind glass is always made from all that it uses, so all of that has to be drawn if any is.
fn grow(behind: &[(usize, Behind)], damage: &mut Region, all: &IRect) {
    let mut is_done = false;
    while !is_done {
        is_done = true;
        for (_, behind) in behind {
            let parts = behind.used.rects().iter().map(|r| r.intersect(all));
            let parts: Vec<IRect> = parts.collect();
            let is_new = parts.iter().any(|p| damage.touches(p));
            if is_new && parts.iter().any(|p| !damage.contains(p)) {
                parts.iter().for_each(|p| damage.add(*p));
                is_done = false;
            }
        }
    }
}

/// Which pixels of each item one can see, and those in which there is nothing
fn exposed(items: &[Item], behind: &[(usize, Behind)], damage: &Region) -> (Vec<Region>, Region) {
    let mut open = damage.clone();
    let mut seen = vec![Region::default(); items.len()];
    for (at, (item, seen)) in items.iter().zip(&mut seen).enumerate().rev() {
        let bounds = item.bounds();
        if matches!(item.look, Look::Capture(_)) {
            let mut all = Region::default();
            for (_, behind) in behind.iter().filter(|b| b.0 == at) {
                let used = behind.used.rects().iter();
                used.for_each(|part| all.add_all(&damage.cut(part)));
            }
            if !all.is_empty() {
                // What is in front of it here is drawn later, over what this needs.
                open.add_all(&all);
                *seen = all;
            }
            continue;
        }
        *seen = open.cut(&bounds);
        let hollow = item.hollow();
        if !seen.is_empty() && !hollow.is_empty() {
            seen.remove(&hollow);
        }
        if seen.is_empty() {
            continue;
        }
        for cover in item.covers() {
            // Something tiny would only make everything more complicated.
            if cover.area() >= 64 && open.rects().len() < MOST_PARTS {
                open.remove(&cover);
            }
        }
    }
    (seen, open)
}

/// Some rows of a picture
struct Canvas<'a> {
    pixels: &'a mut [u32],
    width: usize,
    rows: Range<i32>,
}

impl Canvas<'_> {
    #[inline(always)]
    fn row(&mut self, y: i32, x: Range<i32>) -> &mut [u32] {
        let start = (y - self.rows.start) as usize * self.width;
        &mut self.pixels[start + x.start as usize..start + x.end as usize]
    }
}

fn draw(
    items: &[Item],
    seen: &[Region],
    target: &mut Pixmap,
    surfaces: &Surfaces,
    options: &Options,
) {
    let drawn = items.iter().zip(seen).filter(|(_, seen)| !seen.is_empty());
    let pixels: i64 = drawn
        .clone()
        .map(|(item, seen)| item.work() * seen.area())
        .sum();
    let bounds = drawn.fold(IRect::EMPTY, |all, (_, seen)| all.union(&seen.bounds()));
    if bounds.is_empty() {
        return;
    }
    let stamps = items.iter().zip(seen);
    let stamps = stamps
        .map(|(item, seen)| (options.is_smooth && !seen.is_empty()).then(|| stamp::stamp(item))?);
    let stamps: Vec<Option<Arc<Stamp>>> = stamps.collect();
    let width = target.size().x as usize;
    let threads = (pixels / LEAST_FOR_THREAD).clamp(1, options.threads.max(1) as i64) as i32;
    let threads = threads.min(bounds.height());
    let start = bounds.y0 as usize * width;
    let mut left = &mut target.pixels[start..bounds.y1 as usize * width];
    let band = |mut canvas: Canvas| {
        let rows = IRect::new(0, canvas.rows.start, width as i32, canvas.rows.end);
        for ((item, seen), stamp) in items.iter().zip(seen).zip(&stamps) {
            let item = (item, stamp.as_deref());
            for part in seen.rects() {
                let part = part.intersect(&rows);
                if !part.is_empty() {
                    draw_item(item, part, &mut canvas, surfaces, options.is_smooth);
                }
            }
        }
    };
    if threads == 1 {
        let rows = bounds.y0..bounds.y1;
        return band(Canvas {
            pixels: left,
            width,
            rows,
        });
    }
    // As something is often much more work at one place than at another, there are more parts than threads.
    let count = (threads * 3).min(bounds.height());
    let mut bands = Vec::new();
    for i in 0..count {
        let row = |i: i32| bounds.y0 + bounds.height() * i / count;
        let rows = row(i)..row(i + 1);
        let (pixels, rest) = left.split_at_mut((rows.end - rows.start) as usize * width);
        left = rest;
        bands.push(Canvas {
            pixels,
            width,
            rows,
        });
    }
    let bands = std::sync::Mutex::new(bands);
    let work = || {
        loop {
            let next = bands.lock().ok().and_then(|mut bands| bands.pop());
            match next {
                Some(canvas) => band(canvas),
                None => break,
            }
        }
    };
    std::thread::scope(|scope| {
        for _ in 1..threads {
            // If there can't be any more of them, this one does everything.
            let builder = std::thread::Builder::new();
            if builder.spawn_scoped(scope, work).is_err() {
                break;
            }
        }
        work();
    });
}

fn draw_item(
    (item, stamp): (&Item, Option<&Stamp>),
    part: IRect,
    canvas: &mut Canvas,
    surfaces: &Surfaces,
    is_smooth: bool,
) {
    let mut to = To {
        item,
        part,
        canvas,
        is_smooth,
        light: Light::get(),
        stamp,
    };
    if let Some(size) = item.dots {
        let (start, _) = item.area();
        let checks = |p: Vec2| {
            let cell = ((p - start) / size).floor().as_ivec2();
            (cell.x + cell.y) % 2 == 0
        };
        let only = |is_dot: bool, color: Vec4| if is_dot { color } else { Vec4::ZERO };
        // On the same pixels as the dots of `Paper`, or both together would be stripes
        let (place, by) = (item.place, item.by());
        let is_on_dot = |p: Vec2| {
            let p = place.transform_point2(p).floor().as_ivec2() - by;
            (p.x + p.y) % 2 != 0
        };
        match &item.look {
            Look::Fill(l) => to.each(|p| only(checks(p), Hard(l).at(p)), true),
            Look::Border(l) if l.widths.min_element() == l.widths.max_element() => {
                // Once around it, so that they are as even at corners as anywhere else. There have to be as many dots as gaps, or
                // two would meet where it ends.
                let around = Around::new(l.shape, item.place.translation);
                let parts = ((around.count as f32 / size / 2.0).round() as i32 * 2).max(2);
                let is_dot = |p| around.index(p) * parts / around.count.max(1) % 2 == 0;
                to.each(|p| only(is_dot(p), Hard(l).at(p)), true);
            }
            // Only some sides, which are straight
            Look::Border(l) => to.each(|p| only(checks(p), Hard(l).at(p)), true),
            // Symbols, whose pixels are all or nothing
            Look::Glyphs(l) => to.each(
                |p| {
                    let color = l.0.iter().find_map(|g| g.covers(p).then_some(g.color));
                    only(is_on_dot(p), color.unwrap_or_default())
                },
                true,
            ),
            Look::Picture(l) => {
                // A gray would be a pattern, too, and only what is in both would be left.
                let pure = |c: Vec4| {
                    let light = c.truncate().dot(vec3(0.2126, 0.7152, 0.0722));
                    Vec3::splat(if light < 0.5 * c.w { 0.0 } else { c.w }).extend(c.w)
                };
                to.each(|p| only(is_on_dot(p), pure(l.at(p))), true);
            }
            _ => {}
        }
        return;
    }
    match &item.look {
        Look::Fill(l) if is_smooth => to.shade(l),
        Look::Border(l) if is_smooth => to.shade(l),
        Look::Fill(l) => to.shade(&Hard(l)),
        Look::Border(l) => to.shade(&Hard(l)),
        Look::Shadow(l) => to.shade(l),
        Look::Gradient(l) => to.shade(l),
        Look::Edges(l) => {
            to.shade(l);
            if l.inverted != 0 {
                to.invert(|p| f32::from(u8::from(l.inverts(p))));
            }
        }
        Look::Invert(shape) => to.invert(|p| match is_smooth {
            true => shape.coverage(p),
            false => f32::from(u8::from(shape.steps_in(p) >= 0.0)),
        }),
        Look::Relief(l) => to.shade(&**l),
        Look::Splash(l) => to.shade(l),
        Look::Matter(l) => to.shade(&**l),
        Look::Picture(l) => to.picture(l),
        Look::Glyphs(l) => to.glyphs(l),
        Look::Group(l) => {
            let group = l.with(surfaces);
            if l.is_simple() {
                to.group(&group);
                return;
            }
            if l.shadow.as_ref().is_some_and(|s| s.is_atop) {
                to.darken(|p| group.atop(p));
            }
            to.each(|p| group.at(p), false);
        }
        Look::Capture(_) => {}
    }
}

/// Between which places a row of pixels is completely in a box, if it is anywhere. `y` is its middle.
fn inner(b: &RoundBox, y: f32) -> Option<(f32, f32)> {
    let c = &b.corners.0;
    if y < b.min.y + 0.5 || y > b.max.y - 0.5 {
        return None;
    }
    let side = |top: Vec2, bottom: Vec2| {
        let top = if y < b.min.y + top.y { top.x } else { 0.0 };
        let bottom = if y > b.max.y - bottom.y {
            bottom.x
        } else {
            0.0
        };
        top.max(bottom)
    };
    Some((b.min.x + side(c[0], c[3]), b.max.x - side(c[1], c[2])))
}

/// How much of each pixel of a row isn't cut off: all between two places, and something else around that
struct Cut<'a> {
    clip: &'a Clip,
    is_smooth: bool,
    y: f32,
    whole: Range<i32>,
}

impl<'a> Cut<'a> {
    fn new(clip: &'a Clip, part: &IRect, y: i32, is_smooth: bool) -> Self {
        let mut whole = part.x0..part.x1;
        let middle = y as f32 + 0.5;
        for shape in &clip.shapes {
            let at = &shape.to_local;
            if !at.matrix2.abs_diff_eq(Mat2::IDENTITY, 1e-4) {
                whole = part.x0..part.x0;
                break;
            }
            let Some((left, right)) = inner(&shape.shape, middle + at.translation.y) else {
                whole = part.x0..part.x0;
                break;
            };
            let (left, right) = (left - at.translation.x, right - at.translation.x);
            whole.start = whole.start.max(left.ceil() as i32);
            whole.end = whole.end.min(right.floor() as i32);
        }
        if whole.start >= whole.end {
            whole = part.x0..part.x0;
        }
        Self {
            clip,
            is_smooth,
            y: middle,
            whole,
        }
    }

    #[inline(always)]
    fn at(&self, x: i32) -> f32 {
        if self.whole.contains(&x) {
            return 1.0;
        }
        let p = vec2(x as f32 + 0.5, self.y);
        let shapes = self.clip.shapes.iter();
        shapes.fold(1.0, |share, shape| {
            let scale = shape.to_local.matrix2.x_axis.length().max(1e-4);
            let distance = shape.shape.distance(shape.to_local.transform_point2(p)) / scale;
            let inside = (0.5 - distance).clamp(0.0, 1.0);
            share
                * if self.is_smooth {
                    inside
                } else {
                    inside.round()
                }
        })
    }
}

struct To<'a, 'b> {
    item: &'a Item,
    part: IRect,
    canvas: &'a mut Canvas<'b>,
    is_smooth: bool,
    light: Light,
    /// What it looks like, if that is known from before
    stamp: Option<&'a Stamp>,
}

/// Nothing or all of it. What is translucent as a whole stays so.
fn hard(color: Vec4, full: f32) -> Vec4 {
    match color.w >= full * 0.5 && color.w > 0.0 {
        true => color * (full / color.w),
        false => Vec4::ZERO,
    }
}

impl To<'_, '_> {
    /// Without smooth edges, colors are as strong as this.
    fn full(&self) -> Option<f32> {
        if self.is_smooth {
            return None;
        }
        match &self.item.look {
            Look::Fill(l) => Some(l.color.w),
            // A thin line around a corner would have gaps if it was a pattern there.
            // Soft edges, also those in the picture
            Look::Picture(l) if !l.is_opaque => Some(l.tint.w),
            Look::Border(l) if l.colors.iter().all(|c| c.w == l.colors[0].w) => Some(l.colors[0].w),
            _ => None,
        }
    }

    fn shade<S: Shade>(&mut self, shade: &S) {
        if !self.item.is_plain() {
            self.each(|p| shade.at(p), true);
            return;
        }
        let full = self.full();
        let color = |p: Vec2| match full {
            Some(full) => hard(shade.at(p), full),
            None => shade.at(p),
        };
        let at = self.item.place.translation;
        let first = at.floor().as_ivec2();
        let part = at - at.floor();
        let IRect { x0, x1, y0, y1 } = self.part;
        let x = x0 - first.x..x1 - first.x;
        let down = shade.same_down();
        // It is kept for the next one, which may be the same.
        let (mut row, mut is_kept) = (Row::default(), false);
        for y in y0..y1 {
            if let Some(stamp) = self.stamp
                && let Some((left, same, between, right)) = stamp.row(y - first.y, x.clone())
            {
                self.put(
                    y,
                    left,
                    same.start + first.x..same.end + first.x,
                    between,
                    right,
                );
                continue;
            }
            let (middle, is_same) = stamp::middle(&down, y - first.y, part);
            if !is_same || !is_kept {
                stamp::row(shade, part, middle, x.clone(), color, &mut row);
            }
            is_kept = is_same;
            let same = row.same.start + first.x..row.same.end + first.x;
            self.put(y, &row.left, same, row.between, &row.right);
        }
    }

    /// Draw a row with these colors, of which there is only one in the middle.
    fn put(&mut self, y: i32, left: &[Vec4], same: Range<i32>, between: Vec4, right: &[Vec4]) {
        let (x0, x1) = (self.part.x0, self.part.x1);
        let light = self.light;
        if self.item.clip.shapes.is_empty() {
            let row = self.canvas.row(y, x0..x1);
            let (start, rest) = row.split_at_mut(left.len());
            let (middle, end) = rest.split_at_mut(same.len());
            for (pixels, colors) in [(start, left), (end, right)] {
                for (pixel, color) in pixels.iter_mut().zip(colors) {
                    if *color != Vec4::ZERO {
                        *pixel = light.over(*pixel, *color);
                    }
                }
            }
            light.fill(middle, between);
            return;
        }
        let cut = Cut::new(&self.item.clip, &self.part, y, self.is_smooth);
        let whole = cut.whole.start.max(same.start)..cut.whole.end.min(same.end);
        let row = self.canvas.row(y, x0..x1);
        let mut x = x0;
        while x < x1 {
            if x == whole.start && !whole.is_empty() {
                let end = whole.end;
                light.fill(&mut row[(x - x0) as usize..(end - x0) as usize], between);
                x = end;
                continue;
            }
            let color = match x {
                x if x < same.start => left[(x - x0) as usize],
                x if x >= same.end => right[(x - same.end) as usize],
                _ => between,
            };
            let share = cut.at(x);
            if share > 0.0 && color != Vec4::ZERO {
                let pixel = &mut row[(x - x0) as usize];
                *pixel = light.over(*pixel, color * share);
            }
            x += 1;
        }
    }

    /// Ask for each pixel. Those outside of the area of the item are left out if it says where that is.
    fn each(&mut self, color: impl Fn(Vec2) -> Vec4, has_area: bool) {
        self.each_in(&self.part.clone(), color, has_area);
    }

    fn each_in(&mut self, part: &IRect, color: impl Fn(Vec2) -> Vec4, has_area: bool) {
        let back = self.item.place.inverse();
        let (min, max) = self.item.area();
        let is_sure = !has_area || self.item.is_plain();
        let (light, full) = (self.light, self.full());
        let IRect { x0, x1, y0, y1 } = *part;
        for y in y0..y1 {
            let cut = Cut::new(&self.item.clip, part, y, self.is_smooth);
            let row = self.canvas.row(y, x0..x1);
            for (pixel, x) in row.iter_mut().zip(x0..) {
                let p = back.transform_point2(vec2(x as f32 + 0.5, y as f32 + 0.5));
                if !is_sure && (p.cmplt(min).any() || p.cmpgt(max).any()) {
                    continue;
                }
                let mut color = color(p);
                if let Some(full) = full {
                    color = hard(color, full);
                }
                if color == Vec4::ZERO {
                    continue;
                }
                let share = cut.at(x);
                if share > 0.0 {
                    *pixel = light.over(*pixel, color * share);
                }
            }
        }
    }

    /// Give pixels the opposite color of what is there, or a part of it.
    fn invert(&mut self, share: impl Fn(Vec2) -> f32) {
        let back = self.item.place.inverse();
        let (min, max) = self.item.area();
        let IRect { x0, x1, y0, y1 } = self.part;
        for y in y0..y1 {
            let cut = Cut::new(&self.item.clip, &self.part, y, self.is_smooth);
            let row = self.canvas.row(y, x0..x1);
            for (pixel, x) in row.iter_mut().zip(x0..) {
                let p = back.transform_point2(vec2(x as f32 + 0.5, y as f32 + 0.5));
                let is_in = p.cmpge(min).all() && p.cmple(max).all();
                let share = if is_in { share(p) * cut.at(x) } else { 0.0 };
                if share <= 0.0 {
                    continue;
                }
                let new = inverted(*pixel, !self.is_smooth);
                *pixel = match share >= 0.999 {
                    true => new,
                    false => {
                        let (old, new) = (self.light.decode(*pixel), self.light.decode(new));
                        self.light.encode(old.lerp(new, share))
                    }
                };
            }
        }
    }

    /// Multiply what is there with a color, which is as strong as its alpha.
    fn darken(&mut self, color: impl Fn(Vec2) -> Option<Vec4>) {
        let back = self.item.place.inverse();
        let IRect { x0, x1, y0, y1 } = self.part;
        let light = self.light;
        for y in y0..y1 {
            let row = self.canvas.row(y, x0..x1);
            for (pixel, x) in row.iter_mut().zip(x0..) {
                let p = back.transform_point2(vec2(x as f32 + 0.5, y as f32 + 0.5));
                let Some(color) = color(p).filter(|c| c.w > 0.0) else {
                    continue;
                };
                let old = light.decode(*pixel);
                let left = 1.0 - color.w * (1.0 - color.truncate());
                *pixel = light.encode((old.truncate() * left).extend(old.w));
            }
        }
    }

    fn picture(&mut self, look: &Picture) {
        let at = self.item.place.translation;
        let first = look.source(vec2(0.5, 0.5) - at);
        // A soft edge is either there or not, which needs to be asked for each pixel.
        if !self.item.is_plain() || !(self.is_smooth || look.is_opaque) {
            self.each(|p| look.at(p), true);
            return;
        }
        // Where all of it is, if it is anywhere in this row
        let inside = |y: i32| {
            let y = y as f32 + 0.5 - at.y;
            let (left, right) = inner(&RoundBox::from(look.to), y)?;
            let (left, right) = match look.shape.corners.is_zero() {
                true => (left, right),
                false => {
                    let round = inner(&look.shape, y)?;
                    (left.max(round.0), right.min(round.1))
                }
            };
            Some((left + at.x, right + at.x))
        };
        // Each of its pixels is one here.
        let is_exact = look.pace().abs_diff_eq(Vec2::ONE, 1e-4)
            && (first - first.floor() - 0.5).abs().max_element() < 0.01;
        if is_exact {
            let (light, tint) = (self.light, look.tint);
            self.pixels(
                &look.image,
                first,
                inside,
                |pixel| crate::shape::multiplied(light.decode(pixel) * tint),
                (tint == Vec4::ONE, tint == Vec4::ONE && look.is_opaque),
                |p| look.at(p),
            );
            return;
        }
        let Some(mut scaled) = Scaled::new(look, at, self.part.x0..self.part.x1) else {
            self.each(|p| look.at(p), true);
            return;
        };
        let light = self.light;
        self.spans(
            inside,
            |p| look.at(p),
            |y, start, row| {
                for (pixel, color) in row.iter_mut().zip(scaled.row(y, start)) {
                    *pixel = light.over(*pixel, color);
                }
            },
        );
    }

    /// The picture of a group that only has an opacity
    fn group(&mut self, group: &Drawn) {
        let Some((image, min, size, opacity)) = group.pixels().filter(|_| self.item.is_plain())
        else {
            self.each(|p| group.simple(p), false);
            return;
        };
        let at = self.item.place.translation;
        let first = vec2(0.5, 0.5) - at - min;
        let whole = RoundBox::from((min, min + size));
        let inside = |y: i32| {
            let (left, right) = inner(&whole, y as f32 + 0.5 - at.y)?;
            Some((left + at.x, right + at.x))
        };
        let light = self.light;
        self.pixels(
            image,
            first,
            inside,
            |pixel| light.decode(pixel) * opacity,
            (opacity == 1.0, false),
            |p| group.simple(p),
        );
    }

    /// Put pixels of a picture one by one on those that are here. `first` is the place in it of the one in the corner. With
    /// `is_same`, those that are opaque stay as they are, and all are with `is_copy`.
    fn pixels(
        &mut self,
        image: &Pixmap,
        first: Vec2,
        inside: impl Fn(i32) -> Option<(f32, f32)>,
        color: impl Fn(u32) -> Vec4,
        (is_same, is_copy): (bool, bool),
        rest: impl Fn(Vec2) -> Vec4,
    ) {
        let (light, first, size) = (
            self.light,
            first.floor().as_ivec2(),
            image.size().as_ivec2(),
        );
        let inside = |y: i32| {
            let (left, right) = inside(y).filter(|_| (0..size.y).contains(&(y + first.y)))?;
            let (x0, x1) = (-first.x as f32, (size.x - first.x) as f32);
            Some((left.max(x0), right.min(x1)))
        };
        self.spans(inside, rest, |y, start, row| {
            let from = (start + first.x) as usize;
            let source = &image.row((y + first.y) as u32)[from..from + row.len()];
            if is_copy {
                row.copy_from_slice(source);
                return;
            }
            for (pixel, new) in row.iter_mut().zip(source) {
                if is_same && *new >= 0xff00_0000 {
                    *pixel = *new;
                } else if *new != 0 {
                    *pixel = light.over(*pixel, color(*new));
                }
            }
        });
    }

    /// Draw what is whole in each row at once, and ask for the other pixels one by one. `inside` says where it is whole.
    fn spans(
        &mut self,
        inside: impl Fn(i32) -> Option<(f32, f32)>,
        rest: impl Fn(Vec2) -> Vec4,
        mut whole: impl FnMut(i32, i32, &mut [u32]),
    ) {
        let part = self.part;
        for y in part.y0..part.y1 {
            let cut = Cut::new(&self.item.clip, &part, y, self.is_smooth).whole;
            let (left, right) = inside(y).unwrap_or((0.0, 0.0));
            let start = cut.start.max(left.ceil() as i32);
            let end = cut.end.min(right.floor() as i32);
            let (start, end) = match start < end {
                true => (start, end),
                false => (part.x1, part.x1),
            };
            if start < end {
                whole(y, start, self.canvas.row(y, start..end));
            }
            for (x0, x1) in [(part.x0, start), (end, part.x1)] {
                if x0 < x1 {
                    self.each_in(&IRect::new(x0, y, x1, y + 1), &rest, true);
                }
            }
        }
    }

    fn glyphs(&mut self, glyphs: &Glyphs) {
        let place = self.item.place;
        if !self.item.is_plain() {
            self.turned_glyphs(glyphs, place);
            return;
        }
        let light = self.light;
        let mut between: Vec<u8> = Vec::new();
        let (mut of, mut corrected) = (None, [0; 256]);
        for glyph in &glyphs.0 {
            if of != Some((glyph.color, glyph.contrast)) {
                of = Some((glyph.color, glyph.contrast));
                corrected = crate::shape::corrected(glyph.color, glyph.contrast);
            }
            let size = glyph.mask.size().as_ivec2();
            let exact = place.translation + glyph.at + 0.001;
            let mut at = exact.round().as_ivec2();
            // Letters are between pixels, so that the space between them is even. In eighths, as nobody sees less.
            let eighths = ((exact.x - exact.x.floor()) * 8.0).round() as u32;
            let by = match *glyph.mask {
                Mask::Alpha { .. } if self.is_smooth => eighths % 8,
                // In thirds
                Mask::Thirds { .. } => (((exact.x - exact.x.floor()) * 3.0).round() as u32) % 3,
                _ => 0,
            };
            if by > 0 {
                at.x = exact.x.floor() as i32;
            }
            let all = IRect::new(at.x, at.y, at.x + size.x + i32::from(by > 0), at.y + size.y);
            let part = all.intersect(&self.part);
            if part.is_empty() {
                continue;
            }
            let color = crate::shape::multiplied(glyph.color);
            let solid = light.encode(color);
            let is_solid = color.w >= 0.999;
            for y in part.y0..part.y1 {
                let cut = Cut::new(&self.item.clip, &part, y, self.is_smooth);
                let is_whole = cut.whole == (part.x0..part.x1);
                let row = self.canvas.row(y, part.x0..part.x1);
                let start = ((y - at.y) * size.x + part.x0 - at.x) as usize;
                match &*glyph.mask {
                    Mask::Alpha { alpha, .. } => {
                        let alpha = if by == 0 {
                            alpha.get(start..start + row.len())
                        } else {
                            let first = ((y - at.y) * size.x) as usize;
                            let line = alpha.get(first..first + size.x as usize);
                            line.map(|line| {
                                let of = |x: i32| match x >= 0 && x < size.x {
                                    true => u32::from(line[x as usize]),
                                    false => 0,
                                };
                                let all = (part.x0 - at.x)..(part.x1 - at.x);
                                let all = all
                                    .map(|x| ((of(x - 1) * by + of(x) * (8 - by) + 4) / 8) as u8);
                                between.clear();
                                between.extend(all);
                                &between[..]
                            })
                        };
                        let Some(alpha) = alpha else {
                            continue;
                        };
                        for (i, (pixel, alpha)) in row.iter_mut().zip(alpha).enumerate() {
                            let alpha = match self.is_smooth {
                                true => corrected[usize::from(*alpha)],
                                false if *alpha >= 110 => 255,
                                false => 0,
                            };
                            if alpha == 0 {
                                continue;
                            }
                            if alpha == 255 && is_solid && is_whole {
                                *pixel = solid;
                                continue;
                            }
                            let share = f32::from(alpha) * (1.0 / 255.0);
                            let share = match is_whole {
                                true => share,
                                false => share * cut.at(part.x0 + i as i32),
                            };
                            *pixel = light.over(*pixel, color * share);
                        }
                    }
                    Mask::Thirds { parts, .. } => {
                        let first = ((y - at.y) * size.x) as usize * 3;
                        let Some(line) = parts.get(first..first + size.x as usize * 3) else {
                            continue;
                        };
                        let of = |i: i32| usize::try_from(i).ok().and_then(|i| line.get(i));
                        for (i, pixel) in row.iter_mut().enumerate() {
                            let x = part.x0 + i as i32;
                            let start = (x - at.x) * 3 - by as i32;
                            let all = [start, start + 1, start + 2];
                            let mut shares = all.map(|i| of(i).copied().unwrap_or(0));
                            if shares == [0; 3] {
                                continue;
                            }
                            if shares == [255; 3] && is_solid && is_whole {
                                *pixel = solid;
                                continue;
                            }
                            shares = shares.map(|share| corrected[usize::from(share)]);
                            *pixel = light.over_thirds(*pixel, color * cut.at(x), shares);
                        }
                    }
                    Mask::Color(image) => {
                        let Some(colors) = image.pixels.get(start..start + row.len()) else {
                            continue;
                        };
                        for (i, (pixel, color)) in row.iter_mut().zip(colors).enumerate() {
                            if color >> 24 != 0 {
                                let share = glyph.color.w * cut.at(part.x0 + i as i32);
                                *pixel = light.over(*pixel, light.decode(*color) * share);
                            }
                        }
                    }
                }
            }
        }
    }

    /// Letters that are turned, or another size than they were made for
    fn turned_glyphs(&mut self, glyphs: &Glyphs, place: Affine2) {
        let whole = self.part;
        for glyph in &glyphs.0 {
            let (min, size) = (glyph.at, glyph.mask.size());
            let corners = [
                min,
                min + vec2(size.x, 0.0),
                min + size,
                min + vec2(0.0, size.y),
            ];
            let corners = corners.map(|p| place.transform_point2(p));
            let least = corners.into_iter().reduce(Vec2::min).unwrap_or_default();
            let most = corners.into_iter().reduce(Vec2::max).unwrap_or_default();
            self.part = IRect::around(least, most).intersect(&whole);
            if self.part.is_empty() {
                continue;
            }
            let color = crate::shape::multiplied(glyph.color);
            let light = self.light;
            let shrinks = 1.0 / place.matrix2.determinant().abs().sqrt().max(1e-3);
            let mask = &*glyph.mask;
            let corrected = crate::shape::corrected(glyph.color, glyph.contrast);
            let share = |a: u32| f32::from(corrected[a.min(255) as usize]) / 255.0;
            let at = |p: Vec2| -> Vec4 {
                let (x, y) = (p.x.floor() as i32, p.y.floor() as i32);
                if x < 0 || y < 0 || x >= size.x as i32 || y >= size.y as i32 {
                    return Vec4::ZERO;
                }
                match mask {
                    Mask::Alpha { width, alpha } => {
                        let index = y as usize * *width as usize + x as usize;
                        color * share(alpha.get(index).copied().unwrap_or(0).into())
                    }
                    Mask::Thirds { width, parts, .. } => {
                        // What is turned has no strips.
                        let index = (y as usize * *width as usize + x as usize) * 3;
                        let all = parts.get(index..index + 3).unwrap_or_default();
                        let sum: u32 = all.iter().map(|part| u32::from(*part)).sum();
                        color * share(sum / 3)
                    }
                    Mask::Color(image) => image
                        .get(x, y)
                        .map_or(Vec4::ZERO, |p| light.decode(p) * glyph.color.w),
                }
            };
            let smooth = |p: Vec2| {
                let p = p - 0.5;
                let part = p - p.floor();
                let p = p.floor() + 0.5;
                let top = at(p).lerp(at(p + Vec2::X), part.x);
                let bottom = at(p + Vec2::Y).lerp(at(p + Vec2::ONE), part.x);
                top.lerp(bottom, part.y)
            };
            // If several pixels of a letter become one, all of them count.
            let count = (shrinks.ceil() as i32).clamp(1, 6);
            let sample = |p: Vec2| {
                let p = p - min;
                if count == 1 {
                    return smooth(p);
                }
                let mut sum = Vec4::ZERO;
                for i in 0..count * count {
                    let offset = vec2((i % count) as f32, (i / count) as f32) + 0.5;
                    sum += smooth(p + (offset / count as f32 - 0.5) * shrinks);
                }
                sum / (count * count) as f32
            };
            self.each(sample, false);
        }
        self.part = whole;
    }
}
