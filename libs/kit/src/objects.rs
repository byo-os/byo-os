//! Objects of others, as they are in an `ObjectTree`.

use byo::tree::{ObjectState, PropValue};

pub type Object = ObjectState;

/// The value of a prop, which is empty if it isn't there.
pub fn text<'a>(object: &'a Object, name: &str) -> &'a str {
    match object.props.get(name) {
        Some(PropValue::Str(value)) => value,
        _ => "",
    }
}

/// Whether there is such a prop, for flags.
pub fn is(object: &Object, name: &str) -> bool {
    object.props.contains_key(name)
}

/// How far a `task` is, from 0 to 1, if anyone knows
pub fn share(task: &Object) -> Option<f64> {
    if text(task, "state") == "done" {
        return Some(1.0);
    }
    let of = |name| text(task, name).parse::<f64>().ok();
    let known = of("progress").map(|p| p / 100.0);
    let known = known.or_else(|| Some(of("done")? / of("total").filter(|t| *t > 0.0)?));
    let known = known.filter(|s| s.is_finite());
    known.map(|s| s.clamp(0.0, 1.0))
}
