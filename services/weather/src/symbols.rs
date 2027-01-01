//! What the symbols of a forecast mean, in words and as an icon.
//!
//! The names are those of MET Norway, such as `lightrainshowersandthunder_day`. They are put together from
//! parts, so new ones that are made in the same way are understood, too.

use byo_kit::localized::source;
use byo_kit::{tr_later, tr_now};

#[derive(Debug, Clone, PartialEq)]
pub struct Symbol {
    pub text: String,
    /// Names for an `icon`
    pub icon: &'static str,
}

/// For what nobody knows
const UNKNOWN: &str = "sf:thermometer.medium fd:weather-none-available";

/// All texts that [`read`] makes, so that they can be translated
#[rustfmt::skip]
const TEXTS: [&str; 41] = [
    tr_later!("sky", "Clear"),
    tr_later!("Mostly clear"),
    tr_later!("Partly cloudy"),
    tr_later!("Cloudy"),
    tr_later!("Fog"),
    tr_later!("Rain"),
    tr_later!("Rain and thunder"),
    tr_later!("Rain showers"),
    tr_later!("Rain showers and thunder"),
    tr_later!("Light rain"),
    tr_later!("Light rain and thunder"),
    tr_later!("Light rain showers"),
    tr_later!("Light rain showers and thunder"),
    tr_later!("Heavy rain"),
    tr_later!("Heavy rain and thunder"),
    tr_later!("Heavy rain showers"),
    tr_later!("Heavy rain showers and thunder"),
    tr_later!("Sleet"),
    tr_later!("Sleet and thunder"),
    tr_later!("Sleet showers"),
    tr_later!("Sleet showers and thunder"),
    tr_later!("Light sleet"),
    tr_later!("Light sleet and thunder"),
    tr_later!("Light sleet showers"),
    tr_later!("Light sleet showers and thunder"),
    tr_later!("Heavy sleet"),
    tr_later!("Heavy sleet and thunder"),
    tr_later!("Heavy sleet showers"),
    tr_later!("Heavy sleet showers and thunder"),
    tr_later!("Snow"),
    tr_later!("Snow and thunder"),
    tr_later!("Snow showers"),
    tr_later!("Snow showers and thunder"),
    tr_later!("Light snow"),
    tr_later!("Light snow and thunder"),
    tr_later!("Light snow showers"),
    tr_later!("Light snow showers and thunder"),
    tr_later!("Heavy snow"),
    tr_later!("Heavy snow and thunder"),
    tr_later!("Heavy snow showers"),
    tr_later!("Heavy snow showers and thunder"),
];

fn symbol(text: &str, icon: &'static str) -> Symbol {
    let known = TEXTS.iter().find(|t| source(t) == text);
    Symbol {
        text: known.map_or(text, |t| tr_now!(t)).to_owned(),
        icon,
    }
}

/// The part of a name before what says whether it is at night
fn split(code: &str) -> (&str, bool) {
    let (name, when) = code.split_once('_').unwrap_or((code, ""));
    // With `polartwilight`, the sun doesn't rise.
    (name, matches!(when, "night" | "polartwilight"))
}

/// The same symbol for a whole day
pub fn by_day(code: &str) -> &str {
    split(code).0
}

