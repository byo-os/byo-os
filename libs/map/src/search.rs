//! Searching for places, which others do for us: Nominatim.
//!
//! It is run by volunteers, as is the server for routes of Maps. They ask for at most one request per second, and none that
//! nobody has asked for. So there is one thread for all of them, which waits in between, and nothing is
//! sent while someone types.

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use byo_kit::tr;
use byo_kit::uri::encode;
use byo_kit::web::{Curl, Fetch, Pace, Reply, Request, Trouble};
use serde_json::Value;

use crate::geo::{Area, Place};
use crate::loader::AGENT;

const BETWEEN: Duration = Duration::from_millis(1100);
/// How many places to ask for
const RESULTS: usize = 12;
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

/// The computer that an address is on, with its port if it has one
pub fn host(url: &str) -> Option<String> {
    let (_, rest) = url.split_once("://")?;
    let host = rest.split(['/', '?', '#']).next()?;
    let host = host.rsplit('@').next()?.to_ascii_lowercase();
    (!host.is_empty()).then_some(host)
}

/// What people want names to be in, such as `pt-PT,pt,en`
pub fn language() -> String {
    language_of(&byo_kit::localized::code().replace('-', "_"))
}

/// Those of a list that the person speaks, without the English that is always at its end. Names on the map are
/// rather as people there call something than in a language of others.
pub fn own_languages(all: &str) -> Vec<String> {
    let base = |l: &str| l.split('-').next().unwrap_or(l).to_owned();
    let first = base(all);
    let own = all.split(',').filter(|l| base(l) == first);
    own.map(str::to_owned).collect()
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

pub fn number(value: &Value) -> Option<f64> {
    // Nominatim has them as text.
    value
        .as_f64()
        .or_else(|| value.as_str()?.parse().ok())
        .filter(|n: &f64| n.is_finite())
}

/// Without what doesn't belong into a line, and not longer than `most`
pub fn text(value: &Value, most: usize) -> String {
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
    let mut pace = Pace::new(BETWEEN);
    while let Ok(first) = questions.recv() {
        let mut question = questions.try_iter().last().unwrap_or(first);
        if !known.contains_key(&question.url) {
            pace.wait();
            question = questions.try_iter().last().unwrap_or(question);
        }
        let Question { id, url } = question;
        let result = match known.get(&url) {
            Some(data) => Ok(data.clone()),
            None => {
                let result = get(url.clone());
                pace.note();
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

/// It doesn't go to where the server sends it, as people have only agreed to this one.
fn get(url: String) -> Result<Vec<u8>, String> {
    match Curl.get(&Request::new(url, AGENT)) {
        Ok(reply) => judge(reply),
        Err(Trouble::NotAllowed) => Err(tr!("The server address isn’t encrypted").into()),
        Err(_) => Err(tr!("The server can’t be reached").into()),
    }
}

fn judge(reply: Reply) -> Result<Vec<u8>, String> {
    match reply.status {
        200 => Ok(reply.body),
        // OSRM says why there is no way.
        400 if reply.body.starts_with(b"{") => Ok(reply.body),
        300..=399 => Err(tr!("The server is no longer at this address").into()),
        403 => Err(tr!("The server refused access to this app").into()),
        429 => Err(tr!("The server is busy. Try again later.").into()),
        status => Err(tr!("The server reported an error ({status})", status)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(lat: f64, lon: f64) -> Place {
        Place { lat, lon }
    }

    #[test]
    fn languages_of_their_own() {
        assert_eq!(own_languages("pt-PT,pt,en"), ["pt-PT", "pt"]);
        assert_eq!(own_languages("en-GB,en"), ["en-GB", "en"]);
        assert_eq!(own_languages("en"), ["en"]);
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
        let is = |url: &str, name: Option<&str>| assert_eq!(host(url).as_deref(), name, "{url}");
        is(
            "https://Nominatim.example.org/",
            Some("nominatim.example.org"),
        );
        is("http://localhost:8080", Some("localhost:8080"));
        is("https://good.org@evil.org/x", Some("evil.org"));
        is("https:///x", None);
        is("", None);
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
    fn answers() {
        let judge = |status, body: &[u8]| judge(Reply::of(status, &[], body));
        assert_eq!(judge(200, b"[1]\n"), Ok(b"[1]\n".to_vec()));
        assert!(judge(302, b"").is_err());
        assert!(judge(400, b"{}").is_ok());
        assert!(judge(400, b"no").is_err());
    }
}
