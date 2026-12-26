//! Searching for places, and ways between them, which others do for us: Nominatim and OSRM.
//!
//! Both are run by volunteers, who ask for at most one request per second, and none that nobody has
//! asked for. So there is one thread for all of them, which waits in between, and nothing is
//! sent while someone types.

use std::collections::HashMap;
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use byo_kit::uri::encode;
use serde_json::Value;

use crate::geo::{Area, Place};
use crate::loader::{AGENT, schemes};

const BETWEEN: Duration = Duration::from_millis(1100);
/// How many places to ask for
const RESULTS: usize = 12;
const LARGEST: &str = "8000000";
/// How many answers are kept, so that nobody has to be asked again
const KEPT: usize = 100;

/// Somewhere with a name
#[derive(Debug, Clone, PartialEq)]
pub struct Spot {
    pub name: String,
    /// The rest of the address
    pub detail: String,
    pub place: Place,
    /// How far it goes, if it is something large such as a town
    pub area: Option<Area>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Car,
    Bike,
    Foot,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub text: String,
    /// The name of an icon
    pub icon: &'static str,
    /// Until the next one, in meters
    pub length: f64,
    pub place: Place,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Route {
    /// In meters
    pub length: f64,
    /// In seconds
    pub time: f64,
    pub line: Vec<Place>,
    pub steps: Vec<Step>,
}

impl Spot {
    pub fn at(place: Place) -> Self {
        Self {
            name: place.label(),
            detail: String::new(),
            place,
            area: None,
        }
    }
}

impl Mode {
    pub const ALL: [(Self, &str, &str); 3] = [
        (Self::Car, "car", "Drive"),
        (Self::Bike, "bike", "Cycle"),
        (Self::Foot, "foot", "Walk"),
    ];

    pub fn name(self) -> &'static str {
        let (_, name, _) = Self::ALL[self as usize];
        name
    }

    pub fn by_name(name: &str) -> Option<Self> {
        let mut all = Self::ALL.iter();
        all.find(|(_, n, _)| *n == name).map(|(mode, ..)| *mode)
    }
}

// -- What is asked --------------------------------------------------------------

/// `near` is what can be seen, so that places there come first. Only roughly, as nobody needs to
/// know more.
pub fn search_url(server: &str, text: &str, near: Option<Area>, language: &str) -> String {
    let server = server.trim_end_matches('/');
    let text = encode(text.as_bytes());
    let mut url = format!("{server}/search?format=jsonv2&limit={RESULTS}&q={text}");
    if let Some(Area { from, to }) = near {
        let (west, south) = (from.lon.floor(), from.lat.floor());
        let (east, north) = (to.lon.ceil(), to.lat.ceil());
        url += &format!("&viewbox={west},{south},{east},{north}");
    }
    url + &format!("&accept-language={}", encode(language.as_bytes()))
}

pub fn reverse_url(server: &str, place: Place, language: &str) -> String {
    let server = server.trim_end_matches('/');
    let Place { lat, lon } = place;
    let language = encode(language.as_bytes());
    format!(
        "{server}/reverse?format=jsonv2&lat={lat:.6}&lon={lon:.6}&zoom=18&accept-language={language}"
    )
}

/// `{mode}` in the address is `car`, `bike` or `foot`.
pub fn route_url(server: &str, mode: Mode, from: Place, to: Place) -> String {
    let server = server.replace("{mode}", mode.name());
    let server = server.trim_end_matches('/');
    let at = |p: Place| format!("{:.6},{:.6}", p.lon, p.lat);
    format!(
        "{server}/{};{}?overview=full&geometries=polyline&steps=true",
        at(from),
        at(to)
    )
}

/// What people want names to be in, such as `pt-PT,pt,en`
pub fn language() -> String {
    let set = ["LC_ALL", "LC_MESSAGES", "LANG"].map(std::env::var);
    let set = set.into_iter().flatten().find(|l| !l.is_empty());
    language_of(&set.unwrap_or_default())
}

