//! helios-core `getServerStatus` (`mojang/net/ServerStatusAPI.js` + `Protocol.js`): the Minecraft
//! server list ping.
//! Not ported: the `_minecraft._tcp` SRV lookup (hostnames with an SRV record connect to the plain
//! host:port here; the distribution uses an IP literal), and the original never settles when the
//! server closes the connection without answering (this returns an error instead).
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

type R<T> = Result<T, String>;

const TIMEOUT: Duration = Duration::from_secs(5);
const MAX_TRIES: u32 = 5;

fn write_var_int(buf: &mut Vec<u8>, value: u32) {
    let mut v = value;
    loop {
        let mut temp = (v & 0x7f) as u8;
        v >>= 7;
        if v != 0 {
            temp |= 0x80;
        }
        buf.push(temp);
        if v == 0 {
            break;
        }
    }
}

fn var_int_size(value: u32) -> i64 {
    let mut v = value;
    let mut size = 0;
    loop {
        v >>= 7;
        size += 1;
        if v == 0 {
            return size;
        }
    }
}

/// `writeString`: the length is in UTF-16 units and each byte is `codePointAt(i)` truncated to a byte.
fn write_string(buf: &mut Vec<u8>, s: &str) {
    let units: Vec<u16> = s.encode_utf16().collect();
    write_var_int(buf, units.len() as u32);
    for (i, &u) in units.iter().enumerate() {
        let cp = if (0xD800..0xDC00).contains(&u) && i + 1 < units.len() && (0xDC00..0xE000).contains(&units[i + 1]) {
            0x10000 + (((u as u32) - 0xD800) << 10) + (units[i + 1] as u32 - 0xDC00)
        } else {
            u as u32
        };
        buf.push(cp as u8);
    }
}

fn framed(body: Vec<u8>) -> Vec<u8> {
    let mut out = vec![];
    write_var_int(&mut out, body.len() as u32);
    out.extend(body);
    out
}

pub fn handshake_packet(protocol: u32, hostname: &str, port: u16) -> Vec<u8> {
    let mut b = vec![];
    write_var_int(&mut b, 0);
    write_var_int(&mut b, protocol);
    write_string(&mut b, hostname);
    b.extend(port.to_be_bytes());
    write_var_int(&mut b, 1);
    framed(b)
}

pub fn request_packet() -> Vec<u8> {
    framed(vec![0])
}

/// `ClientBoundPacket`: reading past the end yields `undefined`, which the bit maths turns into 0.
struct Inbound(std::collections::VecDeque<u8>);

impl Inbound {
    fn var_int(&mut self) -> R<i32> {
        let (mut num_read, mut result) = (0u32, 0i32);
        loop {
            let read = self.0.pop_front().unwrap_or(0);
            result |= ((read & 0x7f) as i32).wrapping_shl(7 * num_read);
            num_read += 1;
            if num_read > 5 {
                return Err("VarInt is too big".into());
            }
            if read & 0x80 == 0 {
                return Ok(result);
            }
        }
    }

    /// `readString`, decoded as UTF-8 (the JS original decoded Latin-1, which garbled non-ASCII MOTDs).
    fn string(&mut self) -> R<String> {
        let len = self.var_int()?;
        let n = if len >= 0 { (len as usize).min(self.0.len()) } else { self.0.len().saturating_sub(len.unsigned_abs() as usize) };
        let data: Vec<u8> = self.0.iter().take(n).copied().collect();
        if len >= 0 {
            self.0.drain(..n);
        } // a negative length slices from the end but splices nothing
        Ok(String::from_utf8_lossy(&data).into_owned())
    }
}

fn fail_parse() -> String {
    "Failed to parse server status JSON".into()
}

