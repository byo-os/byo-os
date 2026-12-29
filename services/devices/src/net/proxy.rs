//! Which proxy leads to a relay. iroh takes the one of the environment for everything, also for what `NO_PROXY` names.

use std::net::IpAddr;

/// The address of the proxy for a host, or nothing if there is a direct way. `host` can be an IPv6 address in brackets.
pub fn of(
    host: &str,
    port: Option<u16>,
    is_tls: bool,
    get: impl Fn(&str) -> Option<String>,
) -> Option<String> {
    let find = |names: &[&str]| {
        let mut values = names.iter().filter_map(|n| get(n));
        values
            .find(|v| !v.trim().is_empty())
            .map(|v| v.trim().to_owned())
    };
    let without = find(&["no_proxy", "NO_PROXY"]).unwrap_or_default();
    if is_direct(host, port, &without) {
        return None;
    }
    // A header of a request can be in `HTTP_PROXY` of a program that a web server has started.
    let plain: &[&str] = match get("REQUEST_METHOD") {
        Some(_) => &["http_proxy"],
        None => &["http_proxy", "HTTP_PROXY"],
    };
    let tls: &[&str] = &["https_proxy", "HTTPS_PROXY"];
    let all: &[&str] = &["all_proxy", "ALL_PROXY"];
    let order = match is_tls {
        true => [tls, all, plain],
        false => [plain, all, tls],
    };
    let proxy = order.into_iter().find_map(find)?;
    match proxy.contains("://") {
        true => Some(proxy),
        false => Some(format!("http://{proxy}")),
    }
}

fn is_direct(host: &str, port: Option<u16>, without: &str) -> bool {
    let host = host
        .trim_start_matches('[')
        .trim_end_matches([']', '.'])
        .to_ascii_lowercase();
    let ip = host.parse::<IpAddr>().ok().map(|ip| ip.to_canonical());
    let entries = without.split([',', ' ', '\t']).filter(|e| !e.is_empty());
    entries.map(str::to_ascii_lowercase).any(|entry| {
        if entry == "*" {
            return true;
        }
        let (name, only) = split_port(&entry);
        if only.is_some() && only != port {
            return false;
        }
        match ip {
            Some(ip) => is_in(ip, name),
            None => {
                let name = name.trim_start_matches("*.").trim_matches('.');
                let before = host.strip_suffix(name);
                !name.is_empty() && before.is_some_and(|b| b.is_empty() || b.ends_with('.'))
            }
        }
    })
}

/// `a.example:80`, `[::1]:80`, and also `::1`, which has no port
fn split_port(entry: &str) -> (&str, Option<u16>) {
    if let Some((ip, rest)) = entry.strip_prefix('[').and_then(|e| e.split_once(']')) {
        // `[::1]/64` isn't anything that people write.
        return (ip, rest.strip_prefix(':').and_then(|p| p.parse().ok()));
    }
    match entry.split_once(':') {
        Some((name, port)) if !port.contains(':') => match port.parse() {
            Ok(port) => (name, Some(port)),
            Err(_) => (entry, None),
        },
        _ => (entry, None),
    }
}

/// Whether an address is this one, or in a net such as `10.0.0.0/8`
fn is_in(ip: IpAddr, net: &str) -> bool {
    let (net, length) = net
        .split_once('/')
        .map_or((net, None), |(n, l)| (n, Some(l)));
    let Ok(net) = net.parse::<IpAddr>() else {
        return false;
    };
    let bits = |ip: IpAddr| match ip {
        IpAddr::V4(ip) => (u128::from(u32::from(ip)) << 96, 32),
        IpAddr::V6(ip) => (u128::from(ip), 128),
    };
    let ((ip, longest), (net, of_net)) = (bits(ip), bits(net));
    let length = match length.map(str::parse::<u32>) {
        None => longest,
        Some(Ok(length)) if length <= longest => length,
        Some(_) => return false,
    };
    let mask = u128::MAX.checked_shl(128 - length).unwrap_or(0);
    longest == of_net && ip & mask == net & mask
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_has_no_proxy() {
        let without = "localhost, 127.0.0.1,.example.org *.example.net,example.com:8443,10.0.0.0/8,fd00::/8,[::1]:80";
        let direct = |host: &str, port: u16| is_direct(host, Some(port), without);
        for host in [
            "localhost",
            "LOCALHOST",
            "127.0.0.1",
            "a.example.org",
            "example.org",
            "b.example.net",
        ] {
            assert!(direct(host, 443), "{host}");
        }
        for host in ["10.1.2.3", "[fd12::1]", "::ffff:10.0.0.1"] {
            assert!(direct(host, 443), "{host}");
        }
        for host in [
            "127.0.0.2",
            "notexample.org",
            "11.0.0.1",
            "[::1]",
            "example.com",
            "org",
            "fe80::1",
        ] {
            assert!(!direct(host, 443), "{host}");
        }
        assert!(direct("example.com", 8443) && direct("[::1]", 80));
        assert!(is_direct("a.example", None, "*") && !is_direct("a.example", None, ""));
        assert!(is_direct("1.2.3.4", None, "0.0.0.0/0") && !is_direct("::1", None, "0.0.0.0/0"));
        assert!(!is_direct("1.2.3.4", None, "1.2.3.4/33"));
    }

    fn from(
        all: &'static [(&'static str, &'static str)],
    ) -> impl Fn(&str) -> Option<String> + Copy {
        move |name| {
            all.iter()
                .find(|(n, _)| *n == name)
                .map(|(_, v)| (*v).to_owned())
        }
    }

    #[test]
    fn which_one() {
        let both = from(&[
            ("HTTPS_PROXY", "http://a:1"),
            ("http_proxy", "b:2"),
            ("NO_PROXY", "localhost"),
        ]);
        assert_eq!(
            of("x.example", None, true, both).as_deref(),
            Some("http://a:1")
        );
        assert_eq!(
            of("x.example", None, false, both).as_deref(),
            Some("http://b:2")
        );
        assert_eq!(of("localhost", Some(80), false, both), None);
        let web = from(&[("HTTP_PROXY", "http://bad:1"), ("REQUEST_METHOD", "GET")]);
        assert_eq!(of("x.example", None, false, web), None);
        assert_eq!(of("x.example", None, true, from(&[])), None);
    }
}
