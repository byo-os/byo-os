//! A part of a picture that was selected. As soon as it is moved or changed, it floats above the rest, until
//! something else is selected. That is a part of the current action of the sheet, so it can be taken back.

use crate::pixels::{Area, CLEAR, Color, Image, mix};
use crate::raster::{self, Cover};
use crate::sheet::Sheet;

/// What floats
struct Float {
    /// As it was at first. It is only made larger or smaller for showing it, so that nothing gets lost on the way.
    image: Image,
    /// In the size that it has now, without what one doesn't see
    shown: Image,
    /// What there is instead where it was. `None` if it comes from elsewhere.
    hole: Option<(Cover, Option<Color>)>,
}

pub struct Selection {
    /// Where it is. If it floats, this can be outside of the picture.
    pub area: Area,
    /// The outline, if it was drawn by hand, from 0 to 1 in the area
    pub outline: Option<Vec<(f64, f64)>>,
    /// Which pixels it has
    cover: Cover,
    float: Option<Float>,
}

/// How to show it
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    /// This color isn't there.
    pub without: Option<Color>,
    pub is_smooth: bool,
}

/// How something is turned as a whole
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Turn {
    Left,
    Right,
    Around,
    Sideways,
    UpsideDown,
}

impl Turn {
    pub fn by_name(name: &str) -> Option<Self> {
        Some(match name {
            "turn-left" => Self::Left,
            "turn-right" => Self::Right,
            "turn-around" => Self::Around,
            "flip-across" => Self::Sideways,
            "flip-down" => Self::UpsideDown,
            _ => return None,
        })
    }

    pub fn of(self, image: &Image) -> Image {
        match self {
            Self::Left => image.turned(false),
            Self::Right => image.turned(true),
            Self::Around => image.clone().flipped(true).flipped(false),
            Self::Sideways => image.clone().flipped(true),
            Self::UpsideDown => image.clone().flipped(false),
        }
    }

    fn point(self, (x, y): (f64, f64)) -> (f64, f64) {
        match self {
            Self::Left => (y, 1.0 - x),
            Self::Right => (1.0 - y, x),
            Self::Around => (1.0 - x, 1.0 - y),
            Self::Sideways => (1.0 - x, y),
            Self::UpsideDown => (x, 1.0 - y),
        }
    }
}

fn whole(area: Area) -> Cover {
    Cover {
        area,
        data: vec![255; area.count()],
    }
}

impl Selection {
    /// `None` if there is nothing of the picture in it
    pub fn rectangle(area: Area, sheet: &Sheet) -> Option<Self> {
        let area = area.common(&sheet.area());
        (!area.is_empty()).then(|| Self {
            area,
            outline: None,
            cover: whole(area),
            float: None,
        })
    }

