//! Encrypted connections. A certificate that isn't right ends the connection, and people are told why.
//! Only someone can say that exactly this one is fine, such as for a server at home.

use byo_kit::tr;
use std::fmt;
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{
    CertificateError, ClientConfig, ClientConnection, DigitallySignedStruct, RootCertStore,
    SignatureScheme, StreamOwned,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const CONNECT: Duration = Duration::from_secs(15);
const WAIT: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Security {
    /// Encrypted from the start
    #[default]
    Tls,
    /// It begins without encryption, and nothing is said before there is one.
    StartTls,
    /// Only for servers on this computer
    None,
}

impl Security {
    pub fn name(self) -> &'static str {
        match self {
            Self::Tls => "tls",
            Self::StartTls => "starttls",
            Self::None => "none",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        let all = [Self::Tls, Self::StartTls, Self::None];
        all.into_iter().find(|s| s.name() == name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Server {
    pub host: String,
    pub port: u16,
    pub security: Security,
    /// The SHA-256 of a certificate that someone has allowed although it couldn't be checked
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pin: String,
}

impl Server {
    pub fn new(host: &str, port: u16, security: Security) -> Self {
        Self {
            host: host.trim().trim_end_matches('.').to_ascii_lowercase(),
            port,
            security,
            pin: String::new(),
        }
    }

    pub fn is_here(&self) -> bool {
        matches!(&*self.host, "localhost" | "127.0.0.1" | "::1")
    }

    /// What is wrong with it, before anything is sent there
    pub fn problem(&self) -> Option<&'static str> {
        let is_fine = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '_');
        if self.host.is_empty() || !self.host.chars().all(is_fine) {
            return Some(tr!("The server name isn’t valid."));
        }
        if self.port == 0 {
            return Some(tr!("The port isn’t valid."));
        }
        // Everyone on the way could read the password.
        (self.security == Security::None && !self.is_here()).then_some(tr!(
            "Without encryption, only servers on this computer can be used."
        ))
    }
}

/// Why something didn't work
#[derive(Debug, Clone, PartialEq)]
pub enum Trouble {
    /// Nobody answers, so it is tried again later.
    Offline(String),
    /// The server doesn't accept the password, with what it says about that
    Login(String),
    Certificate {
        host: String,
        /// For people
        why: String,
        /// Its SHA-256
        print: String,
    },
    /// The server says no to this one thing.
    Refused(String),
    /// What it says makes no sense.
    Broken(String),
}

impl fmt::Display for Trouble {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Offline(why) => write!(f, "{why}"),
            Self::Login(why) if why.is_empty() => {
                f.write_str(tr!("Incorrect user name or password."))
            }
            Self::Login(why) => f.write_str(&tr!(
                "The server rejected the user name or password: {reason}",
                reason = why
            )),
            Self::Certificate { host, why, .. } => f.write_str(&tr!(
                "The certificate of {server} isn’t trusted: {reason}",
                server = host,
                reason = why
            )),
            Self::Refused(why) => f.write_str(&tr!("The server responded: {answer}", answer = why)),
            Self::Broken(why) => f.write_str(&tr!(
                "The server sent an unexpected response: {reason}",
                reason = why
            )),
        }
    }
}

impl From<io::Error> for Trouble {
    fn from(e: io::Error) -> Self {
        Self::Offline(match e.kind() {
            io::ErrorKind::UnexpectedEof
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::ConnectionAborted
            | io::ErrorKind::BrokenPipe => tr!("The server closed the connection.").into(),
            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => {
                tr!("The server isn’t responding.").into()
            }
            io::ErrorKind::ConnectionRefused => tr!("The server refused the connection.").into(),
            _ => e.to_string(),
        })
    }
}

/// What someone would want to know about a certificate that isn't right
fn explain(error: &CertificateError) -> String {
    // Translators: These come after “The certificate of mail.example.org isn’t trusted: ”.
    match error {
        CertificateError::Expired | CertificateError::ExpiredContext { .. } => {
            tr!("it has expired, or this computer’s clock is wrong")
        }
        CertificateError::NotValidYet | CertificateError::NotValidYetContext { .. } => {
            tr!("it isn’t valid yet, or this computer’s clock is wrong")
        }
        CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. } => {
            tr!("it is for another server")
        }
        CertificateError::Revoked => tr!("it was revoked"),
        CertificateError::UnknownIssuer => {
            tr!("it isn’t signed by an authority that this computer trusts. Someone may be intercepting the connection")
        }
        _ => tr!("it isn’t valid"),
    }
    .to_owned()
}

