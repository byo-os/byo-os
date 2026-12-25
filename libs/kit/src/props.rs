//! Looking at the props of commands.

use byo::Prop;

pub fn get<'a>(props: &'a [Prop], name: &str) -> Option<&'a str> {
    props.iter().find_map(|p| match p {
        Prop::Value { key, value } if key == name => Some(value.as_ref()),
        _ => None,
    })
}

pub fn has(props: &[Prop], name: &str) -> bool {
    props.iter().any(|p| p.key() == name)
}

pub fn number(props: &[Prop], name: &str) -> Option<f64> {
    get(props, name)?
        .parse()
        .ok()
        .filter(|n: &f64| n.is_finite())
}
