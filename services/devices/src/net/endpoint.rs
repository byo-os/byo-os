//! The endpoint of iroh, which is made anew after sleep, and whenever it seems to be stuck.

use std::net::{Ipv4Addr, Ipv6Addr, UdpSocket};
use std::sync::{Arc, PoisonError, RwLock, mpsc as plain};
use std::time::{Duration, Instant};

use byo_link::TransportId;
use byo_link::account::TRIAL;
use futures_util::StreamExt;
use iroh::endpoint::{
    AfterHandshakeOutcome, BindOpts, Builder, Connection, EndpointHooks, PortmapperConfig,
    QuicTransportConfig, Side, presets,
};
use iroh::endpoint_info::UserData;
use iroh::{Endpoint, RelayMode, RelayUrl, SecretKey, Watcher};
use iroh_mdns_address_lookup::{DiscoveryEvent, MdnsAddressLookup};
use rustls::NamedGroup;
use rustls::crypto::CryptoProvider;
use tokio::sync::{Semaphore, mpsc};
use tokio::task::JoinSet;
use tokio::time::timeout;

use super::{
    Event, Inner, KNOWN, Known, NEAR, Near, PAIRING, Setup, api, code, incoming, proxy, real,
    shown, slots, tags,
};
use crate::clock::Watch;

const SERVICE: &str = "byo-devices";
/// How many connections can be in the middle of their handshake
const HANDSHAKES: usize = 32;
const STREAMS: u32 = 1024;
const STREAM_WINDOW: u32 = 8 << 20;
const WINDOW: u32 = 32 << 20;
/// Late datagrams are worth nothing, so few wait.
const DATAGRAMS: usize = 64 << 10;

const TICK: Duration = Duration::from_secs(2);
/// How long nobody can be reached before the endpoint is made anew, and how long at most if that doesn't help
const STUCK: Duration = Duration::from_secs(10);
const STUCK_LONGEST: Duration = Duration::from_secs(600);
const CLOSING: Duration = Duration::from_secs(2);
/// How often to try to get the same port as last time, as the one before may just be ending
const PORT_TRIES: u32 = 4;
const PORT_PAUSE: Duration = Duration::from_millis(250);
/// After looking for others wasn't possible, perhaps as there was no network yet
const LOOK_AGAIN: Duration = Duration::from_secs(30);
/// If nobody says that the computer is awake again
const NAP: Duration = Duration::from_secs(60);

pub(crate) enum Order {
    Changed,
    Sleep(plain::Sender<()>),
    Wake,
    End(plain::Sender<()>),
}

/// Throws out everyone that we don't know, right after the handshake.
#[derive(Debug)]
struct OnlyKnown(Arc<RwLock<Known>>);

impl EndpointHooks for OnlyKnown {
    async fn after_handshake<'a>(&'a self, connection: &'a Connection) -> AfterHandshakeOutcome {
        let peer = TransportId(*connection.remote_id().as_bytes());
        let is_ours = connection.side() == Side::Client;
        let known = self.0.read().unwrap_or_else(PoisonError::into_inner);
        let is_known = known.devices.contains(&peer);
        let is_fine = match connection.alpn() {
            KNOWN => is_known,
            PAIRING => is_ours || is_known || known.is_pairing,
            NEAR => is_ours || known.is_receiving || known.has_guests,
            // Servers never connect to us.
            api::ALPN => is_ours,
            _ => false,
        };
        if !is_fine {
            tracing::debug!(%peer, is_ours, "refused, as it isn't known");
        }
        match is_fine {
            true => AfterHandshakeOutcome::Accept,
            false => AfterHandshakeOutcome::Reject {
                error_code: code::STRANGER.into(),
                reason: Vec::new(),
            },
        }
    }
}

/// Only with X25519MLKEM768. Whoever records something now can't read it later either, and nobody can talk us into less.
pub fn provider() -> Arc<CryptoProvider> {
    let mut provider = CryptoProvider::clone(&iroh::tls::default_provider());
    provider
        .kx_groups
        .retain(|g| g.name() == NamedGroup::X25519MLKEM768);
    Arc::new(provider)
}

fn proxy_for(relay: &str) -> Option<String> {
    if relay.starts_with(TRIAL) {
        return None;
    }
    let url = real(relay).parse::<RelayUrl>().ok()?;
    let port = url.port_or_known_default();
    proxy::of(url.host_str()?, port, url.scheme() == "https", |name| {
        std::env::var(name).ok()
    })
}

