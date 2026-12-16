//! Zero-unsafe pure-Rust RFC 6455 loopback WebSocket client for local `mihomo` streams
//! (`/traffic`, `/connections`, `/logs?level=info`, `/memory`).

use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};

const WS_OPCODE_TEXT: u8 = 0x1;
const WS_OPCODE_CLOSE: u8 = 0x8;
const WS_OPCODE_PING: u8 = 0x9;
const WS_OPCODE_PONG: u8 = 0xA;
const MAX_FRAME_PAYLOAD_BYTES: usize = 8 * 1024 * 1024;

/// Configuration for a local loopback WebSocket subscription against `mihomo`.
#[derive(Clone, Debug)]
pub struct WsStreamConfig<'a> {
    pub controller_addr: &'a str,
    pub path_and_query: &'a str,
    pub secret: &'a str,
}

/// Connects to `127.0.0.1:<port>` over RFC 6455 WebSocket and streams decoded UTF-8 text messages
/// to `on_message` until the server closes or `cancel` becomes `true`.
pub fn stream_ws_text_frames(
    cfg: WsStreamConfig<'_>,
    cancel: &AtomicBool,
    mut on_message: impl FnMut(&str),
) -> Result<(), String> {
    let addr = parse_loopback_socket_addr(cfg.controller_addr)?;
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(3))
        .map_err(|e| format!("WS connect {addr}: {e}"))?;
    stream
        .set_read_timeout(Some(Duration::from_millis(200)))
        .map_err(|e| format!("WS read timeout: {e}"))?;
    stream
        .set_write_timeout(Some(Duration::from_secs(3)))
        .map_err(|e| format!("WS write timeout: {e}"))?;

    let ws_key = generate_ws_key();
    let mut handshake = format!(
        "GET {} HTTP/1.1\r\n\
         Host: {}\r\n\
         Upgrade: websocket\r\n\
         Connection: Upgrade\r\n\
         Sec-WebSocket-Key: {}\r\n\
         Sec-WebSocket-Version: 13\r\n",
        cfg.path_and_query, addr, ws_key
    );
    if !cfg.secret.is_empty() {
        handshake.push_str(&format!("Authorization: Bearer {}\r\n", cfg.secret));
    }
    handshake.push_str("\r\n");

    stream
        .write_all(handshake.as_bytes())
        .map_err(|e| format!("WS handshake write: {e}"))?;
    stream
        .flush()
        .map_err(|e| format!("WS handshake flush: {e}"))?;

    let mut reader = BufReader::new(
        stream
            .try_clone()
            .map_err(|e| format!("WS clone stream: {e}"))?,
    );
    verify_handshake_response(&mut reader, cancel)?;

    let mut frag_buf = Vec::new();
    while !cancel.load(Ordering::Relaxed) {
        let Some((fin, opcode, payload)) = read_next_frame(&mut reader, cancel)? else {
            break;
        };
        match opcode {
            WS_OPCODE_TEXT | 0x0 => {
                frag_buf.extend_from_slice(&payload);
                if fin {
                    if let Ok(text) = std::str::from_utf8(&frag_buf) {
                        on_message(text);
                    }
                    frag_buf.clear();
                }
            }
            WS_OPCODE_PING => {
                let _ = write_masked_client_frame(&mut stream, WS_OPCODE_PONG, &payload);
            }
            WS_OPCODE_CLOSE => {
                let _ = write_masked_client_frame(&mut stream, WS_OPCODE_CLOSE, &[]);
                break;
            }
            _ => {}
        }
    }
    Ok(())
}

fn parse_loopback_socket_addr(raw: &str) -> Result<SocketAddr, String> {
    let trimmed = raw
        .trim()
        .trim_start_matches("http://")
        .trim_start_matches("https://")
        .trim_start_matches("ws://")
        .trim_start_matches("wss://")
        .split('/')
        .next()
        .unwrap_or("");
    let normalized = if let Some(rest) = trimmed.strip_prefix("localhost:") {
        format!("127.0.0.1:{rest}")
    } else {
        trimmed.to_owned()
    };
    let addr: SocketAddr = normalized
        .parse()
        .map_err(|e| format!("Invalid controller address '{raw}': {e}"))?;
    if !addr.ip().is_loopback() {
        return Err(format!("Refused non-loopback WebSocket address: {addr}"));
    }
    Ok(addr)
}

