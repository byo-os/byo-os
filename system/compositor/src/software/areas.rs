//! Where photos, videos and gradients are in a picture with few colors, as their colors are mixed in another way than those of
//! everything else.
//!
//! A photo that stays as it is gets its dots one after the other, which looks best. What changes all the time, such as a video,
//! has noise that is always the same, or it would flicker.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bevy::math::{IVec2, Mat2, Vec2};
use byo_raster::{
    Area, Dither, IRect, Item, Look, Paper, Photo, Pixmap, Region, Screen, is_photo, still_dotted,
};

/// What has changed twice within this time is a video, or something that moves.
const MOVING: Duration = Duration::from_millis(400);
/// How many groups can be in each other for photos in them to be found
const MOST_DEPTH: usize = 8;

/// What is known about pictures, and where they were in the last frame
#[derive(Default)]
pub struct Areas {
    known: HashMap<(u64, u32), Known>,
    last: Vec<Area>,
    /// Those of the frame before
    before: Vec<Area>,
    /// When something that has changed is a photo, if it stays as it is until then
    pub later: Option<Instant>,
}

struct Known {
    image: Arc<Pixmap>,
    is_photo: bool,
    look: (Mat2, Vec2, Vec2),
    at: Vec2,
    /// When it has changed last, if it has
    changed: Option<Instant>,
    photo: Option<Arc<Photo>>,
}

/// An item, how far it is moved by the groups around it, and where these cut it off
struct Found<'a> {
    item: &'a Item,
    by: IVec2,
    clip: IRect,
}

impl Areas {
    /// The colors of the screen are others.
    pub fn forget(&mut self) {
        self.known.values_mut().for_each(|k| k.photo = None);
    }

