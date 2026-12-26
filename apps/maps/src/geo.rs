//! Places on the earth, and where they are on a flat map and on the screen.
//!
//! The map is a square, as everyone does it on the web (EPSG:3857): 0 to 1 from the left to the
//! right and from the top to the bottom. Further to the right or left it repeats.

use std::f64::consts::{PI, TAU};

/// How large the whole world is without zoom, in pixels
pub const SIDE: f64 = 256.0;
/// The square ends here, as the poles would be infinitely far away.
const END: f64 = 85.051_128_779_806_59;
/// Around the equator, in meters
const AROUND: f64 = 40_075_016.686;

/// In degrees
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub lat: f64,
    pub lon: f64,
}

/// On the flat map
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

/// A part of the earth, from its south west to its north east
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub from: Place,
    pub to: Place,
}

/// What can be seen: what is in the middle, and how large it is. With each zoom level, everything
/// is twice as large.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    pub x: f64,
    pub y: f64,
    pub zoom: f64,
}

type Size = (f64, f64);

impl Place {
    /// Nothing if there is no such place
    pub fn new(lat: f64, lon: f64) -> Option<Self> {
        let is_there = lat.abs() <= 90.0 && lon.abs() <= 180.0;
        is_there.then_some(Self { lat, lon })
    }

    pub fn point(self) -> Point {
        let lat = self.lat.clamp(-END, END).to_radians();
        Point {
            x: self.lon / 360.0 + 0.5,
            y: 0.5 - lat.tan().asinh() / TAU,
        }
    }

    /// As people write it, with about a meter of precision
    pub fn label(self) -> String {
        format!("{:.5}, {:.5}", self.lat, self.lon)
    }

    pub fn link(self, zoom: f64) -> String {
        format!("geo:{:.5},{:.5}?z={:.0}", self.lat, self.lon, zoom)
    }

    /// For people who may not have a program for the others
    pub fn web_link(self, zoom: f64) -> String {
        let Self { lat, lon } = self;
        format!(
            "https://www.openstreetmap.org/?mlat={lat:.5}&mlon={lon:.5}#map={zoom:.0}/{lat:.5}/{lon:.5}"
        )
    }
}

impl Point {
    pub fn place(self) -> Place {
        let lat = (PI * (1.0 - 2.0 * self.y)).sinh().atan();
        Place {
            lat: lat.to_degrees(),
            lon: (self.x.rem_euclid(1.0) - 0.5) * 360.0,
        }
    }
}

impl Camera {
    /// How many pixels the world is wide
    pub fn scale(&self) -> f64 {
        SIDE * self.zoom.exp2()
    }

    pub fn place(&self) -> Place {
        let Self { x, y, .. } = *self;
        Point { x, y }.place()
    }

    pub fn at(place: Place, zoom: f64) -> Self {
        let Point { x, y } = place.point();
        Self { x, y, zoom }
    }

    pub fn to_screen(&self, point: Point, size: Size) -> (f64, f64) {
        let scale = self.scale();
        (
            (point.x - self.x) * scale + size.0 / 2.0,
            (point.y - self.y) * scale + size.1 / 2.0,
        )
    }

    /// The same, for the copy of the world that is the closest
    pub fn to_screen_near(&self, point: Point, size: Size) -> (f64, f64) {
        let x = point.x + (self.x - point.x).round();
        self.to_screen(Point { x, ..point }, size)
    }

    pub fn to_world(&self, at: (f64, f64), size: Size) -> Point {
        let scale = self.scale();
        Point {
            x: self.x + (at.0 - size.0 / 2.0) / scale,
            y: self.y + (at.1 - size.1 / 2.0) / scale,
        }
    }

    /// Move what is shown by some pixels.
    pub fn moved(&self, by: (f64, f64)) -> Self {
        let scale = self.scale();
        Self {
            x: self.x - by.0 / scale,
            y: self.y - by.1 / scale,
            zoom: self.zoom,
        }
    }

    /// Another zoom, with what is at `from` now at `to` then
    pub fn zoomed(&self, zoom: f64, from: (f64, f64), to: (f64, f64), size: Size) -> Self {
        let held = self.to_world(from, size);
        let new = Self { zoom, ..*self };
        let now = new.to_world(to, size);
        Self {
            x: new.x + held.x - now.x,
            y: new.y + held.y - now.y,
            zoom,
        }
    }