#[derive(Debug)]
struct Verifier {
    /// Without any certificates that are trusted, there is none.
    inner: Option<Arc<WebPkiServerVerifier>>,
    provider: Arc<CryptoProvider>,
    pin: String,
    /// What was wrong, for people
    refused: Arc<Mutex<Option<(String, String)>>>,
}

fn print_of(certificate: &CertificateDer<'_>) -> String {
    let hash = Sha256::digest(certificate.as_ref());
    hash.iter().map(|b| format!("{b:02x}")).collect()
}

impl ServerCertVerifier for Verifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let unknown = || Err(CertificateError::UnknownIssuer.into());
        let result = self.inner.as_ref().map_or_else(unknown, |inner| {
            inner.verify_server_cert(end_entity, intermediates, server_name, ocsp_response, now)
        });
        let error = match result {
            Ok(done) => return Ok(done),
            Err(error) => error,
        };
        let print = print_of(end_entity);
        if !self.pin.is_empty() && print == self.pin {
            return Ok(ServerCertVerified::assertion());
        }
        let why = match &error {
            rustls::Error::InvalidCertificate(error) => explain(error),
            other => other.to_string(),
        };
        if let Ok(mut refused) = self.refused.lock() {
            *refused = Some((why, print));
        }
        Err(error)
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        let algorithms = &self.provider.signature_verification_algorithms;
        rustls::crypto::verify_tls12_signature(message, cert, dss, algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        let algorithms = &self.provider.signature_verification_algorithms;
        rustls::crypto::verify_tls13_signature(message, cert, dss, algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        let algorithms = &self.provider.signature_verification_algorithms;
        algorithms.supported_schemes()
    }
}

/// Who may sign certificates, as this computer says. Reading them takes a moment, so that is done once.
fn roots() -> &'static RootCertStore {
    static ROOTS: OnceLock<RootCertStore> = OnceLock::new();
    ROOTS.get_or_init(|| {
        let found = rustls_native_certs::load_native_certs();
        for error in &found.errors {
            tracing::warn!("some certificates can't be read: {error}");
        }
        let mut roots = RootCertStore::empty();
        let (count, _) = roots.add_parsable_certificates(found.certs);
        if count == 0 {
            tracing::error!("this computer trusts no certificates, so no server can be checked");
        }
        roots
    })
}

pub enum Stream {
    Plain(TcpStream),
    Encrypted(Box<StreamOwned<ClientConnection, TcpStream>>),
}

impl Read for Stream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Plain(stream) => stream.read(buffer),
            Self::Encrypted(stream) => stream.read(buffer),
        }
    }
}

impl Write for Stream {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        match self {
            Self::Plain(stream) => stream.write(data),
            Self::Encrypted(stream) => stream.write(data),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Plain(stream) => stream.flush(),
            Self::Encrypted(stream) => stream.flush(),
        }
    }
}

/// Ends a connection from another thread, such as one that waits for something to come.
#[derive(Clone, Default)]
pub struct Stopper(Arc<Mutex<(bool, Option<TcpStream>)>>);

impl Stopper {
    pub fn stop(&self) {
        if let Ok(mut state) = self.0.lock() {
            state.0 = true;
            if let Some(stream) = state.1.take() {
                let _ = stream.shutdown(Shutdown::Both);
            }
        }
    }

    pub fn is_stopped(&self) -> bool {
        self.0.lock().is_ok_and(|s| s.0)
    }

