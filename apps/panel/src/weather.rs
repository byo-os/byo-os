//! What the weather is like at the place that people have chosen, and what a click on it opens: the next
//! hours. All of it is from `byo-weather`. It only asks others while we say that someone looks.

use std::fmt::Write;

use byo::Prop;
use byo::tree::ObjectTree;
use byo_kit::weather::{Weather, degrees};
use byo_kit::{formats, tr};

use crate::draw::{Look, Part, quote};
use crate::{is, text};

/// How many hours are next to each other
const HOURS: usize = 6;

#[derive(Default)]
pub struct Forecast {
    pub is_open: bool,
    /// It isn't hidden, as the settings say. Until they say something, nobody is asked for anything.
    pub is_wanted: bool,
    /// Others know that it is shown.
    pub is_viewed: bool,
    weather: Option<Weather>,
    /// The request that wasn't answered yet, as what others say is too old
    asked: Option<u64>,
}

impl Forecast {
    /// The request with this number is about it.
    pub fn ask(&mut self, seq: u64) {
        self.asked = Some(seq);
    }

    pub fn answer(&mut self, seq: u64, props: &[Prop]) {
        if self.asked == Some(seq) {
            self.asked = None;
            let has_failed = props.iter().any(|p| p.key() == "error");
            self.weather = (!has_failed).then(|| Weather::read(props));
        }
    }

    pub fn close(&mut self) {
        self.is_open = false;
        self.weather = None;
    }

    /// Whether it is shown at all
    pub fn is_needed(&self, tree: &ObjectTree) -> bool {
        self.is_wanted && has_place(tree)
    }

    /// What the app has to show
    pub fn link(&self) -> String {
        let place = self.weather.as_ref().map_or("", |w| &*w.place);
        format!("byo-weather:{place}")
    }
}

/// Whether there is a place that it could be about
pub fn has_place(tree: &ObjectTree) -> bool {
    let all = tree.objects_of_type("weather");
    all.iter().any(|w| !text(w, "place").is_empty())
}

/// An icon and the temperature, if there is a place, and anybody knows it
pub fn button(forecast: &Forecast, tree: &ObjectTree, look: &Look) -> Option<Part> {
    let weather = tree.objects_of_type("weather").pop()?;
    if !forecast.is_needed(tree) || !is(weather, "temperature") {
        return None;
    }
    let temperature = text(weather, "temperature").parse().ok()?;
    let commands = format!(
        "+view weather events=click class=\"flex flex-row items-center gap-1 flex-none h-6 px-2
                skin-menu-bar-item {}\" {{
            +icon weather-i name={} size=18 class=\"flex-none pointer-events-none\"
            +text weather-t content={} class=\"text-sm pointer-events-none {}\" }}",
        if forecast.is_open { look.open } else { "" },
        quote(text(weather, "icon")),
        quote(&degrees(temperature)),
        look.text
    );
    Some(Part::new("weather", commands))
}

pub fn card(forecast: &Forecast, tree: &ObjectTree, look: &Look) -> Part {
    let mut inside = String::new();
    if let Some(weather) = &forecast.weather {
        now(weather, look, &mut inside);
        hours(weather, look, &mut inside);
    } else {
        let _ = writeln!(
            inside,
            "+text wx-wait content={} class=\"text-sm py-2 {}\"",
            quote(tr!("Loading…")),
            look.faint
        );
    }
    let service = tree.objects_of_type("weather").pop();
    let credit = service.map_or("", |w| text(w, "credit"));
    let commands = format!(
        "+view wx class=\"flex flex-col p-3 ml-10 pointer-events-auto {}\" {{
            {inside}
            +view wx-line class=\"w-full h-px my-1.5 skin-separator\"
            +view wx-foot class=\"w-full flex flex-col gap-1.5\" {{
                +text wx-credit content={} class=\"text-xs px-1 {}\"
                +button wx-app label={} size=sm variant=ghost events=press }} }}",
        look.card,
        quote(credit),
        look.faint,
        quote(tr!("Open Weather"))
    );
    Part::new("wx", commands)
}

fn now(weather: &Weather, look: &Look, out: &mut String) {
    let Some(now) = &weather.now else { return };
    let today = weather.days.first();
    let range = today.map(|d| {
        let (low, high) = (degrees(d.low), degrees(d.high));
        // Translators: The lowest and highest temperature of a day
        tr!("Low {low}, high {high}", low, high)
    });
    // Nobody should think that this is new.
    let old = weather.checked.filter(|_| weather.state != "ok");
    let old = old.map(|t| tr!("Updated {time}", time = formats::time(t, "%H:%M, %-d %b")));
    let _ = writeln!(
        out,
        "+view wx-now class=\"w-full flex flex-row items-center gap-3 px-1\" {{
            +icon wx-icon name={} size=40 class=\"flex-none\"
            +text wx-temperature content={} class=\"text-2xl flex-none {}\"
            +view wx-words class=\"flex-1 min-w-0 flex flex-col\" {{
                +text wx-place content={} class=\"text-sm font-semibold truncate {}\"
                +text wx-text content={} class=\"text-xs truncate {}\"
                +text wx-range content={} class=\"text-xs truncate {}\" }} }}",
        quote(&now.icon),
        quote(&degrees(now.temperature)),
        look.text,
        quote(&weather.label),
        look.text,
        quote(&now.text),
        look.faint,
        quote(&old.or(range).unwrap_or_default()),
        look.faint
    );
}

fn hours(weather: &Weather, look: &Look, out: &mut String) {
    *out += "+view wx-hours class=\"w-full flex flex-row pt-2.5\" {\n";
    // The first one is now.
    for (i, hour) in weather.hours.iter().skip(1).take(HOURS).enumerate() {
        let _ = writeln!(
            out,
            "+view wx-hour-{i} class=\"flex-1 min-w-0 flex flex-col items-center gap-1\" {{
                +text wx-time-{i} content={} class=\"text-xs {}\"
                +icon wx-icon-{i} name={} size=24
                +text wx-t-{i} content={} class=\"text-sm {}\" }}",
            quote(&formats::time(hour.time, "%H:%M")),
            look.faint,
            quote(&hour.icon),
            quote(&degrees(hour.temperature)),
            look.text
        );
    }
    *out += "}\n";
}
