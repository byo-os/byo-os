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

/// What `@` does: set those that are mentioned, and take away those with `~`.
pub fn patch(props: &mut Vec<Prop>, new: Vec<Prop>) {
    for prop in new {
        props.retain(|p| p.key() != prop.key());
        if !matches!(prop, Prop::Remove { .. }) {
            props.push(prop);
        }
    }
}

pub fn number(props: &[Prop], name: &str) -> Option<f64> {
    get(props, name)?
        .parse()
        .ok()
        .filter(|n: &f64| n.is_finite())
}

/// How high toolbars are with the theme that is on, from the props of the `appearance` object. `kind` is
/// what the window has as `bar-height`, such as `toolbar-sm`. `is_new` is for `+`: with `@`, it is `None` if
/// nothing about it has changed.
pub fn toolbar_height(props: &[Prop], kind: &str, is_new: bool) -> Option<f64> {
    let usual = match kind {
        "toolbar-sm" => 44.0,
        "toolbar-md" => 48.0,
        _ => 52.0,
    };
    let name = format!("{kind}-size");
    let is_changed = is_new || has(props, &name);
    is_changed.then(|| number(props, &name).unwrap_or(usual))
}

/// Where something is, from the answer to `?measure`, as `x y width height`. `None` if one can't see it.
pub fn place_in(props: &[Prop]) -> Option<String> {
    if has(props, "error") || has(props, "hidden") {
        return None;
    }
    let side = |name| number(props, name);
    let (x, y) = (side("x")?, side("y")?);
    let (width, height) = (side("width")?, side("height")?);
    (width > 0.0 && height > 0.0).then(|| format!("{x:.1} {y:.1} {width:.1} {height:.1}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toolbars() {
        let props = [Prop::val("toolbar-sm-size", "30")];
        assert_eq!(toolbar_height(&props, "toolbar-sm", false), Some(30.0));
        assert_eq!(toolbar_height(&props, "toolbar", true), Some(52.0));
        assert_eq!(toolbar_height(&props, "toolbar", false), None);
        let gone = [Prop::remove("toolbar-sm-size")];
        assert_eq!(toolbar_height(&gone, "toolbar-sm", false), Some(44.0));
    }

    #[test]
    fn places() {
        let value = |name: &'static str, value: &'static str| Prop::val(name, value);
        let mut props = vec![
            value("x", "1"),
            value("y", "2.26"),
            value("width", "64"),
            value("height", "64"),
        ];
        assert_eq!(place_in(&props).as_deref(), Some("1.0 2.3 64.0 64.0"));
        props.push(Prop::flag("hidden"));
        assert_eq!(place_in(&props), None);
        assert_eq!(place_in(&[value("error", "unhandled")]), None);
    }
}