    /// Find them in what was drawn from the back to the front. `inside` is what is in a group. Returns where colors are
    /// mixed in another way than before.
    pub fn find<'a>(
        &mut self,
        items: &'a [Item],
        inside: &dyn Fn(u64) -> Option<&'a [Item]>,
        screen: IRect,
        paper: &Paper,
        now: Instant,
    ) -> Region {
        let mut all = Vec::new();
        flatten(items, inside, IVec2::ZERO, screen, 0, &mut all);
        self.later = None;
        let mut areas: Vec<Area> = Vec::new();
        let mut seen = Vec::new();
        let mut scrolled = Vec::new();
        for Found { item, by, clip } in all {
            let rect = item.bounds().shifted(by).intersect(&clip);
            if rect.is_empty() {
                continue;
            }
            // The dots of all that one sees in a list move with it, also those of what is behind its rows, or there would be seams.
            let by_scroll = item.by();
            if let Some(list) = item.scrolled {
                let list = (list.part.shifted(by).intersect(&clip), list.by);
                if !scrolled.contains(&list) {
                    scrolled.push(list);
                    areas.push(Area {
                        rect: list.0,
                        dither: Dither::Even,
                        by: list.1,
                        photo: None,
                    });
                }
            }
            let area = |dither: Dither, photo: Option<Arc<Photo>>| Area {
                rect,
                dither,
                by: by_scroll,
                photo,
            };
            match &item.look {
                Look::Picture(picture) => {
                    seen.push(item.key);
                    let image = &picture.image;
                    let pace = (picture.from.1 - picture.from.0, picture.to.1 - picture.to.0);
                    let look = (item.place.matrix2, pace.0, pace.1);
                    let at = item.place.translation + by.as_vec2();
                    let known = self.known.entry(item.key).or_insert_with(|| Known {
                        image: image.clone(),
                        is_photo: is_photo(image),
                        look,
                        at,
                        changed: None,
                        photo: None,
                    });
                    let is_same = Arc::ptr_eq(&known.image, image) && known.look == look;
                    if !is_same {
                        if !Arc::ptr_eq(&known.image, image) {
                            known.is_photo = is_photo(image);
                        }
                        (known.image, known.look) = (image.clone(), look);
                        (known.changed, known.photo) = (Some(now), None);
                    } else if known.at != at {
                        let way = at - known.at;
                        let is_whole = (way - way.round()).abs().max_element() < 1e-3;
                        let moved = known.photo.take().filter(|_| is_whole);
                        known.photo = moved.map(|p| Arc::new(p.shifted(way.round().as_ivec2())));
                        if !is_whole {
                            known.changed = Some(now);
                        }
                    }
                    known.at = at;
                    if !known.is_photo {
                        continue;
                    }
                    let still = known.changed.map(|changed| changed + MOVING);
                    match still.filter(|still| *still > now) {
                        Some(still) => {
                            let later = self.later.map_or(still, |later| later.min(still));
                            self.later = Some(later);
                        }
                        None => {
                            if known.photo.is_none() {
                                known.photo = Photo::of(paper, item, by).map(Arc::new);
                            }
                        }
                    }
                    areas.push(area(Dither::Noise, known.photo.clone()));
                }
                // With few colors, a pattern looks better in something that small.
                // The light on bubbles, and what is seen through them, are gradients, too.
                look if is_slow(look) && paper.screen() == Screen::Indexed => {
                    areas.push(area(Dither::Noise, None));
                }
                _ => {
                    for cover in item.covers() {
                        let rect = cover.shifted(by).intersect(&clip);
                        let is_other = |a: &Area| {
                            (a.dither, a.by) != (Dither::Even, by_scroll) || a.photo.is_some()
                        };
                        if areas.iter().any(|a| a.rect.touches(&rect) && is_other(a)) {
                            areas.retain(|a| !rect.contains(&a.rect));
                            areas.push(Area {
                                rect,
                                dither: Dither::Even,
                                by: by_scroll,
                                photo: None,
                            });
                        }
                    }
                }
            }
        }
        self.known.retain(|key, _| seen.contains(key));
        let is_in = |area: &Area, all: &[Area]| {
            let same = |a: &Option<Arc<Photo>>, b: &Option<Arc<Photo>>| match (a, b) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            };
            all.iter().any(|o| {
                (o.rect, o.dither, o.by) == (area.rect, area.dither, area.by)
                    && same(&o.photo, &area.photo)
            })
        };
        let mut other = Region::default();
        let gone = self.last.iter().filter(|a| !is_in(a, &areas));
        let new = areas.iter().filter(|a| !is_in(a, &self.last));
        gone.chain(new).for_each(|area| other.add(area.rect));
        self.before = std::mem::replace(&mut self.last, areas);
        other
    }

    /// The part of something that has moved in which the dots have moved with it, too
    pub fn moved(&self, to: &Region, by: IVec2) -> Region {
        still_dotted(&self.before, &self.last, to, by)
    }

    pub fn all(&self) -> &[Area] {
        &self.last
    }
}

/// Whether colors change so slowly from one pixel to the next that one would see steps
fn is_slow(look: &Look) -> bool {
    match look {
        Look::Gradient(_)
        | Look::Shadow(_)
        | Look::Relief(_)
        | Look::Splash(_)
        | Look::Matter(_) => true,
        Look::Group(group) => group.backdrop.is_some(),
        _ => false,
    }
}

fn flatten<'a>(
    items: &'a [Item],
    inside: &dyn Fn(u64) -> Option<&'a [Item]>,
    by: IVec2,
    clip: IRect,
    depth: usize,
    all: &mut Vec<Found<'a>>,
) {
    for item in items {
        let content = match &item.look {
            Look::Group(group) if group.tilt.is_none() => group.content,
            _ => None,
        };
        let inner = content.and_then(|(id, at, _)| Some((inside(id)?, at)));
        let Some((inner, at)) = inner.filter(|_| depth < MOST_DEPTH) else {
            all.push(Found { item, by, clip });
            continue;
        };
        // What is in it is on top of its glass.
        let is_glass = is_slow(&item.look);
        if is_glass {
            all.push(Found { item, by, clip });
        }
        let at = at + item.place.translation;
        let is_whole = (at - at.round()).abs().max_element() < 1e-3;
        if is_whole && item.place.matrix2.abs_diff_eq(Mat2::IDENTITY, 1e-5) {
            let clip = item.bounds().shifted(by).intersect(&clip);
            flatten(
                inner,
                inside,
                by + at.round().as_ivec2(),
                clip,
                depth + 1,
                all,
            );
        } else if !is_glass {
            all.push(Found { item, by, clip });
        }
    }
}
