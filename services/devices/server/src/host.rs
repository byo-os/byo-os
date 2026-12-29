//! The network of the server: HTTP with the relay, and an endpoint of iroh where devices ask.

use std::collections::HashMap;
use std::convert::Infallible;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::path::Path;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll};
use std::time::{Duration, Instant, SystemTime};

use byo_drops::answer::{self, Ask, Reply as DropReply};
use byo_drops::store::Refusal;
use byo_link::TransportId;
use futures_util::StreamExt;
use hyper::body::{Body, Bytes, Frame, Incoming as Received};
use hyper::http::response::Builder;
use hyper::{Method, Request as Http, Response};
use iroh::endpoint::{Connection, Incoming, RecvStream, SendStream, presets};
use iroh::{Endpoint, EndpointId, RelayMode, RelayUrl, SecretKey};
use iroh_relay::server::http_server::{BytesBody, Handlers, HyperResult, RelayService, TlsConfig};
use iroh_relay::server::{
    self, Access, AccessControl, ClientRateLimit, ClientRequest, ConnectionId, RelayUrls,
};
use rustls::NamedGroup;
use rustls::crypto::CryptoProvider;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use serde_json::json;
use tokio::net::TcpListener;
use tokio::sync::Semaphore;
use tokio::task::JoinHandle;
use tokio::time::timeout;
use tokio_rustls_acme::AcmeConfig;
use tokio_rustls_acme::acme::{ACME_TLS_ALPN_NAME, LETS_ENCRYPT_PRODUCTION_DIRECTORY};
use tokio_rustls_acme::caches::DirCache;

use crate::answers::{Answers, now};
use crate::api::{self, About, Request};
use crate::settings::Settings;

const PATIENCE: Duration = Duration::from_secs(30);
/// How long a connection for HTTP can be there. A part of a file has to fit into that, also over a slow line.
const SLOWEST: Duration = Duration::from_secs(300);
/// How many parts of files are in memory at once. Others wait.
const PARTS: usize = 32;
/// How many connections there can be, and how many questions each has at once
const CONNECTIONS: usize = 20_000;
const QUESTIONS: usize = 8;
/// Strangers only need the relay for pairing.
const GUEST: Duration = Duration::from_secs(900);
/// How often the certificate is looked at, and old messages are removed
const LOOK: Duration = Duration::from_secs(600);

/// A server that runs until this is dropped
pub struct Host {
    pub about: About,
    /// Where HTTP is
    pub http: SocketAddr,
    /// Where the endpoint is
    pub udp: Vec<SocketAddr>,
    pub answers: Arc<Answers>,
    tasks: Vec<JoinHandle<()>>,
    endpoint: Endpoint,
    /// Tells devices their addresses. It ends when it is dropped.
    _finding: Option<server::Server>,
}

impl Host {
    pub async fn close(&self) {
        self.endpoint.close().await;
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

// -- HTTP -----------------------------------------------------------------------------------------------

/// A short answer
struct Whole(Option<Bytes>);

impl Body for Whole {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        Poll::Ready(self.0.take().map(|b| Ok(Frame::data(b))))
    }

    fn is_end_stream(&self) -> bool {
        self.0.is_none()
    }
}

fn body(text: String) -> BytesBody {
    Box::new(Whole(Some(text.into()).filter(|b: &Bytes| !b.is_empty())))
}

type Page = Box<dyn Fn(Http<Received>, Builder) -> HyperResult<Response<BytesBody>> + Send + Sync>;

/// A page with JSON that everyone may read, also other websites. `None` is a 404.
fn page(kind: &'static str, f: impl Fn(&str) -> Option<String> + Send + Sync + 'static) -> Page {
    Box::new(move |request, response| {
        let text = f(request.uri().query().unwrap_or_default());
        let status = if text.is_some() { 200 } else { 404 };
        let response = response
            .status(status)
            .header("Content-Type", kind)
            .header("Access-Control-Allow-Origin", "*");
        Ok(response.body(body(text.unwrap_or_default()))?)
    })
}

/// An answer that comes once the request was read
struct Later(Option<JoinHandle<Vec<u8>>>);

impl Body for Later {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        let Some(task) = &mut self.0 else {
            return Poll::Ready(None);
        };
        let Poll::Ready(result) = Pin::new(task).poll(context) else {
            return Poll::Pending;
        };
        self.0 = None;
        let text = result.unwrap_or_else(|_| DropReply::refusal(Refusal::Failed).body);
        Poll::Ready(Some(Ok(Frame::data(text.into()))))
    }

