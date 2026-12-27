//! The question before something is sent to a server for the first time.
//!
//! Where someone lives or travels to is in what is asked for. So nobody is asked online before this was
//! answered, for each of the two servers by itself. `byo-weather` checks that again. The answer is only for
//! the computer that was named in the question.

use byo_kit::out::{flag, val};
use byo_kit::page::{Page, cut};

use super::APP;

pub const SHEET: &str = "consent";
pub const BODY: &str = "consent-body";
pub const YES: &str = "consent-yes";
pub const NO: &str = "consent-no";
pub const MORE: &str = "consent-more";

const WIDTH: usize = 420;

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

/// Who runs those that are used if nobody has set something else
fn who(host: &str) -> &'static str {
    match host {
        "nominatim.openstreetmap.org" => ", a server of the OpenStreetMap Foundation",
        "api.met.no" => ", a server of the Norwegian Meteorological Institute",
        _ => "",
    }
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
            About::Search(_) => "Search online?",
            About::Forecast(_) => "Get forecasts online?",
        }
    }

    fn text(&self) -> String {
        let what = match &self.about {
            About::Search(text) => {
                format!(
                    "Your search text “{}” and your IP address are",
                    cut(text, 60)
                )
            }
            About::Forecast(place) => format!(
                "The location of {}, rounded to about a kilometer, and your IP address are",
                cut(place, 60)
            ),
        };
        let (host, who) = (&self.host, who(&self.host));
        format!("{what} sent to {host}{who}. Nothing is sent until you agree.")
    }

    fn more(&self) -> &'static str {
        match self.about {
            About::Search(_) => {
                "If you agree, this server also receives your later searches. Each request includes \
                 the languages you read and the name of this app. Nothing is sent while you type."
            }
            About::Forecast(_) => {
                "If you agree, forecasts are requested from this server for each place while it’s \
                 shown here or in the menu bar, at most every half hour. Requests include the name \
                 of this app. The names of your places aren’t sent, and your own location isn’t \
                 looked up."
            }
        }
    }

    fn height(&self) -> usize {
        // About as many letters fit into a line.
        let lines = |text: &str, most: usize| text.chars().count().div_ceil(most);
        let more = match self.shows_more {
            true => 8 + 16 * lines(self.more(), 56),
            false => 0,
        };
        136 + 20 * lines(&self.text(), 50) + more
    }

    pub fn draw(&self, page: &mut Page) {
        let window = [
            val("title", self.title()),
            val("app-id", APP),
            val("parent", "w"),
            val("width", WIDTH.to_string()),
            val("height", self.height().to_string()),
            flag("fixed"),
            flag("sheet"),
            flag("modal"),
        ];
        let class = "w-full h-full flex-col gap-2 p-4 bg-surface rounded-concentric overflow-clip";
        let body = [
            val("class", class),
            val("events", "keydown"),
            flag("focusable"),
            // Another program can't answer for them.
            flag("only-people"),
        ];
        page.put_with("app-window", SHEET, &window, |page| {
            page.put_with("view", BODY, &body, |page| {
                let class = "text-base font-semibold text-fg w-full";
                page.text("consent-title", self.title(), class);
                page.text("consent-text", &self.text(), "text-sm text-fg w-full");
                let class = "text-xs text-fg-muted w-full";
                let once = "You’re only asked once. You can change this in Settings.";
                page.text("consent-once", once, class);
                if self.shows_more {
                    page.text("consent-all", self.more(), class);
                }
                page.view("consent-space", "flex-1", |_| ());
                self.buttons(page);
            });
        });
    }

    fn buttons(&self, page: &mut Page) {
        let class = "w-full shrink-0 flex-row items-center gap-2";
        page.view("consent-row", class, |page| {
            let label = match self.shows_more {
                true => "Show Less",
                false => "Show Details",
            };
            let props = [val("label", label), val("variant", "ghost")];
            page.put("button", MORE, &props);
            page.view("consent-between", "flex-1", |_| ());
            page.put("button", NO, &[val("label", "Cancel")]);
            let label = match self.about {
                About::Search(_) => "Search",
                About::Forecast(_) => "Get Forecast",
            };
            let props = [val("label", label), val("variant", "primary")];
            page.put("button", YES, &props);
        });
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
        let mut forecast = of("api.met.no", About::Forecast("Lisboa".into()));
        let text = forecast.text();
        assert!(text.contains("to about a kilometer"), "{text}");
        assert!(
            text.contains("to api.met.no, a server of the Norwegian Met"),
            "{text}"
        );
        assert_eq!(forecast.what(), "forecast");
        let low = forecast.height();
        forecast.shows_more = true;
        assert!(forecast.height() > low);
        let text = of("weather.example.org", About::Forecast("Lisboa".into())).text();
        assert!(
            text.contains("sent to weather.example.org. Nothing"),
            "{text}"
        );
    }
}
