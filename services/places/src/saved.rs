//! What people have chosen, and where the panel was. It is the same in all apps, and none of them gets to know it.

use std::path::PathBuf;

use byo_map::saved as maps;
use byo_map::search::Spot;

#[derive(Debug, Default)]
pub struct Saved {
    /// Where all this is kept. Nowhere, for tests
    folder: Option<PathBuf>,
    /// Only what was chosen here
    pub own: maps::Saved,
    /// Left and top of the panel
    pub panel: Option<(f64, f64)>,
}

pub fn folder() -> PathBuf {
    byo_kit::folders::data().join("byo-os/places")
}

fn read_place(text: &str) -> Option<(f64, f64)> {
    let (x, y) = text.trim().split_once(' ')?;
    let number = |text: &str| text.parse::<f64>().ok().filter(|n| n.is_finite());
    number(x).zip(number(y))
}

impl Saved {
    pub fn load(folder: PathBuf) -> Self {
        let panel = std::fs::read_to_string(folder.join("panel.txt")).unwrap_or_default();
        Self {
            own: maps::Saved::load(&folder.join("places.json")),
            panel: read_place(&panel),
            folder: Some(folder),
        }
    }

    /// Favorites and so on of the app Maps, which only it changes
    pub fn of_maps(&self) -> maps::Saved {
        match self.folder {
            Some(_) => maps::Saved::peek(&maps::path()),
            None => maps::Saved::default(),
        }
    }

    pub fn add(&mut self, spot: &Spot) {
        self.own.add_recent(spot);
        if let Some(folder) = &self.folder
            && let Err(e) = self.own.store(&folder.join("places.json"))
        {
            tracing::warn!("can't keep what was chosen: {e}");
        }
    }

    pub fn move_panel(&mut self, at: (f64, f64)) {
        self.panel = Some(at);
        if let Some(folder) = &self.folder
            && let Err(e) =
                byo_kit::files::store(&folder.join("panel.txt"), format!("{} {}\n", at.0, at.1))
        {
            tracing::warn!("can't keep where the panel is: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_of_the_panel() {
        assert_eq!(read_place("10 20.5\n"), Some((10.0, 20.5)));
        for wrong in ["", "10", "a b", "NaN 1"] {
            assert_eq!(read_place(wrong), None, "{wrong}");
        }
    }
}
