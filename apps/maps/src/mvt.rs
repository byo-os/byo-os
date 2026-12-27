//! Reads the data of a tile, in the format of Mapbox: <https://github.com/mapbox/vector-tile-spec>.
//!
//! It is a message of Protocol Buffers with layers, each of which has features: a shape, and what is known
//! about it. It comes from a server, so nothing in it is trusted.

use std::borrow::Cow;
use std::io::Read;

/// How many units a tile is wide here, whatever it says itself
pub const EXTENT: f64 = 4096.0;
/// More than this isn't unpacked, in bytes.
const LARGEST: u64 = 32 << 20;

enum Field<'a> {
    Number(u64),
    Bytes(&'a [u8]),
    /// As it is written, from 4 or 8 bytes
    Fixed(&'a [u8]),
}

fn number(data: &mut &[u8]) -> Option<u64> {
    let mut all = 0;
    for shift in (0..70).step_by(7) {
        let (first, rest) = data.split_first()?;
        *data = rest;
        all |= u64::from(first & 0x7f) << shift;
        if first & 0x80 == 0 {
            return Some(all);
        }
    }
    None
}

/// How numbers that can be negative are written
fn signed(number: u64) -> i64 {
    (number >> 1) as i64 ^ -((number & 1) as i64)
}

fn bytes<'a>(data: &mut &'a [u8], count: usize) -> Option<&'a [u8]> {
    let (first, rest) = data.split_at_checked(count)?;
    *data = rest;
    Some(first)
}

/// All fields of a message. Returns nothing if it is broken.
fn fields<'a>(mut data: &'a [u8], mut f: impl FnMut(u64, Field<'a>)) -> Option<()> {
    while !data.is_empty() {
        let key = number(&mut data)?;
        let field = match key & 7 {
            0 => Field::Number(number(&mut data)?),
            1 => Field::Fixed(bytes(&mut data, 8)?),
            2 => {
                let count = usize::try_from(number(&mut data)?).ok()?;
                Field::Bytes(bytes(&mut data, count)?)
            }
            5 => Field::Fixed(bytes(&mut data, 4)?),
            _ => return None,
        };
        f(key >> 3, field);
    }
    Some(())
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Value<'a> {
    Text(&'a str),
    Number(f64),
    Is(bool),
    Other,
}

impl<'a> Value<'a> {
    fn read(data: &'a [u8]) -> Option<Self> {
        let mut value = Self::Other;
        fields(data, |key, field| {
            value = match (key, field) {
                (1, Field::Bytes(text)) => str::from_utf8(text).map_or(Self::Other, Self::Text),
                (2 | 3, Field::Fixed(data)) => match (data.try_into(), data.try_into()) {
                    (Ok(data), _) => Self::Number(f32::from_le_bytes(data).into()),
                    (_, Ok(data)) => Self::Number(f64::from_le_bytes(data)),
                    _ => Self::Other,
                },
                (4, Field::Number(n)) => Self::Number(n as i64 as f64),
                (5, Field::Number(n)) => Self::Number(n as f64),
                (6, Field::Number(n)) => Self::Number(signed(n) as f64),
                (7, Field::Number(n)) => Self::Is(n != 0),
                _ => return,
            }
        })?;
        Some(value)
    }
}

pub struct Layer<'a> {
    pub name: &'a str,
    extent: f64,
    keys: Vec<&'a str>,
    values: Vec<Value<'a>>,
    features: Vec<&'a [u8]>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Points,
    Lines,
    Areas,
}

/// One thing of a layer
pub struct Feature<'l, 'a> {
    layer: &'l Layer<'a>,
    pub kind: Kind,
    tags: &'a [u8],
    shape: &'a [u8],
}

/// Points, lines or the rings of areas, in units from the left and top of the tile
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Shape {
    pub points: Vec<[i16; 2]>,
    /// Where each part ends in `points`
    ends: Vec<u32>,
}

impl Shape {
    pub fn parts(&self) -> impl Iterator<Item = &[[i16; 2]]> {
        let starts = std::iter::once(0).chain(self.ends.iter().copied());
        let ranges = starts.zip(&self.ends);
        ranges.map(|(start, end)| &self.points[start as usize..*end as usize])
    }

    #[cfg(test)]
    pub fn of(parts: &[&[[i16; 2]]]) -> Self {
        let mut shape = Self::default();
        parts.iter().for_each(|part| shape.add(part));
        shape
    }

    fn end_part(&mut self) {
        let end = self.points.len() as u32;
        if end > self.ends.last().copied().unwrap_or(0) {
            self.ends.push(end);
        }
    }

