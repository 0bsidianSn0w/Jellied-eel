//! HTTP, with errors worded for the person holding the Kindle.

use crate::tls::Trust;
use serde_json::Value;
use std::io::Read;
use std::time::Duration;

pub type Res<T> = Result<T, String>;

/// An address and the headers it needs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Req {
    pub url: String,
    pub headers: Vec<(String, String)>,
}

#[derive(Clone)]
pub struct Net {
    agent: ureq::Agent,
    trust: Trust,
}

/// Marks an error that signing in again would fix.
pub const SIGNED_OUT: &str = "The server has signed this Kindle out.";
pub const UNREACHABLE: &str = "Can't reach the server.";
/// What signing in answers until the user has agreed to an unencrypted connection.
pub const PLAIN: &str = "That connection isn't encrypted.";
/// Marks an error that the user can settle by looking at the certificate.
pub const UNTRUSTED: &str = "This Kindle doesn't know that server's certificate.";

impl Net {
    pub fn new(trust: &Trust) -> Self {
        use ureq::unversioned::{resolver::DefaultResolver, transport::*};
        let config = ureq::Agent::config_builder()
            .user_agent(concat!("JelliedEel/", env!("CARGO_PKG_VERSION")))
            .http_status_as_error(false)
            .proxy(None)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .timeout_per_read(Some(Duration::from_secs(30)))
            .build();
        let connector = ().chain(TcpConnector::default()).chain(trust.connector());
        Net { agent: ureq::Agent::with_parts(config, connector, DefaultResolver::default()), trust: trust.clone() }
    }

    /// Sends a request off and puts any failure into words.
    fn go<T>(&self, f: impl FnOnce() -> Result<T, ureq::Error>) -> Res<T> {
        self.trust.forget_refused();
        f().map_err(|e| if self.trust.refused().is_some() { UNTRUSTED.into() } else { words(e) })
    }

    fn check(status: u16) -> Res<()> {
        match status {
            200..=299 => Ok(()),
            401 => Err(SIGNED_OUT.into()),
            403 => Err("The server won't let this account do that.".into()),
            404 => Err("The server doesn't have that any more.".into()),
            500..=599 => Err(format!("The server is having trouble ({status}).")),
            s => Err(format!("The server gave an unexpected answer ({s}).")),
        }
    }

    pub fn json(&self, r: &Req) -> Res<Value> {
        let b = ready(self.agent.get(&r.url), r);
        let mut a = self.go(|| b.call())?;
        Self::check(a.status().as_u16())?;
        // Big libraries are big answers; the default limit is 10 MB.
        a.body_mut()
            .with_config()
            .limit(64 << 20)
            .read_json()
            .map_err(|_| "That address didn't answer like a media server.".to_string())
    }

    /// Sends JSON and reads JSON back, if there is any.
    pub fn send(&self, method: &str, r: &Req, body: &Value) -> Res<Value> {
        let b = match method {
            "PATCH" => self.agent.patch(&r.url),
            _ => self.agent.post(&r.url),
        };
        let b = ready(b, r);
        let mut a = self.go(|| b.send_json(body))?;
        Self::check(a.status().as_u16())?;
        let text = a.body_mut().read_to_string().unwrap_or_default();
        Ok(serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    pub fn bytes(&self, r: &Req, most: u64) -> Res<Vec<u8>> {
        let mut out = Vec::new();
        self.open(r, 0)?.body.take(most).read_to_end(&mut out).map_err(|_| "The connection dropped.".to_string())?;
        Ok(out)
    }

    /// Whether anything answers there, whatever it says.
    pub fn reach(&self, url: &str) -> Res<()> {
        self.go(|| self.agent.get(url).call()).map(|_| ())
    }

    /// Starts reading at `from`. The answer says where it really starts, because a server
    /// may ignore the request and send everything.
    pub fn open(&self, r: &Req, from: u64) -> Res<Opened> {
        // Packed, its length and places would be those of something else.
        let mut b = ready(self.agent.get(&r.url), r).header("Accept-Encoding", "identity");
        if from > 0 {
            b = b.header("Range", format!("bytes={from}-"));
        }
        let a = self.go(|| b.call())?;
        let status = a.status().as_u16();
        Self::check(status)?;
        let from = if status == 206 { from } else { 0 };
        let range = a.headers().get("content-range").and_then(|v| v.to_str().ok());
        if from > 0
            && range.is_some_and(|v| !v.trim_start_matches("bytes").trim_start().starts_with(&format!("{from}-")))
        {
            return Err("The server sent the wrong part of the file.".into());
        }
        let left = a.body().content_length();
        let body = a.into_body().into_with_config().limit(u64::MAX).reader();
        Ok(Opened { from, total: left.map(|n| n + from), body: Box::new(body) })
    }
}

pub struct Opened {
    pub from: u64,
    pub total: Option<u64>,
    pub body: Box<dyn Read + Send + Sync>,
}

/// Adds the headers. What begins encrypted stays encrypted, wherever the server sends it on to.
fn ready<B>(b: ureq::RequestBuilder<B>, r: &Req) -> ureq::RequestBuilder<B> {
    let b = r.headers.iter().fold(b, |b, (k, v)| b.header(k, v));
    b.config().https_only(r.url.starts_with("https://")).build()
}

fn words(e: ureq::Error) -> String {
    use ureq::Error as E;
    match e {
        E::HostNotFound => "Can't find that server. Is Wi-Fi on?".into(),
        E::Timeout(_) => "The server took too long to answer.".into(),
        E::BadUri(_) => "That address doesn't look right.".into(),
        E::RequireHttpsOnly(_) => {
            "The server sent this Kindle to an address that isn't encrypted, so it stopped there.".into()
        }
        _ => UNREACHABLE.into(),
    }
}

/// For putting anything into a web address.
pub fn esc(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}