pub fn read(code: &str) -> Symbol {
    let (name, is_night) = split(code);
    let pick = |day: &'static str, night: &'static str| if is_night { night } else { day };
    match name {
        "" => return symbol("", UNKNOWN),
        "clearsky" => {
            let icon = pick(
                "sf:sun.max.fill fd:weather-clear",
                "sf:moon.stars.fill fd:weather-clear-night",
            );
            return symbol("Clear", icon);
        }
        "fair" | "partlycloudy" => {
            let icon = pick(
                "sf:cloud.sun.fill fd:weather-few-clouds",
                "sf:cloud.moon.fill fd:weather-few-clouds-night",
            );
            let text = match name {
                "fair" => "Mostly clear",
                _ => "Partly cloudy",
            };
            return symbol(text, icon);
        }
        "cloudy" => return symbol("Cloudy", "sf:cloud.fill fd:weather-overcast"),
        "fog" => return symbol("Fog", "sf:cloud.fog.fill fd:weather-fog"),
        _ => {}
    }
    let (rest, has_thunder) = match name.strip_suffix("andthunder") {
        Some(rest) => (rest, true),
        None => (name, false),
    };
    let (rest, is_shower) = match rest.strip_suffix("showers") {
        Some(rest) => (rest, true),
        None => (rest, false),
    };
    let (strength, rest) = match (rest.strip_prefix("light"), rest.strip_prefix("heavy")) {
        // Two of the names have an s too many, and have to stay like that.
        (Some(rest), _) => (
            "Light",
            rest.strip_prefix('s')
                .filter(|r| r.starts_with('s'))
                .unwrap_or(rest),
        ),
        (_, Some(rest)) => ("Heavy", rest),
        _ => ("", rest),
    };
    let icon = match (rest, has_thunder, is_shower) {
        ("rain" | "sleet" | "snow", true, true) => pick(
            "sf:cloud.sun.bolt.fill fd:weather-storm",
            "sf:cloud.moon.bolt.fill fd:weather-storm",
        ),
        ("rain" | "sleet" | "snow", true, _) => "sf:cloud.bolt.rain.fill fd:weather-storm",
        ("rain", _, true) => pick(
            "sf:cloud.sun.rain.fill fd:weather-showers-scattered",
            "sf:cloud.moon.rain.fill fd:weather-showers-scattered",
        ),
        ("rain", ..) => match strength {
            "Light" => "sf:cloud.drizzle.fill fd:weather-showers-scattered",
            "Heavy" => "sf:cloud.heavyrain.fill fd:weather-showers",
            _ => "sf:cloud.rain.fill fd:weather-showers",
        },
        ("sleet", ..) => "sf:cloud.sleet.fill fd:weather-snow",
        ("snow", ..) => "sf:cloud.snow.fill fd:weather-snow",
        // Its name may still say something, but not to people.
        _ => return symbol("", UNKNOWN),
    };
    let mut text = match strength {
        "" => rest.to_owned(),
        strength => format!("{strength} {rest}"),
    };
    if is_shower {
        text += " showers";
    }
    if has_thunder {
        text += " and thunder";
    }
    let first = text[..1].to_uppercase();
    text.replace_range(..1, &first);
    symbol(&text, icon)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_of_them() {
        let is = |code: &str, text: &str, icon: &str| {
            let read = read(code);
            assert_eq!(read.text, text, "{code}");
            assert!(
                text.is_empty() || TEXTS.iter().any(|t| source(t) == text),
                "{text} isn't translated"
            );
            assert!(
                read.icon.starts_with(&format!("sf:{icon} ")),
                "{code}: {}",
                read.icon
            );
        };
        is("clearsky_day", "Clear", "sun.max.fill");
        is("clearsky_night", "Clear", "moon.stars.fill");
        is("fair_polartwilight", "Mostly clear", "cloud.moon.fill");
        is("partlycloudy_day", "Partly cloudy", "cloud.sun.fill");
        is("cloudy", "Cloudy", "cloud.fill");
        is("fog", "Fog", "cloud.fog.fill");
        is("lightrain", "Light rain", "cloud.drizzle.fill");
        is("heavyrain", "Heavy rain", "cloud.heavyrain.fill");
        is("rainshowers_night", "Rain showers", "cloud.moon.rain.fill");
        is("sleet", "Sleet", "cloud.sleet.fill");
        is(
            "heavysnowshowers_day",
            "Heavy snow showers",
            "cloud.snow.fill",
        );
        is("snowandthunder", "Snow and thunder", "cloud.bolt.rain.fill");
        let text = "Light sleet showers and thunder";
        is(
            "lightssleetshowersandthunder_day",
            text,
            "cloud.sun.bolt.fill",
        );
        let text = "Light snow showers and thunder";
        is(
            "lightssnowshowersandthunder_night",
            text,
            "cloud.moon.bolt.fill",
        );
        // Names that nobody has heard of
        for unknown in ["", "frogs", "lightfrogs_day", "light", "_day", "é"] {
            is(unknown, "", "thermometer.medium");
        }
        assert_eq!(by_day("rainshowers_night"), "rainshowers");
    }

    #[test]
    fn every_name_is_known() {
        let mut names = vec!["clearsky", "fair", "partlycloudy", "cloudy", "fog"];
        let all: Vec<String> = ["light", "", "heavy"]
            .iter()
            .flat_map(|s| ["rain", "sleet", "snow"].map(|k| format!("{s}{k}")))
            .flat_map(|n| [n.clone(), format!("{n}showers")])
            .flat_map(|n| [n.clone(), format!("{n}andthunder")])
            .collect();
        names.extend(all.iter().map(String::as_str));
        assert_eq!(names.len(), 41);
        assert!(names.iter().all(|n| read(n).icon != UNKNOWN));
    }
}
