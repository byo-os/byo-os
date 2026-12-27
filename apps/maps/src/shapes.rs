//! What there is on a tile of the map, as far as it is in one of the rows of [`style`].

use crate::geo::Point;
use crate::mvt::{self, EXTENT, Feature, Kind, Shape};
use crate::style::{self, NAMES};
use crate::tiles::Tile;

/// A part of a line counts as straight if it doesn't turn further than this, in degrees.
const STRAIGHT: f64 = 14.0;
/// Names along anything shorter than this never fit, in units. The last level is drawn much larger than
/// others.
const SHORT: f64 = 200.0;
const SHORT_LAST: f64 = 40.0;
const LAST: u8 = 14;

/// A shape with where it is, so that what can't be seen is skipped
#[derive(Debug, Clone, PartialEq)]
pub struct Piece {
    /// The left, top, right and bottom
    pub bounds: [i16; 4],
    pub shape: Shape,
}

impl From<Shape> for Piece {
    fn from(shape: Shape) -> Self {
        Self {
            bounds: shape.bounds(),
            shape,
        }
    }
}

/// How a line gets over others
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Height {
    Tunnel,
    Ground,
    Bridge,
}

/// Lines of the same kind are drawn together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Way {
    pub height: Height,
    /// The row in [`style::LINES`]
    pub row: usize,
    pub is_ramp: bool,
}

/// The flat map only needs the shape. The rest is for one with walls.
#[derive(Debug, Clone, PartialEq)]
pub struct House {
    pub piece: Piece,
    /// Where its roof is, in meters
    pub top: f32,
    /// Where it starts, such as for a bridge between two others
    pub base: f32,
    /// It is only the outline of something that has more exact parts.
    pub is_outline: bool,
}