fn verify_handshake_response(
    reader: &mut BufReader<TcpStream>,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let mut status_line = String::new();
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(());
        }
        match reader.read_line(&mut status_line) {
            Ok(0) => return Err("WS closed before HTTP 101 response".to_owned()),
            Ok(_) => break,
            Err(e) if is_timeout_err(&e) => continue,
            Err(e) => return Err(format!("WS handshake read: {e}")),
        }
    }
    if !status_line.contains(" 101 ") {
        return Err(format!(
            "WS upgrade rejected: {}",
            status_line.trim()
        ));
    }
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) => return Err("WS closed during response headers".to_owned()),
            Ok(_) if line == "\r\n" || line == "\n" => return Ok(()),
            Ok(_) => {}
            Err(e) if is_timeout_err(&e) => {
                if cancel.load(Ordering::Relaxed) {
                    return Ok(());
                }
            }
            Err(e) => return Err(format!("WS header read: {e}")),
        }
    }
}

fn read_exact_cancellable(
    reader: &mut BufReader<TcpStream>,
    buf: &mut [u8],
    cancel: &AtomicBool,
) -> Result<bool, String> {
    let mut filled = 0usize;
    while filled < buf.len() {
        if cancel.load(Ordering::Relaxed) {
            return Ok(false);
        }
        match reader.read(&mut buf[filled..]) {
            Ok(0) => return Ok(false),
            Ok(n) => filled += n,
            Err(e) if is_timeout_err(&e) => continue,
            Err(e) => return Err(format!("WS frame read: {e}")),
        }
    }
    Ok(true)
}

fn read_next_frame(
    reader: &mut BufReader<TcpStream>,
    cancel: &AtomicBool,
) -> Result<Option<(bool, u8, Vec<u8>)>, String> {
    let mut head = [0u8; 2];
    if !read_exact_cancellable(reader, &mut head, cancel)? {
        return Ok(None);
    }
    let fin = (head[0] & 0x80) != 0;
    let opcode = head[0] & 0x0F;
    let masked = (head[1] & 0x80) != 0;
    let len_code = head[1] & 0x7F;

    let payload_len: usize = match len_code {
        0..=125 => usize::from(len_code),
        126 => {
            let mut ext = [0u8; 2];
            if !read_exact_cancellable(reader, &mut ext, cancel)? {
                return Ok(None);
            }
            usize::from(u16::from_be_bytes(ext))
        }
        _ => {
            let mut ext = [0u8; 8];
            if !read_exact_cancellable(reader, &mut ext, cancel)? {
                return Ok(None);
            }
            let len64 = u64::from_be_bytes(ext);
            usize::try_from(len64).map_err(|_| "WS frame length overflow".to_owned())?
        }
    };
    if payload_len > MAX_FRAME_PAYLOAD_BYTES {
        return Err(format!("WS frame exceeds safety limit ({payload_len} bytes)"));
    }

    let mut mask = [0u8; 4];
    if masked && !read_exact_cancellable(reader, &mut mask, cancel)? {
        return Ok(None);
    }
    let mut payload = vec![0u8; payload_len];
    if payload_len > 0 && !read_exact_cancellable(reader, &mut payload, cancel)? {
        return Ok(None);
    }
    if masked {
        for (i, b) in payload.iter_mut().enumerate() {
            *b ^= mask[i % 4];
        }
    }
    Ok(Some((fin, opcode, payload)))
}

fn write_masked_client_frame(
    stream: &mut TcpStream,
    opcode: u8,
    payload: &[u8],
) -> Result<(), String> {
    let mut frame = Vec::with_capacity(payload.len() + 14);
    frame.push(0x80 | (opcode & 0x0F));
    if payload.len() < 126 {
        frame.push(0x80 | (payload.len() as u8));
    } else if payload.len() <= usize::from(u16::MAX) {
        frame.push(0x80 | 126);
        frame.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    } else {
        frame.push(0x80 | 127);
        frame.extend_from_slice(&(payload.len() as u64).to_be_bytes());
    }
    let mask = [0x37u8, 0xFA, 0x21, 0x3D];
    frame.extend_from_slice(&mask);
    for (i, &b) in payload.iter().enumerate() {
        frame.push(b ^ mask[i % 4]);
    }
    stream
        .write_all(&frame)
        .map_err(|e| format!("WS frame write: {e}"))?;
    stream.flush().map_err(|e| format!("WS frame flush: {e}"))
}

