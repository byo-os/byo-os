//! Addresses in feeds, pages and books

use byo_kit::{uri, web};

/// The scheme in lower case, if it begins with one
pub fn scheme(address: &str) -> Option<String> {
    let (scheme, _) = address.split_once(':')?;
    let is_first = scheme.starts_with(|c: char| c.is_ascii_alphabetic());
    let is_one = |c: char| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.');
    (is_first && scheme.chars().all(is_one)).then(|| scheme.to_ascii_lowercase())
}

/// What someone has typed or opened, such as `example.org/blog` or `feed:https://example.org/rss`, as an address that can be
/// asked. `http` becomes `https`, except on this computer.
pub fn typed(text: &str) -> Option<String> {
    let mut text = text.trim();
    for prefix in [
        "feed://",
        "feed:",
        "itpc://",
        "podcast://",
        "podcast:",
        "rss://",
    ] {
        let start = text.get(..prefix.len());
        if start.is_some_and(|s| s.eq_ignore_ascii_case(prefix)) {
            text = text[prefix.len()..].trim_start_matches('/');
            break;
        }
    }
    if text.is_empty() || text.contains(char::is_whitespace) {
        return None;
    }
    let url = match text.contains("://") {
        true => text.to_owned(),
        false => format!("https://{text}"),
    };
    let url = secure(&uri::ascii(&url));
    let host = url.split("://").nth(1)?.split(['/', '?', '#']).next()?;
    let is_name = host.contains('.') || host.contains(':') || host.starts_with("localhost");
    (is_name && web::is_safe(&url)).then_some(url)
}

/// With `https` instead of `http`, except on this computer
pub fn secure(url: &str) -> String {
    let rest = url.get(..7).filter(|s| s.eq_ignore_ascii_case("http://"));
    match rest {
        Some(_) if !web::is_safe(url) => format!("https://{}", &url[7..]),
        _ => url.to_owned(),
    }
}

/// `to` seen from `base`, as a whole address. Only `http` and `https`, so nothing that is in here opens anything else.
pub fn join(base: &str, to: &str) -> Option<String> {
    let to = uri::ascii(to.trim());
    let whole = match scheme(&to) {
        Some(s) if s == "http" || s == "https" => {
            let rest = to[s.len() + 1..].strip_prefix("//")?;
            format!("{s}://{rest}")
        }
        Some(_) => return None,
        None => {
            let (scheme, rest) = base.split_once("://")?;
            if let Some(rest) = to.strip_prefix("//") {
                format!("{scheme}://{rest}")
            } else {
                let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
                let (host, path) = rest.split_at(end);
                let path = match path.starts_with('/') {
                    true => path.to_owned(),
                    false => format!("/{path}"),
                };
                format!("{scheme}://{host}{}", relative(&path, &to))
            }
        }
    };
    let host = whole.split("://").nth(1)?;
    let is_fine = !host.is_empty() && !host.starts_with(['/', '?', '#']);
    (is_fine && whole.len() <= 8192).then_some(whole)
}

/// The path, query and part of `to`, seen from a path such as `/a/b?c`. Also for paths in books, which begin without a slash.
pub fn relative(base: &str, to: &str) -> String {
    let base = base.split('#').next().unwrap_or_default();
    if to.is_empty() {
        return base.to_owned();
    }
    if to.starts_with('#') {
        return format!("{base}{to}");
    }
    let folder = base.split('?').next().unwrap_or_default();
    if to.starts_with('?') {
        return format!("{folder}{to}");
    }
    let end = to.find(['?', '#']).unwrap_or(to.len());
    let (path, rest) = to.split_at(end);
    let folder = match path.starts_with('/') {
        true => "",
        false => folder.rfind('/').map_or("", |at| &folder[..at + 1]),
    };
    let is_whole = path.starts_with('/') || base.starts_with('/') || base.is_empty();
    let joined = format!("{folder}{path}");
    let mut parts: Vec<&str> = Vec::new();
    for part in joined.split('/') {
        match part {
            "." => {}
            ".." => {
                parts.pop();
            }
            "" if parts.is_empty() => {}
            _ => parts.push(part),
        }
    }
    if joined.ends_with("/.") || joined.ends_with("/..") {
        parts.push("");
    }
    let start = if is_whole { "/" } else { "" };
    format!("{start}{}{rest}", parts.join("/"))
}

