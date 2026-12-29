//! Bytes between a stream and a socket of this computer.

use std::io;
use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use byo_peers::Info;
use byo_peers::framed::{self, Splitter};
use bytes::Bytes;
use iroh::TransportAddr;
use iroh::endpoint::{Connection, RecvStream, SendStream};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;
use tokio::sync::mpsc;

use super::{Route, Way};
use crate::wake;

/// How often to see how good a connection is
const LOOK: Duration = Duration::from_secs(1);
const BUFFER: usize = 64 * 1024;

/// Until both sides have finished
pub(super) async fn bytes(
    send: &mut SendStream,
    recv: &mut RecvStream,
    socket: UnixStream,
) -> io::Result<()> {
    let (mut from, mut to) = socket.into_split();
    let out = async {
        tokio::io::copy(&mut from, send).await?;
        send.shutdown().await
    };
    let back = async {
        tokio::io::copy(recv, &mut to).await?;
        to.shutdown().await
    };
    tokio::try_join!(out, back)?;
    Ok(())
}

/// The same with frames. Datagrams go beside the stream, and may get lost.
pub(super) async fn frames(
    connection: &Connection,
    send: &mut SendStream,
    recv: &mut RecvStream,
    mut datagrams: mpsc::Receiver<Bytes>,
    socket: UnixStream,
) -> io::Result<()> {
    let flow: u64 = send.id().into();
    let (mut from, mut to) = socket.into_split();
    let out = async {
        let mut splitter = Splitter::default();
        let mut buffer = vec![0; BUFFER];
        loop {
            let count = from.read(&mut buffer).await?;
            if count == 0 {
                break;
            }
            splitter.feed(&buffer[..count]);
            while let Some((kind, data)) = splitter.take()? {
                match kind {
                    framed::DATA => {
                        let frame = framed::encode(kind, &data)?;
                        send.write_all(&frame).await.map_err(io::Error::other)?;
                    }
                    framed::DATAGRAM => send_datagram(connection, flow, &data),
                    _ => {}
                }
            }
        }
        send.shutdown().await
    };
    let back = async {
        let mut splitter = Splitter::default();
        let mut buffer = vec![0; BUFFER];
        let mut look = tokio::time::interval(LOOK);
        look.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut meter = Meter::default();
        let mut last: Option<Info> = None;
        loop {
            // Only waiting can be given up in here. Half of a frame would be the end.
            tokio::select! {
                biased;
                _ = look.tick() => {
                    if let Some(info) = meter.info(connection)
                        && last.is_none_or(|l| is_other(&l, &info))
                    {
                        last = Some(info);
                        let data = serde_json::to_vec(&info)?;
                        to.write_all(&framed::encode(framed::INFO, &data)?).await?;
                    }
                }
                Some(data) = datagrams.recv() => {
                    to.write_all(&framed::encode(framed::DATAGRAM, &data)?).await?;
                }
                read = recv.read(&mut buffer) => {
                    let Some(count) = read.map_err(io::Error::other)? else {
                        break;
                    };
                    splitter.feed(&buffer[..count]);
                    while let Some((kind, data)) = splitter.take()? {
                        // The other side can't tell us how the way is.
                        if kind == framed::DATA {
                            to.write_all(&framed::encode(kind, &data)?).await?;
                        }
                    }
                }
            }
        }
        to.shutdown().await
    };
    tokio::try_join!(out, back)?;
    Ok(())
}

/// If there is no room, it would only arrive too late.
fn send_datagram(connection: &Connection, flow: u64, data: &[u8]) {
    let mut all = Vec::with_capacity(data.len() + 10);
    put_number(flow, &mut all);
    all.extend_from_slice(data);
    let fits = connection
        .max_datagram_size()
        .is_some_and(|m| all.len() <= m)
        && connection.datagram_send_buffer_space() >= all.len();
    if fits {
        let _ = connection.send_datagram(all.into());
    }
}

/// Seven bits in each byte, the lowest ones first. The highest bit says that there are more.
fn put_number(mut number: u64, to: &mut Vec<u8>) {
    while number >= 0x80 {
        to.push(number as u8 | 0x80);
        number >>= 7;
    }
    to.push(number as u8);
}

/// The number, and how long it was
pub(super) fn number(data: &[u8]) -> Option<(u64, usize)> {
    let mut number = 0u64;
    for (i, byte) in data.iter().take(9).enumerate() {
        number |= u64::from(byte & 0x7f) << (7 * i);
        if byte & 0x80 == 0 {
            return Some((number, i + 1));
        }
    }
    None
}

