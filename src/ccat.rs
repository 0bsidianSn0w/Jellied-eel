//! The percentage on a cover in the Kindle's library.
//!
//! The Kindle keeps its list of books behind a small web service of its own, `ccat`, which its
//! readers tell how far the owner has got. This does the same for audiobooks. Its database is
//! never touched, and nothing here leaves the Kindle.

use crate::net::Res;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

const PATIENCE: Duration = Duration::from_secs(5);

#[derive(Clone)]
pub struct Ccat {
    pub at: SocketAddr,
    /// Holds what the Kindle's own programs show to be let in. It changes with every start.
    pub token: PathBuf,
}

impl Ccat {
    /// Written out by hand because the service is particular: it knows `AuthToken` by exactly
    /// those capitals, which web libraries don't keep, and takes nothing without a length.
    fn ask(&self, what: &str, body: &Value) -> Res<Value> {
        let token = std::fs::read_to_string(&self.token).map_err(|e| e.to_string())?;
        let body = body.to_string();
        let mut answer = Vec::new();
        let mut go = || {
            let mut c = TcpStream::connect_timeout(&self.at, PATIENCE)?;
            c.set_read_timeout(Some(PATIENCE))?;
            c.set_write_timeout(Some(PATIENCE))?;
            write!(
                c,
                "POST /{what} HTTP/1.0\r\nHost: localhost\r\nAuthToken: {}\r\n\
                 Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                token.trim(),
                body.len()
            )?;
            c.take(1 << 20).read_to_end(&mut answer)
        };
        go().map_err(|e: std::io::Error| e.to_string())?;
        let text = String::from_utf8_lossy(&answer);
        let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
        match head.split_whitespace().nth(1) {
            Some("200") => serde_json::from_str(body).map_err(|e| e.to_string()),
            status => Err(format!("the library answered {}", status.unwrap_or("nothing"))),
        }
    }

    /// Shows how much of a file has been heard. `Ok(false)` if the Kindle hasn't listed it yet.
    pub fn heard(&self, file: &Path, percent: u8) -> Res<bool> {
        let here = json!({"Equals": {"path": "location", "value": file}});
        let which = json!({"filter": here, "startIndex": 0, "maxResults": 1, "resultType": "fast"});
        let found = self.ask("query", &which)?;
        let book = &found["values"][0];
        let Some(id) = book["uuid"].as_str() else { return Ok(false) };
        if book["percentFinished"].as_f64().map(|p| p as u8) != Some(percent) {
            // It would say "New" in place of the number.
            let change = json!({"uuid": id, "percentFinished": percent, "displayTags": []});
            if self.ask("change", &json!({"commands": [{"update": change}]}))?["ok"] != true {
                return Err("the library didn't take it".into());
            }
        }
        Ok(true)
    }
}
