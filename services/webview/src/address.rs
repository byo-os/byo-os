//! What someone types into the address field, and how addresses are shown.

use byo_kit::uri;

/// What to search with: a name that the engine knows, too, and where that is
pub const ENGINES: [(&str, &str); 8] = [
    ("DuckDuckGo", "https://duckduckgo.com/?q=%s"),
    ("Ecosia", "https://ecosia.org/search?q=%s"),
    ("Startpage", "https://startpage.com/search?q=%s"),
    ("Qwant", "https://www.qwant.com/?q=%s&t=web"),
    ("Brave", "https://search.brave.com/search?q=%s"),
    ("Kagi", "https://kagi.com/search?q=%s"),
    ("Bing", "https://www.bing.com/search?q=%s"),
    ("Google", "https://www.google.com/search?q=%s"),
];

/// Those that make sense there. Scripts don't: people have been told to paste them.
const SCHEMES: [&str; 6] = ["http", "https", "file", "about", "data", "view-source"];

/// The address that was meant, unless it is something to search for
pub fn meant(text: &str) -> Option<String> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    if text.starts_with('/') && std::path::Path::new(text).exists() {
        return Some(format!("file://{}", encode_path(text)));
    }
    if let Some((scheme, rest)) = text.split_once(':') {
        let scheme = scheme.to_lowercase();
        if SCHEMES.contains(&scheme.as_str()) && !rest.is_empty() && !rest.starts_with(' ') {
            return Some(format!("{scheme}:{rest}"));
        }
    }
    if text.contains(char::is_whitespace) || text.starts_with(['?', '"']) {
        return None;
    }
    let host = text.split(['/', '?', '#']).next().unwrap_or(text);
    // A name in front of an @ is there to mislead someone.
    if host.contains('@') {
        return None;
    }
    let (name, port) = match host.rsplit_once(':') {
        Some((name, port)) if !name.contains(':') || name.ends_with(']') => (name, Some(port)),
        _ => (host, None),
    };
    if port.is_some_and(|p| p.parse::<u16>().is_err()) {
        return None;
    }
    let is_number = name.parse::<std::net::Ipv4Addr>().is_ok()
        || name
            .strip_prefix('[')
            .and_then(|n| n.strip_suffix(']'))
            .is_some_and(|n| n.parse::<std::net::Ipv6Addr>().is_ok());
    if is_number || name == "localhost" || name.ends_with(".localhost") || name.ends_with(".local")
    {
        return Some(format!("http://{text}"));
    }
    let parts: Vec<&str> = name.trim_end_matches('.').split('.').collect();
    let is_part = |p: &&str| {
        !p.is_empty()
            && p.chars()
                .all(|c| c.is_alphanumeric() || c == '-' || c == '_')
    };
    let is_end = |p: &str| {
        p.chars().count() > 1 && p.chars().all(|c| c.is_alphabetic()) || p.starts_with("xn--")
    };
    // One word with a port or a slash is a computer nearby.
    let is_near = parts.len() == 1 && (port.is_some() || text.ends_with('/'));
    let is_host =
        parts.iter().all(is_part) && (is_near || parts.len() > 1 && is_end(parts[parts.len() - 1]));
    is_host.then(|| format!("{}://{text}", if is_near { "http" } else { "https" }))
}

fn encode_path(path: &str) -> String {
    path.split('/')
        .map(|part| uri::encode(part.as_bytes()))
        .collect::<Vec<_>>()
        .join("/")
}

pub fn of_file(path: &str) -> String {
    format!("file://{}", encode_path(path))
}

pub fn search(engine: &str, text: &str) -> String {
    let found = ENGINES
        .iter()
        .find(|(name, _)| *name == engine)
        .unwrap_or(&ENGINES[0]);
    found
        .1
        .replace("%s", &encode_all(text.trim().trim_start_matches('?')))
}

/// Also the slash, which means something in an address
fn encode_all(text: &str) -> String {
    uri::encode(text.as_bytes())
        .replace('/', "%2F")
        .replace('&', "%26")
        .replace('+', "%2B")
        .replace('#', "%23")
}