    /// End what goes on now, but not what comes next.
    pub fn interrupt(&self) {
        if let Ok(mut state) = self.0.lock()
            && let Some(stream) = state.1.take()
        {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }

    fn watch(&self, stream: &TcpStream) -> io::Result<()> {
        let copy = stream.try_clone()?;
        if let Ok(mut state) = self.0.lock() {
            if state.0 {
                return Err(io::ErrorKind::ConnectionAborted.into());
            }
            state.1 = Some(copy);
        }
        Ok(())
    }
}

pub fn connect(server: &Server, stopper: &Stopper) -> Result<Stream, Trouble> {
    if let Some(problem) = server.problem() {
        return Err(Trouble::Offline(problem.into()));
    }
    let nobody = |_| Trouble::Offline(tr!("{server} can’t be found.", server = server.host));
    let places = (&*server.host, server.port)
        .to_socket_addrs()
        .map_err(nobody)?;
    let mut last = Trouble::Offline(tr!("{server} can’t be found.", server = server.host));
    for place in places {
        match TcpStream::connect_timeout(&place, CONNECT) {
            Ok(stream) => {
                stream.set_read_timeout(Some(WAIT))?;
                stream.set_write_timeout(Some(WAIT))?;
                let _ = stream.set_nodelay(true);
                stopper.watch(&stream)?;
                return match server.security {
                    Security::Tls => encrypt(stream, server),
                    _ => Ok(Stream::Plain(stream)),
                };
            }
            Err(e) => last = e.into(),
        }
    }
    Err(last)
}

/// How long to wait for something to come, for connections on which nothing may happen for a while
pub fn set_wait(stream: &Stream, wait: Duration) -> io::Result<()> {
    let stream = match stream {
        Stream::Plain(stream) => stream,
        Stream::Encrypted(stream) => &stream.sock,
    };
    stream.set_read_timeout(Some(wait))
}

/// The one that can use post-quantum algorithms would need another compiler to be built.
#[expect(deprecated)]
fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// Begin with the encryption, and don't go on without it.
pub fn encrypt(stream: TcpStream, server: &Server) -> Result<Stream, Trouble> {
    let broken = |e: rustls::Error| Trouble::Broken(e.to_string());
    let provider = provider();
    let refused = Arc::new(Mutex::new(None));
    let builder =
        WebPkiServerVerifier::builder_with_provider(Arc::new(roots().clone()), provider.clone());
    let verifier = Verifier {
        inner: builder.build().ok(),
        provider: provider.clone(),
        pin: server.pin.clone(),
        refused: refused.clone(),
    };
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(broken)?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(verifier))
        .with_no_client_auth();
    let name = ServerName::try_from(server.host.clone())
        .map_err(|_| Trouble::Offline(tr!("The server name isn’t valid.").into()))?;
    let connection = ClientConnection::new(Arc::new(config), name).map_err(broken)?;
    let mut stream = StreamOwned::new(connection, stream);
    // Now, and not with the first command, so that one knows what is wrong.
    while stream.conn.is_handshaking() {
        let result = stream.conn.complete_io(&mut stream.sock);
        if let Err(e) = result {
            let refused = refused.lock().ok().and_then(|mut r| r.take());
            return Err(match refused {
                Some((why, print)) => Trouble::Certificate {
                    host: server.host.clone(),
                    why,
                    print,
                },
                None if e.kind() == io::ErrorKind::InvalidData => Trouble::Offline(tr!(
                    "{server} doesn’t offer an encrypted connection on port {port}.",
                    server = server.host,
                    port = server.port
                )),
                None => e.into(),
            });
        }
    }
    Ok(Stream::Encrypted(Box::new(stream)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_with_encryption() {
        let here = Server::new("LocalHost", 143, Security::None);
        assert_eq!(here.problem(), None);
        assert!(
            Server::new("mail.example.org", 143, Security::None)
                .problem()
                .is_some()
        );
        assert!(Server::new("", 993, Security::Tls).problem().is_some());
        assert!(Server::new("a b", 993, Security::Tls).problem().is_some());
        assert_eq!(
            Server::new("mail.example.org.", 993, Security::Tls).problem(),
            None
        );
        assert_eq!(Security::from_name("starttls"), Some(Security::StartTls));
    }

    /// Made for these tests, for `localhost`, and signed by nobody else
    const CERTIFICATE: &str = "MIIBlTCCATugAwIBAgIULhRldEtCS6/yxrd1+CWWJi2IhCUwCgYIKoZIzj0EAwIwFDESMBAGA1UEAwwJbG9jYWxob3 \
         N0MCAXDTI2MTIyNjIwNTc1OVoYDzIxMjYxMjAyMjA1NzU5WjAUMRIwEAYDVQQDDAlsb2NhbGhvc3QwWTATBgcqhkjO \
         PQIBBggqhkjOPQMBBwNCAAQedErvYNpSVgOcg7Rg9lDBGxmlnV+yAG4nMygGq76sgvuQ1StNnMfTZ4lsTHsPWIngU3 \
         X++zTLencbzS8N4sTyo2kwZzAdBgNVHQ4EFgQUd+lbx5sFHUmXnGcNkPIvexpyZV8wHwYDVR0jBBgwFoAUd+lbx5sF \
         HUmXnGcNkPIvexpyZV8wDwYDVR0TAQH/BAUwAwEB/zAUBgNVHREEDTALgglsb2NhbGhvc3QwCgYIKoZIzj0EAwIDSA \
         AwRQIhAIQox6dAs/nroIZg9hqUHKkUDAmSuaIeRYnxtPkg5daMAiBd/ywlvEjgJIVInw0p4HIWr+txCgdWhHkyLnW5 \
         fsaREQ==";
    const KEY: &str = "MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQg8wVlWJnpt0Af4sNn1eNAvn2mxl73Dd2g0x8svfJemI \
         2hRANCAAQedErvYNpSVgOcg7Rg9lDBGxmlnV+yAG4nMygGq76sgvuQ1StNnMfTZ4lsTHsPWIngU3X++zTLencbzS8N \
         4sTy";
    const PRINT: &str = "a27f536cd397e40195904e090722e6188920c0a0a8e3e21915fb4fae54d593c6";

    /// A server that says what it hears. With `greeting`, it begins without encryption.
    fn echo(greeting: &'static str) -> u16 {
        use std::io::BufRead;

        use rustls::pki_types::PrivateKeyDer;
        use rustls::{ServerConfig, ServerConnection};

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let certificate =
                CertificateDer::from(crate::codec::decode_base64(CERTIFICATE.as_bytes()));
            let key = crate::codec::decode_base64(KEY.as_bytes());
            let provider = provider();
            let config = ServerConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .unwrap()
                .with_no_client_auth()
                .with_single_cert(vec![certificate], PrivateKeyDer::Pkcs8(key.into()))
                .unwrap();
            let config = Arc::new(config);
            for mut stream in listener.incoming().flatten() {
                if !greeting.is_empty() {
                    stream.write_all(greeting.as_bytes()).unwrap();
                    let mut commands = io::BufReader::new(stream.try_clone().unwrap());
                    for _ in 0..2 {
                        let mut line = String::new();
                        if commands.read_line(&mut line).is_err() || line.is_empty() {
                            break;
                        }
                        let tag = line.split(' ').next().unwrap();
                        let answer = match line.contains("CAPABILITY") {
                            true => format!("* CAPABILITY STARTTLS\r\n{tag} OK\r\n"),
                            // More than it should say at this moment
                            false => format!("{tag} OK go\r\n* CAPABILITY AUTH=PLAIN\r\n"),
                        };
                        let _ = stream.write_all(answer.as_bytes());
                    }
                    continue;
                }
                let connection = ServerConnection::new(config.clone()).unwrap();
                let mut stream = StreamOwned::new(connection, stream);
                let mut byte = [0];
                while stream.read_exact(&mut byte).is_ok() {
                    let _ = stream.write_all(&byte).and_then(|()| stream.flush());
                }
            }
        });
        port
    }

