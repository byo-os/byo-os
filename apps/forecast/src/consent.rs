//! The question before something is sent to a server for the first time.
//!
//! Where someone lives or travels to is in what is asked for. So nobody is asked online before this was
//! answered, for each of the two servers by itself. `byo-weather` checks that again. The answer is only for
//! the computer that was named in the question.

use byo_kit::consent::Question;
use byo_kit::page::{Page, cut};
use byo_kit::{tr, trc};

use super::APP;

/// What would be sent now
#[derive(Debug, Clone, PartialEq)]
pub enum About {
    /// What was typed
    Search(String),
    /// Where the place with this name is
    Forecast(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Consent {
    pub host: String,
    pub about: About,
    pub shows_more: bool,
}

impl Consent {
    /// What `byo-weather` calls it
    pub fn what(&self) -> &'static str {
        match self.about {
            About::Search(_) => "search",
            About::Forecast(_) => "forecast",
        }
    }

    fn title(&self) -> &'static str {
        match self.about {
            About::Search(_) => tr!("Search online?"),
            About::Forecast(_) => tr!("Get forecasts online?"),
        }
    }

    fn text(&self) -> String {
        let host = &self.host;
        // Who runs those that are used if nobody has set something else
        match (&self.about, &**host) {
            (About::Search(text), "nominatim.openstreetmap.org") => tr!(
                "Your search text “{text}” and your IP address are sent to {host}, a server of the OpenStreetMap \
                 Foundation. Nothing is sent until you agree.",
                text = cut(text, 60),
                host
            ),
            (About::Search(text), _) => tr!(
                "Your search text “{text}” and your IP address are sent to {host}. Nothing is sent until you agree.",
                text = cut(text, 60),
                host
            ),
            (About::Forecast(place), "api.met.no") => tr!(
                "The location of {place}, rounded to about a kilometer, and your IP address are sent to {host}, a \
                 server of the Norwegian Meteorological Institute. Nothing is sent until you agree.",
                place = cut(place, 60),
                host
            ),
            (About::Forecast(place), _) => tr!(
                "The location of {place}, rounded to about a kilometer, and your IP address are sent to {host}. \
                 Nothing is sent until you agree.",
                place = cut(place, 60),
                host
            ),
        }
    }

    fn more(&self) -> &'static str {
        match self.about {
            About::Search(_) => {
                tr!(
                    "If you agree, this server also receives your later searches. Each request includes \
                 the languages you read and the name of this app. Nothing is sent while you type."
                )
            }
            About::Forecast(_) => {
                tr!(
                    "If you agree, forecasts are requested from this server for each place while it’s \
                 shown here or in the menu bar, at most every half hour. Requests include the name \
                 of this app. The names of your places aren’t sent, and your own location isn’t \
                 looked up."
                )
            }
        }
    }

    fn yes(&self) -> &'static str {
        match self.about {
            About::Search(_) => trc!("button", "Search"),
            About::Forecast(_) => tr!("Get Forecast"),
        }
    }

    /// Show it, or show it again.
    pub fn ask(&self, page: &mut Page, is_new: bool) {
        let question = Question {
            app: APP,
            title: self.title(),
            text: &self.text(),
            more: self.more(),
            shows_more: self.shows_more,
            yes: self.yes(),
        };
        match is_new {
            true => question.open(page, ""),
            false => question.draw(page),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_it_says() {
        let of = |host: &str, about| Consent {
            host: host.into(),
            about,
            shows_more: false,
        };
        let text = of(
            "nominatim.openstreetmap.org",
            About::Search("Lisboa".into()),
        )
        .text();
        assert!(
            text.starts_with("Your search text “Lisboa” and your IP address"),
            "{text}"
        );
        assert!(text.contains("a server of the OpenStreetMap Foundation"));
        let forecast = of("api.met.no", About::Forecast("Lisboa".into()));
        let text = forecast.text();
        assert!(text.contains("to about a kilometer"), "{text}");
        assert!(
            text.contains("to api.met.no, a server of the Norwegian Met"),
            "{text}"
        );
        assert_eq!(forecast.what(), "forecast");
        let text = of("weather.example.org", About::Forecast("Lisboa".into())).text();
        assert!(
            text.contains("sent to weather.example.org. Nothing"),
            "{text}"
        );
    }
}