fn language_of(locale: &str) -> String {
    let name = locale.split(['.', '@']).next().unwrap_or_default();
    let is_plain = |c: char| c.is_ascii_alphanumeric() || c == '_';
    if name.len() < 2 || name == "POSIX" || !name.chars().all(is_plain) {
        return "en".to_owned();
    }
    let short = name.split('_').next().unwrap_or(name);
    let mut all = vec![name.replace('_', "-"), short.to_owned(), "en".to_owned()];
    all.dedup();
    all.join(",")
}

// -- What comes back ------------------------------------------------------------

fn number(value: &Value) -> Option<f64> {
    // Nominatim has them as text.
    value
        .as_f64()
        .or_else(|| value.as_str()?.parse().ok())
        .filter(|n: &f64| n.is_finite())
}

fn text(value: &Value, most: usize) -> String {
    let text = value.as_str().unwrap_or_default();
    byo_kit::out::clean(text, most).replace('\n', " ")
}

fn read_spot(value: &Value) -> Option<Spot> {
    let place = Place::new(number(&value["lat"])?, number(&value["lon"])?)?;
    let all = text(&value["display_name"], 400);
    let name = text(&value["name"], 200);
    let (name, detail) = match (name.is_empty(), all.strip_prefix(name.as_str())) {
        (false, Some(rest)) => (name, rest.trim_start_matches([',', ' ']).to_owned()),
        (false, None) => (name, all),
        // A house has no name. Its number and street are the first two.
        (true, _) => {
            let has_number = all.starts_with(|c: char| c.is_ascii_digit());
            let mut parts = all.splitn(if has_number { 3 } else { 2 }, ", ");
            let mut name = parts.next().unwrap_or_default().to_owned();
            if has_number && let Some(street) = parts.next() {
                name = format!("{name}, {street}");
            }
            (name, parts.next().unwrap_or_default().to_owned())
        }
    };
    let area = value["boundingbox"].as_array().and_then(|sides| {
        let sides: Vec<f64> = sides.iter().filter_map(number).collect();
        let &[south, north, west, east] = &sides[..] else {
            return None;
        };
        Some(Area {
            from: Place::new(south, west)?,
            to: Place::new(north, east)?,
        })
    });
    let name = if name.is_empty() { place.label() } else { name };
    Some(Spot {
        name,
        detail,
        place,
        area,
    })
}

pub fn read_places(data: &[u8]) -> Option<Vec<Spot>> {
    let all: Value = serde_json::from_slice(data).ok()?;
    Some(all.as_array()?.iter().filter_map(read_spot).collect())
}

/// What is at a place, if there is anything
pub fn read_reverse(data: &[u8]) -> Option<Spot> {
    read_spot(&serde_json::from_slice(data).ok()?)
}

/// The points of a line, as Google has invented it: the differences between them, times 100000, in
/// parts of 5 bits.
pub fn read_line(text: &str) -> Option<Vec<Place>> {
    let mut bytes = text.bytes();
    let mut next = || -> Option<Option<i64>> {
        let (mut value, mut shift) = (0i64, 0);
        loop {
            let Some(byte) = bytes.next() else {
                // Fine only between two numbers
                return (shift == 0).then_some(None);
            };
            let part = i64::from(byte.checked_sub(63)?);
            value |= (part & 0x1f) << shift;
            shift += 5;
            if part < 0x20 {
                break;
            }
            if shift > 40 {
                return None;
            }
        }
        Some(Some(if value & 1 == 1 {
            !(value >> 1)
        } else {
            value >> 1
        }))
    };
    let (mut lat, mut lon) = (0, 0);
    let mut line = Vec::new();
    while let Some(by) = next()? {
        lat += by;
        lon += next()??;
        line.push(Place::new(lat as f64 / 1e5, lon as f64 / 1e5)?);
    }
    Some(line)
}

