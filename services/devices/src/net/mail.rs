//! Asking servers. What they keep for others is sealed, so they are trusted with nothing but keeping it.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use byo_link::TransportId;
use iroh::endpoint::Connection;
use tokio::sync::Mutex;
use tokio::time::timeout;

use super::door::read_frame;
use super::{Event, Inner, Places, code, slots};

/// Both sides have the same file.
#[path = "../../server/src/api.rs"]
pub mod api;

use self::api::{Address, Reply, Request, Trouble};

const REACH: Duration = Duration::from_secs(20);
const PATIENCE: Duration = Duration::from_secs(60);

/// One connection for each
#[derive(Default)]
pub(crate) struct Servers(Mutex<HashMap<TransportId, Connection>>);

impl Servers {
    pub async fn forget(&self) {
        for (_, connection) in self.0.lock().await.drain() {
            connection.close(code::BYE.into(), b"");
        }
    }
}

pub(super) async fn ask(inner: Arc<Inner>, server: Address, tag: u64, request: Request) {
    let answer = try_ask(&inner, &server, &request).await;
    inner.tell(Event::Answered { tag, answer });
}

async fn connect(inner: &Inner, server: &Address) -> Option<Connection> {
    if let Some(old) = inner.servers.0.lock().await.get(&server.key)
        && old.close_reason().is_none()
    {
        return Some(old.clone());
    }
    let mut endpoints = inner.endpoint.subscribe();
    let endpoint = timeout(REACH, endpoints.wait_for(Option::is_some)).await;
    let endpoint = endpoint.ok()?.ok()?.clone()?;
    let places = Places {
        relay: server.relay.clone(),
        addresses: server.addresses.clone(),
    };
    let address = slots::address(&server.key, &places)?;
    let connection = timeout(REACH, endpoint.connect(address, api::ALPN)).await;
    let connection = connection.ok()?.ok()?;
    let mut servers = inner.servers.0.lock().await;
    servers.retain(|_, c| c.close_reason().is_none());
    servers.insert(server.key, connection.clone());
    Some(connection)
}

async fn try_ask(inner: &Inner, server: &Address, request: &Request) -> Result<Reply, Trouble> {
    let connection = connect(inner, server).await.ok_or(Trouble::Unreachable)?;
    let data = serde_json::to_vec(request).map_err(|_| Trouble::Broken)?;
    let length = u32::try_from(data.len()).map_err(|_| Trouble::Broken)?;
    let extra = match request {
        Request::Fetch { wait, .. } => Duration::from_secs(u64::from(*wait)),
        _ => Duration::ZERO,
    };
    let work = async {
        let (mut send, mut recv) = connection.open_bi().await.ok()?;
        send.write_all(&length.to_be_bytes()).await.ok()?;
        send.write_all(&data).await.ok()?;
        send.finish().ok()?;
        read_frame(&mut recv, api::LONGEST).await.ok()?
    };
    let answer = timeout(PATIENCE + extra, work).await.ok().flatten();
    let answer = answer.ok_or(Trouble::Unreachable)?;
    serde_json::from_slice(&answer).map_err(|_| Trouble::Broken)
}