    fn add(&mut self, part: &[[i16; 2]]) {
        self.points.extend(part);
        self.end_part();
    }

    /// Each area by itself, with its holes. Those go around in the other direction.
    pub fn areas(&self) -> Vec<Self> {
        let mut areas: Vec<Self> = Vec::new();
        for ring in self.parts() {
            match areas.last_mut().filter(|_| size(ring) <= 0) {
                Some(last) => last.add(ring),
                None => {
                    let mut area = Self::default();
                    area.add(ring);
                    areas.push(area);
                }
            }
        }
        areas
    }

    /// The smallest and the largest numbers in both directions
    pub fn bounds(&self) -> [i16; 4] {
        let start = [i16::MAX, i16::MAX, i16::MIN, i16::MIN];
        self.points
            .iter()
            .fold(start, |[left, top, right, bottom], [x, y]| {
                [left.min(*x), top.min(*y), right.max(*x), bottom.max(*y)]
            })
    }
}

/// Twice how large the area in a ring is. It is negative for holes.
fn size(ring: &[[i16; 2]]) -> i64 {
    let next = ring.iter().cycle().skip(1);
    let cross = |([x, y], [u, v]): (&[i16; 2], &[i16; 2])| {
        i64::from(*x) * i64::from(*v) - i64::from(*u) * i64::from(*y)
    };
    ring.iter().zip(next).map(cross).sum()
}

impl<'a> Layer<'a> {
    fn read(data: &'a [u8]) -> Option<Self> {
        let mut layer = Self {
            name: "",
            extent: EXTENT,
            keys: Vec::new(),
            values: Vec::new(),
            features: Vec::new(),
        };
        let mut values = Vec::new();
        fields(data, |key, field| match (key, field) {
            (1, Field::Bytes(name)) => layer.name = str::from_utf8(name).unwrap_or_default(),
            (2, Field::Bytes(feature)) => layer.features.push(feature),
            (3, Field::Bytes(key)) => layer.keys.push(str::from_utf8(key).unwrap_or_default()),
            (4, Field::Bytes(value)) => values.push(value),
            (5, Field::Number(extent)) if extent > 0 => layer.extent = extent as f64,
            _ => {}
        })?;
        let values: Option<_> = values.into_iter().map(Value::read).collect();
        layer.values = values?;
        Some(layer)
    }

    /// Those that are broken aren't there.
    pub fn features<'l>(&'l self) -> impl Iterator<Item = Feature<'l, 'a>> {
        self.features.iter().filter_map(|data| {
            let mut feature = Feature {
                layer: self,
                kind: Kind::Points,
                tags: &[],
                shape: &[],
            };
            let mut kind = 0;
            fields(data, |key, field| match (key, field) {
                (2, Field::Bytes(tags)) => feature.tags = tags,
                (3, Field::Number(number)) => kind = number,
                (4, Field::Bytes(shape)) => feature.shape = shape,
                _ => {}
            })?;
            feature.kind = match kind {
                1 => Kind::Points,
                2 => Kind::Lines,
                3 => Kind::Areas,
                _ => return None,
            };
            Some(feature)
        })
    }
}

impl<'a> Feature<'_, 'a> {
    pub fn get(&self, name: &str) -> Option<Value<'a>> {
        let mut tags = self.tags;
        while let (Some(key), Some(value)) = (number(&mut tags), number(&mut tags)) {
            if self.layer.keys.get(usize::try_from(key).ok()?) == Some(&name) {
                return self.layer.values.get(usize::try_from(value).ok()?).copied();
            }
        }
        None
    }

    /// Nothing if it isn't there or something else
    pub fn text(&self, name: &str) -> &'a str {
        match self.get(name) {
            Some(Value::Text(text)) => text,
            _ => "",
        }
    }

    pub fn number(&self, name: &str) -> Option<f64> {
        match self.get(name)? {
            Value::Number(number) if number.is_finite() => Some(number),
            _ => None,
        }
    }

    /// Whether something is set. Some have numbers for that.
    pub fn is(&self, name: &str) -> bool {
        match self.get(name) {
            Some(Value::Is(is)) => is,
            Some(Value::Number(number)) => number != 0.0,
            _ => false,
        }
    }

    pub fn shape(&self) -> Shape {
        let mut data = self.shape;
        let mut shape = Shape::default();
        let mut at = [0_i64; 2];
        let scale = EXTENT / self.layer.extent;
        while let Some(command) = number(&mut data) {
            let is_move = match command & 7 {
                1 => true,
                2 => false,
                // The end of a ring, which goes back to its start
                7 => continue,
                _ => break,
            };
            // It can say that there are more than there are.
            for _ in 0..command >> 3 {
                let (Some(x), Some(y)) = (number(&mut data), number(&mut data)) else {
                    break;
                };
                at = [
                    at[0].saturating_add(signed(x)),
                    at[1].saturating_add(signed(y)),
                ];
                if is_move {
                    shape.end_part();
                }
                shape.points.push(at.map(|n| (n as f64 * scale) as i16));
            }
        }
        shape.end_part();
        shape
    }
}

