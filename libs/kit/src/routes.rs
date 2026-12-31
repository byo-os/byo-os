//! Where someone is in an app, as text that opens it there again: `/notes/Work/Plan.md`. See `platforms/ROUTES.md`.
//!
//! An app says it with `route` in its `navigation-view`, and gets `!navigate` for that if someone goes back, or opens an
//! address. The same comes as `byo-notes:/notes/Work/Plan.md` in `url` of `!open`, or as an argument.

use crate::uri;

/// A route of these parts. They can have any characters in them.
pub fn of<S: AsRef<str>>(parts: impl IntoIterator<Item = S>) -> String {
    let mut route = String::new();
    for part in parts {
        route.push('/');
        route += &uri::encode_part(part.as_ref());
    }
    if route.is_empty() {
        route.push('/');
    }
    route
}

/// The parts of a route, as they were given to [`of`]. It can come from anyone, so whether they mean something is up to the
/// app. `None` if it isn't one
pub fn parts(route: &str) -> Option<Vec<String>> {
    let inside = route.strip_prefix('/')?;
    let parts = inside.split('/').filter(|p| !p.is_empty());
    Some(parts.map(uri::decode).collect())
}

/// The route in an address such as `byo-notes:/notes`, if it is one for the app with this scheme
pub fn in_url<'a>(url: &'a str, scheme: &str) -> Option<&'a str> {
    let route = url.strip_prefix(scheme)?.strip_prefix(':')?;
    route.starts_with('/').then_some(route)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_and_back() {
        let route = of(["notes", "Work", "a/b ü.md"]);
        assert_eq!(route, "/notes/Work/a%2Fb%20%C3%BC.md");
        assert_eq!(parts(&route).unwrap(), ["notes", "Work", "a/b ü.md"]);
        assert_eq!(of([] as [&str; 0]), "/");
        assert!(parts("/").unwrap().is_empty());
        assert_eq!(parts("//a/").unwrap(), ["a"]);
        assert_eq!(parts("notes"), None);
    }

    #[test]
    fn addresses() {
        assert_eq!(in_url("byo-notes:/a/b", "byo-notes"), Some("/a/b"));
        for other in ["byo-notes:a", "byo-notes2:/a", "https://a.org/", ""] {
            assert_eq!(in_url(other, "byo-notes"), None);
        }
    }
}
