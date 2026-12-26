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
