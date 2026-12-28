//! The question before something about a person is sent to a server for the first time.
//!
//! What someone looks for on a map, and where they want to go, says a lot about them. So nobody is asked
//! online before this was answered, for each of the two servers by itself. The answer is only for the
//! computer that was named in the question: with another one in the settings, it comes again.

use byo_kit::consent::Question;
use byo_kit::page::{Page, cut};

use super::APP;

/// What the settings have if nobody has allowed anything
pub const ASK: &str = "ask";

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Service {
    Search,
    Routes,
}

impl Service {
    /// The setting with the computer that may be asked
    pub fn key(self) -> &'static str {
        match self {
            Self::Search => "search-allowed",
            Self::Routes => "routes-allowed",
        }
    }

    /// That with its address
    pub fn server_key(self) -> &'static str {
        match self {
            Self::Search => "search",
            Self::Routes => "routes",
        }
    }
}

/// What would be sent now
#[derive(Debug, Clone, PartialEq)]
pub enum About {
    /// What was typed, and whether it says which part of the map can be seen
    Text(String, bool),
    Point,
    /// How many places
    Route(usize),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Consent {
    pub host: String,
    pub about: About,
    pub shows_more: bool,
}

/// Who runs those that are used if nobody has set something else
fn who(host: &str) -> &'static str {
    match host {
        "nominatim.openstreetmap.org" => ", a server run by the OpenStreetMap Foundation",
        "routing.openstreetmap.de" => {
            ", a server run by FOSSGIS, a German OpenStreetMap association. It logs requests"
        }
        _ => "",
    }
}

impl Consent {
    pub fn service(&self) -> Service {
        match self.about {
            About::Text(..) | About::Point => Service::Search,
            About::Route(_) => Service::Routes,
        }
    }

    fn title(&self) -> &'static str {
        match self.service() {
            Service::Search => "Search online?",
            Service::Routes => "Get directions online?",
        }
    }

    fn text(&self) -> String {
        let what = match &self.about {
            About::Text(text, false) => format!("“{}” is", cut(text, 60)),
            About::Text(text, true) => {
                let text = cut(text, 60);
                format!("“{text}” and roughly which part of the map you’re viewing are")
            }
            About::Point => "This exact location is".to_owned(),
            About::Route(2) => "The exact start and destination are".to_owned(),
            About::Route(count) => format!("The exact locations of all {count} places are"),
        };
        let (host, who) = (&self.host, who(&self.host));
        format!("{what} sent to {host}{who}. Nothing is sent until you agree.")
    }

    fn more(&self) -> &'static str {
        match self.service() {
            Service::Search => {
                "If you agree, later searches are also sent to this server, and the exact location for “What’s Here?”. \
                 Each request includes your languages, the part of the map in whole degrees, the name of this \
                 app and the IP address of your computer. Nothing is sent while you type."
            }
            Service::Routes => {
                "If you agree, the places of later directions are also sent to this server. Each request includes how you \
                 travel, the name of this app and the IP address of your computer. The names of \
                 the places aren’t sent."
            }
        }
    }

    fn yes(&self) -> &'static str {
        match self.service() {
            Service::Search => "Search",
            Service::Routes => "Get Directions",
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
        let usual = "nominatim.openstreetmap.org";
        let text = of(usual, About::Text("Lisboa".into(), true)).text();
        assert!(text.starts_with("“Lisboa” and roughly"), "{text}");
        assert!(text.contains("a server run by the OpenStreetMap Foundation"));
        let text = of("maps.example.org", About::Point).text();
        assert_eq!(
            text,
            "This exact location is sent to maps.example.org. Nothing is sent until you agree."
        );
        let route = of("routing.openstreetmap.de", About::Route(2));
        assert!(route.text().contains("logs requests"));
        assert_eq!(route.service(), Service::Routes);
        assert_ne!(Service::Routes.key(), Service::Search.key());
    }
}