fn builder(inner: &Inner, setup: &Setup) -> Builder {
    let transport = QuicTransportConfig::builder()
        .max_concurrent_bidi_streams(STREAMS.into())
        .stream_receive_window(STREAM_WINDOW.into())
        .receive_window(WINDOW.into())
        .send_window(WINDOW.into())
        .datagram_send_buffer_size(DATAGRAMS)
        .build();
    let relay = setup.relay.as_deref().map(|r| real(r).parse::<RelayUrl>());
    let relay = match relay {
        Some(Ok(url)) => RelayMode::custom([url]),
        Some(Err(e)) => {
            tracing::warn!("the address of the relay can't be used: {e}");
            RelayMode::Disabled
        }
        None => RelayMode::Disabled,
    };
    let proxy = match &relay {
        RelayMode::Disabled => None,
        _ => setup.relay.as_deref().and_then(proxy_for),
    };
    // On a Mac, looking for the router makes its firewall ask. Without a server, there is nobody outside anyway.
    let has_no_ports = cfg!(target_os = "macos") || matches!(relay, RelayMode::Disabled);
    let mut builder = Endpoint::builder(presets::Minimal)
        .secret_key(SecretKey::from_bytes(&setup.transport))
        .crypto_provider(provider())
        .alpns(vec![KNOWN.to_vec(), PAIRING.to_vec(), NEAR.to_vec()])
        .relay_mode(relay)
        .transport_config(transport)
        .hooks(OnlyKnown(inner.known.clone()));
    if let Some(proxy) = proxy {
        match proxy.parse() {
            Ok(url) => builder = builder.proxy_url(url),
            Err(e) => tracing::warn!("the proxy of the environment can't be used: {e}"),
        }
    }
    if has_no_ports {
        builder = builder.portmapper_config(PortmapperConfig::Disabled);
    }
    builder
}

/// With this port, for IPv6 only if that has it free, too
fn with_port(builder: Builder, port: u16) -> Result<Builder, String> {
    let has_both = UdpSocket::bind((Ipv6Addr::UNSPECIFIED, port)).is_ok();
    let builder = builder
        .bind_addr((Ipv4Addr::UNSPECIFIED, port))
        .map_err(|e| e.to_string())?;
    if !has_both {
        return Ok(builder);
    }
    let options = BindOpts::default().set_is_required(false);
    builder
        .bind_addr_with_opts((Ipv6Addr::UNSPECIFIED, port), options)
        .map_err(|e| e.to_string())
}

/// `port` is the one that others know, if there was one.
async fn bind(inner: &Inner, setup: &Setup, port: Option<u16>) -> Result<Endpoint, String> {
    if let Some(address) = setup.bind {
        let builder = builder(inner, setup)
            .clear_ip_transports()
            .bind_addr(address);
        return builder
            .map_err(|e| e.to_string())?
            .bind()
            .await
            .map_err(|e| e.to_string());
    }
    for at in 0..port.map_or(0, |_| PORT_TRIES) {
        if at > 0 {
            tokio::time::sleep(PORT_PAUSE).await;
        }
        let Some(builder) = port.and_then(|p| with_port(builder(inner, setup), p).ok()) else {
            break;
        };
        match builder.bind().await {
            Ok(endpoint) => return Ok(endpoint),
            Err(e) => tracing::debug!("the port from before can't be used: {e}"),
        }
    }
    builder(inner, setup)
        .bind()
        .await
        .map_err(|e| e.to_string())
}

/// Why an endpoint isn't used any more
enum End {
    /// Others should be there, or the same ones once more.
    Again,
    Sleep(plain::Sender<()>),
    All(plain::Sender<()>),
}

