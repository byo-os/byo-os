//! TLS as LocalSend has it: everyone has a certificate that they made themselves, and its hash is their name. So what is
//! sent can't be read by others in the network, but nothing says whose device it is.

use std::io;
use std::net::IpAddr;
use std::path::Path;
use std::sync::Arc;

use byo_kit::files::store;
use rcgen::{CertificateParams, KeyPair, PKCS_ECDSA_P256_SHA256};
use ring::digest::{SHA256, digest};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::{
    CertificateError, ClientConfig, ClientConnection, DigitallySignedStruct, Error, ServerConfig,
    SignatureScheme,
};

/// Bytes as LocalSend writes them
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect()
}

fn fingerprint(certificate: &[u8]) -> String {
    hex(digest(&SHA256, certificate).as_ref())
}

fn provider() -> Arc<CryptoProvider> {
    // Others that speak LocalSend have no post-quantum algorithms yet.
    #[expect(deprecated)]
    Arc::new(rustls::crypto::ring::default_provider())
}

/// Our own certificate, which stays the same
pub struct Identity {
    certificate: Vec<u8>,
    key: Vec<u8>,
    pub fingerprint: String,
}

impl Identity {
    pub fn open(folder: &Path) -> io::Result<Self> {
        let paths = (folder.join("certificate.der"), folder.join("key.der"));
        let read = (std::fs::read(&paths.0), std::fs::read(&paths.1));
        let (certificate, key) = match read {
            (Ok(certificate), Ok(key)) if KeyPair::try_from(&key[..]).is_ok() => (certificate, key),
            _ => {
                let key =
                    KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).map_err(io::Error::other)?;
                let names = vec!["localsend".to_owned()];
                let made = CertificateParams::new(names).and_then(|p| p.self_signed(&key));
                let made = made.map_err(io::Error::other)?;
                let (certificate, key) = (made.der().to_vec(), key.serialize_der());
                store(&paths.1, &key)?;
                store(&paths.0, &certificate)?;
                (certificate, key)
            }
        };
        Ok(Self {
            fingerprint: fingerprint(&certificate),
            certificate,
            key,
        })
    }

    pub fn server(&self) -> io::Result<Arc<ServerConfig>> {
        let certificate = CertificateDer::from(self.certificate.clone());
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(self.key.clone()));
        let config = ServerConfig::builder_with_provider(provider())
            .with_safe_default_protocol_versions()
            .and_then(|c| {
                c.with_no_client_auth()
                    .with_single_cert(vec![certificate], key)
            });
        config.map(Arc::new).map_err(io::Error::other)
    }
}

/// Takes only the certificate with this hash
#[derive(Debug)]
struct Pinned {
    fingerprint: String,
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        certificate: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        match fingerprint(certificate).eq_ignore_ascii_case(&self.fingerprint) {
            true => Ok(ServerCertVerified::assertion()),
            false => Err(CertificateError::ApplicationVerificationFailure.into()),
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        let known = &self.provider.signature_verification_algorithms;
        verify_tls12_signature(message, certificate, signed, known)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        let known = &self.provider.signature_verification_algorithms;
        verify_tls13_signature(message, certificate, signed, known)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

/// A connection to the device with this fingerprint, and to nobody else
pub fn client(ip: IpAddr, fingerprint: &str) -> io::Result<ClientConnection> {
    let provider = provider();
    let pinned = Pinned {
        fingerprint: fingerprint.to_owned(),
        provider: provider.clone(),
    };
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(io::Error::other)?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(pinned))
        .with_no_client_auth();
    ClientConnection::new(Arc::new(config), ServerName::from(ip)).map_err(io::Error::other)
}
