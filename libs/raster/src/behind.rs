//! Which part of what is behind glass has to be blurred.
//!
//! A picture of what is behind glass can be for many panes, such as all buttons of a toolbar, so most of it is where there
//! are none. Blurring takes long, and everything that it uses has to be drawn, so only what the panes show of it is made.

use crate::group::Group;
use crate::item::{Item, Look};
use crate::pixmap::Pixmap;
use crate::region::{IRect, Region};
use crate::soften::{blur_step, blur_with};

/// With more parts, their edges would be more work than what is between them.
const MOST_PARTS: usize = 8;

/// What a [`Capture`](crate::Capture) is used for
#[derive(Debug, Default)]
pub(crate) struct Behind {
    /// What panes show of it
    pub shown: Region,
    /// Which pixels that is made of
    pub used: Region,
}

fn grown(rect: &IRect, by: i32) -> IRect {
    match rect.is_empty() {
        true => IRect::EMPTY,
        false => IRect::new(rect.x0 - by, rect.y0 - by, rect.x1 + by, rect.y1 + by),
    }
}

/// How far a blurred pixel sees
fn reach(blur: f32) -> i32 {
    (3.0 * blur).ceil() as i32 + 5 * blur_step(blur) as i32
}

impl Group {
    /// How far outside of it something can be that one sees in it
    fn sees(&self) -> f32 {
        let Some(backdrop) = &self.backdrop else {
            return 0.0;
        };
        let scale = self.to_node.matrix2.x_axis.length().max(0.0001);
        let mirrors = backdrop.mirroring.as_ref();
        let mirrors = mirrors.map_or(0.0, |m| match m.bubble > 0.0 {
            true => m.reach.abs(),
            false => m.edge.abs() / scale,
        });
        backdrop.refraction.abs() + 50.0 * backdrop.ripple.abs() * self.unit + mirrors + 3.0
    }

    fn uses(&self, image: u64) -> bool {
        let backdrop = self.backdrop.as_ref();
        backdrop.is_some_and(|b| {
            b.image == image || b.mirroring.as_ref().is_some_and(|m| m.image == image)
        })
    }
}

/// For each item that is a capture, what it is used for
pub(crate) fn behind(items: &[Item]) -> Vec<(usize, Behind)> {
    let mut all = Vec::new();
    for (at, item) in items.iter().enumerate() {
        let Look::Capture(capture) = &item.look else {
            continue;
        };
        let bounds = item.bounds();
        let mut new = Behind::default();
        for pane in &items[at + 1..] {
            if let Look::Group(group) = &pane.look
                && capture.to.iter().any(|(id, _)| group.uses(*id))
            {
                let part = grown(&pane.bounds(), group.sees().ceil() as i32);
                new.shown.add(part.intersect(&bounds));
            }
        }
        new.shown.simplify(MOST_PARTS);
        // `blur_parts` makes whole pixels of a smaller picture, and one more around them.
        let read = |blur: f32| reach(blur) + 2 * blur_step(blur) as i32;
        let far = capture.to.iter().map(|(_, blur)| read(*blur)).max();
        for part in new.shown.rects() {
            new.used
                .add(grown(part, far.unwrap_or(0)).intersect(&bounds));
        }
        all.push((at, new));
    }
    all
}

/// The pixels that decide what one sees in a pane of glass
pub(crate) fn seen_in(pane: &Item, items: &[Item]) -> Option<IRect> {
    let Look::Group(group) = &pane.look else {
        return None;
    };
    group.backdrop.as_ref()?;
    let captures = items.iter().filter_map(|item| match &item.look {
        Look::Capture(c) if c.to.iter().any(|(id, _)| group.uses(*id)) => Some(c),
        _ => None,
    });
    let far = captures.flat_map(|c| c.to.iter().map(|(_, blur)| reach(*blur)));
    let far = group.sees().ceil() as i32 + far.max().unwrap_or(0);
    Some(grown(&pane.bounds(), far))
}

/// Like [`blur`], but there is only something in `shown`.
pub(crate) fn blur_parts(
    from: &Pixmap,
    part: IRect,
    sigma: f32,
    shown: &Region,
    threads: usize,
) -> Pixmap {
    let step = blur_step(sigma) as i32;
    let size = glam::UVec2::new(
        (part.width() as u32).div_ceil(step as u32),
        (part.height() as u32).div_ceil(step as u32),
    );
    let whole = IRect::new(0, 0, size.x as i32, size.y as i32);
    // In pixels of the result
    let small = |rect: &IRect| {
        let (x0, y0) = (rect.x0 - part.x0, rect.y0 - part.y0);
        let (x1, y1) = (rect.x1 - part.x0, rect.y1 - part.y0);
        let up = |v: i32| (v + step - 1).div_euclid(step);
        IRect::new(x0.div_euclid(step), y0.div_euclid(step), up(x1), up(y1)).intersect(&whole)
    };
    let mut to = Pixmap::new(size);
    for shown in shown.rects() {
        // One more, as colors between two pixels are mixed.
        let shown = grown(&small(shown), 1).intersect(&whole);
        let used = grown(&shown, reach(sigma).div_euclid(step)).intersect(&whole);
        let big = IRect::new(
            part.x0 + used.x0 * step,
            part.y0 + used.y0 * step,
            (part.x0 + used.x1 * step).min(part.x1),
            (part.y0 + used.y1 * step).min(part.y1),
        );
        let new = blur_with(from, big, sigma, true, threads);
        for y in shown.y0..shown.y1 {
            let row = new.row((y - used.y0) as u32);
            let (start, end) = ((shown.x0 - used.x0) as usize, (shown.x1 - used.x0) as usize);
            to.row_mut(y as u32)[shown.x0 as usize..shown.x1 as usize]
                .copy_from_slice(&row[start..end]);
        }
    }
    to
}
