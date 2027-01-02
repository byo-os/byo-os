//! Ways between places, which a server with OSRM finds for us. It is asked by the same thread as the one for searching,
//! see [`byo_map::search`].

use byo_kit::{tr, tr_later, trc};
use byo_map::geo::Place;
use byo_map::search::{number, text};
use serde_json::Value;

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
    /// Which stop it leads to: 0 is the first one after the start.
    pub leg: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Route {
    /// In meters
    pub length: f64,
    /// In seconds
    pub time: f64,
    /// The most important roads
    pub via: String,
    pub line: Vec<Place>,
    pub steps: Vec<Step>,
}

impl Mode {
    pub const ALL: [(Self, &str, &str); 3] = [
        // Translators: The verb: go by car
        (Self::Car, "car", tr_later!("Drive")),
        // Translators: The verb: go by bicycle
        (Self::Bike, "bike", tr_later!("Cycle")),
        (Self::Foot, "foot", tr_later!("Walk")),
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

/// The way through all of these. `{mode}` in the address is `car`, `bike` or `foot`.
pub fn route_url(server: &str, mode: Mode, places: &[Place]) -> String {
    let server = server.replace("{mode}", mode.name());
    let server = server.trim_end_matches('/');
    let at = |p: &Place| format!("{:.6},{:.6}", p.lon, p.lat);
    let all: Vec<String> = places.iter().map(at).collect();
    // With stops in between, OSRM only knows one way.
    let others = places.len() == 2;
    format!(
        "{server}/{}?overview=full&geometries=polyline&steps=true&alternatives={others}",
        all.join(";")
    )
}

// -- What comes back ------------------------------------------------------------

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

/// What a road is called, with its number
fn road(step: &Value) -> String {
    let name = text(&step["name"], 200);
    let numbers = text(&step["ref"], 40);
    let numbers: Vec<&str> = numbers.split(';').map(str::trim).collect();
    let number = numbers.join(", ");
    match (name.is_empty(), number.is_empty()) {
        (true, _) => number,
        (_, true) => name,
        _ if name.contains(&number) => name,
        _ => format!("{name} ({number})"),
    }
}

/// Where signs say that a road goes to, without its number
fn towards(step: &Value) -> String {
    let all = text(&step["destinations"], 200);
    let places = all.split_once(": ").map_or(&*all, |(_, places)| places);
    let places: Vec<&str> = places.split(',').map(str::trim).take(2).collect();
    places.join(", ")
}

/// An arrow for a direction, as in the names of OSRM
fn arrow(modifier: &str) -> &'static str {
    match modifier {
        "uturn" => "sf:arrow.uturn.down fd:edit-undo",
        "slight left" => "sf:arrow.up.left fd:go-previous",
        "slight right" => "sf:arrow.up.right fd:go-next",
        "sharp left" => "sf:arrow.turn.down.left fd:go-previous",
        "sharp right" => "sf:arrow.turn.down.right fd:go-next",
        "left" => "sf:arrow.turn.up.left fd:go-previous",
        "right" => "sf:arrow.turn.up.right fd:go-next",
        _ => "sf:arrow.up fd:go-up",
    }
}

const FERRY: &str = "sf:ferry.fill fd:go-next";

/// What to do where a step begins, in words, and an icon for it. `stop` is the number of the stop that
/// this leads to, if it isn't the destination. `was_ferry` is about the step before.
fn instruction(step: &Value, stop: Option<usize>, was_ferry: bool) -> (String, &'static str) {
    let maneuver = &step["maneuver"];
    let kind = maneuver["type"].as_str().unwrap_or_default();
    let modifier = maneuver["modifier"].as_str().unwrap_or_default();
    let road = road(step);
    let icon = arrow(modifier);
    // One of two whole sentences: without a road, or with one
    let pick = |plain: &str, with_road: String| match road.is_empty() {
        true => plain.to_owned(),
        false => with_road,
    };
    let towards = |instruction: String| match towards(step) {
        places if places.is_empty() => instruction,
        // Translators: {instruction} is a whole one, such as “Take exit 12 onto A 1”, and {places} are on the signs of that road.
        places => tr!("{instruction} toward {places}", instruction, places),
    };
    let side = match modifier {
        m if m.ends_with("left") => "left",
        m if m.ends_with("right") => "right",
        _ => "",
    };
    if kind == "arrive" {
        let text = match (stop, side) {
            (Some(stop), _) => tr!("Arrive at stop {stop}", stop),
            (None, "") => tr!("Arrive at your destination").to_owned(),
            (None, "left") => tr!("Arrive at your destination on the left").to_owned(),
            (None, _) => tr!("Arrive at your destination on the right").to_owned(),
        };
        return (text, "sf:flag.checkered fd:emblem-ok");
    }
    if step["mode"].as_str() == Some("ferry") {
        let text = pick(tr!("Take the ferry"), tr!("Take the ferry “{road}”", road));
        return (text, FERRY);
    }
    if was_ferry {
        let text = pick(
            tr!("Leave the ferry"),
            tr!("Leave the ferry onto {road}", road),
        );
        return (text, icon);
    }
    if step["mode"].as_str() == Some("pushing bike") {
        let text = pick(tr!("Walk your bike"), tr!("Walk your bike on {road}", road));
        return (text, "sf:figure.walk fd:go-up");
    }
    let turn = || match modifier {
        "uturn" => pick(tr!("Make a U-turn"), tr!("Make a U-turn onto {road}", road)),
        "straight" | "" => pick(
            tr!("Continue straight"),
            tr!("Continue straight on {road}", road),
        ),
        "slight left" => pick(tr!("Bear left"), tr!("Bear left onto {road}", road)),
        "slight right" => pick(tr!("Bear right"), tr!("Bear right onto {road}", road)),
        "sharp left" => pick(
            tr!("Take a sharp left"),
            tr!("Take a sharp left onto {road}", road),
        ),
        "sharp right" => pick(
            tr!("Take a sharp right"),
            tr!("Take a sharp right onto {road}", road),
        ),
        _ if side == "left" => pick(tr!("Turn left"), tr!("Turn left onto {road}", road)),
        _ => pick(tr!("Turn right"), tr!("Turn right onto {road}", road)),
    };
    // Where one drives on the left, they turn the other way.
    let circle = match step["driving_side"].as_str() {
        Some("left") => "sf:arrow.clockwise fd:view-refresh",
        _ => "sf:arrow.counterclockwise fd:view-refresh",
    };
    match kind {
        "depart" => (
            pick(trc!("navigation", "Start"), tr!("Start on {road}", road)),
            arrow(""),
        ),
        "roundabout" | "rotary" => {
            let name = text(&step["rotary_name"], 100);
            let exit = maneuver["exit"].as_u64();
            let text = match (name.is_empty(), exit) {
                (true, None) => tr!("At the roundabout").to_owned(),
                (false, None) => tr!("At the roundabout {name}", name),
                (true, Some(exit)) => pick(
                    &tr!("At the roundabout, take exit {exit}", exit),
                    tr!(
                        "At the roundabout, take exit {exit} onto {road}",
                        exit,
                        road
                    ),
                ),
                (false, Some(exit)) => pick(
                    &tr!("At the roundabout {name}, take exit {exit}", name, exit),
                    tr!(
                        "At the roundabout {name}, take exit {exit} onto {road}",
                        name,
                        exit,
                        road
                    ),
                ),
            };
            (text, circle)
        }
        "exit roundabout" | "exit rotary" => {
            let text = pick(
                tr!("Exit the roundabout"),
                tr!("Exit the roundabout onto {road}", road),
            );
            (text, circle)
        }
        "roundabout turn" => {
            let text = match side {
                "left" => pick(
                    tr!("At the roundabout, turn left"),
                    tr!("At the roundabout, turn left onto {road}", road),
                ),
                "right" => pick(
                    tr!("At the roundabout, turn right"),
                    tr!("At the roundabout, turn right onto {road}", road),
                ),
                _ if modifier == "uturn" => pick(
                    tr!("At the roundabout, make a U-turn"),
                    tr!("At the roundabout, make a U-turn onto {road}", road),
                ),
                _ => pick(
                    tr!("At the roundabout, continue straight"),
                    tr!("At the roundabout, continue straight onto {road}", road),
                ),
            };
            (text, icon)
        }
        "merge" => (
            towards(pick(trc!("road", "Merge"), tr!("Merge onto {road}", road))),
            "sf:arrow.merge fd:go-up",
        ),
        "on ramp" => {
            let text = pick(tr!("Take the ramp"), tr!("Take the ramp onto {road}", road));
            (towards(text), icon)
        }
        "off ramp" => {
            let text = match text(&step["exits"], 20) {
                number if number.is_empty() => {
                    pick(tr!("Take the exit"), tr!("Take the exit onto {road}", road))
                }
                number => pick(
                    &tr!("Take exit {number}", number),
                    tr!("Take exit {number} onto {road}", number, road),
                ),
            };
            (towards(text), icon)
        }
        "fork" if !side.is_empty() => {
            let text = match side {
                "left" => pick(tr!("Keep left"), tr!("Keep left onto {road}", road)),
                _ => pick(tr!("Keep right"), tr!("Keep right onto {road}", road)),
            };
            (towards(text), icon)
        }
        "new name" | "continue" | "notification" if side.is_empty() && modifier != "uturn" => {
            let text = pick(
                trc!("navigation", "Continue"),
                tr!("Continue on {road}", road),
            );
            (text, icon)
        }
        "end of road" if !side.is_empty() => {
            let text = match side {
                "left" => pick(
                    tr!("At the end of the road, turn left"),
                    tr!("At the end of the road, turn left onto {road}", road),
                ),
                _ => pick(
                    tr!("At the end of the road, turn right"),
                    tr!("At the end of the road, turn right onto {road}", road),
                ),
            };
            (text, icon)
        }
        _ => (turn(), icon),
    }
}

fn read_steps(route: &Value) -> Vec<Step> {
    let none = Vec::new();
    let legs = route["legs"].as_array().unwrap_or(&none);
    let mut all = Vec::new();
    for (leg, value) in legs.iter().enumerate() {
        let stop = (leg + 1 < legs.len()).then_some(leg + 1);
        let mut was_ferry = false;
        for step in value["steps"].as_array().into_iter().flatten() {
            let (text, icon) = instruction(step, stop, was_ferry);
            was_ferry = step["mode"].as_str() == Some("ferry");
            let at = &step["maneuver"]["location"];
            let place = number(&at[1]).zip(number(&at[0]));
            let place = place.and_then(|(lat, lon)| Place::new(lat, lon));
            let (Some(place), Some(length)) = (place, number(&step["distance"])) else {
                continue;
            };
            all.push(Step {
                text,
                icon,
                length,
                place,
                leg,
            });
        }
    }
    all
}

fn read_route(route: &Value) -> Option<Route> {
    let legs = route["legs"].as_array().into_iter().flatten();
    let via = legs.map(|leg| text(&leg["summary"], 100));
    let via: Vec<String> = via.filter(|v| !v.is_empty()).collect();
    Some(Route {
        length: number(&route["distance"])?,
        time: number(&route["duration"])?,
        via: via.join(", "),
        line: read_line(route["geometry"].as_str()?).filter(|l| l.len() > 1)?,
        steps: read_steps(route),
    })
}

/// The best one first. There is at least one.
pub fn read_routes(data: &[u8]) -> Result<Vec<Route>, String> {
    let broken = || tr!("The server sent an invalid response").to_owned();
    let all: Value = serde_json::from_slice(data).map_err(|_| broken())?;
    match all["code"].as_str() {
        Some("Ok") => {}
        Some("NoRoute" | "NoSegment") => return Err(tr!("No route found").into()),
        Some("TooBig") => return Err(tr!("The route is too long for the server").into()),
        _ => return Err(broken()),
    }
    let routes = all["routes"].as_array().into_iter().flatten();
    let routes: Vec<Route> = routes.filter_map(read_route).collect();
    match routes.is_empty() {
        true => Err(broken()),
        false => Ok(routes),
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
        let server = "https://r.example.org/routed-{mode}/route/v1/driving";
        assert_eq!(
            route_url(server, Mode::Bike, &[place(1.0, 2.0), place(3.0, 4.0)]),
            "https://r.example.org/routed-bike/route/v1/driving/2.000000,1.000000;4.000000,3.000000\
             ?overview=full&geometries=polyline&steps=true&alternatives=true"
        );
        let url = route_url(server, Mode::Car, &[place(1.0, 2.0); 3]);
        assert!(url.contains("2.000000,1.000000;2.000000,1.000000;2.000000,1.000000?"));
        assert!(url.ends_with("alternatives=false"), "{url}");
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
        let routes = read_routes(data.as_bytes()).unwrap();
        let route = &routes[0];
        assert_eq!((route.length, route.time), (1200.5, 300.0));
        assert_eq!(route.line.len(), 2);
        let steps: Vec<_> = route.steps.iter().map(|s| &*s.text).collect();
        let expected = [
            "Start on Rua A",
            "Bear left onto Rua B",
            "At the roundabout, take exit 2",
            "Arrive at your destination",
        ];
        assert_eq!(steps, expected);
        assert_eq!(route.steps[0].place, place(38.7, -9.1));
        let none = read_routes(br#"{"code":"NoRoute","message":"x"}"#);
        assert_eq!(none.unwrap_err(), "No route found");
        assert!(read_routes(b"{}").is_err() && read_routes(b"").is_err());
        assert!(read_routes(br#"{"code":"Ok","routes":[]}"#).is_err());
    }

    #[test]
    fn words_for_steps() {
        let says = |step: &str| {
            let step: Value = serde_json::from_str(step).unwrap();
            instruction(&step, None, false)
        };
        let is = |step: &str, text: &str, icon: &str| {
            let said = says(step);
            assert_eq!(said.0, text);
            assert!(said.1.starts_with(icon), "{text}: {}", said.1);
        };
        is(
            r#"{"name":"Rua A","ref":"N 6;E 1","maneuver":{"type":"turn","modifier":"sharp right"}}"#,
            "Take a sharp right onto Rua A (N 6, E 1)",
            "sf:arrow.turn.down.right ",
        );
        is(
            r#"{"name":"","ref":"A 1","destinations":"A 1: Porto, Braga, Vigo","exits":"12",
                "maneuver":{"type":"off ramp","modifier":"slight right"}}"#,
            "Take exit 12 onto A 1 toward Porto, Braga",
            "sf:arrow.up.right ",
        );
        is(
            r#"{"name":"High Street","driving_side":"left","rotary_name":"Magic",
                "maneuver":{"type":"rotary","exit":3,"modifier":"left"}}"#,
            "At the roundabout Magic, take exit 3 onto High Street",
            "sf:arrow.clockwise ",
        );
        is(
            r#"{"name":"","maneuver":{"type":"end of road","modifier":"left"}}"#,
            "At the end of the road, turn left",
            "sf:arrow.turn.up.left ",
        );
        is(
            r#"{"name":"","maneuver":{"type":"continue","modifier":"uturn"}}"#,
            "Make a U-turn",
            "sf:arrow.uturn.down ",
        );
        is(
            r#"{"name":"Barreiro","mode":"ferry","maneuver":{"type":"notification"}}"#,
            "Take the ferry “Barreiro”",
            "sf:ferry.fill ",
        );
        is(
            r#"{"name":"","maneuver":{"type":"arrive","modifier":"right"}}"#,
            "Arrive at your destination on the right",
            "sf:flag.checkered ",
        );
        is(
            r#"{"name":"","ref":"N 4","maneuver":{"type":"new name","modifier":"straight"}}"#,
            "Continue on N 4",
            "sf:arrow.up ",
        );
        assert_eq!(says(r#"{"maneuver":5}"#).0, "Continue straight");
    }

    #[test]
    fn stops_and_ferries() {
        let step = |mode: &str, kind: &str| {
            format!(
                r#"{{"distance":1,"name":"X","mode":"{mode}",
                    "maneuver":{{"type":"{kind}","location":[1,2]}}}}"#
            )
        };
        let first = [step("ferry", "depart"), step("driving", "notification")].join(",");
        let first = format!("{first},{}", step("driving", "arrive"));
        let second = [step("driving", "depart"), step("driving", "arrive")].join(",");
        let route = format!(
            r#"{{"distance":5,"duration":6,"geometry":"_p~iF~ps|U_ulLnnqC","legs":[
                {{"summary":"A 1, N 2","steps":[{first}]}},{{"summary":"","steps":[{second}]}}]}}"#
        );
        let data = format!(r#"{{"code":"Ok","routes":[{route},{route}]}}"#);
        let routes = read_routes(data.as_bytes()).unwrap();
        assert_eq!((routes.len(), &*routes[1].via), (2, "A 1, N 2"));
        let steps = routes[0].steps.iter().map(|s| (&*s.text, s.leg));
        let expected = [
            ("Take the ferry “X”", 0),
            ("Leave the ferry onto X", 0),
            ("Arrive at stop 1", 0),
            ("Start on X", 1),
            ("Arrive at your destination", 1),
        ];
        assert_eq!(steps.collect::<Vec<_>>(), expected);
    }
}