/// The scheme, and the host with its port
pub fn parts(url: &str) -> (&str, &str) {
    let Some((scheme, rest)) = url.split_once("://") else {
        return (url.split(':').next().unwrap_or_default(), "");
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    (scheme, host.rsplit('@').next().unwrap_or(host))
}

/// What to call where it is: `example.org`, without what most of them begin with
pub fn site(url: &str) -> &str {
    let (scheme, host) = parts(url);
    match host {
        "" => scheme,
        host => host.strip_prefix("www.").unwrap_or(host),
    }
}

/// How it is in the field, unless someone changes it there. What isn't encrypted says so.
pub fn show(url: &str) -> String {
    if is_blank(url) {
        return String::new();
    }
    let short = url.strip_prefix("https://").unwrap_or(url);
    match short.matches('/').count() {
        1 => short.strip_suffix('/').unwrap_or(short).to_owned(),
        _ => short.to_owned(),
    }
}

pub fn is_blank(url: &str) -> bool {
    url.is_empty() || url == "about:blank"
}

/// Whether passwords for one may be typed into the other. The one of `example.org` is also for `login.example.org`, but
/// never the other way around, and never for one that isn't encrypted.
pub fn is_for(entry: &str, page: &str) -> bool {
    let entry = match entry.contains("://") {
        true => entry.to_owned(),
        false => format!("https://{entry}"),
    };
    let ((scheme, host), (page_scheme, page_host)) = (parts(&entry), parts(page));
    let is_safe =
        page_scheme == "https" || (page_scheme == "http" && scheme == "http" && host == page_host);
    let host = host.strip_prefix("www.").unwrap_or(host).to_lowercase();
    // `org` is not for everyone there.
    let is_whole = host.contains('.') || host == page_host;
    let page_host = page_host.to_lowercase();
    is_safe
        && is_whole
        && !host.is_empty()
        && (page_host == host || page_host.ends_with(&format!(".{host}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_and_words() {
        let is = |text: &str, url: &str| assert_eq!(meant(text).as_deref(), Some(url), "{text}");
        is(" example.org ", "https://example.org");
        is(
            "example.org/a b".split(' ').next().unwrap(),
            "https://example.org/a",
        );
        is("example.org:8080/x?y", "https://example.org:8080/x?y");
        is("HTTP://example.org", "http://example.org");
        is("localhost:3000", "http://localhost:3000");
        is("192.168.1.1", "http://192.168.1.1");
        is("[::1]:80/", "http://[::1]:80/");
        is("printer/", "http://printer/");
        is("bücher.de", "https://bücher.de");
        is("about:blank", "about:blank");
        for text in [
            "ladybird",
            "what is example.org",
            "3.14",
            "a.b.",
            "",
            "javascript:alert(1)",
            "bank.com@evil.org",
            "e.g.",
            "x:y",
        ] {
            assert_eq!(meant(text), None, "{text}");
        }
        assert_eq!(
            search("Ecosia", "a/b & c"),
            "https://ecosia.org/search?q=a%2Fb%20%26%20c"
        );
        assert!(search("nobody", "x").starts_with("https://duckduckgo.com/"));
    }

    #[test]
    fn how_they_are_shown() {
        assert_eq!(show("https://example.org/"), "example.org");
        assert_eq!(show("https://example.org/a/"), "example.org/a/");
        assert_eq!(show("http://example.org/a"), "http://example.org/a");
        assert_eq!(show("about:blank"), "");
        assert_eq!(site("https://www.example.org:80/a@b"), "example.org:80");
        assert_eq!(site("https://bank.com@evil.org/"), "evil.org");
        assert_eq!(site("file:///home"), "file");
    }

    #[test]
    fn passwords_stay_where_they_belong() {
        assert!(is_for(
            "https://www.example.org/login",
            "https://example.org/x"
        ));
        assert!(is_for("example.org", "https://login.example.org/"));
        assert!(!is_for("https://login.example.org", "https://example.org/"));
        assert!(!is_for("example.org", "https://badexample.org/"));
        assert!(!is_for("example.org", "http://example.org/"));
        assert!(!is_for("org", "https://example.org/"));
        assert!(is_for("http://router.lan", "http://router.lan/x"));
        assert!(!is_for("", "https://example.org/"));
    }
}
