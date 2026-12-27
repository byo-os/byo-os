//! A picture that is being changed, and what it was before.
//!
//! What is being drawn right now is already in the picture. Until `commit`, all of it can be taken back with
//! `revert`, such as for a shape that is still being dragged. Only the squares that change are kept.

use std::collections::BTreeMap;

use crate::pixels::{Area, Color, Image};

/// How large the squares are
const TILE: i32 = 64;

/// How much of the past is kept
const MOST_STEPS: usize = 200;
const MOST_BYTES: usize = 384 << 20;

/// What has to be swapped with what is in the picture to get back, or forward again
enum Change {
    /// By number, row by row
    Tiles(Vec<(usize, Vec<Color>)>),
    Whole(Image),
}

impl Change {
    fn bytes(&self) -> usize {
        let pixels = match self {
            Self::Tiles(tiles) => tiles.iter().map(|(_, pixels)| pixels.len()).sum(),
            Self::Whole(image) => image.pixels.len(),
        };
        pixels * size_of::<Color>()
    }
}

struct Step {
    change: Change,
    /// Which state the picture is in afterwards
    state: u64,
}

pub struct Sheet {
    image: Image,
    past: Vec<Step>,
    future: Vec<Step>,
    /// What was in the squares that the current action has changed
    live: BTreeMap<usize, Vec<Color>>,
    /// Each state that the picture was in has a number of its own.
    state: u64,
    states: u64,
    /// The one that is in the file
    saved: Option<u64>,
    /// What looks different since someone has asked
    dirty: Area,
}

impl Sheet {
    /// `is_saved` says whether it is just like that in a file.
    pub fn new(image: Image, is_saved: bool) -> Self {
        Self {
            dirty: image.area(),
            image,
            past: Vec::new(),
            future: Vec::new(),
            live: BTreeMap::new(),
            state: 0,
            states: 0,
            saved: is_saved.then_some(0),
        }
    }

    pub fn image(&self) -> &Image {
        &self.image
    }

    pub fn area(&self) -> Area {
        self.image.area()
    }

    /// What looks different since the last time
    pub fn take_dirty(&mut self) -> Area {
        std::mem::take(&mut self.dirty).common(&self.image.area())
    }

    /// Whether there is something that isn't in the file. A new picture without anything in it has nothing to lose.
    pub fn is_changed(&self) -> bool {
        self.saved != Some(self.state) || self.is_live()
    }

    pub fn state(&self) -> u64 {
        self.state
    }

    /// It is in the file as it was in this state.
    pub fn set_saved(&mut self, state: u64) {
        self.saved = Some(state);
    }

    /// The file has something else now.
    pub fn set_unsaved(&mut self) {
        self.saved = None;
    }

    pub fn can_undo(&self) -> bool {
        !self.past.is_empty() || self.is_live()
    }

    pub fn can_redo(&self) -> bool {
        !self.future.is_empty() && !self.is_live()
    }

    /// Whether something was drawn that isn't a step yet
    pub fn is_live(&self) -> bool {
        !self.live.is_empty()
    }

    fn columns(&self) -> i32 {
        self.image.width.div_ceil(TILE as u32) as i32
    }

    fn tile(&self, number: usize) -> Area {
        let (x, y) = (
            number as i32 % self.columns(),
            number as i32 / self.columns(),
        );
        Area::sized(x * TILE, y * TILE, TILE, TILE).common(&self.area())
    }

    /// Change the pixels in `area`. `new` gets the place of each and the color that it had before the current action,
    /// not what that has made of it since.
    pub fn paint(&mut self, area: Area, mut new: impl FnMut(i32, i32, Color) -> Color) {
        let area = area.common(&self.area());
        if area.is_empty() {
            return;
        }
        let width = self.image.width as usize;
        for row in area.top / TILE..=(area.bottom - 1) / TILE {
            for column in area.left / TILE..=(area.right - 1) / TILE {
                let number = (row * self.columns() + column) as usize;
                let tile = self.tile(number);
                let image = &self.image;
                let before = || copy(image, tile);
                let old = self.live.entry(number).or_insert_with(before);
                let part = tile.common(&area);
                for y in part.top..part.bottom {
                    let start = (y - tile.top) * tile.width() - tile.left;
                    let line = y as usize * width;
                    for x in part.left..part.right {
                        self.image.pixels[line + x as usize] = new(x, y, old[(start + x) as usize]);
                    }
                }
            }
        }
        self.dirty = self.dirty.with(&area);
    }

