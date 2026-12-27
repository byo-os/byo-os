//! What the tools do to a picture when someone presses, drags and lets go. This knows nothing about windows.

use crate::brush::{Freehand, Way};
use crate::pixels::{Area, CLEAR, Color, Image, MOST_SIDE, can_be, mix};
use crate::raster::{flood, is_like};
use crate::screen::Line;
use crate::select::{Look, Selection, Turn};
use crate::shapes::{self, Kind, Shape};
use crate::sheet::Sheet;
use crate::tools::{Tool, Tools};

/// How large a box for text is if someone only clicks
const BOX: i32 = 240;
/// Boxes that are smaller weren't meant to be boxes.
const LEAST: i32 = 8;
/// How small something can get when it is dragged at its edges
const SMALLEST: i32 = 1;

/// Keys that are held, and so on
#[derive(Debug, Clone, Copy, Default)]
pub struct Held {
    pub is_right: bool,
    /// Straight lines, squares and circles
    pub shift: bool,
    /// Drag a copy.
    pub copies: bool,
    /// How far away something still is the same place, in pixels of the picture
    pub near: f64,
}

/// A box with text that isn't a part of the picture yet
#[derive(Debug, Clone, PartialEq)]
pub struct Writing {
    pub area: Area,
    pub text: String,
}

#[derive(Default)]
enum Action {
    #[default]
    Nothing,
    Freehand(Box<Freehand>),
    /// Where it began, and the way since then
    Selecting((i32, i32), Vec<(f64, f64)>),
    /// Where it was grabbed, and where the selection was then
    Moving((i32, i32), Area),
    /// The same for one of its corners or edges
    Sizing(Area),
    /// For text
    Boxing((i32, i32), (i32, i32)),
    /// The last point of `shape` follows the pointer.
    Shaping,
}

pub struct Board {
    pub sheet: Sheet,
    /// One sees through where nothing is, instead of the second color.
    pub is_clear: bool,
    pub selection: Option<Selection>,
    pub writing: Option<Writing>,
    action: Action,
    /// One that isn't finished
    shape: Option<Shape>,
}

fn whole(point: (f64, f64)) -> (i32, i32) {
    let whole = |n: f64| n.floor().clamp(-1e6, 1e6) as i32;
    (whole(point.0), whole(point.1))
}

/// How to show what is selected
fn look(tools: &Tools) -> Look {
    Look {
        without: tools.leaves_out.then_some(tools.colors[1]),
        is_smooth: tools.is_smooth,
    }
}

impl Board {
    pub fn new(image: Image, is_saved: bool) -> Self {
        Self {
            is_clear: !image.is_opaque(),
            sheet: Sheet::new(image, is_saved),
            selection: None,
            writing: None,
            action: Action::Nothing,
            shape: None,
        }
    }

    /// What there is where something is taken away. `None` is nothing at all.
    pub fn behind(&self, tools: &Tools) -> Option<Color> {
        (!self.is_clear).then_some(tools.colors[1])
    }

    pub fn is_spraying(&self) -> bool {
        matches!(&self.action, Action::Freehand(hand) if hand.is_airbrush())
    }

    /// Whether the pointer is doing something
    pub fn is_busy(&self) -> bool {
        !matches!(self.action, Action::Nothing)
    }

    /// Whether there is a shape that needs more points
    pub fn has_shape(&self) -> bool {
        self.shape.is_some()
    }

    /// What is around the part that is or gets selected
    pub fn lines(&self, is_freeform: bool) -> Vec<Line> {
        let line = match &self.action {
            Action::Selecting(_, way) if is_freeform => Some(Line::Through(way.clone())),
            Action::Selecting(from, way) => way.last().map(|to| {
                let area = Area::between(*from, whole(*to));
                Line::Around(area.common(&self.sheet.area()))
            }),
            Action::Boxing(from, to) => {
                let area = Area::between(*from, *to);
                Some(Line::Around(area.common(&self.sheet.area())))
            }
            _ => self.selection.as_ref().map(|selection| {
                let area = selection.area;
                let place = |(x, y): &(f64, f64)| {
                    (
                        f64::from(area.left) + x * f64::from(area.width()),
                        f64::from(area.top) + y * f64::from(area.height()),
                    )
                };
                match &selection.outline {
                    Some(points) => Line::Through(points.iter().map(place).collect()),
                    None => Line::Around(area),
                }
            }),
        };
        line.into_iter().collect()
    }

