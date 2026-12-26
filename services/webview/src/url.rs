//! Addresses of websites, as far as one has to know what is in them: relative ones, and whether one is within another.
//!
//! Only `http` and `https`. What browsers would guess about something strange is an error here, so that nothing is taken
//! for a part of a website that isn't.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Url {
    is_secure: bool,
    host: String,
    /// Unless it is the usual one
    port: Option<u16>,
    /// It begins with a slash, and has no `..` in it.
    path: String,
    query: Option<String>,
}

/// Without what browsers leave out as well
fn trimmed(text: &str) -> String {
    text.trim_matches(|c: char| c <= ' ')
        .chars()
        .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
        .collect()
}

/// What can't be in an address is written as `%20` and so on.
fn encoded(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'"' | b'<' | b'>' | b'`' | b'{' | b'}' => out += &format!("%{byte:02X}"),
            0x21..=0x7e => out.push(char::from(byte)),
            _ => out += &format!("%{byte:02X}"),
        }
    }
    out
}

/// Without `.` and `..`, also if they are written as `%2e`
fn normal(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    let mut is_folder = false;
    for part in path.strip_prefix('/').unwrap_or(path).split('/') {
        let plain = part.to_ascii_lowercase().replace("%2e", ".");
        is_folder = matches!(plain.as_str(), "." | "..");
        match plain.as_str() {
            "." => {}
            ".." => drop(parts.pop()),
            _ => parts.push(part),
        }
    }
    let end = if is_folder && !parts.is_empty() {
        "/"
    } else {
        ""
    };
    format!("/{}{end}", parts.join("/"))
}

/// The scheme, if it begins with one
fn scheme(text: &str) -> Option<&str> {
    let (scheme, _) = text.split_once(':')?;
    let mut chars = scheme.chars();
    let is_scheme = chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    is_scheme.then_some(scheme)
}

impl Url {
    pub fn parse(text: &str) -> Option<Self> {
        let text = trimmed(text);
        let (scheme, rest) = text.split_once("://")?;
        let is_secure = match scheme.to_ascii_lowercase().as_str() {
            "https" => true,
            "http" => false,
            _ => return None,
        };
        Self::after_scheme(is_secure, rest)
    }

    fn after_scheme(is_secure: bool, rest: &str) -> Option<Self> {
        let end = rest.find(['/', '\\', '?', '#']).unwrap_or(rest.len());
        let (host, rest) = rest.split_at(end);
        let (host, port) = match host.rsplit_once(':') {
            Some((host, port)) if !host.contains(':') || host.ends_with(']') => {
                let port = match port {
                    "" => None,
                    port if port.bytes().all(|b| b.is_ascii_digit()) => Some(port.parse().ok()?),
                    _ => return None,
                };
                (host, port)
            }
            _ => (host, None),
        };
        let is_number = |host: &str| {
            let inside = host.strip_prefix('[').and_then(|h| h.strip_suffix(']'));
            inside.is_some_and(|h| h.parse::<std::net::Ipv6Addr>().is_ok())
        };
        // Names in front of an @ are left out here, as are letters that would have to be written in another way.
        let is_name = |host: &str| {
            !host.is_empty()
                && host
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_'))
        };
        if !is_name(host) && !is_number(host) {
            return None;
        }
        let usual = if is_secure { 443 } else { 80 };
        let mut url = Self {
            is_secure,
            host: host.to_ascii_lowercase(),
            port: port.filter(|p| *p != usual),
            path: "/".into(),
            query: None,
        };
        url.set_rest(rest);
        Some(url)
    }

    /// The path and what comes after it. What is after `#` isn't kept.
    fn set_rest(&mut self, rest: &str) {
        let rest = rest.split('#').next().unwrap_or_default();
        let (path, query) = match rest.split_once('?') {
            Some((path, query)) => (path, Some(encoded(query))),
            None => (rest, None),
        };
        self.path = normal(&encoded(&path.replace('\\', "/")));
        self.query = query;
    }

    /// What `text` means on this page
    pub fn join(&self, text: &str) -> Option<Self> {
        let text = trimmed(text);
        if let Some(scheme) = scheme(&text) {
            let is_web =
                scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https");
            return is_web.then(|| Self::parse(&text)).flatten();
        }
        let slashes = text.replace('\\', "/");
        if let Some(rest) = slashes.strip_prefix("//") {
            return Self::after_scheme(self.is_secure, rest);
        }
        let mut url = self.clone();
        match text.chars().next() {
            None | Some('#') => {}
            Some('?') => url.set_rest(&format!("{}{text}", self.path)),
            Some('/' | '\\') => url.set_rest(&text),
            _ => url.set_rest(&format!("{}{text}", self.folder())),
        }
        Some(url)
    }