    fn is_end_stream(&self) -> bool {
        self.0.is_none()
    }
}

/// All of a body, if it isn't longer than a part of a file
async fn whole(mut from: Received) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    while let Some(frame) = std::future::poll_fn(|c| Pin::new(&mut from).poll_frame(c)).await {
        let Ok(more) = frame.ok()?.into_data() else {
            continue;
        };
        if data.len() + more.len() > answer::LONGEST {
            return None;
        }
        data.extend_from_slice(&more);
    }
    Some(data)
}

/// What people with a link ask for
fn drop_answer(answers: &Answers, about: (&str, &str, &str, &str), body: &[u8]) -> DropReply {
    let (method, path, query, key) = about;
    let ask = Ask {
        method,
        path,
        query,
        key,
        body,
    };
    match answers.drops() {
        Some(drops) => answer::answer(drops, &ask, now().try_into().unwrap_or(0)),
        None => DropReply::refusal(Refusal::Gone),
    }
}

fn drop_page(answers: Arc<Answers>, parts: Arc<Semaphore>) -> Page {
    Box::new(move |request, mut response| {
        for (name, value) in answer::HEADERS {
            response = response.header(*name, *value);
        }
        let key = request
            .headers()
            .get(answer::KEY)
            .and_then(|k| k.to_str().ok());
        let key = key.unwrap_or_default().to_owned();
        let query = request.uri().query().unwrap_or_default().to_owned();
        let (method, path) = (
            request.method().to_string(),
            request.uri().path().to_owned(),
        );
        if (&*method, &*path) != ("POST", "/drop/part") {
            // Reading a part takes a moment.
            let answer = || drop_answer(&answers, (&method, &path, &query, &key), &[]);
            let reply = tokio::task::block_in_place(answer);
            let response = response
                .status(reply.status)
                .header("Content-Type", reply.kind);
            return Ok(response.body(Box::new(Whole(Some(reply.body.into()))) as BytesBody)?);
        }
        let (answers, parts) = (answers.clone(), parts.clone());
        let task = tokio::spawn(async move {
            let failed = DropReply::refusal(Refusal::Failed).body;
            let Ok(_permit) = parts.acquire_owned().await else {
                return failed;
            };
            let Ok(Some(body)) = timeout(SLOWEST, whole(request.into_body())).await else {
                return DropReply::refusal(Refusal::Invalid).body;
            };
            let write = move || drop_answer(&answers, (&method, &path, &query, &key), &body).body;
            tokio::task::spawn_blocking(write).await.unwrap_or(failed)
        });
        // It has to say something before all has come. What counts is in the answer itself.
        let response = response
            .status(200)
            .header("Content-Type", "application/json");
        Ok(response.body(Box::new(Later(Some(task))) as BytesBody)?)
    })
}

/// `%40` and so on, as WebFinger has them
fn unescape(text: &str) -> Option<String> {
    let mut bytes = Vec::new();
    let mut rest = text.bytes();
    while let Some(byte) = rest.next() {
        bytes.push(match byte {
            b'%' => {
                let mut digit = || char::from(rest.next()?).to_digit(16);
                u8::try_from(digit()? * 16 + digit()?).ok()?
            }
            byte => byte,
        });
    }
    String::from_utf8(bytes).ok()
}

