//! What the text of a code is for.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Meaning {
    /// A website. `host` is the computer that it is on, as people should see it before they open it.
    Link { address: String, host: String },
    /// A pass for guests of a device, which Devices opens. It never adds one.
    Pass(String),
    /// It adds a device or a person to BYO/OS. That only begins in Settings: nothing may be opened with this text.
    Device,
    /// Anything else
    Text(String),
}

/// Secrets of `libs/link` that lead into an account or set up a device
const DEVICES: [&str; 2] = ["byo1:", "byo-setup1:"];

const PASS: &str = "byo-guest1:";

pub fn meaning(text: &str) -> Meaning {
    let text = text.trim();
    let small = text.to_ascii_lowercase();
    // Also inside of a link, as one must not add devices
    if DEVICES.iter().any(|d| small.contains(d)) {
        return Meaning::Device;
    }
    let is_word = !text.contains(|c: char| c.is_whitespace() || c.is_control());
    if small.starts_with(PASS) && is_word {
        return Meaning::Pass(format!("{PASS}{}", &text[PASS.len()..]));
    }
    match host(text).filter(|_| is_word) {
        Some(host) => Meaning::Link {
            address: text.to_owned(),
            host,
        },
        None => Meaning::Text(text.to_owned()),
    }
}

/// The computer that the address of a website is on, as browsers see it
fn host(address: &str) -> Option<String> {
    let (scheme, rest) = address.split_once("://")?;
    if !["http", "https"]
        .iter()
        .any(|s| scheme.eq_ignore_ascii_case(s))
    {
        return None;
    }
    let server = rest.split(['/', '?', '#', '\\']).next()?;
    // What is before it is only a name, which can look like another host.
    let server = server.rsplit('@').next()?;
    let host = match server.rsplit_once(':') {
        Some((host, port)) if port.bytes().all(|b| b.is_ascii_digit()) => host,
        _ => server,
    };
    let is_plain = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_');
    let is_number = || {
        let inside = host.strip_prefix('[').and_then(|h| h.strip_suffix(']'));
        inside.is_some_and(|h| h.parse::<std::net::Ipv6Addr>().is_ok())
    };
    // Letters of other scripts can look like those of a known one. Real ones are written as `xn--`.
    let is_fine = !host.is_empty() && (host.bytes().all(is_plain) || is_number());
    is_fine.then(|| host.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts() {
        for (address, expected) in [
            ("https://Example.org/a?b#c", Some("example.org")),
            ("HTTP://example.org:8080", Some("example.org")),
            ("https://bank.com@evil.org/", Some("evil.org")),
            ("https://evil.org\\@bank.com/", Some("evil.org")),
            ("http://[::1]:80/x", Some("[::1]")),
            ("https://b\u{430}nk.com/", None),
            ("https:///x", None),
            ("ftp://example.org/", None),
            ("example.org", None),
        ] {
            assert_eq!(host(address).as_deref(), expected, "{address}");
        }
    }

    #[test]
    fn what_it_is_for() {
        let link = Meaning::Link {
            address: "https://a.org/x".into(),
            host: "a.org".into(),
        };
        assert_eq!(meaning(" https://a.org/x\n"), link);
        for text in [
            "byo1:AbC",
            "BYO1:ABC",
            "byo-devices:byo1:AbC",
            "https://a.org/#byo1:AbC",
            "byo-setup1:x",
        ] {
            assert_eq!(meaning(text), Meaning::Device, "{text}");
        }
        assert_eq!(
            meaning("BYO-GUEST1:AbC"),
            Meaning::Pass("byo-guest1:AbC".into())
        );
        for text in ["javascript:alert(1)", "https://a.org/ and more", "Hello"] {
            assert_eq!(meaning(text), Meaning::Text(text.into()));
        }
    }
}
