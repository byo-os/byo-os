//! Checks of texts that aren't only a number: addresses, names of computers, dates and so on. The rules are in `sources.toml`.

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// Without zeros in front
fn is_number(text: &str, most: u64) -> bool {
    let is_digits = !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    let has_zero = text.len() > 1 && text.starts_with('0');
    is_digits && !has_zero && text.parse::<u64>().is_ok_and(|n| n <= most)
}

fn ipv4(text: &str) -> bool {
    text.split('.').count() == 4 && text.split('.').all(|part| is_number(part, 255))
}

fn ipv6(text: &str) -> bool {
    // The library is as strict as the RFC.
    text.parse::<std::net::Ipv6Addr>().is_ok()
}

/// `255.255.255.0` or `24`
fn ipv4_mask(text: &str) -> bool {
    if !text.contains('.') {
        return is_number(text, 32) && text != "0";
    }
    let bits = text.parse::<std::net::Ipv4Addr>().map_or(0, u32::from);
    bits != 0 && bits.leading_ones() + bits.trailing_zeros() == 32
}

fn network(text: &str, is_address: fn(&str) -> bool, most: u64) -> bool {
    let parts = text.split_once('/');
    parts.is_some_and(|(address, bits)| is_address(address) && is_number(bits, most))
}

/// How many characters a part of a name has if it is written in ASCII, by RFC 3492
fn punycode_length(text: &str) -> usize {
    let adapt = |delta: u32, count: u32, is_first: bool| {
        let mut delta = if is_first { delta / 700 } else { delta / 2 };
        delta += delta / count;
        let mut k = 0;
        while delta > 455 {
            delta /= 35;
            k += 36;
        }
        k + 36 * delta / (delta + 38)
    };
    let codes: Vec<u32> = text.chars().map(u32::from).collect();
    let basic = codes.iter().filter(|c| **c < 128).count();
    let mut length = basic + usize::from(basic > 0);
    let (mut next, mut delta, mut bias, mut done) = (128, 0u32, 72, basic as u32);
    while (done as usize) < codes.len() {
        let Some(least) = codes.iter().copied().filter(|c| *c >= next).min() else {
            break;
        };
        delta = delta.saturating_add((least - next).saturating_mul(done + 1));
        next = least;
        for code in &codes {
            if *code < next {
                delta = delta.saturating_add(1);
            }
            if *code == next {
                let (mut q, mut k) = (delta, 36u32);
                loop {
                    let t = k.saturating_sub(bias).clamp(1, 26);
                    length += 1;
                    if q < t {
                        break;
                    }
                    q = (q - t) / (36 - t);
                    k += 36;
                }
                bias = adapt(delta, done + 1, done == basic as u32);
                delta = 0;
                done += 1;
            }
        }
        delta = delta.saturating_add(1);
        next += 1;
    }
    length
}

fn host_name(text: &str) -> bool {
    let text = text.strip_suffix('.').unwrap_or(text);
    let mut length = 0;
    for part in text.split('.') {
        let part: String = part.to_lowercase().nfc().collect();
        let is_fine = |c: char| match c.is_ascii() {
            true => c == '-' || c.is_ascii_alphanumeric(),
            false => c.is_alphanumeric() || is_combining_mark(c),
        };
        let has_dashes = part.chars().skip(2).take(2).eq(['-', '-']);
        if part.is_empty()
            || part.starts_with('-')
            || part.ends_with('-')
            || !part.chars().all(is_fine)
            || (has_dashes && !part.starts_with("xn--"))
        {
            return false;
        }
        // It wouldn't fit whatever it is made of.
        if part.len() > 255 {
            return false;
        }
        let count = match part.is_ascii() {
            true => part.len(),
            false => 4 + punycode_length(&part),
        };
        if count > 63 {
            return false;
        }
        length += count + 1;
    }
    let last = text.rsplit('.').next().unwrap_or_default();
    length - 1 <= 253 && !last.bytes().all(|b| b.is_ascii_digit())
}

fn email(text: &str) -> bool {
    let Some((name, host)) = text.rsplit_once('@') else {
        return false;
    };
    if name.is_empty() || name.len() > 64 || text.len() > 254 {
        return false;
    }
    let is_plain = |c: char| {
        c.is_ascii_alphanumeric() || "!#$%&'*+-/=?^_`{|}~".contains(c) || u32::from(c) >= 0x80
    };
    let is_name = match name.strip_prefix('"') {
        Some(rest) => {
            let inside = rest.strip_suffix('"');
            inside.is_some_and(is_quoted)
        }
        None => name
            .split('.')
            .all(|part| !part.is_empty() && part.chars().all(is_plain)),
    };
    let address = host.strip_prefix('[').and_then(|h| h.strip_suffix(']'));
    is_name
        && match address {
            Some(address) => match address.get(..5) {
                Some(start) if start.eq_ignore_ascii_case("ipv6:") => ipv6(&address[5..]),
                _ => ipv4(address),
            },
            None => !host.ends_with('.') && host_name(host),
        }
}