/// The name in `resource=acct:ana@example.org`
fn asked_name(query: &str, domain: &str) -> Option<String> {
    let resource = query.split('&').find_map(|p| p.strip_prefix("resource="))?;
    let resource = unescape(resource)?;
    let (name, host) = resource.strip_prefix("acct:")?.rsplit_once('@')?;
    host.eq_ignore_ascii_case(domain)
        .then(|| name.to_ascii_lowercase())
}

fn handlers(settings: &Settings, about: &About, answers: &Arc<Answers>) -> Handlers {
    let mut all = Handlers::default();
    let mut add = |path, page| drop(all.insert((Method::GET, path), page));
    // Clients of iroh ask for these to see how it is with their network.
    add("/ping", page("text/plain", |_| Some(String::new())));
    add(
        "/healthz",
        page("application/json", |_| {
            Some(json!({ "status": "ok" }).to_string())
        }),
    );
    add(
        "/generate_204",
        Box::new(|_, response| Ok(response.status(204).body(body(String::new()))?)),
    );
    let text = serde_json::to_string(about).unwrap_or_default();
    add(
        api::ABOUT,
        page("application/json", move |_| Some(text.clone())),
    );
    let (domain, known) = (settings.domain().to_owned(), answers.clone());
    let url = format!("{}{}", settings.url(), api::ABOUT);
    let finger = move |query: &str| {
        let name = asked_name(query, &domain)?;
        let account = known.by_name(&name)?;
        let answer = json!({
            "subject": format!("acct:{name}@{domain}"),
            "links": [{ "rel": api::REL, "href": url, "properties": { api::REL: account } }],
        });
        Some(answer.to_string())
    };
    add(
        "/.well-known/webfinger",
        page("application/jrd+json", finger),
    );
    if answers.drops().is_some() {
        let parts = Arc::new(Semaphore::new(PARTS));
        for (method, path) in answer::PATHS {
            let method = if *method == "POST" {
                Method::POST
            } else {
                Method::GET
            };
            all.insert((method, *path), drop_page(answers.clone(), parts.clone()));
        }
    }
    all
}

// -- Who may use the relay -----------------------------------------------------------------------------

struct Rules {
    answers: Arc<Answers>,
    is_open: bool,
    most: usize,
    guests: Mutex<HashMap<EndpointId, Instant>>,
}

impl std::fmt::Debug for Rules {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Rules")
    }
}

impl AccessControl for Rules {
    async fn on_connect(&self, request: &ClientRequest) -> Access {
        let id = request.endpoint_id();
        let answers = self.answers.clone();
        let key = TransportId(*id.as_bytes());
        let is_known = self.is_open
            || tokio::task::spawn_blocking(move || answers.is_known(&key))
                .await
                .unwrap_or(false);
        if is_known {
            return Access::Allow;
        }
        let mut guests = lock(&self.guests);
        let now = Instant::now();
        guests.retain(|_, until| *until > now);
        if guests.contains_key(&id) || guests.len() < self.most {
            guests.entry(id).or_insert(now + GUEST);
            return Access::Allow;
        }
        Access::Deny {
            reason: Some("only for those with an account here".into()),
        }
    }

    fn on_disconnect(&self, _: EndpointId, _: ConnectionId) {}
}

// -- TLS ------------------------------------------------------------------------------------------------------

/// The hybrid group first. Others are for browsers and programs that look at our pages; devices only offer that one.
fn provider() -> Arc<CryptoProvider> {
    let mut provider = CryptoProvider::clone(&iroh::tls::default_provider());
    provider
        .kx_groups
        .sort_by_key(|g| g.name() != NamedGroup::X25519MLKEM768);
    Arc::new(provider)
}

fn tls(certificate: &Path, key: &Path) -> Result<rustls::ServerConfig, String> {
    let say =
        |path: &Path, e: &dyn std::fmt::Display| format!("{} can’t be read: {e}.", path.display());
    let certificates: Result<Vec<_>, _> = CertificateDer::pem_file_iter(certificate)
        .map_err(|e| say(certificate, &e))?
        .collect();
    let certificates = certificates.map_err(|e| say(certificate, &e))?;
    let key = PrivateKeyDer::from_pem_file(key).map_err(|e| say(key, &e))?;
    let config = rustls::ServerConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .with_no_client_auth()
        .with_single_cert(certificates, key);
    config.map_err(|e| format!("The certificate can’t be used: {e}."))
}

