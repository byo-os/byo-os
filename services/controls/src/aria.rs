//! What a control is for those who don't see it. These props have the names of ARIA, and are on the view that someone
//! presses or gives the focus to. A compositor without a use for them ignores them. The one for browsers makes its
//! elements from them, see `platforms/web/desktop`.

use byo::protocol::Prop;

pub fn role(name: &'static str) -> Prop {
    Prop::val("role", name)
}

/// Something that is either true or false, and not just missing
pub fn state(name: &'static str, is_so: bool) -> Prop {
    Prop::val(name, if is_so { "true" } else { "false" })
}

/// Only for what can't be used now
pub fn disabled(is_disabled: bool) -> Option<Prop> {
    is_disabled.then(|| state("aria-disabled", true))
}

/// Something with a number, such as a slider
pub fn range(value: f64, min: Option<f64>, max: Option<f64>) -> impl Iterator<Item = Prop> {
    let all = [
        ("aria-valuenow", Some(value)),
        ("aria-valuemin", min),
        ("aria-valuemax", max),
    ];
    let all = all.into_iter().filter_map(|(name, v)| Some((name, v?)));
    all.map(|(name, v)| Prop::val(name, ((v * 1000.0).round() / 1000.0).to_string()))
}