    /// What is within a line that was drawn by hand
    pub fn lasso(points: &[(f64, f64)], sheet: &Sheet) -> Option<Self> {
        let path = raster::through(points, true)?;
        let cover = Cover::of(&path, sheet.area(), false).tight()?;
        let area = cover.area;
        let place = |(x, y): &(f64, f64)| {
            let x = (x - f64::from(area.left)) / f64::from(area.width());
            let y = (y - f64::from(area.top)) / f64::from(area.height());
            (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0))
        };
        Some(Self {
            area,
            outline: Some(points.iter().map(place).collect()),
            cover,
            float: None,
        })
    }

    /// A picture from elsewhere
    pub fn pasted(image: Image, at: (i32, i32), sheet: &mut Sheet, look: Look) -> Self {
        let area = image.area().moved(at.0, at.1);
        let mut new = Self {
            area,
            outline: None,
            cover: Cover::default(),
            float: Some(Float {
                shown: image.clone(),
                image,
                hole: None,
            }),
        };
        new.refresh(sheet, look);
        new
    }

    pub fn is_floating(&self) -> bool {
        self.float.is_some()
    }

    /// What is in it, for copying. One sees through what was left out.
    pub fn image(&self, sheet: &Sheet) -> Image {
        if let Some(float) = &self.float {
            return float.shown.clone();
        }
        let mut image = sheet.image().part(self.area, CLEAR);
        for (pixel, cover) in image.pixels.iter_mut().zip(&self.cover.data) {
            if *cover == 0 {
                *pixel = CLEAR;
            }
        }
        image
    }

    /// Take it out of the picture. `behind` is what stays there, or nothing at all.
    fn lift(&mut self, sheet: &Sheet, behind: Option<Color>) {
        if self.float.is_none() {
            let image = self.image(sheet);
            let cover = std::mem::take(&mut self.cover);
            self.float = Some(Float {
                shown: image.clone(),
                image,
                hole: Some((cover, behind)),
            });
        }
    }

    /// Put it into the picture where it is now.
    fn show(&self, sheet: &mut Sheet) {
        sheet.revert();
        let Some(float) = &self.float else {
            return;
        };
        if let Some((cover, behind)) = &float.hole {
            punch(sheet, cover, *behind);
        }
        let area = self.area.common(&sheet.area());
        if area.is_empty() {
            return;
        }
        // The hole may be below it.
        let below = sheet.image().part(area, CLEAR);
        sheet.paint(area, |x, y, _| {
            let old = below.pixels[below.index(x - area.left, y - area.top)];
            let new = float.shown.index(x - self.area.left, y - self.area.top);
            mix(old, float.shown.pixels[new], 255)
        });
    }

    /// Show it in another way.
    pub fn refresh(&mut self, sheet: &mut Sheet, look: Look) {
        let (width, height) = (self.area.width() as u32, self.area.height() as u32);
        if let Some(float) = &mut self.float {
            let mut image = float.image.clone();
            if let Some(color) = look.without {
                for pixel in &mut image.pixels {
                    if *pixel == color {
                        *pixel = CLEAR;
                    }
                }
            }
            float.shown = image.resized(width.max(1), height.max(1), look.is_smooth);
        }
        self.show(sheet);
    }

    /// Move it, and change its size, if that is another one.
    pub fn place(&mut self, area: Area, sheet: &mut Sheet, behind: Option<Color>, look: Look) {
        let is_new = !self.is_floating();
        self.lift(sheet, behind);
        let is_same_size = (area.width(), area.height()) == (self.area.width(), self.area.height());
        self.area = area;
        // What isn't seen is only left out from now on.
        match is_same_size && !is_new {
            true => self.show(sheet),
            false => self.refresh(sheet, look),
        }
    }

    /// Leave a copy in the picture where it is, and go on with another one.
    pub fn stamp(&mut self, sheet: &mut Sheet, look: Look) {
        if self.float.is_none() {
            self.lift(sheet, None);
            // Nothing is taken out of the picture this time.
            if let Some(float) = &mut self.float {
                float.hole = None;
            }
        } else {
            self.show(sheet);
            sheet.commit();
            if let Some(float) = &mut self.float {
                float.hole = None;
            }
        }
        self.refresh(sheet, look);
    }

    pub fn turn(&mut self, turn: Turn, sheet: &mut Sheet, behind: Option<Color>, look: Look) {
        self.lift(sheet, behind);
        let Some(float) = &mut self.float else {
            return;
        };
        float.image = turn.of(&float.image);
        if let Some(outline) = &mut self.outline {
            outline
                .iter_mut()
                .for_each(|point| *point = turn.point(*point));
        }
        if matches!(turn, Turn::Left | Turn::Right) {
            // It stays around the same middle.
            let (width, height) = (self.area.height(), self.area.width());
            let left = self.area.left + (self.area.width() - width) / 2;
            let top = self.area.top + (self.area.height() - height) / 2;
            self.area = Area::sized(left, top, width, height);
        }
        self.refresh(sheet, look);
    }

    pub fn invert(&mut self, sheet: &mut Sheet, behind: Option<Color>, look: Look) {
        self.lift(sheet, behind);
        if let Some(float) = &mut self.float {
            let image = std::mem::replace(&mut float.image, Image::new(1, 1, CLEAR));
            float.image = image.inverted();
        }
        self.refresh(sheet, look);
    }

    /// Take it away. What was below it if it floats stays.
    pub fn delete(self, sheet: &mut Sheet, behind: Option<Color>) {
        sheet.revert();
        match self.float {
            None => punch(sheet, &self.cover, behind),
            Some(float) => {
                if let Some((cover, behind)) = float.hole {
                    punch(sheet, &cover, behind);
                }
            }
        }
        sheet.commit();
    }

    /// Whether a pixel is inside, so that it can be dragged there
    pub fn has(&self, x: i32, y: i32) -> bool {
        self.area.has(x, y) && (self.is_floating() || self.cover.at(x, y) != 0)
    }
}