/// Get certificates from Let's Encrypt, for as long as the task runs. They check on port 443 that the name leads here.
fn acme(
    settings: &Settings,
    contact: &str,
) -> Result<(rustls::ServerConfig, JoinHandle<()>), String> {
    let roots = iroh::tls::CaTlsConfig::default();
    let client = roots.client_config(provider()).map_err(|e| e.to_string())?;
    let mut state = AcmeConfig::new_with_client_tls_config([&settings.host], Arc::new(client))
        .contact([format!("mailto:{contact}")])
        .directory(LETS_ENCRYPT_PRODUCTION_DIRECTORY)
        .cache(DirCache::new(settings.folder.join("certificates")))
        .state();
    let mut config = rustls::ServerConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .with_no_client_auth()
        .with_cert_resolver(state.resolver());
    config.alpn_protocols = vec![b"http/1.1".to_vec(), ACME_TLS_ALPN_NAME.to_vec()];
    let task = tokio::spawn(async move {
        while let Some(event) = state.next().await {
            match event {
                Ok(event) => tracing::info!("certificate: {event:?}"),
                Err(e) => tracing::error!("there is no new certificate yet: {e:?}"),
            }
        }
    });
    Ok((config, task))
}

fn changed(settings: &Settings) -> Option<SystemTime> {
    let path = settings.certificate.as_deref()?;
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

// ----------------------------------------------------------------------------------------------------------------

pub async fn start(settings: &Settings, answers: Answers) -> Result<Host, String> {
    let say = |what: &'static str| move |e: &dyn std::fmt::Display| format!("{what}: {e}.");
    let answers = Arc::new(answers);
    let files = settings.certificate.as_deref().zip(settings.key.as_deref());
    let mut tasks = Vec::new();
    let config = match (&settings.acme, files) {
        (Some(contact), _) => {
            let (config, task) = acme(settings, contact)?;
            tasks.push(task);
            Some(config)
        }
        (None, Some((certificate, key))) => Some(tls(certificate, key)?),
        (None, None) => None,
    };
    let listener = TcpListener::bind(settings.http).await;
    let listener = listener.map_err(|e| say("Can’t listen for HTTP")(&e))?;
    let http = listener.local_addr().map_err(|e| e.to_string())?;
    let mut settings = settings.clone();
    if settings.is_plain {
        settings.host = http.to_string();
    }
    let relay: RelayUrl = settings
        .url()
        .parse()
        .map_err(|e| say("`host` can’t be used")(&e))?;
    let about = About {
        key: answers.keys().transport.id(),
        relay: relay.to_string(),
        is_invited: settings.accounts == crate::settings::Accounts::Invited,
    };

    let rules = Rules {
        answers: answers.clone(),
        is_open: settings.open_relay,
        most: settings.guests,
        guests: Mutex::default(),
    };
    let urls = RelayUrls::new([relay.clone()]).map_err(|e| say("`host` can’t be used")(&e))?;
    let mut service = RelayService::builder()
        .handlers(handlers(&settings, &about, &answers))
        .access(Arc::new(rules))
        .relay_urls(urls);
    if let Ok(speed) = settings.speed.try_into() {
        service = service.client_rx_ratelimit(ClientRateLimit::new(speed));
    }
    let service = service.build().map_err(|e| e.to_string())?;
    let shown = config.clone().map(|c| TlsConfig::new(Arc::new(c)));
    let shown = Arc::new(Mutex::new(shown));
    tasks.push(tokio::spawn(serve(listener, service, shown.clone())));

    let finding = match config {
        Some(config) => {
            let mut quic = server::QuicConfig::new(settings.finding);
            quic.server_config = Some(config);
            let mut only = server::ServerConfig::default();
            only.quic = Some(quic);
            let server = server::Server::spawn(only).await;
            Some(server.map_err(|e| say("Can’t listen at `finding`")(&e))?)
        }
        None => None,
    };

    let endpoint = Endpoint::builder(presets::Minimal)
        .secret_key(SecretKey::from_bytes(&answers.keys().transport.to_bytes()))
        .alpns(vec![api::ALPN.to_vec()])
        .relay_mode(RelayMode::custom([relay]))
        .clear_ip_transports()
        .bind_addr(settings.udp)
        .map_err(|e| say("`udp` can’t be used")(&e))?
        .bind()
        .await
        .map_err(|e| say("Can’t listen at `udp`")(&e))?;
    tasks.push(tokio::spawn(accept(endpoint.clone(), answers.clone())));
    {
        let answers = answers.clone();
        tasks.push(tokio::spawn(async move {
            let mut last = changed(&settings);
            let mut look = tokio::time::interval(LOOK);
            loop {
                look.tick().await;
                let tidied = answers.clone();
                let _ = tokio::task::spawn_blocking(move || tidied.tidy()).await;
                let new = changed(&settings);
                let files = settings.certificate.as_deref().zip(settings.key.as_deref());
                let Some((certificate, key)) = files.filter(|_| new != last) else {
                    continue;
                };
                match tls(certificate, key) {
                    Ok(config) => {
                        *lock(&shown) = Some(TlsConfig::new(Arc::new(config)));
                        last = new;
                        tracing::info!("there is a new certificate");
                    }
                    // The old one is good for a while. It may be half written.
                    Err(e) => tracing::error!("{e}"),
                }
            }
        }));
    }
    Ok(Host {
        about,
        http,
        udp: endpoint.bound_sockets(),
        answers,
        tasks,
        endpoint,
        _finding: finding,
    })
}

async fn serve(listener: TcpListener, service: RelayService, tls: Arc<Mutex<Option<TlsConfig>>>) {
    let connections = Arc::new(Semaphore::new(CONNECTIONS));
    loop {
        let Ok((stream, _)) = listener.accept().await else {
            // Most likely there are too many open files.
            tokio::time::sleep(Duration::from_millis(200)).await;
            continue;
        };
        let Ok(permit) = connections.clone().try_acquire_owned() else {
            continue;
        };
        let (service, tls) = (service.clone(), lock(&tls).clone());
        tokio::spawn(async move {
            service.handle_connection(stream, tls, SLOWEST).await;
            drop(permit);
        });
    }
}

async fn accept(endpoint: Endpoint, answers: Arc<Answers>) {
    let connections = Arc::new(Semaphore::new(CONNECTIONS));
    while let Some(incoming) = endpoint.accept().await {
        let Ok(permit) = connections.clone().try_acquire_owned() else {
            incoming.refuse();
            continue;
        };
        let answers = answers.clone();
        tokio::spawn(async move {
            connection(incoming, answers).await;
            drop(permit);
        });
    }
}

async fn connection(incoming: Incoming, answers: Arc<Answers>) {
    let Ok(accepting) = incoming.accept() else {
        return;
    };
    let Ok(Ok(connection)) = timeout(PATIENCE, accepting).await else {
        return;
    };
    let from = TransportId(*connection.remote_id().as_bytes());
    let questions = Arc::new(Semaphore::new(QUESTIONS));
    while let Ok((send, recv)) = connection.accept_bi().await {
        let Ok(permit) = questions.clone().acquire_owned().await else {
            return;
        };
        let (answers, connection) = (answers.clone(), connection.clone());
        tokio::spawn(async move {
            let _ = question(&connection, from, &answers, send, recv).await;
            drop(permit);
        });
    }
}

async fn read(recv: &mut RecvStream) -> io::Result<Request> {
    let mut length = [0; 4];
    recv.read_exact(&mut length)
        .await
        .map_err(io::Error::other)?;
    let length = u32::from_be_bytes(length) as usize;
    if length > api::LONGEST {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let data = recv.read_to_end(length).await.map_err(io::Error::other)?;
    if data.len() != length {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(serde_json::from_slice(&data)?)
}

async fn question(
    connection: &Connection,
    from: TransportId,
    answers: &Arc<Answers>,
    mut send: SendStream,
    mut recv: RecvStream,
) -> io::Result<()> {
    let request = timeout(PATIENCE * 4, read(&mut recv)).await??;
    if let Request::Fetch { wait, knows } = request {
        tokio::select! {
            () = news(answers, from, wait, knows) => {}
            _ = connection.closed() => return Ok(()),
        }
    }
    // Over the relay, nobody knows it.
    let paths = connection.paths();
    let ip = paths.iter().find(|p| p.is_selected() && !p.is_relay());
    let ip: Option<IpAddr> = ip.and_then(|p| match p.remote_addr() {
        iroh::TransportAddr::Ip(address) => Some(address.ip()),
        _ => None,
    });
    let known = answers.clone();
    // Signatures and the database take a moment.
    let reply = tokio::task::spawn_blocking(move || known.answer(&from, ip, request, now()));
    let reply = reply.await.map_err(io::Error::other)?;
    let data = serde_json::to_vec(&reply)?;
    let length = u32::try_from(data.len()).map_err(io::Error::other)?;
    let write = async {
        send.write_all(&length.to_be_bytes()).await?;
        send.write_all(&data).await
    };
    timeout(PATIENCE * 4, write)
        .await?
        .map_err(io::Error::other)?;
    let _ = send.finish();
    // Whoever has asked has to have it before the stream is gone.
    let _ = timeout(PATIENCE, send.stopped()).await;
    Ok(())
}

/// Until there is something new, or the time is over
async fn news(answers: &Arc<Answers>, of: TransportId, wait: u32, knows: Option<u64>) {
    let end = tokio::time::Instant::now() + Duration::from_secs(wait.min(api::WAIT).into());
    let waiting = answers.news(&of);
    loop {
        // It has to listen before it looks.
        let mut next = std::pin::pin!(waiting.notified());
        next.as_mut().enable();
        let answers = answers.clone();
        let look = tokio::task::spawn_blocking(move || {
            let own = answers.account_of(&of);
            answers
                .fetch(&of, own, knows, now())
                .is_ok_and(|(_, is_new)| is_new)
        });
        if look.await.unwrap_or(true) {
            return;
        }
        if tokio::time::timeout_at(end, next).await.is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_are_only_there_if_they_are_allowed() {
        let mut settings =
            Settings::parse("host = \"a.example\"\nhttp = \"127.0.0.1:8080\"\nlinks = 0").unwrap();
        settings.folder = std::env::temp_dir().join(format!("byo-links-{}", std::process::id()));
        let store = || crate::store::Store::in_memory().unwrap();
        let without = Answers::new(store(), settings.clone())
            .unwrap()
            .with_links()
            .unwrap();
        let ask = ("GET", "/drop", "", "");
        assert_eq!(drop_answer(&without, ask, &[]).status, 404);
        assert!(!settings.folder.exists());
        settings.links = 1000;
        let with = Answers::new(store(), settings.clone())
            .unwrap()
            .with_links()
            .unwrap();
        assert_eq!(drop_answer(&with, ask, &[]).status, 200);
        std::fs::remove_dir_all(&settings.folder).unwrap();
    }

    #[test]
    fn addresses() {
        let name = |query| asked_name(query, "example.org");
        assert_eq!(
            name("resource=acct%3Aana%40example.org").as_deref(),
            Some("ana")
        );
        assert_eq!(
            name("rel=x&resource=acct:Ana@Example.org").as_deref(),
            Some("ana")
        );
        assert_eq!(name("resource=acct:ana@other.org"), None);
        assert_eq!(name("resource=https://example.org/ana"), None);
        assert_eq!(name("resource=acct%3"), None);
        assert_eq!(name(""), None);
    }
}
