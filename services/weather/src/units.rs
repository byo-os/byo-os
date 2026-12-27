//! In what temperatures and so on are shown. What is kept is always in °C, m/s and mm.

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Units {
    pub is_fahrenheit: bool,
    pub speed: Speed,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Speed {
    Kilometers,
    Miles,
    Meters,
    Knots,
}

/// The country in what the system says about units, such as `US`
pub fn country() -> String {
    let names = ["LC_ALL", "LC_MEASUREMENT", "LANG"].map(std::env::var);
    let set = names.into_iter().flatten().find(|l| !l.is_empty());
    country_of(&set.unwrap_or_default())
}

fn country_of(locale: &str) -> String {
    let name = locale.split(['.', '@']).next().unwrap_or_default();
    let country = name.split_once('_').map_or("", |(_, country)| country);
    country.to_uppercase()
}

impl Units {
    /// What the settings say, where `auto` is what is usual in the country
    pub fn of(temperature: &str, wind: &str, country: &str) -> Self {
        const FAHRENHEIT: [&str; 9] = ["US", "LR", "BS", "BZ", "KY", "PW", "FM", "MH", "PR"];
        let is_fahrenheit = match temperature {
            "c" => false,
            "f" => true,
            _ => FAHRENHEIT.contains(&country),
        };
        let speed = match wind {
            "kmh" => Speed::Kilometers,
            "mph" => Speed::Miles,
            "ms" => Speed::Meters,
            "kn" => Speed::Knots,
            _ => match country {
                "GB" => Speed::Miles,
                "NO" | "SE" | "DK" | "FI" | "IS" | "RU" => Speed::Meters,
                _ if FAHRENHEIT.contains(&country) => Speed::Miles,
                _ => Speed::Kilometers,
            },
        };
        Self {
            is_fahrenheit,
            speed,
        }
    }

    pub fn temperature(self, celsius: f64) -> i32 {
        let value = match self.is_fahrenheit {
            true => celsius * 1.8 + 32.0,
            false => celsius,
        };
        value.round() as i32
    }

    pub fn temperature_unit(self) -> &'static str {
        if self.is_fahrenheit { "°F" } else { "°C" }
    }

    pub fn wind(self, meters: f64) -> i32 {
        let factor = match self.speed {
            Speed::Kilometers => 3.6,
            Speed::Miles => 2.236_936,
            Speed::Meters => 1.0,
            Speed::Knots => 1.943_844,
        };
        (meters * factor).round() as i32
    }

    pub fn wind_unit(self) -> &'static str {
        match self.speed {
            Speed::Kilometers => "km/h",
            Speed::Miles => "mph",
            Speed::Meters => "m/s",
            Speed::Knots => "kn",
        }
    }

    /// `0` if there isn't any worth mentioning
    pub fn rain(self, millimeters: f64) -> String {
        let text = match (self.is_fahrenheit, millimeters) {
            (true, mm) => format!("{:.2}", mm / 25.4),
            (_, mm) if mm < 9.95 => format!("{mm:.1}"),
            (_, mm) => format!("{mm:.0}"),
        };
        match text.trim_matches(['0', '.']) {
            "" => "0".to_owned(),
            _ => text,
        }
    }

    pub fn rain_unit(self) -> &'static str {
        if self.is_fahrenheit { "in" } else { "mm" }
    }
}

/// Where the wind comes from, such as `SW`
pub fn direction(degrees: f64) -> &'static str {
    const NAMES: [&str; 8] = ["N", "NE", "E", "SE", "S", "SW", "W", "NW"];
    NAMES[(degrees.rem_euclid(360.0) / 45.0).round() as usize % 8]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_usual_there() {
        let auto = |locale| Units::of("auto", "auto", &country_of(locale));
        let here = auto("pt_PT.UTF-8");
        assert_eq!((here.temperature_unit(), here.wind_unit()), ("°C", "km/h"));
        assert_eq!((here.temperature(-0.4), here.wind(10.0)), (0, 36));
        let there = auto("en_US.UTF-8");
        assert_eq!((there.temperature_unit(), there.wind_unit()), ("°F", "mph"));
        assert_eq!((there.temperature(20.0), there.wind(10.0)), (68, 22));
        assert_eq!(auto("en_GB").wind_unit(), "mph");
        assert_eq!(auto("nb_NO@x").wind_unit(), "m/s");
        assert_eq!(auto("C"), here);
        let own = Units::of("f", "kn", "PT");
        assert_eq!((own.temperature_unit(), own.wind(10.0)), ("°F", 19));
    }

    #[test]
    fn rain_and_directions() {
        let here = Units::of("c", "ms", "");
        let all = [0.0, 0.04, 0.6, 9.96, 20.4].map(|mm| here.rain(mm));
        assert_eq!(all, ["0", "0", "0.6", "10", "20"]);
        let there = Units::of("f", "mph", "");
        assert_eq!(
            (there.rain(25.4), there.rain(0.1)),
            ("1.00".into(), "0".into())
        );
        let all = [0.0, 225.0, 350.0, 100.0].map(direction);
        assert_eq!(all, ["N", "SW", "N", "E"]);
    }
}
