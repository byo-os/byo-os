//! The places that someone has added, in a file.

use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// Where something is, in hundredths of a degree, which is about a kilometer. More than that is
/// never kept, nor sent to anyone, as this is the only type for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct At {
    pub lat: i32,
    pub lon: i32,
}

impl At {
    pub fn new(lat: f64, lon: f64) -> Option<Self> {
        let is_there = lat.abs() <= 90.0 && lon.abs() <= 180.0;
        // Cut off, but 59.91 isn't exactly that as a number.
        let cut = |n: f64| (n * 100.0 + n.signum() * 1e-6).trunc() as i32;
        is_there.then(|| Self {
            lat: cut(lat),
            lon: cut(lon),
        })
    }

    pub fn degrees(self) -> (f64, f64) {
        (f64::from(self.lat) / 100.0, f64::from(self.lon) / 100.0)
    }

    /// With two decimals
    pub fn text(self) -> (String, String) {
        let one = |n: i32| {
            let sign = if n < 0 { "-" } else { "" };
            let n = n.abs();
            format!("{sign}{}.{:02}", n / 100, n % 100)
        };
        (one(self.lat), one(self.lon))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    /// Such as `place-1`, which is also that of its object
    pub id: String,
    pub label: String,
    /// Where that is, such as a country
    pub detail: String,
    pub at: At,
    /// Its time zone, or nothing if that isn't known
    pub zone: String,
}

/// All of them, in order
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Places {
    pub all: Vec<Place>,
    /// The one that the menu bar shows
    chosen: String,
}

pub fn path() -> PathBuf {
    let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let data = data.filter(|d| d.is_absolute());
    let data = data.unwrap_or_else(|| byo_kit::folders::home().join(".local/share"));
    data.join("byo-os/weather/places.json")
}

/// Either all of it is there afterwards, or what was there before.
pub fn write(path: &Path, text: &str) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let new = path.with_file_name(format!(".{name}.new"));
    std::fs::write(&new, text)?;
    std::fs::rename(&new, path)
}

impl Places {
    pub fn find(&self, id: &str) -> Option<&Place> {
        self.all.iter().find(|p| p.id == id)
    }

    /// The first one, unless someone has chosen another
    pub fn chosen(&self) -> Option<&Place> {
        self.find(&self.chosen).or(self.all.first())
    }

    pub fn choose(&mut self, id: &str) {
        id.clone_into(&mut self.chosen);
    }

    /// Returns its ID. One that is there already isn't added again.
    pub fn add(&mut self, label: &str, detail: &str, at: At, zone: String) -> String {
        if let Some(old) = self.all.iter().find(|p| p.at == at) {
            return old.id.clone();
        }
        let used: BTreeSet<_> = self.all.iter().map(|p| p.id.as_str()).collect();
        let mut ids = (1..).map(|n| format!("place-{n}"));
        let id = ids.find(|id| !used.contains(id.as_str()));
        let id = id.expect("there are always more numbers");
        self.all.push(Place {
            id: id.clone(),
            label: label.to_owned(),
            detail: detail.to_owned(),
            at,
            zone,
        });
        id
    }

    pub fn remove(&mut self, id: &str) {
        self.all.retain(|p| p.id != id);
        // Another one can get this ID later.
        if self.chosen == id {
            self.chosen.clear();
        }
    }

    /// Have them in this order. Those that aren't mentioned come last.
    pub fn arrange(&mut self, ids: &[&str]) {
        let place = |p: &Place| ids.iter().position(|id| *id == p.id).unwrap_or(ids.len());
        self.all.sort_by_key(place);
    }

    pub fn parse(text: &str) -> Option<Self> {
        let all: Value = serde_json::from_str(text).ok()?;
        let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        let place = |value: &Value| {
            Some(Place {
                id: value["id"].as_str().filter(|id| is_id(id))?.to_owned(),
                label: value["label"].as_str()?.to_owned(),
                detail: text(&value["detail"]),
                at: At::new(value["lat"].as_f64()?, value["lon"].as_f64()?)?,
                zone: text(&value["zone"]),
            })
        };
        Some(Self {
            all: all["places"].as_array()?.iter().filter_map(place).collect(),
            chosen: text(&all["chosen"]),
        })
    }

    pub fn show(&self) -> String {
        let places = self.all.iter().map(|p| {
            let (lat, lon) = p.at.degrees();
            json!({ "id": p.id, "label": p.label, "detail": p.detail, "lat": lat, "lon": lon, "zone": p.zone })
        });
        let places: Vec<_> = places.collect();
        let all = json!({ "places": places, "chosen": self.chosen });
        format!("{all:#}\n")
    }
}

/// They are written into commands as they are.
fn is_id(id: &str) -> bool {
    let number = id.strip_prefix("place-");
    number.is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_roughly() {
        let text = |lat, lon| At::new(lat, lon).unwrap().text();
        assert_eq!(
            text(38.707_751, -9.136_592),
            ("38.70".into(), "-9.13".into())
        );
        assert_eq!(text(59.91, -0.05), ("59.91".into(), "-0.05".into()));
        assert_eq!(text(-0.001, 180.0), ("0.00".into(), "180.00".into()));
        assert_eq!(At::new(91.0, 0.0), None);
        assert_eq!(At::new(f64::NAN, 0.0), None);
        // What was read from the file is the same as before.
        for n in -9000..=9000 {
            let at = At { lat: n, lon: n };
            let (lat, lon) = at.degrees();
            assert_eq!(At::new(lat, lon), Some(at));
        }
    }

    #[test]
    fn a_list() {
        let mut places = Places::default();
        let at = |lat| At::new(lat, 0.0).unwrap();
        let zone = || "Europe/Lisbon".to_owned();
        assert_eq!(places.add("A", "x", at(1.0), zone()), "place-1");
        assert_eq!(places.add("B", "", at(2.0), String::new()), "place-2");
        assert_eq!(places.add("B again", "", at(2.0), zone()), "place-2");
        assert_eq!(places.chosen().unwrap().label, "A");
        places.choose("place-2");
        places.arrange(&["place-2"]);
        assert_eq!(places.all[0].label, "B");
        assert_eq!(Places::parse(&places.show()), Some(places.clone()));
        places.remove("place-2");
        // The number is free again, and the other one counts now.
        assert_eq!(places.chosen().unwrap().label, "A");
        assert_eq!(places.add("C", "", at(3.0), zone()), "place-2");
        assert_eq!(places.chosen().unwrap().label, "A");
        let odd = r#"{"places":[{"id":"x y","label":"a","lat":1,"lon":2},5]}"#;
        assert_eq!(Places::parse(odd), Some(Places::default()));
        assert_eq!(Places::parse("no"), None);
    }
}