    /// How large what is being drawn or selected is
    pub fn measure(&self) -> Option<(i32, i32)> {
        let area = match (&self.action, &self.shape, &self.selection) {
            (Action::Selecting(from, way), ..) => {
                Area::between(*from, whole(*way.last()?)).common(&self.sheet.area())
            }
            (Action::Boxing(from, to), ..) => Area::between(*from, *to),
            (_, Some(shape), _) if shape.points.len() == 2 => shape.area(),
            (_, None, Some(selection)) => selection.area,
            _ => return None,
        };
        Some((area.width(), area.height()))
    }

    // The pointer

    /// Something is pressed. Returns whether the tools are different after that.
    pub fn down(&mut self, tools: &mut Tools, point: (f64, f64), held: Held) -> bool {
        // Another button while one is held stops it.
        if self.is_busy() {
            self.cancel(tools);
            return false;
        }
        let at = whole(point);
        if self.writing.is_some() {
            // This only ends what was written.
            self.settle_text(tools);
            return false;
        }
        let color = tools.colors[usize::from(held.is_right)];
        let hand = |sheet: &Sheet, way: Way| {
            Box::new(Freehand::new(
                sheet,
                way,
                tools.size(),
                tools.is_smooth,
                point,
            ))
        };
        let way = match tools.tool {
            Tool::Pencil => Some(Way::Pencil(color)),
            Tool::Brush => Some(Way::Brush(tools.brush, color)),
            Tool::Airbrush => Some(Way::Airbrush(color)),
            Tool::Eraser if held.is_right => {
                Some(Way::Replace(tools.colors[0], self.behind(tools)))
            }
            Tool::Eraser => Some(Way::Erase(self.behind(tools))),
            _ => None,
        };
        if let Some(way) = way {
            let mut hand = hand(&self.sheet, way);
            hand.draw(&mut self.sheet, point);
            self.action = Action::Freehand(hand);
            return false;
        }
        match tools.tool {
            Tool::Lasso | Tool::Select => self.press_selection(tools, point, held),
            Tool::Bucket => {
                let there = self.sheet.image().get(at.0, at.1);
                if there.is_some_and(|there| !is_like(there, color, 0)) {
                    let cover = flood(&self.sheet, at, tools.tolerance);
                    cover.paint(&mut self.sheet, color);
                    self.sheet.commit();
                }
            }
            Tool::Picker => {
                let Some(there) = self.sheet.image().get(at.0, at.1) else {
                    return false;
                };
                // Nothing isn't a color.
                if there[3] != 0 {
                    let [r, g, b, _] = there;
                    tools.colors[usize::from(held.is_right)] = [r, g, b, 255];
                }
                tools.tool = tools.previous;
                return true;
            }
            Tool::Text if !held.is_right => self.action = Action::Boxing(at, at),
            tool => {
                if let Some(kind) = tool.shape() {
                    self.press_shape(tools, kind, at, held);
                }
            }
        }
        false
    }

    fn press_selection(&mut self, tools: &Tools, point: (f64, f64), held: Held) {
        let at = whole(point);
        if held.is_right {
            return;
        }
        let look = look(tools);
        if let Some(selection) = self.selection.as_mut().filter(|s| s.has(at.0, at.1)) {
            if held.copies {
                selection.stamp(&mut self.sheet, look);
            }
            self.action = Action::Moving(at, selection.area);
            return;
        }
        self.deselect();
        self.action = Action::Selecting(at, vec![point]);
    }

