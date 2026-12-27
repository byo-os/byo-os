//! What is still there the next time: favorites, what was looked for, and what was shown.

use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::geo::{Area, Camera, Place};
use crate::web::Spot;

/// How many places that were looked for are kept
const RECENT: usize = 30;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Saved {
    pub favorites: Vec<Spot>,
    /// The last one is first.
    pub recent: Vec<Spot>,
    /// What was shown in the end
    pub last: Option<(Place, f64)>,
}

pub fn path() -> PathBuf {
    let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let data = data.filter(|d| d.is_absolute());
    let data = data.unwrap_or_else(|| byo_kit::folders::home().join(".local/share"));
    data.join("byo-os/maps/places.json")
}

fn write_spot(spot: &Spot) -> Value {
    let Place { lat, lon } = spot.place;
    let mut value = json!({ "name": spot.name, "detail": spot.detail, "lat": lat, "lon": lon });
    if let Some(Area { from, to }) = spot.area {
        value["area"] = json!([from.lat, from.lon, to.lat, to.lon]);
    }
    value
}

fn read_place(value: &Value) -> Option<Place> {
    Place::new(value["lat"].as_f64()?, value["lon"].as_f64()?)
}

fn read_spot(value: &Value) -> Option<Spot> {
    let area = value["area"].as_array().and_then(|sides| {
        let sides: Vec<f64> = sides.iter().filter_map(Value::as_f64).collect();
        let &[south, west, north, east] = &sides[..] else {
            return None;
        };
        Some(Area {
            from: Place::new(south, west)?,
            to: Place::new(north, east)?,
        })
    });
    Some(Spot {
        name: value["name"].as_str()?.to_owned(),
        detail: value["detail"].as_str().unwrap_or_default().to_owned(),
        place: read_place(value)?,
        area,
    })
}

impl Saved {
    fn parse(text: &str) -> Option<Self> {
        let all: Value = serde_json::from_str(text).ok()?;
        let spots = |name: &str| -> Vec<Spot> {
            let spots = all[name].as_array().into_iter().flatten();
            spots.filter_map(read_spot).collect()
        };
        let last = &all["last"];
        let zoom = last["zoom"].as_f64().filter(|z| (0.0..=30.0).contains(z));
        all.is_object().then(|| Self {
            favorites: spots("favorites"),
            recent: spots("recent"),
            last: read_place(last).zip(zoom),
        })
    }

    fn write(&self) -> String {
        let spots = |all: &[Spot]| all.iter().map(write_spot).collect::<Vec<_>>();
        let mut all = json!({
            "favorites": spots(&self.favorites),
            "recent": spots(&self.recent),
        });
        if let Some((Place { lat, lon }, zoom)) = self.last {
            all["last"] = json!({ "lat": lat, "lon": lon, "zoom": zoom });
        }
        format!("{all:#}\n")
    }

    /// If the file has something else in it, it is kept under another name.
    pub fn load(path: &Path) -> Self {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) => {
                if e.kind() != io::ErrorKind::NotFound {
                    tracing::warn!("can't read {}: {e}", path.display());
                    aside(path);
                }
                return Self::default();
            }
        };
        Self::parse(&text).unwrap_or_else(|| {
            tracing::warn!("{} makes no sense", path.display());
            aside(path);
            Self::default()
        })
    }

    pub fn store(&self, path: &Path) -> io::Result<()> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let new = path.with_extension("new");
        let mut file = std::fs::File::create(&new)?;
        file.write_all(self.write().as_bytes())?;
        file.sync_all()?;
        std::fs::rename(new, path)
    }

    pub fn add_recent(&mut self, spot: &Spot) {
        self.recent.retain(|s| s.place != spot.place);
        self.recent.insert(0, spot.clone());
        self.recent.truncate(RECENT);
    }

    pub fn favorite(&self, place: Place) -> Option<usize> {
        self.favorites.iter().position(|s| s.place == place)
    }
}

fn aside(path: &Path) {
    let kept = path.with_extension(format!("broken-{}", crate::cache::now()));
    if let Err(e) = std::fs::rename(path, &kept) {
        tracing::warn!("can't keep it as {}: {e}", kept.display());
    }
}

/// What is shown at first: where it was the last time, or all of the world
pub fn start(saved: &Saved) -> Camera {
    match saved.last {
        Some((place, zoom)) => Camera::at(place, zoom),
        None => Camera {
            x: 0.5,
            y: 0.36,
            zoom: 2.0,
            ..Camera::default()
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spot(name: &str, lat: f64) -> Spot {
        Spot {
            name: name.to_owned(),
            ..Spot::at(Place { lat, lon: 1.25 })
        }
    }

    #[test]
    fn again_the_next_time() {
        let name = format!("byo-maps-saved-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let path = folder.join("places.json");
        assert_eq!(Saved::load(&path), Saved::default());
        let area = Area {
            from: Place { lat: 1.0, lon: 2.0 },
            to: Place { lat: 3.0, lon: 4.0 },
        };
        let mut saved = Saved {
            favorites: vec![Spot {
                area: Some(area),
                ..spot("“Home”\n", 5.123_456_789)
            }],
            last: Some((Place { lat: 1.5, lon: 2.5 }, 7.25)),
            ..Saved::default()
        };
        saved.add_recent(&spot("a", 1.0));
        saved.add_recent(&spot("b", 2.0));
        saved.add_recent(&spot("a again", 1.0));
        let names: Vec<_> = saved.recent.iter().map(|s| &*s.name).collect();
        assert_eq!(names, ["a again", "b"]);
        saved.store(&path).unwrap();
        assert_eq!(Saved::load(&path), saved);
        assert_eq!(saved.favorite(saved.favorites[0].place), Some(0));

        // Nothing is lost if someone has made a mistake in it.
        std::fs::write(&path, "{ oops").unwrap();
        assert_eq!(Saved::load(&path), Saved::default());
        let kept = std::fs::read_dir(&folder).unwrap().flatten();
        let mut kept = kept.filter_map(|e| std::fs::read_to_string(e.path()).ok());
        assert!(kept.any(|text| text == "{ oops"));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
