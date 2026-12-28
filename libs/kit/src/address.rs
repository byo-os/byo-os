//! Where a server is, and whether that is this computer. We decide that, never the server.

use std::net::{Ipv4Addr, Ipv6Addr};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    pub is_secure: bool,
    /// Without the brackets of IPv6
    host: String,
    port: Option<u16>,
    /// What comes before `/v1`, without a slash at its end
    path: String,
}

/// The only names and numbers that count as this computer. `localhost` could be something else in a network, so it
/// is always asked by its number.
fn is_loopback(host: &str) -> bool {
    let v4 = host.parse::<Ipv4Addr>().is_ok_and(|a| a.is_loopback());
    v4 || host.parse::<Ipv6Addr>().is_ok_and(|a| a.is_loopback())
}

impl Address {
    /// On this computer
    pub fn here(port: u16) -> Self {
        Self {
            is_secure: false,
            host: "127.0.0.1".to_owned(),
            port: Some(port),
            path: String::new(),
        }
    }

    /// As people type it: `localhost:8080`, `https://ai.example.org/v1` and so on
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let (scheme, rest) = match text.split_once("://") {
            Some((scheme, rest)) => (Some(scheme.to_lowercase()), rest),
            None => (None, text),
        };
        let is_odd =
            |c: char| c.is_whitespace() || c.is_control() || "@?#\\\"'<>{}|^`%".contains(c);
        if rest.contains(is_odd) {
            return None;
        }
        let (place, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
        let (host, port) = match place.strip_prefix('[') {
            Some(rest) => {
                let (host, rest) = rest.split_once(']')?;
                host.parse::<Ipv6Addr>().ok()?;
                (
                    host,
                    rest.strip_prefix(':').or(rest.is_empty().then_some("")),
                )
            }
            None => match place.split_once(':') {
                Some((host, port)) => (host, Some(port)),
                None => (place, Some("")),
            },
        };
        let port = match port? {
            "" => None,
            port => Some(port.parse::<u16>().ok().filter(|p| *p > 0)?),
        };
        let host = host.to_lowercase();
        let is_name = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':');
        if host.is_empty() || host.starts_with('-') || !host.chars().all(is_name) {
            return None;
        }
        let host = match host.as_str() {
            "localhost" => "127.0.0.1".to_owned(),
            _ => host,
        };
        let is_secure = match scheme.as_deref() {
            Some("http") => false,
            Some("https") => true,
            Some(_) => return None,
            // Nothing goes over a network without encryption unless someone says so.
            None => !is_loopback(&host),
        };
        let path = path.trim_end_matches('/');
        let path = path.strip_suffix("/v1").unwrap_or(path);
        Some(Self {
            is_secure,
            host,
            port,
            path: path.trim_end_matches('/').to_owned(),
        })
    }

    pub fn is_here(&self) -> bool {
        is_loopback(&self.host)
    }

    /// The server, as people know it
    pub fn name(&self) -> String {
        let host = match self.host.contains(':') {
            true => format!("[{}]", self.host),
            false => self.host.clone(),
        };
        match self.port {
            Some(port) => format!("{host}:{port}"),
            None => host,
        }
    }

    /// The server without what is on it, which is what people agree to
    pub fn origin(&self) -> String {
        let scheme = if self.is_secure { "https" } else { "http" };
        format!("{scheme}://{}", self.name())
    }

    pub fn url(&self, path: &str) -> String {
        format!("{}{}{path}", self.origin(), self.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Option<(String, bool)> {
        Address::parse(text).map(|a| (a.url("/v1/models"), a.is_here()))
    }

    #[test]
    fn this_computer() {
        let here = |url: &str| Some((url.to_owned(), true));
        assert_eq!(
            read("localhost:8080"),
            here("http://127.0.0.1:8080/v1/models")
        );
        assert_eq!(
            read(" http://LOCALHOST:1/v1/ "),
            here("http://127.0.0.1:1/v1/models")
        );
        assert_eq!(read("127.0.0.2"), here("http://127.0.0.2/v1/models"));
        assert_eq!(read("http://[::1]:80"), here("http://[::1]:80/v1/models"));
        assert_eq!(Address::here(5).url("/x"), "http://127.0.0.1:5/x");
    }

    #[test]
    fn others() {
        let there = |url: &str| Some((url.to_owned(), false));
        assert_eq!(
            read("ai.example.org"),
            there("https://ai.example.org/v1/models")
        );
        assert_eq!(
            read("http://192.168.1.5:11434"),
            there("http://192.168.1.5:11434/v1/models")
        );
        assert_eq!(
            read("https://a.org/b/v1"),
            there("https://a.org/b/v1/models")
        );
        // These only look like it, or could lead anywhere.
        for text in [
            "0.0.0.0",
            "localhost.example.org",
            "127.0.0.1.example.org",
            "127.1",
            "[::]",
        ] {
            assert!(read(text).is_some_and(|(_, is_here)| !is_here), "{text}");
        }
    }

    #[test]
    fn nonsense() {
        let all = [
            "",
            "http://",
            "ftp://a",
            "a:b",
            "a:0",
            "a:70000",
            "me@a",
            "http://127.0.0.1@evil.org",
            "a b",
            "[1]",
            "[::1",
            "a/?x",
            "-x",
            "a%2e",
        ];
        for text in all {
            assert_eq!(read(text), None, "{text}");
        }
    }
}