    fn press_shape(&mut self, tools: &Tools, kind: Kind, at: (i32, i32), held: Held) {
        match &mut self.shape {
            Some(shape) => shape.points.push(at),
            None => {
                let [first, second] = tools.colors;
                let (outline, inside) = match held.is_right {
                    true => (second, first),
                    false => (first, second),
                };
                self.shape = Some(Shape {
                    kind,
                    points: vec![at, at],
                    is_done: false,
                    width: tools.size(),
                    fill: tools.fill,
                    outline,
                    inside,
                    is_smooth: tools.is_smooth,
                });
            }
        }
        self.action = Action::Shaping;
        self.draw_shape();
    }

    fn draw_shape(&mut self) {
        if let Some(shape) = &self.shape {
            shape.draw(&mut self.sheet);
        }
    }

    /// The pointer moves while something is held.
    pub fn drag(&mut self, tools: &Tools, point: (f64, f64), held: Held) {
        let at = whole(point);
        let behind = self.behind(tools);
        match &mut self.action {
            Action::Nothing | Action::Sizing(_) => {}
            Action::Freehand(hand) => hand.draw(&mut self.sheet, point),
            Action::Selecting(from, way) => {
                let at = match held.shift && tools.tool == Tool::Select {
                    true => {
                        let (x, y) = shapes::straight(Kind::Rectangle, *from, at);
                        (f64::from(x) + 0.5, f64::from(y) + 0.5)
                    }
                    false => point,
                };
                match tools.tool {
                    Tool::Lasso => way.push(at),
                    _ => *way = vec![way[0], at],
                }
            }
            Action::Moving(from, area) => {
                let area = area.moved(at.0 - from.0, at.1 - from.1);
                if let Some(selection) = &mut self.selection
                    && selection.area != area
                {
                    selection.place(area, &mut self.sheet, behind, look(tools));
                }
            }
            Action::Boxing(_, to) => *to = at,
            Action::Shaping => {
                let Some(shape) = &mut self.shape else {
                    return;
                };
                let last = shape.points.len() - 1;
                // Points that a curve bends toward can be anywhere.
                let is_bend = shape.kind == Kind::Curve && last > 1;
                let to = match held.shift && !is_bend {
                    true => shapes::straight(shape.kind, shape.points[last - 1], at),
                    false => at,
                };
                if shape.points[last] != to {
                    shape.points[last] = to;
                    self.draw_shape();
                }
            }
        }
    }

    /// Everything is let go.
    pub fn up(&mut self, tools: &Tools, held: Held) {
        match std::mem::take(&mut self.action) {
            Action::Nothing | Action::Moving(..) | Action::Sizing(_) => {}
            Action::Freehand(_) => {
                self.sheet.commit();
            }
            Action::Selecting(from, way) => {
                let last = way.last().copied().unwrap_or_default();
                self.selection = match tools.tool {
                    Tool::Lasso if way.len() > 2 => Selection::lasso(&way, &self.sheet),
                    Tool::Select if whole(last) != from => {
                        Selection::rectangle(Area::between(from, whole(last)), &self.sheet)
                    }
                    // Only a click
                    _ => None,
                };
            }
            Action::Boxing(from, to) => {
                let mut area = Area::between(from, to);
                if area.width() < LEAST {
                    area = Area::sized(from.0, from.1, BOX, 1);
                }
                let area = area.common(&self.sheet.area());
                if !area.is_empty() {
                    let text = String::new();
                    self.writing = Some(Writing { area, text });
                }
            }
            Action::Shaping => self.release_shape(tools, held),
        }
    }

    fn release_shape(&mut self, tools: &Tools, held: Held) {
        let Some(shape) = &mut self.shape else {
            return;
        };
        let count = shape.points.len();
        let (first, last) = (shape.points[0], shape.points[count - 1]);
        let far = f64::from(first.0 - last.0).hypot(f64::from(first.1 - last.1));
        match shape.kind {
            // A click isn't a line yet.
            Kind::Curve | Kind::Polygon if count == 2 && first == last => {
                self.cancel(tools);
            }
            Kind::Curve if count < 4 => {}
            Kind::Polygon if count > 3 && far <= held.near.max(1.0) => {
                shape.points.pop();
                self.complete();
            }
            Kind::Polygon => {}
            _ => self.complete(),
        }
    }

