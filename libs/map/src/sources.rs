//! Who is asked for the map and for places, unless someone has set something else. All programs that show maps have the same
//! settings, those of Maps.

use crate::canvas;

/// The domain of the settings
pub const DOMAIN: &str = "maps";
/// What people get to read about the data
pub const COPYRIGHT: &str = "https://www.openstreetmap.org/copyright";

pub const SETTINGS: [(&str, &str); 6] = [
    ("vector-tiles", "https://tiles.openfreemap.org/planet"),
    (
        "vector-tiles-credit",
        // Not translated, as this is how they want to be named
        "OpenFreeMap © OpenMapTiles © OpenStreetMap contributors",
    ),
    ("tiles", "https://tile.openstreetmap.org/{z}/{x}/{y}.png"),
    ("tiles-credit", "© OpenStreetMap contributors"),
    ("tiles-max-zoom", "19"),
    ("search", "https://nominatim.openstreetmap.org"),
];

/// What we draw ourselves can be looked at closer than pictures.
const CLOSEST: f64 = 20.0;
const PICTURES: f64 = 19.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Sources {
    /// Where the data of the map is that we draw, and who has made it
    pub shapes: String,
    pub shapes_credit: String,
    /// The same for the pictures of the classic map, with how close they go
    pub pictures: String,
    pub pictures_credit: String,
    pub most: f64,
    pub search: String,
}

impl Default for Sources {
    fn default() -> Self {
        let of = |key: &str| {
            let found = SETTINGS.iter().find(|(k, _)| *k == key);
            found.map_or(String::new(), |(_, value)| (*value).to_owned())
        };
        Self {
            shapes: of("vector-tiles"),
            shapes_credit: of("vector-tiles-credit"),
            pictures: of("tiles"),
            pictures_credit: of("tiles-credit"),
            most: PICTURES,
            search: of("search"),
        }
    }
}

impl Sources {
    /// Returns whether it is one of these settings.
    pub fn learn(&mut self, key: &str, value: &str) -> bool {
        let place = match key {
            "vector-tiles" => &mut self.shapes,
            "vector-tiles-credit" => &mut self.shapes_credit,
            "tiles" => &mut self.pictures,
            "tiles-credit" => &mut self.pictures_credit,
            "search" => &mut self.search,
            "tiles-max-zoom" => {
                let most = value.parse::<f64>().ok().filter(|z| z.is_finite());
                let highest = f64::from(canvas::LEVELS - 1);
                self.most = most.unwrap_or(PICTURES).round().clamp(1.0, highest);
                return true;
            }
            _ => return false,
        };
        value.clone_into(place);
        true
    }

    /// Who has made the map
    pub fn credit(&self, is_classic: bool) -> &str {
        match is_classic {
            true => &self.pictures_credit,
            false => &self.shapes_credit,
        }
    }

    /// The highest zoom
    pub fn closest(&self, is_classic: bool) -> f64 {
        if is_classic { self.most } else { CLOSEST }
    }
}