fn is_other(old: &Info, new: &Info) -> bool {
    let differs = |a: f64, b: f64, least: f64| (a - b).abs() > least.max(a.abs() * 0.1);
    differs(old.rtt, new.rtt, 2.0)
        || differs(old.loss, new.loss, 0.005)
        || differs(old.rate, new.rate, 100_000.0)
        || old.largest != new.largest
        || old.relayed != new.relayed
}

/// Counts what is lost between two looks.
#[derive(Default)]
struct Meter {
    sent: u64,
    lost: u64,
    share: f64,
}

impl Meter {
    /// The share of the last few looks. Another way begins at 0 again.
    fn count(&mut self, sent: u64, lost: u64) -> f64 {
        let new = sent.checked_sub(self.sent).zip(lost.checked_sub(self.lost));
        (self.sent, self.lost) = (sent, lost);
        match new {
            None => self.share = 0.0,
            Some((sent, lost)) if sent >= 10 => {
                let now = (lost as f64 / sent as f64).min(1.0);
                self.share = self.share * 0.6 + now * 0.4;
            }
            Some(_) => {}
        }
        self.share
    }

    fn info(&mut self, connection: &Connection) -> Option<Info> {
        let paths = connection.paths();
        let path = paths.iter().find(|p| p.is_selected())?;
        let (stats, rtt) = (path.stats(), path.rtt());
        let room = stats.cwnd as f64 * 8.0 / rtt.as_secs_f64().max(0.001);
        Some(Info {
            rtt: rtt.as_secs_f64() * 1000.0,
            loss: self.count(stats.sent_packets, stats.lost_packets),
            rate: stats.bandwidth_estimate.map_or(room, |b| b as f64),
            // The number of the flow is before it.
            largest: connection
                .max_datagram_size()
                .unwrap_or(0)
                .saturating_sub(9),
            relayed: path.is_relay(),
        })
    }
}

/// Which way is used now
pub(super) fn route(connection: &Connection) -> Option<Route> {
    let paths = connection.paths();
    let path = paths.iter().find(|p| p.is_selected())?;
    let way = match path.remote_addr() {
        TransportAddr::Ip(address) if is_local(address) => Way::Local,
        TransportAddr::Ip(_) => Way::Direct,
        _ => Way::Relayed,
    };
    Some(Route {
        way,
        rtt: u32::try_from(path.rtt().as_millis()).unwrap_or(u32::MAX),
    })
}

pub(super) fn is_local(address: &SocketAddr) -> bool {
    match address.ip().to_canonical() {
        IpAddr::V4(ip) => {
            ip.is_private() || ip.is_link_local() || ip.is_loopback() || wake::is_beside_us(address)
        }
        IpAddr::V6(ip) => ip.is_unique_local() || ip.is_unicast_link_local() || ip.is_loopback(),
    }
}

/// Whether anybody would care about the difference
pub(super) fn is_other_route(old: &Route, new: &Route) -> bool {
    let (a, b) = (f64::from(old.rtt), f64::from(new.rtt));
    old.way != new.way || (a - b).abs() > a * 0.3 + 3.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_of_flows() {
        for value in [0, 1, 0x7f, 0x80, 300, 1 << 40, (1 << 62) - 1] {
            let mut data = Vec::new();
            put_number(value, &mut data);
            let length = data.len();
            data.push(7);
            assert_eq!(number(&data), Some((value, length)));
        }
        assert_eq!(number(&[]), None);
        assert_eq!(number(&[0x80, 0x80]), None);
        assert_eq!(number(&[0xff; 20]), None);
    }

    #[test]
    fn loss_is_counted_between_looks() {
        let mut meter = Meter::default();
        assert_eq!(meter.count(100, 0), 0.0);
        let first = meter.count(200, 50);
        assert!(first > 0.1 && first < 0.5);
        // Too few to say anything
        assert_eq!(meter.count(203, 53), first);
        // Another way
        assert_eq!(meter.count(5, 0), 0.0);
        for i in 1..50 {
            meter.count(5 + i * 100, 0);
        }
        assert!(meter.share < 0.001);
    }

    #[test]
    fn what_is_local() {
        let is = |a: &str| is_local(&a.parse().unwrap());
        assert!(is("192.168.1.4:5") && is("[::ffff:10.0.0.1]:5") && is("[fe80::1]:5"));
        assert!(!is("9.9.9.9:5") && !is("[2001:db8::1]:5"));
    }
}