    /// A shape has all of its points.
    pub fn complete(&mut self) {
        let Some(shape) = &mut self.shape else {
            return;
        };
        if shape.kind == Kind::Polygon {
            // The second click of two is at the same place.
            shape.points.dedup();
            shape.is_done = shape.points.len() > 2;
        }
        self.draw_shape();
        self.sheet.commit();
        self.shape = None;
        self.action = Action::Nothing;
    }

    /// Someone has clicked twice.
    pub fn double(&mut self) {
        if self
            .shape
            .as_ref()
            .is_some_and(|s| s.kind == Kind::Polygon && s.points.len() > 2)
        {
            self.complete();
        }
    }

    /// More drops while the airbrush is held
    pub fn spray(&mut self) {
        if let Action::Freehand(hand) = &mut self.action
            && hand.is_airbrush()
        {
            hand.spray(&mut self.sheet);
        }
    }

    /// Take back what is being done. Returns whether there was something.
    pub fn cancel(&mut self, tools: &Tools) -> bool {
        let action = std::mem::take(&mut self.action);
        if let Action::Moving(_, area) | Action::Sizing(area) = action {
            // It goes back to where it was, but still floats if it did.
            let behind = self.behind(tools);
            if let Some(selection) = &mut self.selection
                && selection.is_floating()
            {
                selection.place(area, &mut self.sheet, behind, look(tools));
            }
            return true;
        }
        let had_shape = self.shape.take().is_some();
        if had_shape || matches!(action, Action::Freehand(_)) {
            self.sheet.revert();
        }
        had_shape || !matches!(action, Action::Nothing)
    }

    /// The Escape key. Returns whether it was for something.
    pub fn escape(&mut self, tools: &mut Tools) -> bool {
        if self.cancel(tools) {
            return true;
        }
        if self.writing.is_some() {
            self.settle_text(tools);
            return true;
        }
        let had_selection = self.selection.is_some();
        self.deselect();
        had_selection
    }

    // What is selected, and text

    /// What floats becomes a part of the picture.
    pub fn deselect(&mut self) {
        if self.selection.take().is_some_and(|s| s.is_floating()) {
            self.sheet.commit();
        }
    }

    /// So does text.
    fn settle_text(&mut self, tools: &mut Tools) {
        let Some(Writing { area, text }) = self.writing.take() else {
            return;
        };
        if text.trim().is_empty() {
            return;
        }
        // It can be longer than the box.
        let height = self.sheet.area().bottom - area.top;
        let size = (area.width() as u32, height.max(1) as u32);
        let Some(image) = tools.write(&text, size) else {
            return;
        };
        self.sheet.revert();
        let there = Area::sized(area.left, area.top, image.width as i32, image.height as i32);
        self.sheet.paint(there, |x, y, old| {
            let at = image.index(x - there.left, y - there.top);
            mix(old, image.pixels[at], 255)
        });
        self.sheet.commit();
    }

    /// Nothing is unfinished any more, such as before another tool or saving.
    pub fn finish(&mut self, tools: &mut Tools) {
        if matches!(self.action, Action::Freehand(_)) {
            self.sheet.commit();
        }
        self.action = Action::Nothing;
        self.complete();
        self.settle_text(tools);
        self.deselect();
    }

    /// Colors or options have changed.
    pub fn refresh(&mut self, tools: &Tools) {
        if let Some(selection) = self.selection.as_mut().filter(|s| s.is_floating()) {
            selection.refresh(&mut self.sheet, look(tools));
        }
    }

    pub fn select_all(&mut self, tools: &mut Tools) {
        self.finish(tools);
        self.selection = Selection::rectangle(self.sheet.area(), &self.sheet);
    }

    /// Returns whether there was something to delete.
    pub fn delete(&mut self, tools: &Tools) -> bool {
        self.cancel(tools);
        let behind = self.behind(tools);
        let Some(selection) = self.selection.take() else {
            return false;
        };
        selection.delete(&mut self.sheet, behind);
        true
    }

