//! Deciding whether a server is who it says it is.
//!
//! A certificate is accepted when a public authority vouches for it, when one of the user's
//! own certificate files does, or when the user has looked at its fingerprint and said yes.
//! There is no "accept anything" switch: the server's password and library go over this.

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::client::WebPkiServerVerifier;
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{
    CertificateError, ClientConfig, ClientConnection, DigitallySignedStruct, RootCertStore, SignatureScheme,
    StreamOwned,
};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::{Arc, Mutex};
use ureq::unversioned::transport::*;

/// A certificate that was turned away, for the user to judge.
#[derive(Clone, Debug, PartialEq)]
pub struct Refused {
    pub print: String,
    pub why: &'static str,
}

#[derive(Clone, Default, Debug)]
pub struct Trust {
    /// The user's own certificate files.
    own: Arc<Vec<CertificateDer<'static>>>,
    /// Fingerprint of the one certificate the user accepted for this server.
    pub pin: String,
    refused: Arc<Mutex<Option<Refused>>>,
}

pub fn fingerprint(der: &[u8]) -> String {
    Sha256::digest(der).iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":")
}

impl Trust {
    /// Reads every certificate in a folder, PEM or DER. Also gives the names of files that
    /// couldn't be used, so that a bad one isn't silently ignored.
    pub fn load(dir: &Path) -> (Trust, Vec<String>) {
        let (mut own, mut bad) = (Vec::new(), Vec::new());
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            let ext = name.rsplit('.').next().unwrap_or("").to_lowercase();
            if name.starts_with('.') || !["pem", "crt", "cer", "der"].contains(&ext.as_str()) {
                continue;
            }
            let Ok(data) = std::fs::read(e.path()) else {
                bad.push(name);
                continue;
            };
            let mut found: Vec<CertificateDer<'static>> = Vec::new();
            if data.windows(10).any(|w| w == b"-----BEGIN") {
                for p in ureq::tls::parse_pem(&data).flatten() {
                    if let ureq::tls::PemItem::Certificate(c) = p {
                        found.push(CertificateDer::from(c.der().to_vec()));
                    }
                }
            } else {
                found.push(CertificateDer::from(data));
            }
            // A root store only takes what really parses as a certificate.
            found.retain(|c| RootCertStore::empty().add(c.clone()).is_ok());
            if found.is_empty() {
                bad.push(name);
            }
            own.extend(found);
        }
        (Trust { own: Arc::new(own), ..Default::default() }, bad)
    }

    pub fn count(&self) -> usize {
        self.own.len()
    }

    pub fn pinned(&self, pin: &str) -> Trust {
        Trust { own: self.own.clone(), pin: pin.into(), refused: Arc::default() }
    }

    /// The certificate that was turned away by the last connection, if one was.
    pub fn refused(&self) -> Option<Refused> {
        self.refused.lock().unwrap().clone()
    }

    pub fn forget_refused(&self) {
        *self.refused.lock().unwrap() = None;
    }

    pub fn connector(&self) -> Tls {
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let mut roots = RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
        roots.add_parsable_certificates(self.own.iter().cloned());
        let usual = WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider.clone())
            .build()
            .expect("there are always some roots");
        let judge = Judge { usual, trust: self.clone(), provider: provider.clone() };
        let config = ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("the provider has ciphers for every version")
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(judge))
            .with_no_client_auth();
        Tls { config: Arc::new(config) }
    }
}

#[derive(Debug)]
struct Judge {
    usual: Arc<WebPkiServerVerifier>,
    trust: Trust,
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for Judge {
    fn verify_server_cert(
        &self,
        leaf: &CertificateDer<'_>,
        rest: &[CertificateDer<'_>],
        name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let e = match self.usual.verify_server_cert(leaf, rest, name, ocsp, now) {
            Ok(v) => return Ok(v),
            Err(e) => e,
        };
        // Home-made certificates are often both authority and server in one, or carry no
        // usable name, and strict checking turns those away even when their own file is
        // trusted. This very certificate being the one the user gave us settles it: the
        // handshake still proves that the server holds its key.
        let print = fingerprint(leaf);
        if print == self.trust.pin || self.trust.own.iter().any(|c| c.as_ref() == leaf.as_ref()) {
            return Ok(ServerCertVerified::assertion());
        }
        let why = match &e {
            rustls::Error::InvalidCertificate(c) => match c {
                CertificateError::Expired | CertificateError::ExpiredContext { .. } => {
                    "It has expired, or the Kindle's clock is wrong."
                }
                CertificateError::NotValidYet | CertificateError::NotValidYetContext { .. } => {
                    "It isn't valid yet. The Kindle's clock may be wrong."
                }
                CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. } => {
                    "It was made for a different address."
                }
                _ => "No authority this Kindle knows vouches for it.",
            },
            _ => "It couldn't be checked.",
        };
        *self.trust.refused.lock().unwrap() = Some(Refused { print, why });
        Err(e)
    }

    fn verify_tls12_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        d: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(m, c, d, &self.provider.signature_verification_algorithms)
    }

    fn verify_tls13_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        d: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(m, c, d, &self.provider.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}

/// Adds TLS to a plain connection. ureq's own connector can't take a custom check.
#[derive(Debug)]
pub struct Tls {
    config: Arc<ClientConfig>,
}

impl<In: Transport> Connector<In> for Tls {
    type Out = Either<In, Secure>;

    fn connect(&self, d: &ConnectionDetails, chained: Option<In>) -> Result<Option<Self::Out>, ureq::Error> {
        let Some(plain) = chained else { return Ok(None) };
        if !d.needs_tls() || plain.is_tls() {
            return Ok(Some(Either::A(plain)));
        }
        let host = d.uri.host().unwrap_or("").trim_matches(['[', ']']).to_string();
        let name = ServerName::try_from(host).map_err(|_| ureq::Error::Tls("not a usable host name"))?;
        let mut conn = ClientConnection::new(self.config.clone(), name)?;
        let mut sock = TransportAdapter::new(plain.boxed(), d.current_time.clone());
        sock.set_timeout(d.timeout);
        conn.complete_io(&mut sock)?;
        let buffers = LazyBuffers::new(d.config.input_buffer_size(), d.config.output_buffer_size());
        Ok(Some(Either::B(Secure { buffers, stream: StreamOwned { conn, sock } })))
    }
}

pub struct Secure {
    buffers: LazyBuffers,
    stream: StreamOwned<ClientConnection, TransportAdapter>,
}

impl std::fmt::Debug for Secure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secure")
    }
}

impl Transport for Secure {
    fn buffers(&mut self) -> &mut dyn Buffers {
        &mut self.buffers
    }

    fn transmit_output(&mut self, amount: usize, timeout: NextTimeout) -> Result<(), ureq::Error> {
        use std::io::Write;
        self.stream.sock.set_timeout(timeout);
        self.stream.write_all(&self.buffers.output()[..amount])?;
        Ok(())
    }

    fn await_input(&mut self, timeout: NextTimeout) -> Result<bool, ureq::Error> {
        use std::io::Read;
        self.stream.sock.set_timeout(timeout);
        let n = self.stream.read(self.buffers.input_append_buf())?;
        self.buffers.input_appended(n);
        Ok(n > 0)
    }

    fn is_open(&mut self) -> bool {
        self.stream.sock.get_mut().is_open()
    }

    fn is_tls(&self) -> bool {
        true
    }
}