    #[test]
    fn certificates() {
        let mut server = Server::new("localhost", echo(""), Security::Tls);
        let stopper = Stopper::default();
        let Err(Trouble::Certificate { host, print, .. }) = connect(&server, &stopper) else {
            panic!("nobody has signed this");
        };
        assert_eq!((&*host, &*print), ("localhost", PRINT));
        // Someone says that it is fine, but only this one.
        server.pin = "00".repeat(32);
        assert!(matches!(
            connect(&server, &stopper),
            Err(Trouble::Certificate { .. })
        ));
        server.pin = PRINT.into();
        let mut stream = connect(&server, &stopper).unwrap();
        stream.write_all(b"hi").unwrap();
        stream.flush().unwrap();
        let mut answer = [0; 2];
        stream.read_exact(&mut answer).unwrap();
        assert_eq!(&answer, b"hi");
        stopper.stop();
        assert!(stream.read_exact(&mut answer).is_err());
        assert!(connect(&server, &stopper).is_err());
    }

    #[test]
    fn nothing_before_the_encryption() {
        let server = Server::new("localhost", echo("* OK hi\r\n"), Security::StartTls);
        let result = crate::imap::Client::connect(&server, "ana", "secret", &Stopper::default());
        assert!(matches!(result.err(), Some(Trouble::Broken(why)) if why.contains("before")));
    }
}