/// What to do at a point, in words
fn instruction(maneuver: &Value, name: &str) -> (String, &'static str) {
    const AHEAD: &str = "sf:arrow.up fd:go-up";
    let kind = maneuver["type"].as_str().unwrap_or_default();
    let modifier = maneuver["modifier"].as_str().unwrap_or_default();
    let icon = match modifier {
        "uturn" => "sf:arrow.uturn.down fd:edit-undo",
        m if m.ends_with("left") => "sf:arrow.turn.up.left fd:go-previous",
        m if m.ends_with("right") => "sf:arrow.turn.up.right fd:go-next",
        _ => AHEAD,
    };
    let onto = |text: &str| match name.is_empty() {
        true => text.to_owned(),
        false => format!("{text} onto {name}"),
    };
    let side = match modifier {
        m if m.ends_with("left") => "left",
        m if m.ends_with("right") => "right",
        _ => "",
    };
    let turn = match modifier {
        "uturn" => "Turn around".to_owned(),
        "straight" | "" => "Go straight on".to_owned(),
        "slight left" | "slight right" => format!("Bear {side}"),
        "sharp left" | "sharp right" => format!("Turn sharply {side}"),
        _ => format!("Turn {side}"),
    };
    match kind {
        "depart" if name.is_empty() => ("Start".to_owned(), AHEAD),
        "depart" => (format!("Start on {name}"), AHEAD),
        "arrive" => ("You are there".to_owned(), "sf:flag.fill fd:emblem-ok"),
        "roundabout" | "rotary" | "exit roundabout" | "exit rotary" => {
            let text = match maneuver["exit"].as_u64() {
                Some(exit) => format!("In the roundabout, take exit {exit}"),
                None => "Leave the roundabout".to_owned(),
            };
            (
                onto(&text),
                "sf:arrow.triangle.2.circlepath fd:view-refresh",
            )
        }
        "merge" => (onto("Merge"), icon),
        "on ramp" => (onto("Take the ramp"), icon),
        "off ramp" => (onto("Take the exit"), icon),
        "fork" if !side.is_empty() => (onto(&format!("Keep {side}")), icon),
        "new name" | "continue" if side.is_empty() => (onto("Go on"), icon),
        _ => (onto(&turn), icon),
    }
}

pub fn read_route(data: &[u8]) -> Result<Route, String> {
    let broken = || "The answer makes no sense.".to_owned();
    let all: Value = serde_json::from_slice(data).map_err(|_| broken())?;
    match all["code"].as_str() {
        Some("Ok") => {}
        Some("NoRoute" | "NoSegment") => return Err("There is no way there.".into()),
        _ => return Err(broken()),
    }
    let route = &all["routes"][0];
    let line = route["geometry"].as_str().and_then(read_line);
    let legs = route["legs"].as_array().into_iter().flatten();
    let steps = legs.flat_map(|leg| leg["steps"].as_array().into_iter().flatten());
    let steps = steps.filter_map(|step| {
        let maneuver = &step["maneuver"];
        let at = &maneuver["location"];
        let name = match text(&step["name"], 200) {
            name if name.is_empty() => text(&step["ref"], 40),
            name => name,
        };
        let (text, icon) = instruction(maneuver, &name);
        Some(Step {
            text,
            icon,
            length: number(&step["distance"])?,
            place: Place::new(number(&at[1])?, number(&at[0])?)?,
        })
    });
    Ok(Route {
        length: number(&route["distance"]).ok_or_else(broken)?,
        time: number(&route["duration"]).ok_or_else(broken)?,
        line: line.filter(|l| l.len() > 1).ok_or_else(broken)?,
        steps: steps.collect(),
    })
}

// -- Asking ---------------------------------------------------------------------

pub struct Question {
    pub id: u64,
    pub url: String,
}

pub struct Answer {
    pub id: u64,
    pub result: Result<Vec<u8>, String>,
}