    /// What is selected as a picture, or all of it
    pub fn copy(&self) -> Image {
        match &self.selection {
            Some(selection) => selection.image(&self.sheet),
            None => self.sheet.image().clone(),
        }
    }

    /// Put a picture there, which floats at first. The canvas gets larger if it has to.
    pub fn paste(&mut self, image: Image, at: (i32, i32), tools: &mut Tools) {
        self.finish(tools);
        let old = self.sheet.area();
        let area = old.with(&image.area());
        if area != old && can_be(area.right as u32, area.bottom as u32) {
            self.set_canvas(area.right as u32, area.bottom as u32, tools);
        }
        // All of it should be there, if it fits.
        let (width, height) = (image.width as i32, image.height as i32);
        let at = (
            at.0.min(area.right - width).max(0),
            at.1.min(area.bottom - height).max(0),
        );
        let new = Selection::pasted(image, at, &mut self.sheet, look(tools));
        self.selection = Some(new);
    }

    /// Move what is selected with the arrow keys.
    pub fn nudge(&mut self, by: (i32, i32), tools: &Tools) -> bool {
        let behind = self.behind(tools);
        let Some(selection) = &mut self.selection else {
            return false;
        };
        let area = selection.area.moved(by.0, by.1);
        selection.place(area, &mut self.sheet, behind, look(tools));
        true
    }

    /// One of the eight handles is grabbed.
    pub fn grab(&mut self) {
        if let Some(selection) = &self.selection {
            self.action = Action::Sizing(selection.area);
        }
    }

    /// `side` says which edges move: -1 is left or top, 1 is right or bottom. `by` is how far, in pixels.
    pub fn pull(&mut self, side: (i32, i32), by: (f64, f64), keeps_shape: bool, tools: &Tools) {
        let Action::Sizing(start) = self.action else {
            return;
        };
        let behind = self.behind(tools);
        let Some(selection) = &mut self.selection else {
            return;
        };
        let area = pulled(start, side, by, keeps_shape);
        if area != selection.area {
            selection.place(area, &mut self.sheet, behind, look(tools));
        }
    }

    // All of the picture

    pub fn crop(&mut self, tools: &Tools) {
        self.cancel(tools);
        let Some(selection) = self.selection.take() else {
            return;
        };
        let image = selection.image(&self.sheet);
        let image = match self.behind(tools) {
            Some(color) => image.flat(color),
            None => image,
        };
        self.sheet.replace(image);
    }

    /// Only what is selected is turned, if something is.
    pub fn turn(&mut self, turn: Turn, tools: &mut Tools) {
        self.cancel(tools);
        let behind = self.behind(tools);
        if let Some(selection) = &mut self.selection {
            selection.turn(turn, &mut self.sheet, behind, look(tools));
            return;
        }
        self.finish(tools);
        self.sheet.replace(turn.of(self.sheet.image()));
    }

    pub fn invert(&mut self, tools: &mut Tools) {
        self.cancel(tools);
        let behind = self.behind(tools);
        if let Some(selection) = &mut self.selection {
            selection.invert(&mut self.sheet, behind, look(tools));
            return;
        }
        self.finish(tools);
        self.sheet.replace(self.sheet.image().clone().inverted());
    }

    pub fn resize(&mut self, width: u32, height: u32, tools: &mut Tools) {
        self.finish(tools);
        if can_be(width, height) {
            let image = self.sheet.image().resized(width, height, tools.is_smooth);
            self.sheet.replace(image);
        }
    }

    /// More or less space at the right and at the bottom
    pub fn set_canvas(&mut self, width: u32, height: u32, tools: &mut Tools) {
        self.finish(tools);
        if can_be(width, height) {
            let area = Area::new(0, 0, width as i32, height as i32);
            let around = self.behind(tools).unwrap_or(CLEAR);
            self.sheet.replace(self.sheet.image().part(area, around));
        }
    }

    pub fn set_clear(&mut self, is_clear: bool, tools: &mut Tools) {
        self.finish(tools);
        self.is_clear = is_clear;
        if !is_clear && !self.sheet.image().is_opaque() {
            let image = self.sheet.image().clone().flat(tools.colors[1]);
            self.sheet.replace(image);
        }
    }

