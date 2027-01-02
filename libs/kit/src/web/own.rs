//! Asking servers in this process, for systems that have no `curl`, and let apps start no other programs

use std::io::{self, Read};
use std::sync::{Arc, OnceLock};

use flate2::read::MultiGzDecoder;
use ureq::config::Config;
use ureq::http::Request as Asked;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use ureq::{Agent, AsSendBody, Error};

use super::{Reply, Request, Server, Stop, Trouble};
use crate::uri;

/// It has nothing but connections that are still open, so that not each request makes a new one.
// There is nothing that one could save and decrypt in many years in what is asked here, and the other one needs more to be built.
#[expect(deprecated)]
fn agent() -> &'static Agent {
    static AGENT: OnceLock<Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        let crypto = Arc::new(rustls::crypto::ring::default_provider());
        let tls = TlsConfig::builder()
            .provider(TlsProvider::Rustls)
            .unversioned_rustls_crypto_provider(crypto)
            .root_certs(RootCerts::WebPki);
        let config = Config::builder()
            .tls_config(tls.build())
            .http_status_as_error(false)
            // Whoever calls us follows them.
            .max_redirects(0)
            .max_redirects_will_error(false);
        config.build().new_agent()
    })
}

fn trouble(e: &Error) -> Trouble {
    match e {
        Error::HostNotFound | Error::ConnectionFailed => Trouble::Offline,
        Error::Timeout(_) => Trouble::Slow,
        Error::Io(e) if e.kind() == io::ErrorKind::ConnectionRefused => Trouble::Offline,
        Error::Io(e) if e.kind() == io::ErrorKind::NetworkUnreachable => Trouble::Offline,
        Error::Io(e) if e.kind() == io::ErrorKind::HostUnreachable => Trouble::Offline,
        _ => Trouble::Broken,
    }
}

/// Ask once.
pub fn open(request: &Request) -> Result<(Reply, Box<dyn Read + Send>), Trouble> {
    if request.stop.is_stopped() {
        return Err(Trouble::Stopped);
    }
    let mut asked = Asked::builder()
        .uri(uri::ascii(&request.url))
        .header("user-agent", request.agent);
    let headers = request.all_headers();
    for (name, value) in headers.iter().filter_map(|h| h.split_once(':')) {
        asked = asked.header(name.trim(), value.trim());
    }
    if request.from > 0 {
        asked = asked.header("range", format!("bytes={}-", request.from));
    }
    let wants_packed = request.wants_packed();
    if wants_packed {
        asked = asked.header("accept-encoding", "gzip");
    }
    let broken = |e: ureq::http::Error| {
        tracing::warn!("can't ask for that: {e}");
        Trouble::Broken
    };
    let reply = match &request.body {
        None => send(request, asked.body(()).map_err(broken)?),
        Some(body) => {
            let asked = asked.method("POST").body(body.as_str());
            send(request, asked.map_err(broken)?)
        }
    };
    let reply = reply.map_err(|e| {
        tracing::info!("no answer: {e}");
        trouble(&e)
    })?;
    let headers = reply.headers().iter().map(|(name, value)| {
        let value = String::from_utf8_lossy(value.as_bytes());
        (name.as_str().to_owned(), value.trim().to_owned())
    });
    let head = Reply {
        status: reply.status().as_u16(),
        headers: headers.collect(),
        ..Reply::default()
    };
    let body = Plain {
        from: reply.into_body().into_reader(),
        stop: request.stop.clone(),
    };
    let is_packed = head.header("content-encoding") == Some("gzip");
    let body: Box<dyn Read + Send> = match wants_packed && is_packed {
        true => Box::new(MultiGzDecoder::new(body)),
        false => Box::new(body),
    };
    Ok((head, body))
}

fn send(
    request: &Request,
    asked: Asked<impl AsSendBody>,
) -> Result<ureq::http::Response<ureq::Body>, Error> {
    let server = Server::of(&request.url);
    let config = agent()
        .configure_request(asked)
        .https_only(server.as_ref().is_none_or(|s| s.is_secure))
        .timeout_global(Some(request.time))
        .timeout_connect(Some(request.connect))
        .timeout_per_read(Some(request.stall));
    // A proxy would look for it on its own computer.
    let asked = match server.is_some_and(|s| s.is_here()) {
        true => config.proxy(None).build(),
        false => config.build(),
    };
    agent().run(asked)
}

/// What comes, until someone stops it
struct Plain<R> {
    from: R,
    stop: Stop,
}

impl<R: Read> Read for Plain<R> {
    fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
        if self.stop.is_stopped() {
            return Err(io::Error::other(Trouble::Stopped));
        }
        self.from.read(to).map_err(|e| {
            let why = e.get_ref().and_then(|e| e.downcast_ref::<Error>());
            io::Error::other(why.map_or(Trouble::Broken, trouble))
        })
    }
}