    /// The least zoom with which the world is as high as the window
    pub fn least(size: Size) -> f64 {
        (size.1 / SIDE).max(1.0).log2()
    }

    /// Without anything above and below the world
    pub fn within(&self, size: Size) -> Self {
        let half = (size.1 / 2.0 / self.scale()).min(0.5);
        Self {
            y: self.y.clamp(half, 1.0 - half),
            ..*self
        }
    }

    /// One that shows all of an area, with some space around it
    pub fn showing(area: Area, size: Size, most: f64) -> Self {
        let from = area.from.point();
        let mut to = area.to.point();
        if to.x < from.x {
            // Across the date line
            to.x += 1.0;
        }
        let space = |size: f64| (size - 96.0).max(size / 2.0).max(1.0) / SIDE;
        let wide = space(size.0) / (to.x - from.x).max(1e-9);
        let high = space(size.1) / (from.y - to.y).max(1e-9);
        let zoom = wide.min(high).log2();
        let camera = Self {
            x: (from.x + to.x) / 2.0,
            y: (from.y + to.y) / 2.0,
            zoom: zoom.clamp(Self::least(size), most.max(Self::least(size))),
        };
        camera.within(size)
    }

    /// How many meters a pixel is in the middle
    pub fn meters(&self) -> f64 {
        AROUND * self.place().lat.to_radians().cos() / self.scale()
    }
}

impl Area {
    pub fn around(places: &[Place]) -> Option<Self> {
        let first = *places.first()?;
        let start = Self {
            from: first,
            to: first,
        };
        Some(places.iter().fold(start, |a, p| Self {
            from: Place {
                lat: a.from.lat.min(p.lat),
                lon: a.from.lon.min(p.lon),
            },
            to: Place {
                lat: a.to.lat.max(p.lat),
                lon: a.to.lon.max(p.lon),
            },
        }))
    }
}

/// What a link or something that was typed means
#[derive(Debug, Clone, PartialEq)]
pub enum Wanted {
    At(Place, Option<f64>),
    Search(String),
}

/// `geo:38.7,-9.1?z=12`, or with `q` for something to search for (RFC 5870, and what others have
/// added to it)
pub fn read_link(link: &str) -> Option<Wanted> {
    let (scheme, rest) = link.split_once(':')?;
    if !scheme.eq_ignore_ascii_case("geo") {
        return None;
    }
    let (at, query) = rest.split_once('?').unwrap_or((rest, ""));
    let entry = |name: &str| {
        let mut entries = query.split('&').filter_map(|e| e.split_once('='));
        let (_, value) = entries.find(|(key, _)| *key == name)?;
        Some(byo_kit::uri::decode(&value.replace('+', " ")))
    };
    let mut numbers = at.split(';').next()?.split(',').map(str::trim);
    let lat = numbers.next()?.parse::<f64>().ok()?;
    let lon = numbers.next()?.parse::<f64>().ok()?;
    let place = Place::new(lat, lon)?;
    let zoom = entry("z").and_then(|z| z.parse::<f64>().ok());
    let zoom = zoom.filter(|z| z.is_finite());
    let search = entry("q").filter(|q| !q.trim().is_empty());
    match search {
        // `q=1.5,2.5(A name)` is a place, too.
        Some(text) => {
            let numbers = text.split('(').next().unwrap_or_default();
            match read_place(numbers) {
                Some(place) => Some(Wanted::At(place, zoom)),
                None => Some(Wanted::Search(text.trim().to_owned())),
            }
        }
        None => Some(Wanted::At(place, zoom)),
    }
}

/// Two numbers in degrees, such as `38.7, -9.1` or `38.7° N 9.1° W`
pub fn read_place(text: &str) -> Option<Place> {
    let text = text.replace([',', ';', '°'], " ").to_uppercase();
    // The letters can be right after the numbers.
    let mut spaced = String::new();
    for c in text.chars() {
        match c {
            'N' | 'S' | 'E' | 'W' => spaced.extend([' ', c, ' ']),
            _ => spaced.push(c),
        }
    }
    let mut numbers = Vec::new();
    let mut letters = Vec::new();
    for word in spaced.split_whitespace() {
        match word {
            "N" | "S" | "E" | "W" => letters.push(word.to_owned()),
            _ => {
                let is_plain = |c: char| c.is_ascii_digit() || matches!(c, '.' | '-' | '+');
                let number = word.chars().all(is_plain).then(|| word.parse::<f64>());
                numbers.push(number?.ok()?);
            }
        }
    }
    let &[lat, lon] = &numbers[..] else {
        return None;
    };
    match letters.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => Place::new(lat, lon),
        [ns @ ("N" | "S"), ew @ ("E" | "W")] => {
            let sign = |is_negative: bool| if is_negative { -1.0 } else { 1.0 };
            Place::new(lat * sign(ns == "S"), lon * sign(ew == "W"))
        }
        _ => None,
    }
}