/// Returns where to send questions to. Only the last one is answered if there are several.
pub fn start(tell: impl Fn(Answer) + Send + 'static) -> Sender<Question> {
    let (sender, questions) = channel();
    std::thread::spawn(move || run(&questions, tell));
    sender
}

fn run(questions: &Receiver<Question>, tell: impl Fn(Answer)) {
    let mut known: HashMap<String, Vec<u8>> = HashMap::new();
    let mut last: Option<Instant> = None;
    while let Ok(first) = questions.recv() {
        let mut question = questions.try_iter().last().unwrap_or(first);
        if !known.contains_key(&question.url)
            && let Some(rest) = last.and_then(|l| BETWEEN.checked_sub(l.elapsed()))
        {
            std::thread::sleep(rest);
            question = questions.try_iter().last().unwrap_or(question);
        }
        let Question { id, url } = question;
        let result = match known.get(&url) {
            Some(data) => Ok(data.clone()),
            None => {
                let result = get(&url);
                last = Some(Instant::now());
                result
            }
        };
        if let Ok(data) = &result {
            if known.len() >= KEPT {
                known.clear();
            }
            known.insert(url, data.clone());
        }
        tell(Answer { id, result });
    }
}

fn get(url: &str) -> Result<Vec<u8>, String> {
    let scheme = schemes(url).ok_or("The address of the server isn’t encrypted.")?;
    let output = Command::new("curl")
        // First, so that nobody's settings count
        .args(["-q", "--silent", "--globoff", "--location"])
        .args(["--max-redirs", "3", "--connect-timeout", "10"])
        .args(["--max-time", "30", "--max-filesize", LARGEST])
        .args(["--proto", scheme, "--proto-redir", scheme])
        .args(["--user-agent", AGENT])
        .args(["--write-out", "\\n%{http_code}", "--url", url])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|e| format!("curl: {e}"))?;
    read_answer(output.stdout)
}