fn punch(sheet: &mut Sheet, cover: &Cover, behind: Option<Color>) {
    let new = behind.unwrap_or(CLEAR);
    sheet.paint(cover.area, |x, y, old| match cover.at(x, y) {
        0 => old,
        _ => new,
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pixels::{BLACK, WHITE};

    const RED: Color = [255, 0, 0, 255];
    const LOOK: Look = Look {
        without: None,
        is_smooth: false,
    };

    /// White, with a red pixel at 2, 2 and a black one at 3, 2
    fn sheet() -> Sheet {
        let mut image = Image::new(10, 8, WHITE);
        image.pixels[22] = RED;
        image.pixels[23] = BLACK;
        Sheet::new(image, true)
    }

    fn at(sheet: &Sheet, x: i32, y: i32) -> Color {
        sheet.image().get(x, y).unwrap()
    }

    #[test]
    fn moving() {
        let mut sheet = sheet();
        let mut part = Selection::rectangle(Area::new(2, 2, 4, 3), &sheet).unwrap();
        assert_eq!(part.image(&sheet).pixels, [RED, BLACK]);
        assert!(part.has(3, 2) && !part.has(4, 2) && !part.is_floating());
        part.place(Area::new(5, 5, 7, 6), &mut sheet, Some(WHITE), LOOK);
        assert_eq!((at(&sheet, 2, 2), at(&sheet, 5, 5)), (WHITE, RED));
        // One that is moved on leaves no trace.
        part.place(Area::new(9, 7, 11, 8), &mut sheet, Some(WHITE), LOOK);
        assert_eq!((at(&sheet, 5, 5), at(&sheet, 9, 7)), (WHITE, RED));
        part.place(Area::new(2, 2, 6, 4), &mut sheet, Some(WHITE), LOOK);
        assert_eq!((at(&sheet, 3, 3), at(&sheet, 5, 2)), (RED, BLACK));
        // What was outside, or smaller for a while, is still there.
        assert_eq!(part.image(&sheet).width, 4);
        sheet.revert();
        assert_eq!((at(&sheet, 2, 2), at(&sheet, 3, 3)), (RED, WHITE));
    }

    #[test]
    fn without_a_color() {
        let mut sheet = sheet();
        let look = Look {
            without: Some(BLACK),
            ..LOOK
        };
        let mut part = Selection::rectangle(Area::new(2, 2, 4, 3), &sheet).unwrap();
        part.place(Area::new(5, 5, 7, 6), &mut sheet, None, look);
        assert_eq!((at(&sheet, 5, 5), at(&sheet, 6, 5)), (RED, WHITE));
        assert_eq!(at(&sheet, 2, 2), CLEAR);
        part.refresh(&mut sheet, LOOK);
        assert_eq!(at(&sheet, 6, 5), BLACK);
    }

    #[test]
    fn stamping() {
        let mut sheet = sheet();
        let mut part = Selection::rectangle(Area::new(2, 2, 3, 3), &sheet).unwrap();
        part.stamp(&mut sheet, LOOK);
        part.place(Area::new(5, 5, 6, 6), &mut sheet, Some(WHITE), LOOK);
        assert_eq!((at(&sheet, 2, 2), at(&sheet, 5, 5)), (RED, RED));
        part.stamp(&mut sheet, LOOK);
        part.place(Area::new(7, 7, 8, 8), &mut sheet, Some(WHITE), LOOK);
        assert_eq!((at(&sheet, 5, 5), at(&sheet, 7, 7)), (RED, RED));
        sheet.revert();
        assert_eq!((at(&sheet, 5, 5), at(&sheet, 7, 7)), (RED, WHITE));
    }

    #[test]
    fn turning_and_deleting() {
        let mut sheet = sheet();
        let mut part = Selection::rectangle(Area::new(2, 2, 4, 3), &sheet).unwrap();
        part.turn(Turn::Sideways, &mut sheet, Some(WHITE), LOOK);
        assert_eq!((at(&sheet, 2, 2), at(&sheet, 3, 2)), (BLACK, RED));
        part.turn(Turn::Right, &mut sheet, Some(WHITE), LOOK);
        assert_eq!((part.area.width(), part.area.height()), (1, 2));
        part.delete(&mut sheet, Some(WHITE));
        assert_eq!(sheet.image(), &Image::new(10, 8, WHITE));
        assert!(sheet.undo());
        assert_eq!(at(&sheet, 2, 2), RED);
        let part = Selection::rectangle(sheet.area(), &sheet).unwrap();
        part.delete(&mut sheet, None);
        assert_eq!(sheet.image(), &Image::new(10, 8, CLEAR));
        assert!(Selection::rectangle(Area::new(20, 0, 30, 9), &sheet).is_none());
    }

    #[test]
    fn by_hand() {
        let sheet = sheet();
        let points = [(2.0, 2.0), (8.5, 2.0), (2.0, 8.5)];
        let part = Selection::lasso(&points, &sheet).unwrap();
        assert_eq!(part.area, Area::new(2, 2, 8, 8));
        assert!(part.has(2, 2) && !part.has(7, 7));
        let image = part.image(&sheet);
        assert_eq!((image.pixels[0], image.get(5, 5)), (RED, Some(CLEAR)));
        assert_eq!(part.outline.unwrap()[1], (1.0, 0.0));
        assert!(Selection::lasso(&points[..1], &sheet).is_none());
    }

    #[test]
    fn from_elsewhere() {
        let mut sheet = sheet();
        let part = Selection::pasted(Image::new(3, 3, RED), (-1, -1), &mut sheet, LOOK);
        assert!(part.is_floating());
        assert_eq!((at(&sheet, 1, 1), at(&sheet, 2, 1)), (RED, WHITE));
        assert!(sheet.commit() && sheet.can_undo());
    }
}
