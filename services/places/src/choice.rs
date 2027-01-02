//! A place that someone has chosen.

use byo::Prop;
use byo_kit::out::val;
use byo_kit::props::{get, number};
use byo_map::geo::Place;
use byo_map::search::Spot;

use crate::marks;

/// The smallest and the largest circle that people can choose, in meters
const RADII: (f64, f64) = (50.0, 100_000.0);
/// How many steps the slider has
pub const STEPS: f64 = 100.0;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Choice {
    pub place: Option<Place>,
    pub name: String,
    pub address: String,
    /// Only if the app has asked for one
    pub radius: Option<f64>,
}

impl Choice {
    /// What an app says about it
    pub fn read(props: &[Prop]) -> Self {
        let text = |name| get(props, name).unwrap_or_default().to_owned();
        let radius = number(props, "radius").filter(|r| r.is_finite());
        Self {
            place: marks::place(props),
            name: text("name"),
            address: text("address"),
            radius: radius.map(|r| r.clamp(RADII.0, RADII.1)),
        }
    }

    pub fn of(spot: &Spot, radius: Option<f64>) -> Self {
        Self {
            place: Some(spot.place),
            name: spot.name.clone(),
            address: spot.detail.clone(),
            radius,
        }
    }

    /// Somewhere that nobody knows anything about yet
    pub fn at(place: Place, radius: Option<f64>) -> Self {
        Self {
            place: Some(place),
            radius,
            ..Self::default()
        }
    }

    pub fn spot(&self) -> Option<Spot> {
        let mut spot = Spot::at(self.place?);
        if !self.name.is_empty() {
            spot.name.clone_from(&self.name);
        }
        spot.detail.clone_from(&self.address);
        Some(spot)
    }

    /// What people get to read
    pub fn label(&self) -> Option<String> {
        let texts = [&self.name, &self.address];
        let text = texts.into_iter().find(|t| !t.is_empty()).cloned();
        text.or_else(|| self.place.map(Place::label))
    }

    /// What the app is told
    pub fn told(&self) -> Vec<Prop> {
        let mut props: Vec<Prop> = self.place.map(marks::said).unwrap_or_default();
        props.push(val("name", &*self.name));
        props.push(val("address", &*self.address));
        props.extend(self.radius.map(|r| val("radius", format!("{r:.0}"))));
        props
    }

    /// Where the slider is. Each step makes it larger by the same share.
    pub fn step(&self) -> Option<f64> {
        let share = (self.radius? / RADII.0).ln() / (RADII.1 / RADII.0).ln();
        Some((share * STEPS).round())
    }

    pub fn set_step(&mut self, step: f64) {
        let share = step.clamp(0.0, STEPS) / STEPS;
        let radius = RADII.0 * (RADII.1 / RADII.0).powf(share);
        // Two digits are enough for everyone.
        let unit = 10_f64.powf(radius.log10().floor() - 1.0);
        self.radius = Some((radius / unit).round() * unit);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_told() {
        let props = [
            val("latitude", "38.7"),
            val("longitude", "-9.1"),
            val("radius", "1"),
        ];
        let choice = Choice::read(&props);
        assert_eq!(choice.radius, Some(50.0));
        assert_eq!(choice.label().as_deref(), Some("38.70000, -9.10000"));
        let told = choice.told();
        assert_eq!(get(&told, "latitude"), Some("38.700000"));
        assert_eq!(get(&told, "name"), Some(""));
        assert_eq!(get(&told, "radius"), Some("50"));
        // Nowhere isn't a place.
        let props = [val("latitude", "91"), val("longitude", "0")];
        assert_eq!(Choice::read(&props).label(), None);
    }

    #[test]
    fn steps_of_the_radius() {
        let mut choice = Choice {
            radius: Some(1.0),
            ..Choice::default()
        };
        for (step, radius) in [(0.0, 50.0), (50.0, 2200.0), (100.0, 100_000.0)] {
            choice.set_step(step);
            assert!((choice.radius.unwrap() - radius).abs() < 0.01, "{choice:?}");
            assert_eq!(choice.step(), Some(step));
        }
    }
}