    /// Returns whether there was something to undo.
    pub fn undo(&mut self, tools: &Tools) -> bool {
        if self.cancel(tools) || self.writing.take().is_some() {
            return true;
        }
        // What floats goes back to where it was.
        self.selection = None;
        let has_undone = self.sheet.undo();
        self.follow();
        has_undone
    }

    pub fn redo(&mut self, tools: &mut Tools) -> bool {
        if self.sheet.is_live() || self.writing.is_some() {
            return false;
        }
        self.finish(tools);
        let has_redone = self.sheet.redo();
        self.follow();
        has_redone
    }

    /// One may see through it again.
    fn follow(&mut self) {
        self.is_clear = self.is_clear || !self.sheet.image().is_opaque();
    }
}

/// An area after some of its edges were moved
fn pulled(start: Area, side: (i32, i32), by: (f64, f64), keeps_shape: bool) -> Area {
    let (width, height) = (f64::from(start.width()), f64::from(start.height()));
    let new = |old: f64, side: i32, by: f64| old + f64::from(side) * by;
    let (mut new_width, mut new_height) = (new(width, side.0, by.0), new(height, side.1, by.1));
    if keeps_shape && side.0 != 0 && side.1 != 0 {
        let factor = (new_width / width).max(new_height / height);
        (new_width, new_height) = (width * factor, height * factor);
    }
    let whole = |n: f64| (n.round() as i32).clamp(SMALLEST, MOST_SIDE as i32);
    let (width, height) = (whole(new_width), whole(new_height));
    let left = if side.0 < 0 {
        start.right - width
    } else {
        start.left
    };
    let top = if side.1 < 0 {
        start.bottom - height
    } else {
        start.top
    };
    Area::sized(left, top, width, height)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pixels::{BLACK, WHITE};
    use crate::shapes::Fill;

    const RED: Color = [255, 0, 0, 255];
    const NONE: Held = Held {
        is_right: false,
        shift: false,
        copies: false,
        near: 1.0,
    };

    fn board() -> (Board, Tools) {
        let mut tools = Tools::default();
        tools.colors = [BLACK, RED];
        (Board::new(Image::new(40, 30, WHITE), true), tools)
    }

    fn at(board: &Board, x: i32, y: i32) -> Color {
        board.sheet.image().get(x, y).unwrap()
    }

    /// Press, drag and let go.
    fn pull(board: &mut Board, tools: &mut Tools, points: &[(i32, i32)], held: Held) {
        let point = |i: usize| (f64::from(points[i].0) + 0.5, f64::from(points[i].1) + 0.5);
        board.down(tools, point(0), held);
        for i in 1..points.len() {
            board.drag(tools, point(i), held);
        }
        board.up(tools, held);
    }

    #[test]
    fn by_hand() {
        let (mut board, mut tools) = board();
        pull(&mut board, &mut tools, &[(1, 1), (5, 1)], NONE);
        assert_eq!((at(&board, 5, 1), at(&board, 6, 1)), (BLACK, WHITE));
        let right = Held {
            is_right: true,
            ..NONE
        };
        pull(&mut board, &mut tools, &[(1, 3), (1, 3)], right);
        assert_eq!(at(&board, 1, 3), RED);
        // The eraser leaves the second color, or nothing.
        tools.choose(Tool::Eraser);
        pull(&mut board, &mut tools, &[(4, 4), (4, 4)], NONE);
        assert_eq!(at(&board, 4, 4), RED);
        board.set_clear(true, &mut tools);
        pull(&mut board, &mut tools, &[(20, 20), (20, 20)], NONE);
        assert_eq!(at(&board, 20, 20), CLEAR);
        assert!(board.undo(&tools) && at(&board, 20, 20) == WHITE);
        // Another button in between takes it back.
        board.down(&mut tools, (20.0, 20.0), NONE);
        assert!(board.is_busy());
        board.down(&mut tools, (20.0, 20.0), right);
        assert!(!board.is_busy() && at(&board, 20, 20) == WHITE);
    }

    #[test]
    fn colors() {
        let (mut board, mut tools) = board();
        tools.choose(Tool::Bucket);
        pull(&mut board, &mut tools, &[(3, 3)], NONE);
        assert_eq!(at(&board, 39, 29), BLACK);
        tools.colors = [WHITE, WHITE];
        tools.choose(Tool::Picker);
        assert!(board.down(&mut tools, (2.0, 2.0), NONE));
        assert_eq!((tools.colors, tools.tool), ([BLACK, WHITE], Tool::Bucket));
    }

    #[test]
    fn shapes() {
        let (mut board, mut tools) = board();
        tools.choose(Tool::Rectangle);
        tools.fill = Fill::Both;
        let square = Held {
            shift: true,
            ..NONE
        };
        pull(&mut board, &mut tools, &[(2, 2), (3, 3), (10, 5)], square);
        assert_eq!((at(&board, 10, 10), at(&board, 5, 5)), (BLACK, RED));
        assert!(!board.sheet.is_live() && !board.has_shape());
        // Escape takes back what isn't finished.
        board.down(&mut tools, (20.0, 20.0), NONE);
        board.drag(&tools, (30.0, 25.0), NONE);
        assert_eq!(board.measure(), Some((11, 6)));
        assert!(board.escape(&mut tools) && !board.escape(&mut tools));
        assert_eq!(at(&board, 20, 20), WHITE);
    }

    #[test]
    fn curves_and_polygons() {
        let (mut board, mut tools) = board();
        tools.choose(Tool::Curve);
        pull(&mut board, &mut tools, &[(2, 25), (36, 25)], NONE);
        assert!(board.has_shape() && at(&board, 19, 25) == BLACK);
        pull(&mut board, &mut tools, &[(19, 2)], NONE);
        assert!(board.has_shape() && at(&board, 19, 25) == WHITE);
        pull(&mut board, &mut tools, &[(19, 2)], NONE);
        // Two bends at the same place
        assert!(!board.has_shape());
        assert!(board.undo(&tools) && !board.sheet.can_undo());

        tools.choose(Tool::Polygon);
        tools.fill = Fill::Inside;
        pull(&mut board, &mut tools, &[(2, 2), (30, 2)], NONE);
        pull(&mut board, &mut tools, &[(30, 25)], NONE);
        assert_eq!(at(&board, 25, 10), WHITE);
        pull(&mut board, &mut tools, &[(2, 3)], NONE);
        assert!(!board.has_shape() && at(&board, 25, 10) == BLACK);
        board.undo(&tools);
        // Or with two clicks
        pull(&mut board, &mut tools, &[(2, 2), (30, 2)], NONE);
        pull(&mut board, &mut tools, &[(30, 25)], NONE);
        pull(&mut board, &mut tools, &[(30, 25)], NONE);
        board.double();
        assert!(!board.has_shape() && at(&board, 25, 10) == BLACK);
        // A click alone is nothing.
        pull(&mut board, &mut tools, &[(5, 5)], NONE);
        assert!(!board.has_shape() && !board.sheet.is_live());
    }

    #[test]
    fn selecting() {
        let (mut board, mut tools) = board();
        pull(&mut board, &mut tools, &[(5, 5), (8, 5)], NONE);
        tools.choose(Tool::Select);
        pull(&mut board, &mut tools, &[(4, 4), (9, 6)], NONE);
        assert_eq!(board.measure(), Some((6, 3)));
        assert_eq!(board.lines(false), [Line::Around(Area::new(4, 4, 10, 7))]);
        pull(&mut board, &mut tools, &[(5, 5), (15, 15)], NONE);
        assert_eq!((at(&board, 5, 5), at(&board, 15, 15)), (RED, BLACK));
        assert!(board.sheet.is_live());
        // A copy
        let copy = Held {
            copies: true,
            ..NONE
        };
        pull(&mut board, &mut tools, &[(15, 15), (25, 15)], copy);
        assert_eq!((at(&board, 15, 15), at(&board, 25, 15)), (BLACK, BLACK));
        // A click elsewhere puts it there.
        pull(&mut board, &mut tools, &[(0, 0)], NONE);
        assert!(board.selection.is_none() && !board.sheet.is_live());
        assert!(board.undo(&tools) && board.undo(&tools));
        assert_eq!((at(&board, 5, 5), at(&board, 15, 15)), (BLACK, WHITE));
        board.select_all(&mut tools);
        assert!(board.nudge((1, 0), &tools) && at(&board, 0, 0) == RED);
        // While it floats, undoing puts it back.
        assert!(board.undo(&tools) && at(&board, 6, 5) == BLACK && at(&board, 9, 5) == WHITE);
        assert!(!board.delete(&tools));
        board.select_all(&mut tools);
        assert!(board.delete(&tools) && at(&board, 5, 5) == RED);
    }

    #[test]
    fn cropping_and_pasting() {
        let (mut board, mut tools) = board();
        tools.choose(Tool::Select);
        pull(&mut board, &mut tools, &[(4, 4), (9, 6)], NONE);
        board.crop(&tools);
        assert_eq!(board.sheet.area(), Area::new(0, 0, 6, 3));
        assert!(board.undo(&tools) && board.sheet.area().right == 40);
        // One that is larger than the canvas
        board.paste(Image::new(50, 10, BLACK), (5, 5), &mut tools);
        assert_eq!(board.sheet.area(), Area::new(0, 0, 50, 30));
        assert_eq!((at(&board, 49, 5), at(&board, 45, 25)), (BLACK, RED));
        assert_eq!(board.copy(), Image::new(50, 10, BLACK));
        board.turn(Turn::Right, &mut tools);
        assert_eq!(board.measure(), Some((10, 50)));
        board.finish(&mut tools);
        board.turn(Turn::Right, &mut tools);
        assert_eq!(board.sheet.area(), Area::new(0, 0, 30, 50));
        board.resize(3, 5, &mut tools);
        assert_eq!(board.sheet.area(), Area::new(0, 0, 3, 5));
        board.resize(0, 5, &mut tools);
        assert_eq!(board.sheet.area(), Area::new(0, 0, 3, 5));
    }

    #[test]
    fn sizing() {
        let start = Area::new(10, 10, 20, 15);
        let by = |side, by, keeps| pulled(start, side, by, keeps);
        assert_eq!(by((1, 0), (5.2, 9.0), false), Area::new(10, 10, 25, 15));
        assert_eq!(by((-1, -1), (5.0, 1.0), false), Area::new(15, 11, 20, 15));
        assert_eq!(by((1, 1), (10.0, 0.0), true), Area::new(10, 10, 30, 20));
        assert_eq!(by((-1, 0), (50.0, 0.0), false), Area::new(19, 10, 20, 15));
        let (mut board, mut tools) = board();
        board.select_all(&mut tools);
        board.grab();
        board.pull((1, 1), (-20.0, -10.0), false, &tools);
        assert_eq!((at(&board, 5, 5), at(&board, 30, 5)), (WHITE, RED));
        assert!(board.cancel(&tools) && at(&board, 30, 5) == WHITE);
    }

    #[test]
    fn writing() {
        let (mut board, mut tools) = board();
        tools.choose(Tool::Text);
        pull(&mut board, &mut tools, &[(5, 3)], NONE);
        assert_eq!(board.writing.as_ref().unwrap().area, Area::new(5, 3, 40, 4));
        // Without any text, nothing happens.
        pull(&mut board, &mut tools, &[(1, 1)], NONE);
        assert!(board.writing.is_none() && !board.sheet.can_undo());
        pull(&mut board, &mut tools, &[(2, 2), (30, 12)], NONE);
        let writing = board.writing.as_mut().unwrap();
        assert_eq!(writing.area, Area::new(2, 2, 31, 13));
        writing.text = "Il".into();
        board.finish(&mut tools);
        // Unless there is no font
        let is_written = board.sheet.image().pixels.iter().any(|p| *p != WHITE);
        assert_eq!(board.sheet.can_undo(), is_written);
    }
}