fn is_quoted(text: &str) -> bool {
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        let is_fine = match c {
            '\\' => chars.next().is_some_and(|c| (' '..='~').contains(&c)),
            '"' => false,
            _ => (' '..='~').contains(&c) || u32::from(c) >= 0x80,
        };
        if !is_fine {
            return false;
        }
    }
    true
}

fn url(text: &str) -> bool {
    let Some((scheme, rest)) = text.split_once(':') else {
        return false;
    };
    let is_scheme = scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c));
    let is_bad = |c: char| c <= ' ' || c == '\u{7f}' || "\"<>`{}|\\^".contains(c);
    let mut escapes = text.split('%').skip(1);
    let has_escapes =
        escapes.all(|e| e.len() > 1 && e.bytes().take(2).all(|b| b.is_ascii_hexdigit()));
    if !is_scheme || rest.is_empty() || text.contains(is_bad) || !has_escapes {
        return false;
    }
    let scheme = scheme.to_ascii_lowercase();
    let is_web = ["http", "https", "ws", "wss", "ftp", "file"].contains(&&*scheme);
    let Some(rest) = rest.strip_prefix("//") else {
        return !is_web;
    };
    let place = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let (host, port) = match place.rfind(':') {
        Some(at) if !place.ends_with(']') => (&place[..at], Some(&place[at + 1..])),
        _ => (place, None),
    };
    let digits = port.unwrap_or_default();
    let is_port = digits.bytes().all(|b| b.is_ascii_digit())
        && (digits.is_empty() || digits.parse::<u16>().is_ok());
    if !is_port || place.contains('@') {
        return false;
    }
    match host.strip_prefix('[') {
        Some(host) => host.strip_suffix(']').is_some_and(ipv6),
        None if host.is_empty() => port.is_none() && (scheme == "file" || !is_web),
        None => ipv4(host) || host_name(host),
    }
}

/// A URL of the web, or one without `https://`, as people write them
fn website(text: &str) -> bool {
    let start = text.to_ascii_lowercase();
    match start.starts_with("http://") || start.starts_with("https://") {
        true => url(text),
        false => {
            let host = text.split(['/', ':', '?', '#']).next();
            host.is_some_and(|h| h.contains('.')) && url(&format!("https://{text}"))
        }
    }
}

fn version(text: &str) -> bool {
    let (text, build) = match text.split_once('+') {
        Some((text, build)) => (text, Some(build)),
        None => (text, None),
    };
    let (core, before) = match text.split_once('-') {
        Some((core, before)) => (core, Some(before)),
        None => (text, None),
    };
    let is_part =
        |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    let has_no_zeros = |p: &str| !p.bytes().all(|b| b.is_ascii_digit()) || is_number(p, u64::MAX);
    core.split('.').count() == 3
        && core.split('.').all(|n| is_number(n, u64::MAX))
        && before.is_none_or(|b| b.split('.').all(|p| is_part(p) && has_no_zeros(p)))
        && build.is_none_or(|b| b.split('.').all(is_part))
}

/// A number with exactly that many digits
fn part(text: &str, digits: usize) -> Option<u32> {
    let is_fine = text.len() == digits && text.bytes().all(|b| b.is_ascii_digit());
    is_fine.then(|| text.parse().ok())?
}

fn date(text: &str) -> bool {
    let text = text.replace('-', "");
    if text.len() != 8 || !text.is_ascii() {
        return false;
    }
    let (year, month, day) = (
        part(&text[..4], 4),
        part(&text[4..6], 2),
        part(&text[6..], 2),
    );
    let (Some(year), Some(month), Some(day)) = (year, month, day) else {
        return false;
    };
    let is_leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        2 if is_leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => 0,
    };
    (1..=days).contains(&day)
}