/// Where a name can be
#[derive(Debug, Clone, PartialEq)]
pub enum Spot {
    At(Point),
    /// Along straight parts of a line, from one point to another
    Along(Vec<(Point, Point)>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Label {
    /// In [`NAMES`]
    pub row: usize,
    pub text: String,
    /// How unimportant it is
    pub rank: f32,
    pub spot: Spot,
}

/// All of a tile, sorted by what is drawn first
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Shapes {
    /// With the row in [`style::AREAS`]
    pub areas: Vec<(usize, Piece)>,
    pub lines: Vec<(Way, Piece)>,
    pub houses: Vec<House>,
    pub labels: Vec<Label>,
}

/// The name in one of the languages, or else what people there call it
fn name(feature: &Feature, languages: &[String]) -> String {
    let own = languages.iter().flat_map(|l| {
        let keys = [format!("name:{l}"), format!("name_{l}")];
        keys.map(|key| feature.text(&key))
    });
    let mut all = own.chain([feature.text("name")]);
    clean(all.find(|n| !n.trim().is_empty()).unwrap_or_default())
}

fn clean(text: &str) -> String {
    text.replace(char::is_control, " ").trim().to_owned()
}

/// The parts of a line that are straight enough for a name
fn straight(line: &[[i16; 2]], least: f64) -> Vec<([i16; 2], [i16; 2])> {
    let toward = |a: [i16; 2], b: [i16; 2]| {
        let [x, y] = [0, 1].map(|i| f64::from(b[i]) - f64::from(a[i]));
        (x.hypot(y), y.atan2(x).to_degrees())
    };
    let turn = |a: f64, b: f64| ((a - b + 180.0).rem_euclid(360.0) - 180.0).abs();
    let mut parts = Vec::new();
    let mut add = |from, to| {
        if toward(from, to).0 >= least {
            parts.push((from, to));
        }
    };
    let Some(mut start) = line.first().copied() else {
        return parts;
    };
    let mut last = start;
    for next in line.iter().skip(1).copied() {
        let is_new = last == start;
        if !is_new && turn(toward(start, last).1, toward(last, next).1) > STRAIGHT {
            add(start, last);
            start = last;
        }
        last = next;
    }
    add(start, last);
    parts
}

/// Where a point of a tile is in the world
fn point(tile: Tile, at: [i16; 2]) -> Point {
    let count = f64::from(tile.z).exp2();
    Point {
        x: (tile.x as f64 + f64::from(at[0]) / EXTENT) / count,
        y: (tile.y as f64 + f64::from(at[1]) / EXTENT) / count,
    }
}

/// Neighbors have what is around the edges, too. Only one of them should say what it is called.
fn is_inside(at: [i16; 2]) -> bool {
    at.iter().all(|n| (0..EXTENT as i16).contains(n))
}

impl Shapes {
    /// Nothing if it isn't a tile
    pub fn read(tile: Tile, data: &[u8], languages: &[String]) -> Option<Self> {
        let data = mvt::unpack(data)?;
        let mut all = Self::default();
        for layer in mvt::layers(&data)? {
            for feature in layer.features() {
                match (layer.name, feature.kind) {
                    ("building", Kind::Areas) => all.add_houses(&feature),
                    (name, Kind::Areas) => all.add_areas(name, &feature),
                    (name, Kind::Lines) => all.add_line(name, &feature),
                    _ => {}
                }
                all.add_labels(layer.name, &feature, tile, languages);
            }
        }
        all.areas.sort_by_key(|a| a.0);
        all.lines.sort_by_key(|l| l.0);
        Some(all)
    }

    fn add_houses(&mut self, feature: &Feature) {
        let meters = |name| feature.number(name).unwrap_or(0.0).clamp(0.0, 1000.0) as f32;
        let (top, base) = (meters("render_height"), meters("render_min_height"));
        let is_outline = feature.is("hide_3d");
        // Many with the same height are one feature.
        let areas = feature.shape().areas().into_iter();
        self.houses.extend(areas.map(|shape| House {
            piece: shape.into(),
            top,
            base,
            is_outline,
        }));
    }

    fn add_areas(&mut self, layer: &str, feature: &Feature) {
        // Water in a tunnel can't be seen.
        if feature.text("brunnel") == "tunnel" {
            return;
        }
        let classes = [feature.text("class"), feature.text("subclass")];
        if let Some(row) = style::area_of(layer, classes) {
            let areas = feature.shape().areas().into_iter();
            self.areas.extend(areas.map(|shape| (row, shape.into())));
        }
    }

    fn add_line(&mut self, layer: &str, feature: &Feature) {
        let classes = match layer {
            "boundary" if feature.is("maritime") => return,
            "boundary" => match feature.number("admin_level").map(|n| n as i64) {
                Some(..=2) if feature.is("disputed") => ["disputed", ""],
                Some(..=2) => ["country", ""],
                Some(3 | 4) => ["state", ""],
                _ => return,
            },
            _ => [feature.text("class"), feature.text("subclass")],
        };
        let Some(row) = style::line_of(layer, classes) else {
            return;
        };
        let height = match feature.text("brunnel") {
            // Only streets that go on in a tunnel help to find the way.
            "tunnel" if style::LINES[row].edge.is_none() => return,
            "tunnel" => Height::Tunnel,
            "bridge" => Height::Bridge,
            _ => Height::Ground,
        };
        let is_ramp = feature.is("ramp");
        let way = Way {
            height,
            row,
            is_ramp,
        };
        self.lines.push((way, feature.shape().into()));
    }

    fn add_labels(&mut self, layer: &str, feature: &Feature, tile: Tile, languages: &[String]) {
        let classes = [feature.text("class"), feature.text("subclass")];
        // The areas of lakes and parks have a point of their own for that.
        if feature.kind == Kind::Areas {
            return;
        }
        for row in style::names_of(layer, classes) {
            let shape = NAMES[row].shape;
            let text = match shape {
                style::Shape::Shield => clean(feature.text("ref")),
                _ => name(feature, languages),
            };
            // Several numbers at once are too long for a box.
            let is_long = shape == style::Shape::Shield && text.chars().count() > 6;
            if text.is_empty() || is_long {
                continue;
            }
            let places = feature.shape();
            let spot = match (shape, feature.kind) {
                (style::Shape::Along, Kind::Lines) => {
                    let least = if tile.z < LAST { SHORT } else { SHORT_LAST };
                    let parts = places.parts().flat_map(|line| straight(line, least));
                    let parts = parts.map(|(a, b)| (point(tile, a), point(tile, b)));
                    Spot::Along(parts.collect())
                }
                (style::Shape::Along, _) => continue,
                (_, Kind::Lines) => {
                    let longest = places.parts().max_by_key(|p| p.len());
                    let Some(at) = longest.and_then(|line| line.get(line.len() / 2)) else {
                        continue;
                    };
                    Spot::At(point(tile, *at))
                }
                _ => match places.points.first().filter(|at| is_inside(**at)) {
                    Some(at) => Spot::At(point(tile, *at)),
                    None => continue,
                },
            };
            if spot == Spot::Along(Vec::new()) {
                continue;
            }
            self.labels.push(Label {
                row,
                text,
                rank: feature.number("rank").unwrap_or(0.0) as f32,
                spot,
            });
        }
    }

    #[cfg(test)]
    fn texts(&self) -> Vec<&str> {
        self.labels.iter().map(|l| &*l.text).collect()
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Vík in Iceland, from OpenStreetMap. See MAPS.md for its license.
    pub const DATA: &[u8] = include_bytes!("../tests/14-7327-4429.pbf.gz");
    pub const TILE: Tile = Tile {
        z: 14,
        x: 7327,
        y: 4429,
    };

    pub fn shapes() -> Shapes {
        Shapes::read(TILE, DATA, &["is".to_owned()]).unwrap()
    }

    #[test]
    fn a_village() {
        let shapes = shapes();
        let inks: Vec<_> = shapes.areas.iter().map(|a| style::AREAS[a.0].ink).collect();
        assert!(inks.contains(&style::Ink::Water) && inks.contains(&style::Ink::Sand));
        assert!(shapes.areas.is_sorted_by_key(|a| a.0));
        assert!(shapes.lines.is_sorted_by_key(|l| l.0));
        assert!(shapes.houses.len() > 20, "{}", shapes.houses.len());
        assert!(shapes.houses.iter().all(|h| h.top > h.base));
        let texts = shapes.texts();
        assert!(texts.contains(&"Vík í Mýrdal"), "{texts:?}");
        let english = Shapes::read(TILE, DATA, &["en".to_owned()]).unwrap();
        assert!(english.texts().contains(&"Vik"));
        let street = |l: &&Label| l.text == "Hátún";
        let street = shapes.labels.iter().find(street).unwrap();
        assert!(matches!(&street.spot, Spot::Along(parts) if !parts.is_empty()));
        let place = shapes
            .labels
            .iter()
            .find(|l| l.text == "Vík í Mýrdal")
            .unwrap();
        let Spot::At(at) = place.spot else {
            panic!("a village is at a point");
        };
        let place = at.place();
        assert!((place.lat - 63.42).abs() < 0.02 && (place.lon + 19.01).abs() < 0.02);
    }

    #[test]
    fn not_a_tile() {
        assert!(Shapes::read(TILE, b"<html>no</html>", &[]).is_none());
        assert_eq!(Shapes::read(TILE, b"", &[]), Some(Shapes::default()));
        assert!(Shapes::read(TILE, &DATA[..200], &[]).is_none());
    }

    #[test]
    fn straight_parts() {
        let line = [
            [0, 0],
            [100, 5],
            [200, 0],
            [200, 90],
            [205, 200],
            [210, 200],
        ];
        let parts = straight(&line, 50.0);
        assert_eq!(parts, [([0, 0], [200, 0]), ([200, 0], [205, 200])]);
        assert!(straight(&line, 500.0).is_empty());
        assert!(straight(&[], 0.0).is_empty());
    }
}