/// `unifyStatusResponse` plus the parse: only objects and arrays can take `retrievedAt`.
fn unify(text: &str) -> R<Value> {
    let mut v: Value = serde_json::from_str(text).map_err(|_| fail_parse())?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    match &mut v {
        Value::Object(m) => {
            if let Some(Value::String(d)) = m.get("description").cloned() {
                m.insert("description".into(), json!({ "text": d }));
            }
            m.insert("retrievedAt".into(), json!(now));
        }
        Value::Array(_) => {} // the property is set on the array object; it is not part of its JSON
        _ => return Err(fail_parse()),
    }
    Ok(v)
}

fn io_err(host: &str, port: u16, e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::ConnectionRefused => format!("Server {host}:{port} refused to connect, is the port correct?"),
        _ => e.to_string(),
    }
}

/// `getServerStatus(protocol, hostname, port)`.
pub fn get_server_status(protocol: u32, hostname: &str, port: u16) -> R<Value> {
    let addr = (hostname, port)
        .to_socket_addrs()
        .map_err(|_| format!("Server {hostname}:{port} not found!"))?
        .next()
        .ok_or_else(|| format!("Server {hostname}:{port} not found!"))?;
    let timed_out = || format!("Server Status Socket timed out ({hostname}:{port})");
    let mut sock = TcpStream::connect_timeout(&addr, TIMEOUT).map_err(|e| io_err(hostname, port, &e))?;
    sock.set_read_timeout(Some(TIMEOUT)).ok();
    sock.write_all(&handshake_packet(protocol, hostname, port)).map_err(|e| e.to_string())?;
    let sent = std::time::Instant::now();
    sock.write_all(&request_packet()).map_err(|e| e.to_string())?;

    let read_chunk = |sock: &mut TcpStream| -> R<Vec<u8>> {
        let mut buf = vec![0u8; 65536];
        match sock.read(&mut buf) {
            Ok(0) => Err(format!("Server {hostname}:{port} closed the connection without a status")),
            Ok(n) => Ok(buf[..n].to_vec()),
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => Err(timed_out()),
            Err(e) => Err(io_err(hostname, port, &e)),
        }
    };

    let first = read_chunk(&mut sock)?;
    let latency = sent.elapsed().as_millis() as u64; // request -> first bytes back: close enough to a ping
    let mut inbound = Inbound(first.iter().copied().collect());
    let packet_length = inbound.var_int()?;
    let packet_type = inbound.var_int()?;
    if packet_type != 0 {
        return Err(format!("Invalid response. Expected packet type 0, received {packet_type}!"));
    }
    let mut bytes_left = packet_length as i64 + var_int_size(packet_length as u32);
    let mut iterations = 0;
    let mut data = first;
    let mut first_chunk = true;
    loop {
        if iterations > MAX_TRIES {
            return Err(format!("Data read from {hostname}:{port} exceeded {MAX_TRIES} iterations, closing connection."));
        }
        iterations += 1;
        if bytes_left > 0 {
            bytes_left -= data.len() as i64;
            if !first_chunk {
                inbound.0.extend(data.iter().copied());
            }
        }
        first_chunk = false;
        if bytes_left == 0 {
            let text = inbound.string()?;
            let mut v = unify(&text)?;
            if v.is_object() {
                v["latency"] = json!(latency);
            }
            return Ok(v);
        }
        data = read_chunk(&mut sock)?;
    }
}

pub fn call(op: &str, args: &[Value]) -> R<Option<Value>> {
    match op {
        "getServerStatus" => {
            let protocol = args.first().and_then(Value::as_u64).ok_or("TypeError: protocol must be a number")? as u32;
            let host = args.get(1).and_then(Value::as_str).ok_or("TypeError: hostname must be a string")?;
            let port = match args.get(2) {
                None | Some(Value::Null) => 25565,
                Some(v) => v.as_u64().filter(|p| *p <= 65535).ok_or("RangeError: port out of range")? as u16,
            };
            get_server_status(protocol, host, port).map(Some)
        }
        other => Err(format!("unknown server_status op {other}")),
    }
}