/// What `--write-out` adds is after the last line break.
fn read_answer(mut data: Vec<u8>) -> Result<Vec<u8>, String> {
    let end = data.iter().rposition(|b| *b == b'\n').unwrap_or(0);
    let status = data.split_off(end);
    let status = String::from_utf8_lossy(&status).trim().parse().unwrap_or(0);
    match status {
        200 => Ok(data),
        // OSRM says why there is no way.
        400 if data.starts_with(b"{") => Ok(data),
        0 => Err("The server can’t be reached.".into()),
        403 => Err("The server doesn’t answer this app.".into()),
        429 => Err("The server is busy. Try again in a while.".into()),
        status => Err(format!("The server has a problem ({status}).")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(lat: f64, lon: f64) -> Place {
        Place { lat, lon }
    }

    #[test]
    fn addresses() {
        let server = "https://nominatim.example.org/";
        let area = Area {
            from: place(38.71, -9.23),
            to: place(38.79, -9.09),
        };
        assert_eq!(
            search_url(server, "Rua & 5", Some(area), "pt,en"),
            "https://nominatim.example.org/search?format=jsonv2&limit=12&q=Rua%20%26%205\
             &viewbox=-10,38,-9,39&accept-language=pt%2Cen"
        );
        let url = reverse_url(server, place(1.5, -2.25), "en");
        assert!(url.contains("/reverse?format=jsonv2&lat=1.500000&lon=-2.250000&"));
        let server = "https://r.example.org/routed-{mode}/route/v1/driving";
        assert_eq!(
            route_url(server, Mode::Bike, place(1.0, 2.0), place(3.0, 4.0)),
            "https://r.example.org/routed-bike/route/v1/driving/2.000000,1.000000;4.000000,3.000000\
             ?overview=full&geometries=polyline&steps=true"
        );
    }

    #[test]
    fn languages() {
        assert_eq!(language_of("pt_PT.UTF-8"), "pt-PT,pt,en");
        assert_eq!(language_of("en_GB"), "en-GB,en");
        for none in ["", "C", "C.UTF-8", "POSIX", "a&b"] {
            assert_eq!(language_of(none), "en", "{none}");
        }
    }

    #[test]
    fn places() {
        let data = r#"[
            {"lat":"38.7","lon":"-9.1","name":"Lisboa","display_name":"Lisboa, Portugal",
             "boundingbox":["38.6","38.8","-9.3","-9.0"]},
            {"lat":"1","lon":"2","name":"","display_name":"5, Main Street, Town, Land"},
            {"lat":"1","lon":"2","name":"","display_name":"Main Street, Town"},
            {"lat":"100","lon":"2","display_name":"nowhere"},
            {"lat":1,"lon":2},
            5
        ]"#;
        let all = read_places(data.as_bytes()).unwrap();
        let names: Vec<_> = all.iter().map(|s| (&*s.name, &*s.detail)).collect();
        assert_eq!(
            names,
            [
                ("Lisboa", "Portugal"),
                ("5, Main Street", "Town, Land"),
                ("Main Street", "Town"),
                ("1.00000, 2.00000", ""),
            ]
        );
        let area = all[0].area.unwrap();
        assert_eq!((area.from, area.to), (place(38.6, -9.3), place(38.8, -9.0)));
        assert_eq!(read_places(b"<html>"), None);
        assert_eq!(read_reverse(br#"{"error":"Unable to geocode"}"#), None);
    }

    #[test]
    fn lines() {
        // The example in Google's description
        let line = read_line("_p~iF~ps|U_ulLnnqC_mqNvxq`@").unwrap();
        assert_eq!(
            line,
            [
                place(38.5, -120.2),
                place(40.7, -120.95),
                place(43.252, -126.453)
            ]
        );
        assert_eq!(read_line(""), Some(Vec::new()));
        for wrong in ["_p~iF", "_p~iF~ps|", "\u{1}\u{1}", "~~~~~~~~~~~~~~~~"] {
            assert_eq!(read_line(wrong), None, "{wrong:?}");
        }
    }

    #[test]
    fn routes() {
        let data = r#"{"code":"Ok","routes":[{"distance":1200.5,"duration":300,
            "geometry":"_p~iF~ps|U_ulLnnqC","legs":[{"steps":[
            {"distance":1000,"name":"Rua A","maneuver":{"type":"depart","location":[-9.1,38.7]}},
            {"distance":200.5,"name":"Rua B","maneuver":
                {"type":"turn","modifier":"slight left","location":[-9.2,38.7]}},
            {"distance":10,"name":"","maneuver":
                {"type":"roundabout","exit":2,"modifier":"right","location":[-9.2,38.7]}},
            {"distance":0,"name":"","maneuver":{"type":"arrive","location":[-9.2,38.8]}}
            ]}]}]}"#;
        let route = read_route(data.as_bytes()).unwrap();
        assert_eq!((route.length, route.time), (1200.5, 300.0));
        assert_eq!(route.line.len(), 2);
        let steps: Vec<_> = route.steps.iter().map(|s| &*s.text).collect();
        let expected = [
            "Start on Rua A",
            "Bear left onto Rua B",
            "In the roundabout, take exit 2",
            "You are there",
        ];
        assert_eq!(steps, expected);
        assert_eq!(route.steps[0].place, place(38.7, -9.1));
        let none = read_route(br#"{"code":"NoRoute","message":"x"}"#);
        assert_eq!(none.unwrap_err(), "There is no way there.");
        assert!(read_route(b"{}").is_err() && read_route(b"").is_err());
    }

    #[test]
    fn answers() {
        assert_eq!(read_answer(b"[1]\n\n200".to_vec()), Ok(b"[1]\n".to_vec()));
        assert!(read_answer(b"\n000".to_vec()).is_err());
        assert!(read_answer(b"{}\n400".to_vec()).is_ok());
        assert!(read_answer(b"no\n400".to_vec()).is_err());
        assert!(read_answer(Vec::new()).is_err());
    }
}