pub(super) async fn manage(inner: Arc<Inner>, mut orders: mpsc::UnboundedReceiver<Order>) {
    let mut setups = inner.setup.subscribe();
    let mut failures = 0u32;
    let mut stuck = STUCK;
    // The last port, and for which key. With a new one, nobody should recognize us.
    let mut last = None;
    loop {
        let setup = setups.borrow_and_update().clone();
        let Some(mut setup) = setup else {
            tokio::select! {
                _ = setups.changed() => {}
                order = orders.recv() => match order {
                    None => return,
                    Some(Order::End(done)) => {
                        let _ = done.send(());
                        return;
                    }
                    Some(Order::Sleep(done)) => drop(done.send(())),
                    Some(Order::Changed | Order::Wake) => {}
                },
            }
            continue;
        };
        let port = last
            .as_ref()
            .filter(|(key, _)| *key == setup.transport)
            .map(|(_, port)| *port);
        let endpoint = match bind(&inner, &setup, port.or(setup.port)).await {
            Ok(endpoint) => endpoint,
            Err(e) => {
                tracing::warn!("no connections are possible: {e}");
                inner.tell(Event::Trouble(e));
                failures = (failures + 1).min(6);
                let pause = tokio::time::sleep(Duration::from_secs(1 << failures));
                tokio::select! {
                    () = pause => {}
                    _ = setups.changed() => {}
                    order = orders.recv() => match order {
                        None => return,
                        Some(Order::End(done)) => {
                        let _ = done.send(());
                        return;
                    }
                        Some(Order::Sleep(done)) => drop(done.send(())),
                        Some(Order::Changed | Order::Wake) => {}
                    },
                }
                continue;
            }
        };
        failures = 0;
        let port = endpoint
            .bound_sockets()
            .iter()
            .find(|a| a.is_ipv4())
            .map(|a| a.port());
        if let Some(port) = port.filter(|_| setup.bind.is_none()) {
            last = Some((setup.transport.clone(), port));
            inner.tell(Event::Port(port));
        }
        let mut tasks = JoinSet::new();
        if setup.is_findable {
            let is_alone = setup.bind.is_some_and(|a| a.ip().is_loopback());
            tasks.spawn(tags::look(inner.clone(), endpoint.clone(), is_alone));
        }
        tasks.spawn(accept(inner.clone(), endpoint.clone()));
        tasks.spawn(watch(inner.clone(), endpoint.clone()));
        let mut looking = tasks.spawn(look_near(
            inner.clone(),
            endpoint.clone(),
            setup.near.clone(),
        ));
        inner.endpoint.send_replace(Some(endpoint.clone()));
        let end = loop {
            tokio::select! {
                _ = setups.changed() => {}
                end = run(&inner, &endpoint, &setup, &mut orders, &mut stuck) => break end,
            }
            let new = setups.borrow_and_update().clone();
            let Some(new) = new.filter(|n| n.is_same_but_near(&setup)) else {
                break End::Again;
            };
            // Whether others can see us changes nothing for those that are connected.
            if new.near != setup.near {
                looking.abort();
                looking = tasks.spawn(look_near(inner.clone(), endpoint.clone(), new.near.clone()));
            }
            setup = new;
        };
        inner.endpoint.send_replace(None);
        inner.servers.forget().await;
        let code = match end {
            End::Again => code::BYE,
            End::Sleep(_) | End::All(_) => code::SLEEP,
        };
        slots::close_all(&inner, code);
        let _ = timeout(CLOSING, endpoint.close()).await;
        tasks.shutdown().await;
        match end {
            End::Again => {}
            End::All(done) => {
                let _ = done.send(());
                return;
            }
            End::Sleep(done) => {
                let _ = done.send(());
                // Whatever comes first: it is awake, or it never slept.
                let nap = tokio::time::sleep(NAP);
                tokio::pin!(nap);
                loop {
                    tokio::select! {
                        () = &mut nap => break,
                        order = orders.recv() => match order {
                            None => return,
                            Some(Order::Wake) => break,
                            Some(Order::End(done)) => {
                        let _ = done.send(());
                        return;
                    }
                            Some(Order::Sleep(done)) => drop(done.send(())),
                            Some(Order::Changed) => {}
                        },
                    }
                }
            }
        }
    }
}