    /// The path up to its last slash
    fn folder(&self) -> &str {
        &self.path[..=self.path.rfind('/').unwrap_or(0)]
    }

    /// Everything next to this page and below that, which is the scope of an app that doesn't say another
    pub fn beside(&self) -> Self {
        Self {
            path: self.folder().to_owned(),
            query: None,
            ..self.clone()
        }
    }

    pub fn has_same_origin(&self, other: &Self) -> bool {
        (self.is_secure, &self.host, self.port) == (other.is_secure, &other.host, other.port)
    }

    /// As in the specification of manifests: `/app` also has `/application`, so most end with a slash.
    pub fn is_within(&self, scope: &Self) -> bool {
        self.has_same_origin(scope) && self.path.starts_with(&scope.path)
    }

    /// Nobody on the way can read or change what is there: it is encrypted, or on this computer.
    pub fn is_safe(&self) -> bool {
        let is_here = matches!(self.host.as_str(), "localhost" | "127.0.0.1" | "[::1]")
            || self.host.ends_with(".localhost");
        self.is_secure || is_here
    }

    pub fn host(&self) -> &str {
        &self.host
    }
}

impl fmt::Display for Url {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let scheme = if self.is_secure { "https" } else { "http" };
        write!(f, "{scheme}://{}", self.host)?;
        if let Some(port) = self.port {
            write!(f, ":{port}")?;
        }
        write!(f, "{}", self.path)?;
        match &self.query {
            Some(query) => write!(f, "?{query}"),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> Url {
        Url::parse(text).unwrap_or_else(|| panic!("{text}"))
    }

    #[test]
    fn addresses_are_read_and_written() {
        for (text, is) in [
            ("https://a.org", "https://a.org/"),
            (" HTTPS://A.org:443/x/../y?z#w ", "https://a.org/y?z"),
            ("http://a.org:8080/%2e%2E/a/./b/", "http://a.org:8080/a/b/"),
            ("https://a.org/ü b", "https://a.org/%C3%BC%20b"),
            ("https://a.org\\b\\..\\c", "https://a.org/c"),
            ("http://[::1]:3000/", "http://[::1]:3000/"),
            ("https://a.org/x/..", "https://a.org/"),
            ("https://a.org/x/y/..", "https://a.org/x/"),
        ] {
            assert_eq!(url(text).to_string(), is, "{text}");
        }
        for text in [
            "a.org",
            "ftp://a.org",
            "https://",
            "https://a@b.org/",
            "https://a.org:x/",
            "https://a.org:99999/",
            "https://bü.org/",
            "https://a b/",
            "javascript://a.org/%0aalert(1)",
        ] {
            assert_eq!(Url::parse(text), None, "{text}");
        }
    }

    #[test]
    fn relative_ones() {
        let base = url("https://a.org/one/two?three");
        for (text, is) in [
            ("", "https://a.org/one/two?three"),
            ("#x", "https://a.org/one/two?three"),
            ("?q", "https://a.org/one/two?q"),
            ("x", "https://a.org/one/x"),
            (".", "https://a.org/one/"),
            ("../x?y", "https://a.org/x?y"),
            ("../../../x", "https://a.org/x"),
            ("/x", "https://a.org/x"),
            ("//b.org/x", "https://b.org/x"),
            ("\\\\b.org\\x", "https://b.org/x"),
            ("http://b.org", "http://b.org/"),
        ] {
            assert_eq!(
                base.join(text).map(|u| u.to_string()).as_deref(),
                Some(is),
                "{text}"
            );
        }
        assert_eq!(base.join("javascript:alert(1)"), None);
        assert_eq!(base.join("data:text/html,x"), None);
    }

    #[test]
    fn what_is_within() {
        let scope = url("https://a.org/app/");
        let is = |text: &str| url(text).is_within(&scope);
        assert!(is("https://a.org/app/") && is("https://a.org/app/x?y#z"));
        assert!(!is("https://a.org/app") && !is("https://a.org/other"));
        assert!(!is("http://a.org/app/") && !is("https://a.org:444/app/"));
        assert!(!is("https://a.org.evil.org/app/") && !is("https://x.a.org/app/"));
        assert!(!is("https://a.org/app/../secret"));
        assert!(!is("https://a.org/app/%2e%2e/secret"));
        assert_eq!(
            url("https://a.org/app/start?x").beside().to_string(),
            "https://a.org/app/"
        );
        assert!(url("http://localhost:3000/").is_safe() && !url("http://a.org/").is_safe());
    }
}