fn time(text: &str) -> bool {
    let (text, offset) = match text.find(['Z', '+', '-']) {
        Some(at) => text.split_at(at),
        None => (text, ""),
    };
    let pair = |text: &str, hours: u32| {
        let (h, m) = text.split_once(':')?;
        Some((part(h, 2)?, part(m, 2)?)).filter(|(h, m)| *h <= hours && *m < 60)
    };
    let is_offset = match offset {
        "" | "Z" => true,
        offset => pair(&offset[1..], 23).is_some(),
    };
    let Some((minutes, seconds)) = text.get(..5).map(|m| (m, &text[5..])) else {
        return false;
    };
    let Some((hour, minute)) = pair(minutes, 24) else {
        return false;
    };
    let (second, more) = match seconds.strip_prefix(':') {
        Some(seconds) => {
            let (whole, more) = seconds.split_once(['.', ',']).unwrap_or((seconds, "0"));
            let is_more = !more.is_empty() && more.bytes().all(|b| b.is_ascii_digit());
            match part(whole, 2).filter(|s| *s <= 60 && is_more) {
                Some(second) => (second, more),
                None => return false,
            }
        }
        None if seconds.is_empty() => (0, "0"),
        None => return false,
    };
    let is_midnight = minute == 0 && second == 0 && more.bytes().all(|b| b == b'0');
    is_offset && (hour < 24 || is_midnight)
}

/// Latitude and longitude, as numbers or with degrees, minutes and seconds
fn coordinates(text: &str) -> bool {
    let number = |text: &str, most: f64| {
        let digits = text.trim_start_matches(['+', '-']);
        let is_plain = digits.bytes().all(|b| b.is_ascii_digit() || b == b'.')
            && digits.starts_with(|c: char| c.is_ascii_digit())
            && !digits.ends_with('.');
        is_plain && text.parse::<f64>().is_ok_and(|n| n.abs() <= most)
    };
    let degrees = |text: &str, most: f64, signs: [char; 2]| {
        let text = text.strip_suffix(signs)?;
        let (degrees, text) = text.split_once('°')?;
        let (minutes, seconds) = text.split_once('′')?;
        let seconds = seconds.strip_suffix('″')?;
        let all = [degrees, minutes, seconds].map(|t| t.parse::<f64>().ok());
        let [Some(d), Some(m), Some(s)] = all else {
            return None;
        };
        let is_fine = (0.0..60.0).contains(&m) && (0.0..60.0).contains(&s) && d >= 0.0;
        (is_fine && d + m / 60.0 + s / 3600.0 <= most).then_some(())
    };
    let Some((latitude, longitude)) = text.split_once([',', ' ']) else {
        return false;
    };
    let longitude = longitude.trim_start();
    number(latitude, 90.0) && number(longitude, 180.0)
        || degrees(latitude, 90.0, ['N', 'S']).is_some()
            && degrees(longitude, 180.0, ['E', 'W']).is_some()
}

/// The same address in the form that everyone should write, as RFC 5952 says
pub fn tidy_ipv6(text: &str) -> Option<String> {
    Some(text.parse::<std::net::Ipv6Addr>().ok()?.to_string())
}

/// Nothing if there is no such check here
pub fn check(name: &str, text: &str) -> Option<bool> {
    Some(match name {
        "ipv4" => ipv4(text),
        "ipv4-mask" => ipv4_mask(text),
        "ipv4-cidr" => network(text, ipv4, 32),
        "ipv6" => ipv6(text),
        "ipv6-canonical" => tidy_ipv6(text).is_some_and(|t| t == text),
        "ipv6-cidr" => network(text, ipv6, 128),
        "ipv6-zone" => text.split_once('%').is_some_and(|(address, zone)| {
            let is_zone = !zone.contains(|c: char| c.is_whitespace() || c == '%' || c == '/');
            ipv6(address) && !zone.is_empty() && is_zone
        }),
        "port" => is_number(text, 65535) && text != "0",
        "port-forward" => {
            let ports = text.split_once('/').map_or(text, |(ports, _)| ports);
            let is_port = |text| is_number(text, 65535) && text != "0";
            ports
                .split_once(':')
                .is_some_and(|(here, there)| is_port(here) && is_port(there))
        }
        "hostname" => host_name(text),
        "email" => email(text),
        "url" => url(text),
        "website" => website(text),
        "semver" => version(text),
        "asn" => {
            let number = text.strip_prefix("AS").unwrap_or(text);
            match number.split_once('.') {
                Some((a, b)) => is_number(a, 65535) && is_number(b, 65535),
                None => is_number(number, u64::from(u32::MAX)),
            }
        }
        "date" => date(text),
        "time" => time(text),
        "date-time" => text
            .split_once('T')
            .is_some_and(|(d, t)| date(d) && time(t)),
        "card-expiry" => {
            let month = text.get(..2).and_then(|m| part(m, 2));
            month.is_some_and(|m| (1..=12).contains(&m))
        }
        "coordinates" => coordinates(text),
        _ => return None,
    })
}
