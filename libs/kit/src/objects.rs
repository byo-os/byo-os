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

/// An ID without the program that the object is of: `save` for `notes-app:save`
pub fn local(id: &str) -> &str {
    id.split_once(':').map_or(id, |(_, local)| local)
}

/// The program that an object is of, or nothing if its ID doesn't say so
pub fn owner(id: &str) -> &str {
    id.split_once(':').map_or("", |(owner, _)| owner)
}

/// Whether all that goes over the network may cost something, from the `network` objects. If there is another way, such as
/// a cable next to a phone, it doesn't have to.
pub fn is_metered<'a>(networks: impl IntoIterator<Item = &'a Object>) -> bool {
    let of = |n| (text(n, "state"), text(n, "kind"), is(n, "metered"));
    costs(networks.into_iter().map(of))
}

/// The same for who keeps objects differently: the state and kind of each network, and whether it is metered
pub fn costs<'a>(networks: impl IntoIterator<Item = (&'a str, &'a str, bool)>) -> bool {
    // A VPN goes over another one, which knows what it costs.
    let is_used = |(state, kind, _): &(&str, &str, bool)| *state == "connected" && *kind != "vpn";
    let mut used = networks.into_iter().filter(is_used).peekable();
    used.peek().is_some() && used.all(|(.., is_metered)| is_metered)
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo::parser::parse;
    use byo::tree::ObjectTree;

    #[test]
    fn parts_of_ids() {
        assert_eq!((owner("a:b"), local("a:b")), ("a", "b"));
        assert_eq!((owner("b"), local("b")), ("", "b"));
        assert_eq!(local(""), "");
    }

    #[test]
    fn what_costs_something() {
        let is_metered = |commands: &str| {
            let mut tree = ObjectTree::default();
            tree.apply(&parse(commands).unwrap(), str::to_owned, |_, _| ());
            is_metered(tree.objects_of_type("network"))
        };
        let phone = "+network h:a kind=wifi state=connected metered";
        assert!(!is_metered(""));
        assert!(is_metered(phone));
        assert!(!is_metered(&format!(
            "{phone} +network h:b kind=wired state=connected"
        )));
        assert!(is_metered(&format!(
            "{phone} +network h:b kind=wired state=unplugged"
        )));
        assert!(is_metered(&format!(
            "{phone} +network h:b kind=vpn state=connected"
        )));
        assert!(!is_metered("+network h:b kind=vpn state=connected metered"));
    }
}
