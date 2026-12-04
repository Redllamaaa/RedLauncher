//! Port of `app/assets/js/serverstatus.js` (legacy 0xFE 0x01 server-list ping).
//! Checked against the Node original in `tests/serverstatus_golden.rs`.
//!
//! Known, kept quirk: the reply is UTF-16BE but the original decodes it as UTF-8, so non-ASCII
//! text comes back garbled. The port reproduces that byte for byte; it is not "fixed" here.
//! Deviation: a server that closes without replying gives `ETIMEDOUT` at once, where Node
//! waits out its 2.5 s idle timer first.
use serde::Serialize;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_millis(2500);
const NUM_FIELDS: usize = 6;

#[derive(Debug, PartialEq, Serialize)]
pub struct Status {
    pub online: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub motd: Option<String>,
    #[serde(rename = "onlinePlayers", skip_serializing_if = "Option::is_none")]
    pub online_players: Option<String>,
    #[serde(rename = "maxPlayers", skip_serializing_if = "Option::is_none")]
    pub max_players: Option<String>,
}

/// Parse the first chunk the server sent, exactly as the original does.
pub fn parse_reply(data: &[u8]) -> Status {
    let text = String::from_utf8_lossy(data);
    let fields: Vec<&str> = text.split("\u{0}\u{0}\u{0}").collect();
    if fields.len() >= NUM_FIELDS {
        let clean = |s: &str| Some(s.replace('\u{0}', ""));
        Status {
            online: true,
            version: clean(fields[2]),
            motd: clean(fields[3]),
            online_players: clean(fields[4]),
            max_players: clean(fields[5]),
        }
    } else {
        Status { online: false, version: None, motd: None, online_players: None, max_players: None }
    }
}

/// Error is the Node error code (`ECONNREFUSED`, `ETIMEDOUT`, `ENOTFOUND`, ...).
pub fn get_status(address: &str, port: Option<u16>) -> Result<Status, String> {
    let port = port.unwrap_or(25565);
    let addr = (address, port)
        .to_socket_addrs()
        .map_err(|_| "ENOTFOUND".to_string())?
        .next()
        .ok_or_else(|| "ENOTFOUND".to_string())?;
    let mut sock = TcpStream::connect_timeout(&addr, TIMEOUT).map_err(code)?;
    sock.set_read_timeout(Some(TIMEOUT)).map_err(code)?;
    sock.set_write_timeout(Some(TIMEOUT)).map_err(code)?;
    sock.write_all(&[0xfe, 0x01]).map_err(code)?;
    let mut buf = vec![0u8; 64 * 1024];
    match sock.read(&mut buf).map_err(code)? {
        0 => Err("ETIMEDOUT".into()),
        n => Ok(parse_reply(&buf[..n])),
    }
}

fn code(e: std::io::Error) -> String {
    use std::io::ErrorKind::*;
    match e.kind() {
        ConnectionRefused => "ECONNREFUSED",
        TimedOut | WouldBlock => "ETIMEDOUT",
        ConnectionReset => "ECONNRESET",
        _ => "EUNKNOWN",
    }
    .to_string()
}