    /// The color that a pixel had before the current action
    #[cfg(test)]
    fn old(&self, x: i32, y: i32) -> Option<Color> {
        if !self.area().has(x, y) {
            return None;
        }
        let number = (y / TILE * self.columns() + x / TILE) as usize;
        let tile = self.tile(number);
        let at = |old: &Vec<Color>| old[((y - tile.top) * tile.width() + x - tile.left) as usize];
        self.live
            .get(&number)
            .map(at)
            .or_else(|| self.image.get(x, y))
    }

    /// Take back what the current action has done so far.
    pub fn revert(&mut self) {
        for (number, old) in std::mem::take(&mut self.live) {
            let tile = self.tile(number);
            put(&mut self.image, tile, &old);
            self.dirty = self.dirty.with(&tile);
        }
    }

    /// The current action is finished. Returns whether anything is different.
    pub fn commit(&mut self) -> bool {
        let live = std::mem::take(&mut self.live);
        let mut tiles = Vec::new();
        for (number, old) in live {
            if copy(&self.image, self.tile(number)) != old {
                tiles.push((number, old));
            }
        }
        if tiles.is_empty() {
            return false;
        }
        self.add(Change::Tiles(tiles));
        true
    }

    /// Another picture in place of this one, as one step
    pub fn replace(&mut self, image: Image) {
        self.revert();
        if image == self.image {
            return;
        }
        let old = std::mem::replace(&mut self.image, image);
        self.dirty = self.image.area();
        self.add(Change::Whole(old));
    }

    fn add(&mut self, change: Change) {
        self.past.push(Step {
            change,
            state: self.state,
        });
        self.future.clear();
        self.states += 1;
        self.state = self.states;
        let mut bytes: usize = self.past.iter().map(|step| step.change.bytes()).sum();
        let mut forgotten = 0;
        // The last one always stays.
        while forgotten + 1 < self.past.len()
            && (bytes > MOST_BYTES || self.past.len() - forgotten > MOST_STEPS)
        {
            bytes -= self.past[forgotten].change.bytes();
            forgotten += 1;
        }
        self.past.drain(..forgotten);
    }

    /// Returns whether there was something to undo.
    pub fn undo(&mut self) -> bool {
        if self.is_live() {
            self.revert();
            return true;
        }
        let Some(step) = self.past.pop() else {
            return false;
        };
        let back = self.swap(step);
        self.future.push(back);
        true
    }

    pub fn redo(&mut self) -> bool {
        if self.is_live() {
            return false;
        }
        let Some(step) = self.future.pop() else {
            return false;
        };
        let back = self.swap(step);
        self.past.push(back);
        true
    }

    fn swap(&mut self, step: Step) -> Step {
        let change = match step.change {
            Change::Whole(image) => {
                let old = std::mem::replace(&mut self.image, image);
                self.dirty = self.image.area();
                Change::Whole(old)
            }
            Change::Tiles(tiles) => {
                let mut old = Vec::with_capacity(tiles.len());
                for (number, pixels) in tiles {
                    let tile = self.tile(number);
                    old.push((number, copy(&self.image, tile)));
                    put(&mut self.image, tile, &pixels);
                    self.dirty = self.dirty.with(&tile);
                }
                Change::Tiles(old)
            }
        };
        let state = std::mem::replace(&mut self.state, step.state);
        Step { change, state }
    }
}

fn copy(image: &Image, area: Area) -> Vec<Color> {
    let mut pixels = Vec::with_capacity(area.count());
    for y in area.top..area.bottom {
        let start = image.index(area.left, y);
        pixels.extend_from_slice(&image.pixels[start..start + area.width() as usize]);
    }
    pixels
}