/// Until there is a reason to begin anew
async fn run(
    inner: &Inner,
    endpoint: &Endpoint,
    setup: &Setup,
    orders: &mut mpsc::UnboundedReceiver<Order>,
    stuck: &mut Duration,
) -> End {
    let mut watch = Watch::now();
    let mut look = tokio::time::interval(TICK);
    look.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut last_good = Instant::now();
    loop {
        tokio::select! {
            order = orders.recv() => match order {
                None => return End::Again,
                Some(Order::Changed) => {
                    endpoint.network_change().await;
                    *stuck = STUCK;
                    last_good = Instant::now();
                }
                // Without `Sleep` before it, it slept without telling us.
                Some(Order::Wake) => return End::Again,
                Some(Order::Sleep(done)) => return End::Sleep(done),
                Some(Order::End(done)) => return End::All(done),
            },
            _ = look.tick() => {
                if watch.has_slept(Instant::now(), crate::clock::since_start()) {
                    tracing::info!("the computer has slept, so all connections are made anew");
                    *stuck = STUCK;
                    return End::Again;
                }
                // In the local network alone, it is normal that nobody is there.
                let is_expected = setup.relay.is_some() && slots::is_anyone_known(inner);
                let has_relay = endpoint.home_relay_status().get().iter().any(|r| r.is_connected());
                if !is_expected || has_relay || slots::is_anyone_there(inner) {
                    last_good = Instant::now();
                    if has_relay {
                        *stuck = STUCK;
                    }
                } else if last_good.elapsed() > *stuck {
                    tracing::info!("nobody can be reached, so all connections are made anew");
                    // Most likely there is just no network.
                    *stuck = (*stuck * 2).min(STUCK_LONGEST);
                    return End::Again;
                }
            }
        }
    }
}

async fn accept(inner: Arc<Inner>, endpoint: Endpoint) {
    let own = TransportId(*endpoint.id().as_bytes());
    let handshakes = Arc::new(Semaphore::new(HANDSHAKES));
    while let Some(incoming) = endpoint.accept().await {
        match handshakes.clone().try_acquire_owned() {
            Ok(permit) => {
                tokio::spawn(incoming::connection(inner.clone(), incoming, own, permit));
            }
            Err(_) => incoming.refuse(),
        }
    }
}

/// Tell where we are, and how it is with the relay.
async fn watch(inner: Arc<Inner>, endpoint: Endpoint) {
    let mut last = None;
    let mut last_relay = None;
    let mut look = tokio::time::interval(TICK);
    loop {
        look.tick().await;
        let address = endpoint.addr();
        let now = (
            address.relay_urls().next().map(|r| shown(r.as_str())),
            address.ip_addrs().copied().collect::<Vec<_>>(),
        );
        if last.as_ref() != Some(&now) {
            last = Some(now.clone());
            let (relay, addresses) = now;
            inner.tell(Event::Addresses { relay, addresses });
        }
        let relays = endpoint.home_relay_status().get();
        let now = (
            relays.iter().any(|r| r.is_connected()),
            relays.iter().any(|r| r.auth_denied_reason().is_some()),
        );
        if last_relay != Some(now) {
            last_relay = Some(now);
            let (is_there, is_denied) = now;
            inner.tell(Event::Relay {
                is_there,
                is_denied,
            });
        }
    }
}

/// Find others with mDNS, and be found if that is wanted.
async fn look_near(inner: Arc<Inner>, endpoint: Endpoint, near: Near) {
    let Ok(lookup) = endpoint.address_lookup() else {
        return;
    };
    // That from before, if there was one
    lookup.clear();
    let about = match &near {
        Near::Off => return,
        Near::Look => None,
        Near::Show(about) => UserData::try_from(about.clone()).ok(),
    };
    endpoint.set_user_data_for_address_lookup(about);
    let mdns = loop {
        let mdns = MdnsAddressLookup::builder()
            .service_name(SERVICE)
            .advertise(matches!(near, Near::Show(_)))
            .build(endpoint.id());
        match mdns {
            Ok(mdns) => break mdns,
            Err(e) => tracing::info!("devices in the local network can't be found: {e}"),
        }
        tokio::time::sleep(LOOK_AGAIN).await;
    };
    lookup.add(mdns.clone());
    let mut events = Box::pin(mdns.subscribe().await);
    while let Some(event) = events.next().await {
        match event {
            DiscoveryEvent::Discovered { endpoint_info, .. } => {
                let addresses = endpoint_info.ip_addrs().copied();
                inner.tell(Event::Near {
                    peer: TransportId(*endpoint_info.endpoint_id.as_bytes()),
                    addresses: addresses.filter(slots::is_usable).take(16).collect(),
                    about: endpoint_info.user_data().map(ToString::to_string),
                });
            }
            DiscoveryEvent::Expired { endpoint_id } => {
                inner.tell(Event::Far(TransportId(*endpoint_id.as_bytes())));
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_less_than_both_algorithms() {
        let provider = provider();
        let groups: Vec<_> = provider.kx_groups.iter().map(|g| g.name()).collect();
        assert_eq!(groups, [NamedGroup::X25519MLKEM768]);
        assert!(!provider.cipher_suites.is_empty());
    }
}