/// Without the compression, if it has any
pub fn unpack(data: &[u8]) -> Option<Cow<'_, [u8]>> {
    if !data.starts_with(&[0x1f, 0x8b]) {
        return Some(data.into());
    }
    let mut all = Vec::new();
    let reader = flate2::read::MultiGzDecoder::new(data);
    reader.take(LARGEST + 1).read_to_end(&mut all).ok()?;
    (all.len() as u64 <= LARGEST).then_some(all.into())
}

/// All layers of a tile. Nothing if it isn't one
pub fn layers(data: &[u8]) -> Option<Vec<Layer<'_>>> {
    let mut layers = Vec::new();
    fields(data, |key, field| {
        if let (3, Field::Bytes(layer)) = (key, field) {
            layers.push(layer);
        }
    })?;
    layers.into_iter().map(Layer::read).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The one from the specification: a layer `points` with a point, and a ring with a hole
    fn layer(kind: u8, shape: &[u8]) -> Vec<u8> {
        let mut feature = vec![0x12, 4, 0, 0, 1, 1, 0x18, kind, 0x22, shape.len() as u8];
        feature.extend(shape);
        let mut layer = vec![0x0a, 1, b'a', 0x12, feature.len() as u8];
        layer.extend(feature);
        layer.extend([0x1a, 1, b'k', 0x1a, 1, b'n']);
        layer.extend([0x22, 3, 0x0a, 1, b'v', 0x22, 2, 0x30, 5]);
        layer.extend([0x28, 0x80, 0x10]);
        let mut tile = vec![0x1a, layer.len() as u8];
        tile.extend(layer);
        tile
    }

    #[test]
    fn numbers() {
        assert_eq!(number(&mut &[0x96, 0x01][..]), Some(150));
        assert_eq!(number(&mut &[0x96][..]), None);
        assert_eq!(number(&mut &[0xff; 20][..]), None);
        assert_eq!([0, 1, 2, 3].map(signed), [0, -1, 1, -2]);
    }

    #[test]
    fn a_feature() {
        // A point at 25, 17. The tile is only half as fine as ours.
        let tile = layer(1, &[9, 50, 34]);
        let layers = layers(&tile).unwrap();
        assert_eq!(layers[0].name, "a");
        let feature = layers[0].features().next().unwrap();
        assert_eq!(feature.kind, Kind::Points);
        assert_eq!(feature.text("k"), "v");
        assert_eq!(feature.number("n"), Some(-3.0));
        assert!(feature.is("n") && !feature.is("other"));
        assert_eq!(feature.shape().points, [[50, 34]]);
    }

    #[test]
    fn rings() {
        // Two squares, the second in the other direction
        let shape = [
            9, 0, 0, 26, 20, 0, 0, 20, 19, 0, 15, 9, 4, 15, 26, 0, 8, 8, 0, 0, 7, 15,
        ];
        let tile = layer(3, &shape);
        let layers = layers(&tile).unwrap();
        let shape = layers[0].features().next().unwrap().shape();
        assert_eq!(shape.parts().count(), 2);
        assert_eq!(shape.bounds(), [0, 0, 20, 20]);
        assert!(size(shape.parts().next().unwrap()) > 0);
        assert!(size(shape.parts().nth(1).unwrap()) < 0);
        assert_eq!(shape.areas().len(), 1, "a hole belongs to what it is in");
    }

    #[test]
    fn broken() {
        assert!(layers(b"<html>").is_none());
        assert!(layers(&[]).unwrap().is_empty());
        let tile = layer(2, &[9, 50, 34, 0xfa, 0xff, 0xff, 0xff, 0x0f, 2]);
        for end in 0..tile.len() {
            for layer in layers(&tile[..end]).into_iter().flatten() {
                layer.features().for_each(|f| drop(f.shape()));
            }
        }
        // It says that there are far more points than there are.
        let layers = layers(&tile).unwrap();
        assert_eq!(layers[0].features().next().unwrap().shape().points.len(), 1);
        assert!(unpack(&[0x1f, 0x8b, 0]).is_none());
        assert_eq!(unpack(b"abc").unwrap(), &b"abc"[..]);
    }
}
