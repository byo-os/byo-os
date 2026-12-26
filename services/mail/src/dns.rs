//! Asks the name server of this computer which servers a domain has for mail. The system can only be asked
//! for addresses, not for `SRV` and `MX`.
//!
//! Anyone on the way can answer something else, so people see what was found before it is used, and the
//! certificate of the server has to be right in any case.

use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::time::Duration;

const MX: u16 = 15;
const SRV: u16 = 33;
const WAIT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, PartialEq)]
enum Record {
    Mx(u16, String),
    /// Priority, weight, port and host
    Srv(u16, u16, u16, String),
}

fn servers() -> Vec<IpAddr> {
    let text = std::fs::read_to_string("/etc/resolv.conf").unwrap_or_default();
    let lines = text
        .lines()
        .filter_map(|l| l.trim().strip_prefix("nameserver"));
    let addresses = lines.filter_map(|l| l.split('%').next()?.trim().parse().ok());
    addresses.take(3).collect()
}

fn question(id: u16, name: &str, kind: u16) -> Option<Vec<u8>> {
    let mut out = id.to_be_bytes().to_vec();
    // One question, which the server should ask others about
    out.extend([1, 0, 0, 1, 0, 0, 0, 0, 0, 0]);
    for label in name.split('.') {
        if label.is_empty() || label.len() > 63 || !label.is_ascii() {
            return None;
        }
        out.push(label.len() as u8);
        out.extend(label.bytes());
    }
    out.push(0);
    out.extend(kind.to_be_bytes());
    out.extend([0, 1]);
    (name.len() < 254).then_some(out)
}

fn number(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*data.get(at)?, *data.get(at + 1)?]))
}

/// The name at a place, and where it ends. Names can go on somewhere before.
fn name(data: &[u8], mut at: usize) -> Option<(String, usize)> {
    let mut out = String::new();
    let mut end = None;
    // Each jump goes back, so this comes to an end.
    let mut before = at;
    loop {
        let length = usize::from(*data.get(at)?);
        match length {
            0 => return Some((out, end.unwrap_or(at + 1))),
            1..64 => {
                let label = data.get(at + 1..at + 1 + length)?;
                let is_fine = |b: &u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_');
                if !label.iter().all(is_fine) || out.len() > 254 {
                    return None;
                }
                if !out.is_empty() {
                    out.push('.');
                }
                out.extend(label.iter().map(|b| char::from(b.to_ascii_lowercase())));
                at += 1 + length;
            }
            192.. => {
                let to = usize::from(number(data, at)? & 0x3fff);
                end.get_or_insert(at + 2);
                if to >= before {
                    return None;
                }
                (at, before) = (to, to);
            }
            _ => return None,
        }
    }
}

fn answers(data: &[u8], id: u16, kind: u16) -> Option<Vec<Record>> {
    let flags = number(data, 2)?;
    let is_answer = number(data, 0)? == id && flags & 0x8000 != 0;
    if !is_answer {
        return None;
    }
    let mut at = 12;
    for _ in 0..number(data, 4)? {
        at = name(data, at)?.1 + 4;
    }
    let mut all = Vec::new();
    for _ in 0..number(data, 6)? {
        at = name(data, at)?.1;
        let found = number(data, at)?;
        let length = usize::from(number(data, at + 8)?);
        let start = at + 10;
        at = start + length;
        if found != kind {
            continue;
        }
        all.push(match kind {
            MX => Record::Mx(number(data, start)?, name(data, start + 2)?.0),
            _ => Record::Srv(
                number(data, start)?,
                number(data, start + 2)?,
                number(data, start + 4)?,
                name(data, start + 6)?.0,
            ),
        });
    }
    Some(all)
}

fn ask_one(server: IpAddr, id: u16, name: &str, kind: u16) -> Option<Vec<Record>> {
    let here = match server {
        IpAddr::V4(_) => "0.0.0.0:0",
        IpAddr::V6(_) => "[::]:0",
    };
    let socket = UdpSocket::bind(here).ok()?;
    // Only what comes from there counts.
    socket.connect(SocketAddr::new(server, 53)).ok()?;
    socket.set_read_timeout(Some(WAIT)).ok()?;
    socket.send(&question(id, name, kind)?).ok()?;
    let mut data = [0; 4096];
    let count = socket.recv(&mut data).ok()?;
    answers(&data[..count], id, kind)
}

