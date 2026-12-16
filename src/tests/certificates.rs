//! Certificates.

use super::*;

/// Makes certificates with openssl, the way people really do at home.
pub fn openssl(dir: &Path, args: &str) {
    let o = std::process::Command::new("openssl")
        .args(args.split_whitespace())
        .current_dir(dir)
        .output()
        .expect("openssl is needed for this test");
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
}

pub fn secure(dir: &Path, cert: &str, key: &str) -> (String, Arc<AtomicU64>) {
    use rustls::pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer};
    let chain: Vec<_> = CertificateDer::pem_file_iter(dir.join(cert)).unwrap().map(|c| c.unwrap()).collect();
    let key = PrivateKeyDer::from_pem_file(dir.join(key)).unwrap();
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let conf = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(chain, key)
        .unwrap();
    let conf = Arc::new(conf);
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("localhost:{}", l.local_addr().unwrap().port());
    let heard = Arc::new(AtomicU64::new(0));
    let h = heard.clone();
    std::thread::spawn(move || {
        for c in l.incoming().flatten() {
            let mut s = rustls::StreamOwned::new(rustls::ServerConnection::new(conf.clone()).unwrap(), c);
            let mut buf = [0; 4096];
            if s.read(&mut buf).unwrap_or(0) > 0 {
                h.fetch_add(1, Ordering::SeqCst);
                let body = r#"{"subsonic-response":{"status":"ok"}}"#;
                let _ =
                    write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                s.conn.send_close_notify();
                let _ = s.flush();
            }
        }
    });
    (url, heard)
}

#[test]
fn certificates() {
    let d = scratch("certs");
    let folder = d.join("trusted");
    std::fs::create_dir_all(&folder).unwrap();
    // One made in a single step, which is an authority and has no proper name.
    openssl(&d, "req -x509 -newkey rsa:2048 -nodes -keyout self.key -out self.pem -days 30 -subj /CN=myserver");
    // And one signed by a home authority.
    openssl(&d, "req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -keyout ca.key -out ca.pem -days 30 -subj /CN=Home");
    openssl(&d, "req -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -keyout leaf.key -out leaf.csr -subj /CN=localhost -addext subjectAltName=DNS:localhost");
    openssl(&d, "x509 -req -in leaf.csr -CA ca.pem -CAkey ca.key -days 30 -copy_extensions copy -out leaf.pem");
    let sign = |url: &str, t: &Trust| Server::sign_in(&joins(Brand::Subsonic, url, "pw"), "k", "s", t);

    let (own, own_heard) = secure(&d, "self.pem", "self.key");
    let (signed, _) = secure(&d, "leaf.pem", "leaf.key");
    let none = Trust::load(&folder).0;
    for url in [&own, &signed] {
        assert_eq!(sign(url, &none).unwrap_err(), UNTRUSTED);
    }
    assert_eq!(own_heard.load(Ordering::SeqCst), 0, "nothing was said to a server that isn't trusted");

    // The user looks at the fingerprint and says yes; only that certificate gets in.
    let r = none.refused().unwrap();
    assert_eq!(r.print.len(), 95);
    let yes = none.pinned(&r.print);
    let acc = sign(&signed, &yes).unwrap();
    assert_eq!(acc.pin, r.print);
    assert!(acc.url.starts_with("https://"));
    assert_eq!(sign(&own, &yes).unwrap_err(), UNTRUSTED);

    // Files in the folder: the certificate itself as DER, the authority as PEM, and junk.
    openssl(&d, "x509 -in self.pem -outform der -out trusted/self.cer");
    std::fs::copy(d.join("ca.pem"), folder.join("ca.pem")).unwrap();
    std::fs::write(folder.join("junk.crt"), "hello").unwrap();
    std::fs::write(folder.join("readme.txt"), "hello").unwrap();
    let (t, bad) = Trust::load(&folder);
    assert_eq!((t.count(), bad), (2, vec!["junk.crt".to_string()]));
    sign(&own, &t).unwrap();
    sign(&signed, &t).unwrap();
    // The home authority doesn't vouch for other addresses.
    assert_eq!(sign(&signed.replace("localhost", "127.0.0.1"), &t).unwrap_err(), UNTRUSTED);
    assert!(t.refused().unwrap().why.contains("different address"));
}