fn put(image: &mut Image, area: Area, pixels: &[Color]) {
    let width = area.width() as usize;
    for (y, row) in (area.top..area.bottom).zip(pixels.chunks_exact(width)) {
        let start = image.index(area.left, y);
        image.pixels[start..start + width].copy_from_slice(row);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pixels::{BLACK, WHITE};

    const RED: Color = [255, 0, 0, 255];

    fn sheet() -> Sheet {
        let mut sheet = Sheet::new(Image::new(150, 70, WHITE), true);
        assert_eq!(sheet.take_dirty(), Area::new(0, 0, 150, 70));
        sheet
    }

    #[test]
    fn an_action() {
        let mut sheet = sheet();
        let area = Area::new(60, 60, 70, 100);
        sheet.paint(area, |_, _, _| BLACK);
        assert_eq!(sheet.take_dirty(), Area::new(60, 60, 70, 70));
        assert_eq!(sheet.take_dirty(), Area::default());
        assert_eq!(sheet.image().get(63, 65), Some(BLACK));
        assert_eq!(sheet.old(63, 65), Some(WHITE));
        assert_eq!(sheet.old(149, 69), Some(WHITE));
        assert_eq!(sheet.old(150, 69), None);
        // It always starts from what was there before.
        sheet.paint(area, |_, _, old| if old == WHITE { RED } else { BLACK });
        assert_eq!(sheet.image().get(69, 69), Some(RED));
        assert!(sheet.is_changed() && sheet.can_undo());
        sheet.revert();
        assert_eq!(sheet.image(), &Image::new(150, 70, WHITE));
        assert!(!sheet.is_changed() && !sheet.can_undo());
    }

    #[test]
    fn undoing() {
        let mut sheet = sheet();
        sheet.paint(Area::new(0, 0, 1, 1), |_, _, _| BLACK);
        assert!(sheet.commit());
        sheet.paint(Area::new(140, 0, 141, 1), |_, _, _| RED);
        assert!(sheet.commit());
        // Nothing is different after this one.
        sheet.paint(Area::new(140, 0, 141, 1), |_, _, old| old);
        assert!(!sheet.commit());
        sheet.set_saved(sheet.state());
        assert!(!sheet.is_changed());
        assert!(sheet.undo());
        assert!(sheet.is_changed());
        assert_eq!(sheet.image().get(140, 0), Some(WHITE));
        assert_eq!(sheet.image().get(0, 0), Some(BLACK));
        assert!(sheet.redo() && !sheet.redo());
        assert_eq!(sheet.image().get(140, 0), Some(RED));
        assert!(!sheet.is_changed());
        assert!(sheet.undo() && sheet.undo() && !sheet.undo());
        assert_eq!(sheet.image(), &Image::new(150, 70, WHITE));
        // Something new ends what could be done again.
        sheet.paint(Area::new(0, 0, 1, 1), |_, _, _| RED);
        sheet.commit();
        assert!(!sheet.can_redo());
        // It is another picture than the one that was saved, though as many steps were made.
        sheet.paint(Area::new(1, 0, 2, 1), |_, _, _| RED);
        sheet.commit();
        assert!(sheet.is_changed());
    }

    #[test]
    fn another_size() {
        let mut sheet = sheet();
        sheet.paint(Area::new(0, 0, 1, 1), |_, _, _| BLACK);
        sheet.commit();
        sheet.replace(Image::new(10, 10, RED));
        assert_eq!(sheet.area(), Area::new(0, 0, 10, 10));
        // The same again is no step.
        sheet.replace(Image::new(10, 10, RED));
        assert!(sheet.undo());
        assert_eq!(sheet.image().get(0, 0), Some(BLACK));
        assert!(sheet.undo() && !sheet.can_undo());
        assert!(sheet.redo() && sheet.redo());
        assert_eq!(sheet.image(), &Image::new(10, 10, RED));
    }

    #[test]
    fn it_forgets() {
        let mut sheet = sheet();
        for i in 0..MOST_STEPS + 20 {
            sheet.paint(Area::new(0, 0, 1, 1), |_, _, _| [i as u8, 0, 0, 255]);
            sheet.commit();
        }
        assert_eq!(sheet.past.len(), MOST_STEPS);
    }
}