fn is_timeout_err(err: &std::io::Error) -> bool {
    matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut)
}

fn generate_ws_key() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let mut hasher = Sha256::new();
    hasher.update(nanos.to_le_bytes());
    hasher.update(std::process::id().to_le_bytes());
    let digest = hasher.finalize();
    base64_encode(&digest[..16])
}

fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = if chunk.len() > 1 { u32::from(chunk[1]) } else { 0 };
        let b2 = if chunk.len() > 2 { u32::from(chunk[2]) } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(char::from(TABLE[((n >> 18) & 0x3F) as usize]));
        out.push(char::from(TABLE[((n >> 12) & 0x3F) as usize]));
        if chunk.len() > 1 {
            out.push(char::from(TABLE[((n >> 6) & 0x3F) as usize]));
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(char::from(TABLE[(n & 0x3F) as usize]));
        } else {
            out.push('=');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::thread;

    use super::*;

    fn write_server_text_frame(stream: &mut TcpStream, text: &str) -> std::io::Result<()> {
        let bytes = text.as_bytes();
        let mut frame = Vec::with_capacity(bytes.len() + 10);
        frame.push(0x81); // FIN + TEXT
        if bytes.len() < 126 {
            frame.push(bytes.len() as u8);
        } else {
            frame.push(126);
            frame.extend_from_slice(&(bytes.len() as u16).to_be_bytes());
        }
        frame.extend_from_slice(bytes);
        stream.write_all(&frame)?;
        stream.flush()
    }

    #[test]
    fn ws_stream_receives_traffic_frames_and_stops_cleanly_on_cancel()
    -> Result<(), Box<dyn std::error::Error>> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let addr = listener.local_addr()?.to_string();

        let server = thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let Ok(cloned) = stream.try_clone() else {
                return;
            };
            let mut reader = BufReader::new(cloned);
            let mut got_auth = false;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).is_err() || line == "\r\n" || line.is_empty() {
                    break;
                }
                if line.trim().eq_ignore_ascii_case("Authorization: Bearer ws-sec") {
                    got_auth = true;
                }
            }
            if !got_auth {
                let _ = stream.write_all(b"HTTP/1.1 401 Unauthorized\r\n\r\n");
                return;
            }
            let _ = stream.write_all(
                b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: dummy\r\n\r\n",
            );
            let _ = write_server_text_frame(&mut stream, r#"{"up":1024,"down":20480}"#);
            let _ = write_server_text_frame(&mut stream, r#"{"up":4096,"down":65536}"#);
            // Keep socket open briefly to verify AtomicBool cancellation exits cleanly without waiting for EOF.
            thread::sleep(Duration::from_millis(400));
        });

        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_cb = Arc::clone(&cancel);
        let mut messages = Vec::new();
        stream_ws_text_frames(
            WsStreamConfig {
                controller_addr: &addr,
                path_and_query: "/traffic",
                secret: "ws-sec",
            },
            &cancel,
            |msg| {
                messages.push(msg.to_owned());
                if messages.len() >= 2 {
                    cancel_cb.store(true, Ordering::Relaxed);
                }
            },
        )?;

        let _ = server.join();
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0], r#"{"up":1024,"down":20480}"#);
        assert_eq!(messages[1], r#"{"up":4096,"down":65536}"#);
        Ok(())
    }

    #[test]
    fn ws_stream_rejects_non_loopback_address() {
        let cancel = AtomicBool::new(false);
        let res = stream_ws_text_frames(
            WsStreamConfig {
                controller_addr: "192.168.1.99:9090",
                path_and_query: "/traffic",
                secret: "s",
            },
            &cancel,
            |_| {},
        );
        assert!(res.is_err());
    }
}