/// The computer that it is on, in lower case, with neither name nor port
pub fn host(url: &str) -> Option<String> {
    let rest = url.split_once("://")?.1;
    let all = rest.split(['/', '?', '#', '\\']).next()?;
    let all = all.rsplit('@').next()?;
    let name = match all.starts_with('[') {
        true => all.split_inclusive(']').next()?,
        false => all.split(':').next()?,
    };
    (!name.is_empty()).then(|| name.to_ascii_lowercase())
}

/// The part of a name that people have registered, roughly: `images.example.co.uk` is `example.co.uk`.
pub fn site(host: &str) -> &str {
    let mut dots = host.rmatch_indices('.').map(|(at, _)| at);
    let (last, second, third) = (dots.next(), dots.next(), dots.next());
    let (Some(last), Some(second)) = (last, second) else {
        return host;
    };
    let is_country = host.len() - last == 3;
    let family = &host[second + 1..last];
    let is_shared = matches!(
        family,
        "co" | "com" | "org" | "net" | "ac" | "gov" | "edu" | "or" | "ne"
    );
    match (is_country && is_shared, third) {
        (true, Some(third)) => &host[third + 1..],
        (true, None) => host,
        (false, _) => &host[second + 1..],
    }
}

/// What is shown of an address: `example.org/blog`
pub fn short(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let rest = rest.strip_prefix("www.").unwrap_or(rest);
    rest.trim_end_matches('/')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_people_type() {
        let is = |text: &str, url: &str| assert_eq!(typed(text).as_deref(), Some(url), "{text}");
        is(" example.org/blog ", "https://example.org/blog");
        is("feed://example.org/rss", "https://example.org/rss");
        is("feed:https://example.org/rss", "https://example.org/rss");
        is("http://example.org/ä", "https://example.org/%C3%A4");
        is("http://localhost:8080/feed", "http://localhost:8080/feed");
        for wrong in [
            "",
            "example",
            "two words.org",
            "file:///etc/passwd",
            "javascript:alert(1)",
        ] {
            assert_eq!(typed(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn whole_addresses() {
        let to = |to: &str| join("https://a.org/x/y?z#w", to).unwrap_or_default();
        assert_eq!(to("b"), "https://a.org/x/b");
        assert_eq!(to("../b/./c?d=/../e"), "https://a.org/b/c?d=/../e");
        assert_eq!(to("../../../b"), "https://a.org/b");
        assert_eq!(to("/b/"), "https://a.org/b/");
        assert_eq!(to("//b.org/x y"), "https://b.org/x%20y");
        assert_eq!(to("?q"), "https://a.org/x/y?q");
        assert_eq!(to("#t"), "https://a.org/x/y?z#t");
        assert_eq!(to("HTTP://b.org/"), "http://b.org/");
        assert_eq!(
            join("https://a.org", "b").as_deref(),
            Some("https://a.org/b")
        );
        assert_eq!(
            join("https://a.org?q", "b").as_deref(),
            Some("https://a.org/b")
        );
        for wrong in [
            "javascript:x",
            "data:text/html,x",
            "file:///x",
            "https:///x",
            "mailto:a@b.org",
        ] {
            assert_eq!(to(wrong), "", "{wrong}");
        }
        assert_eq!(
            relative("OEBPS/text/one.xhtml", "../images/a.png"),
            "OEBPS/images/a.png"
        );
        assert_eq!(relative("one.xhtml", "../../a.png"), "a.png");
        assert_eq!(relative("text/one.xhtml", "#n1"), "text/one.xhtml#n1");
    }

    #[test]
    fn parts() {
        assert_eq!(host("https://ana@B.org:80/x").as_deref(), Some("b.org"));
        assert_eq!(host("https://[::1]:80/x").as_deref(), Some("[::1]"));
        assert_eq!(host("x"), None);
        assert_eq!(site("i.example.co.uk"), "example.co.uk");
        assert_eq!(site("www.example.org"), "example.org");
        assert_eq!(site("example.org"), "example.org");
        assert_eq!(short("https://www.example.org/"), "example.org");
    }
}
