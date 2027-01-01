//! Events of something whose lines begin at the right, as in Arabic and Hebrew. They have the flag `rtl` then, and say where
//! something is on the screen: `x` counts from the left, and ← is ←. Whoever computes with places from where lines begin,
//! such as `start`, can turn them around here first, and needn't know about it otherwise.

use std::borrow::Cow;

use byo::Prop;

use crate::out::{flag, val};
use crate::props::{has, number};

/// What [`event`] has turned around says so.
const TURNED: &str = "turned";

/// Whether what an event is about begins at the right
pub fn is_rtl(event: &[Prop]) -> bool {
    has(event, "rtl")
}

/// An event as if all of it began at the left: `x` and `delta-x` count from the right, and ← is → and the other way around.
/// `client-x` stays, as it is a place on the screen, see [`across`].
pub fn event(event: &[Prop]) -> Cow<'_, [Prop]> {
    if !is_rtl(event) || has(event, TURNED) {
        return Cow::Borrowed(event);
    }
    let width = number(event, "width");
    let turned = |prop: &Prop| match prop {
        Prop::Value { key, value } => {
            let value: &str = value;
            let new = match key.as_ref() {
                "key" | "code" => Some(match value {
                    "ArrowLeft" => "ArrowRight".to_owned(),
                    "ArrowRight" => "ArrowLeft".to_owned(),
                    _ => return prop.clone(),
                }),
                "x" => width.and_then(|width| Some(written(width - value.parse::<f64>().ok()?))),
                "delta-x" => value.parse::<f64>().ok().map(|by| written(-by)),
                _ => None,
            };
            new.map_or_else(|| prop.clone(), |new| val(key, new))
        }
        _ => prop.clone(),
    };
    let mut new: Vec<Prop> = event.iter().map(turned).collect();
    new.push(flag(TURNED));
    Cow::Owned(new)
}

fn written(number: f64) -> String {
    // No -0
    format!("{}", (number * 1000.0).round() / 1000.0 + 0.0)
}

/// How far a pointer is in the direction of the lines. Only the distance between two of them means something.
pub fn across(event: &[Prop]) -> Option<f64> {
    let x = number(event, "client-x")?;
    Some(if is_rtl(event) { -x } else { x })
}

/// `x` as it is on the screen, also if [`event`] has turned it around
pub fn from_left(event: &[Prop]) -> Option<f64> {
    let x = number(event, "x")?;
    match has(event, TURNED) {
        true => Some(number(event, "width")? - x),
        false => Some(x),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::props::get;

    #[test]
    fn events_are_turned_around() {
        let own = [val("x", "30"), val("width", "100"), val("key", "ArrowLeft")];
        assert_eq!(&*event(&own), &own);
        let more = [val("client-x", "230"), val("delta-x", "-4"), flag("rtl")];
        let all: Vec<Prop> = own.iter().chain(&more).cloned().collect();
        let turned = event(&all);
        assert_eq!(number(&turned, "x"), Some(70.0));
        assert_eq!(number(&turned, "delta-x"), Some(4.0));
        assert_eq!(get(&turned, "key"), Some("ArrowRight"));
        assert_eq!(get(&turned, "client-x"), Some("230"));
        assert_eq!(from_left(&turned), Some(30.0));
        assert_eq!(across(&turned), Some(-230.0));
        // Only once
        assert_eq!(event(&turned), turned);
    }
}