fn ask(name: &str, kind: u16) -> Vec<Record> {
    let id = u16::from_str_radix(&crate::compose::random()[..4], 16).unwrap_or(1);
    let mut tries = servers().into_iter().map(|s| ask_one(s, id, name, kind));
    tries.find_map(|answer| answer).unwrap_or_default()
}

/// The host and port of a service such as `_imaps._tcp`
pub fn service(service: &str, domain: &str) -> Option<(String, u16)> {
    let all = ask(&format!("{service}.{domain}"), SRV).into_iter();
    best(all)
}

fn best(all: impl Iterator<Item = Record>) -> Option<(String, u16)> {
    let all = all.filter_map(|r| match r {
        // A host without a name says that there is no such service.
        Record::Srv(priority, weight, port, host) if !host.is_empty() && port > 0 => {
            Some(((priority, u16::MAX - weight), host, port))
        }
        _ => None,
    });
    let best = all.min_by_key(|(order, ..)| *order)?;
    Some((best.1, best.2))
}

/// The hosts that take mail for a domain
pub fn exchanges(domain: &str) -> Vec<String> {
    let mut all: Vec<_> = ask(domain, MX)
        .into_iter()
        .filter_map(|r| match r {
            Record::Mx(order, host) if !host.is_empty() => Some((order, host)),
            _ => None,
        })
        .collect();
    all.sort();
    all.into_iter().map(|(_, host)| host).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(kind: u16, records: &[&[u8]]) -> Vec<u8> {
        let mut out = question(7, "_imaps._tcp.x.org", kind).unwrap();
        out[2] = 0x81;
        out[7] = records.len() as u8;
        for record in records {
            // The name is that of the question.
            out.extend([0xc0, 12]);
            out.extend(kind.to_be_bytes());
            out.extend([0, 1, 0, 0, 0, 9, 0, record.len() as u8]);
            out.extend(*record);
        }
        out
    }

    #[test]
    fn services() {
        // x.org begins at 12 + 7 + 5
        let first = b"\0\x0a\0\x05\x03\xe1\x04mail\xc0\x18";
        let second = b"\0\x05\0\x05\x03\xe1\x05Other\xc0\x18";
        let all = answers(&answer(SRV, &[first, second]), 7, SRV).unwrap();
        assert_eq!(all[0], Record::Srv(10, 5, 993, "mail.x.org".into()));
        assert_eq!(best(all.into_iter()), Some(("other.x.org".into(), 993)));
        let none = answers(&answer(SRV, &[b"\0\0\0\0\0\0\0"]), 7, SRV).unwrap();
        assert_eq!(best(none.into_iter()), None);
    }

    #[test]
    fn exchanges() {
        let data = answer(MX, &[b"\0\x0a\x02mx\xc0\x18"]);
        assert_eq!(
            answers(&data, 7, MX),
            Some(vec![Record::Mx(10, "mx.x.org".into())])
        );
        // Others are for someone else.
        assert_eq!(answers(&data, 8, MX), None);
        assert_eq!(answers(&question(7, "x.org", MX).unwrap(), 7, MX), None);
    }

    #[test]
    fn nonsense() {
        // A name that goes on in itself, and one that has other signs
        assert_eq!(answers(&answer(MX, &[b"\0\x0a\xc0\x31"]), 7, MX), None);
        assert_eq!(answers(&answer(MX, &[b"\0\x0a\x02a \0"]), 7, MX), None);
        let good = answer(MX, &[b"\0\x0a\x02mx\xc0\x18"]);
        for end in 0..good.len() {
            assert_eq!(answers(&good[..end], 7, MX), None);
        }
        assert_eq!(question(1, "a..b", MX), None);
        assert_eq!(question(1, &"a".repeat(64), MX), None);
    }
}