const MILE: f64 = 1609.344;
const FOOT: f64 = 0.3048;

/// How far something is, for people
pub fn distance(meters: f64, is_imperial: bool) -> String {
    let (large, small, name, small_name, limit) = match is_imperial {
        true => (MILE, FOOT, "mi", "ft", 0.1 * MILE),
        false => (1000.0, 1.0, "km", "m", 1000.0),
    };
    if meters < limit {
        let step = if meters / small < 100.0 { 5.0 } else { 10.0 };
        let shown = (meters / small / step).round() * step;
        return format!("{shown:.0} {small_name}");
    }
    match meters / large {
        far if far < 10.0 => format!("{far:.1} {name}"),
        far => format!("{far:.0} {name}"),
    }
}

/// How long it takes
pub fn duration(seconds: f64) -> String {
    let minutes = (seconds / 60.0).round().max(1.0) as u64;
    match (minutes / 60, minutes % 60) {
        (0, minutes) => format!("{minutes} min"),
        (hours, 0) => format!("{hours} h"),
        (hours, minutes) => format!("{hours} h {minutes} min"),
    }
}

/// A round length that isn't wider than `most` pixels: what it is called, and how wide it is
pub fn scale_bar(meters_per_pixel: f64, most: f64, is_imperial: bool) -> (String, f64) {
    let longest = meters_per_pixel * most;
    let (unit, name) = match (is_imperial, longest) {
        (true, m) if m >= MILE => (MILE, "mi"),
        (true, _) => (FOOT, "ft"),
        (false, m) if m >= 1000.0 => (1000.0, "km"),
        (false, _) => (1.0, "m"),
    };
    let most = (longest / unit).max(1e-6);
    let power = 10f64.powf(most.log10().floor());
    let steps = [5.0, 2.0, 1.0].map(|s| s * power);
    let round = steps.into_iter().find(|s| *s <= most).unwrap_or(power);
    (format!("{round} {name}"), round * unit / meters_per_pixel)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: Size = (800.0, 600.0);

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn projection() {
        let lisbon = Place::new(38.7223, -9.1393).unwrap();
        let point = lisbon.point();
        let back = point.place();
        assert!(close(back.lat, lisbon.lat) && close(back.lon, lisbon.lon));
        // With the formula of the OpenStreetMap wiki
        let tile = ((point.x * 4096.0) as i64, (point.y * 4096.0) as i64);
        assert_eq!(tile, (1944, 1569));
        let middle = Place::new(0.0, 0.0).unwrap().point();
        assert!(close(middle.x, 0.5) && close(middle.y, 0.5));
        let north = Place::new(90.0, 180.0).unwrap().point();
        assert!(close(north.x, 1.0) && north.y.abs() < 1e-6);
        assert_eq!(Place::new(91.0, 0.0), None);
        assert_eq!(Place::new(f64::NAN, 0.0), None);
        // Around the world
        assert!(close(Point { x: 1.25, y: 0.5 }.place().lon, -90.0));
    }

    #[test]
    fn screen() {
        let camera = Camera::at(Place::new(50.0, 10.0).unwrap(), 7.5);
        let at = (100.0, 420.0);
        let point = camera.to_world(at, SIZE);
        let back = camera.to_screen(point, SIZE);
        assert!(close(back.0, at.0) && close(back.1, at.1));

        // What is between the fingers stays there.
        let larger = camera.zoomed(9.0, at, (130.0, 400.0), SIZE);
        let now = larger.to_screen(point, SIZE);
        assert!(close(now.0, 130.0) && close(now.1, 400.0), "{now:?}");

        let moved = camera.moved((10.0, -5.0));
        let now = moved.to_screen(point, SIZE);
        assert!(close(now.0, 110.0) && close(now.1, 415.0), "{now:?}");

        // A place is shown where one is, also after going around the world.
        let far = Camera { x: 3.51, ..camera };
        let near = far.to_screen_near(Point { x: 0.51, y: 0.5 }, SIZE);
        assert!(close(near.0, 400.0));
    }

    #[test]
    fn edges() {
        assert!(close(Camera::least((900.0, 1024.0)), 2.0));
        assert!(close(Camera::least((900.0, 100.0)), 0.0));
        let camera = Camera {
            x: 0.2,
            y: 0.01,
            zoom: 2.0,
        };
        let within = camera.within((900.0, 512.0));
        assert!(close(within.y, 0.25) && close(within.x, 0.2));
        let small = Camera {
            zoom: 0.0,
            ..camera
        };
        assert!(close(small.within((900.0, 512.0)).y, 0.5));
    }

    #[test]
    fn areas() {
        let place = |lat, lon| Place::new(lat, lon).unwrap();
        let area = Area::around(&[place(38.0, -9.0), place(41.0, -8.0), place(40.0, -9.5)]);
        let area = area.unwrap();
        assert_eq!((area.from.lon, area.to.lat), (-9.5, 41.0));
        let camera = Camera::showing(area, SIZE, 19.0);
        for corner in [area.from, area.to] {
            let (x, y) = camera.to_screen(corner.point(), SIZE);
            assert!((0.0..SIZE.0).contains(&x) && (0.0..SIZE.1).contains(&y));
        }
        let one = Area::around(&[place(38.0, -9.0)]).unwrap();
        assert_eq!(Camera::showing(one, SIZE, 17.0).zoom, 17.0);
        let fiji = Area {
            from: place(-20.0, 177.0),
            to: place(-16.0, -178.0),
        };
        let camera = Camera::showing(fiji, SIZE, 19.0);
        assert!(camera.zoom > 5.0, "{camera:?}");
        assert_eq!(Area::around(&[]), None);
    }

    #[test]
    fn links() {
        let at = |lat, lon, zoom| Some(Wanted::At(Place { lat, lon }, zoom));
        assert_eq!(read_link("geo:38.7,-9.1"), at(38.7, -9.1, None));
        assert_eq!(
            read_link("GEO:38.7,-9.1,12;u=35?z=12"),
            at(38.7, -9.1, Some(12.0))
        );
        assert_eq!(
            read_link("geo:0,0?q=Rua%20Nova+5"),
            Some(Wanted::Search("Rua Nova 5".into()))
        );
        assert_eq!(
            read_link("geo:0,0?q=1.5,2.5(Here)"),
            at(1.5, 2.5, None),
            "with a name"
        );
        for wrong in ["geo:", "geo:a,b", "geo:99,0", "http://a", "geo:1"] {
            assert_eq!(read_link(wrong), None, "{wrong}");
        }
        let place = Place::new(38.7, -9.1).unwrap();
        assert_eq!(
            read_link(&place.link(12.4)),
            at(38.7, -9.1, Some(12.0)),
            "ours"
        );
    }

    #[test]
    fn typed_places() {
        let is = |text: &str, lat: f64, lon: f64| {
            assert_eq!(read_place(text), Place::new(lat, lon), "{text}");
        };
        is("38.7, -9.1", 38.7, -9.1);
        is("38.7 -9.1", 38.7, -9.1);
        is("38.7° N, 9.1° W", 38.7, -9.1);
        is("33.9S 151.2E", -33.9, 151.2);
        for text in [
            "",
            "12",
            "12 Main Street",
            "1 2 3",
            "99, 1",
            "inf nan",
            "5 E",
        ] {
            assert_eq!(read_place(text), None, "{text}");
        }
    }

    #[test]
    fn lengths() {
        assert_eq!(distance(43.0, false), "45 m");
        assert_eq!(distance(456.0, false), "460 m");
        assert_eq!(distance(3456.0, false), "3.5 km");
        assert_eq!(distance(34567.0, false), "35 km");
        assert_eq!(distance(100.0, true), "330 ft");
        assert_eq!(distance(1609.344, true), "1.0 mi");
        assert_eq!(duration(20.0), "1 min");
        assert_eq!(duration(3600.0), "1 h");
        assert_eq!(duration(8000.0), "2 h 13 min");

        let (label, width) = scale_bar(10.0, 100.0, false);
        assert_eq!((label.as_str(), width), ("1 km", 100.0));
        let (label, width) = scale_bar(7.0, 100.0, false);
        assert_eq!(label, "500 m");
        assert!(width <= 100.0 && width > 40.0);
        assert_eq!(scale_bar(0.3, 100.0, true).0, "50 ft");
    }
}
