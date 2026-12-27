//! Salt Player (SPW Lyrics plugin) Local Lyrics API v1 SSE client.
//!
//! Reads port and Bearer token from `%LOCALAPPDATA%\SPW Lyrics\本地歌词API.properties`
//! and subscribes to `http://127.0.0.1:<port>/v1/events`.
use crate::Post;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, SocketAddrV4, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Snapshot { json: String, reset_baseline: bool },
    Playback(String),
    Disconnected,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    Enable(bool),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ApiConfig {
    port: u16,
    token: String,
}

/// Handle to toggle the SPW Lyrics SSE subscription at runtime.
#[derive(Clone)]
pub struct Handle {
    tx: Sender<Cmd>,
    enabled: Arc<AtomicBool>,
    stream: Arc<Mutex<Option<TcpStream>>>,
}

impl Handle {
    pub fn set_enabled(&self, on: bool) {
        self.enabled.store(on, Ordering::SeqCst);
        if !on {
            if let Ok(guard) = self.stream.lock() {
                if let Some(s) = guard.as_ref() {
                    let _ = s.shutdown(Shutdown::Both);
                }
            }
        }
        let _ = self.tx.send(Cmd::Enable(on));
    }
}

fn default_properties_path() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from))?;
    Some(base.join("SPW Lyrics").join("本地歌词API.properties"))
}

fn parse_properties(content: &str) -> Option<ApiConfig> {
    let mut port: Option<u16> = None;
    let mut token: Option<String> = None;
    for raw in content.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('!') {
            continue;
        }
        let Some((k, v)) = line.split_once('=').or_else(|| line.split_once(':')) else { continue };
        let key = k.trim();
        let val = v.trim().replace("\\=", "=").replace("\\:", ":").replace("\\\\", "\\");
        match key {
            "port" => {
                if let Ok(p) = val.parse::<u16>() {
                    if p >= 1024 {
                        port = Some(p);
                    }
                }
            }
            "token" => {
                if (32..=256).contains(&val.len()) && val.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
                    token = Some(val);
                }
            }
            _ => {}
        }
    }
    Some(ApiConfig { port: port.unwrap_or(47831), token: token? })
}

fn load_config(path: &Path) -> Option<ApiConfig> {
    let content = std::fs::read_to_string(path).ok()?;
    parse_properties(&content)
}

/// Reader that transparently decodes HTTP/1.1 `Transfer-Encoding: chunked` streams.
struct ChunkedReader<R> {
    inner: R,
    remaining: usize,
    eof: bool,
}

impl<R: BufRead> ChunkedReader<R> {
    fn new(inner: R) -> Self {
        Self { inner, remaining: 0, eof: false }
    }
}

impl<R: BufRead> Read for ChunkedReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.eof || buf.is_empty() {
            return Ok(0);
        }
        if self.remaining == 0 {
            let mut size_line = String::new();
            loop {
                size_line.clear();
                let n = self.inner.read_line(&mut size_line)?;
                if n == 0 {
                    self.eof = true;
                    return Ok(0);
                }
                let trimmed = size_line.trim();
                if !trimmed.is_empty() {
                    let hex = trimmed.split(';').next().unwrap_or("").trim();
                    let len = usize::from_str_radix(hex, 16)
                        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid chunk size"))?;
                    if len == 0 {
                        self.eof = true;
                        return Ok(0);
                    }
                    self.remaining = len;
                    break;
                }
            }
        }
        let to_read = buf.len().min(self.remaining);
        let n = self.inner.read(&mut buf[..to_read])?;
        if n == 0 {
            self.eof = true;
            return Ok(0);
        }
        self.remaining -= n;
        if self.remaining == 0 {
            // Consume trailing CRLF after the chunk payload.
            let mut crlf = String::new();
            let _ = self.inner.read_line(&mut crlf);
        }
        Ok(n)
    }
}

enum StreamOutcome {
    Closed(Duration),
    AuthError,
}

fn parse_sse_stream<R: BufRead>(mut reader: R, enabled: &AtomicBool, post: &Post<Event>) -> Duration {
    let mut retry = Duration::from_secs(3);
    let mut awaiting_snapshot = true;
    let mut event_name = String::from("message");
    let mut data_lines: Vec<String> = Vec::new();
    let mut line = String::new();

    while enabled.load(Ordering::SeqCst) {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {}
            Err(_) => break,
        }
        let s = line.trim_end_matches(['\r', '\n']);
        if s.starts_with(':') {
            continue;
        }
        if let Some(rest) = s.strip_prefix("retry:") {
            if let Ok(ms) = rest.trim().parse::<u64>() {
                retry = Duration::from_millis(ms.clamp(1_000, 30_000));
            }
        } else if let Some(rest) = s.strip_prefix("event:") {
            event_name.clear();
            event_name.push_str(rest.trim());
        } else if let Some(rest) = s.strip_prefix("data:") {
            let payload = rest.strip_prefix(' ').unwrap_or(rest);
            data_lines.push(payload.to_string());
        } else if s.is_empty() {
            if !data_lines.is_empty() {
                let data = data_lines.join("\n");
                match event_name.as_str() {
                    "snapshot" => {
                        post(Event::Snapshot { json: data, reset_baseline: awaiting_snapshot });
                        awaiting_snapshot = false;
                    }
                    "playback" if !awaiting_snapshot => {
                        post(Event::Playback(data));
                    }
                    _ => {}
                }
            }
            event_name.clear();
            event_name.push_str("message");
            data_lines.clear();
        }
    }
    retry
}

fn subscribe_once(cfg: &ApiConfig, enabled: &AtomicBool, active_stream: &Mutex<Option<TcpStream>>, post: &Post<Event>) -> StreamOutcome {
    let addr = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, cfg.port));
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_secs(2)) else {
        return StreamOutcome::Closed(Duration::from_secs(5));
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(45)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

    let req = format!(
        "GET /v1/events HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\nAccept: text/event-stream\r\nConnection: close\r\n\r\n",
        cfg.port, cfg.token
    );
    if stream.write_all(req.as_bytes()).is_err() || stream.flush().is_err() {
        return StreamOutcome::Closed(Duration::from_secs(3));
    }

    if let Ok(clone) = stream.try_clone() {
        if let Ok(mut guard) = active_stream.lock() {
            *guard = Some(clone);
        }
    }

    let mut reader = BufReader::new(stream);
    let mut status_line = String::new();
    let outcome = if reader.read_line(&mut status_line).is_ok() {
        let code = status_line.split_whitespace().nth(1).and_then(|c| c.parse::<u16>().ok()).unwrap_or(0);
        if code == 401 || code == 403 {
            StreamOutcome::AuthError
        } else if code != 200 {
            StreamOutcome::Closed(Duration::from_secs(5))
        } else {
            let mut chunked = false;
            let mut header = String::new();
            loop {
                header.clear();
                if reader.read_line(&mut header).unwrap_or(0) == 0 {
                    break;
                }
                let trimmed = header.trim();
                if trimmed.is_empty() {
                    break;
                }
                if let Some((k, v)) = trimmed.split_once(':') {
                    if k.eq_ignore_ascii_case("transfer-encoding") && v.to_ascii_lowercase().contains("chunked") {
                        chunked = true;
                    }
                }
            }
            let retry = if chunked {
                parse_sse_stream(BufReader::new(ChunkedReader::new(reader)), enabled, post)
            } else {
                parse_sse_stream(reader, enabled, post)
            };
            StreamOutcome::Closed(retry)
        }
    } else {
        StreamOutcome::Closed(Duration::from_secs(5))
    };

    if let Ok(mut guard) = active_stream.lock() {
        *guard = None;
    }
    outcome
}

fn wait_or_cmd(rx: &Receiver<Cmd>, timeout: Duration) -> Option<bool> {
    match rx.recv_timeout(timeout) {
        Ok(Cmd::Enable(mut on)) => {
            while let Ok(Cmd::Enable(next)) = rx.try_recv() {
                on = next;
            }
            Some(on)
        }
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => None,
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => Some(false),
    }
}

/// Start the background SPW Lyrics SSE listener.
pub fn start(initially_enabled: bool, post: Post<Event>) -> Handle {
    let (tx, rx) = channel();
    let enabled = Arc::new(AtomicBool::new(initially_enabled));
    let stream: Arc<Mutex<Option<TcpStream>>> = Arc::new(Mutex::new(None));
    let (bg_enabled, bg_stream) = (enabled.clone(), stream.clone());

    crate::util::thread("spw-lyrics", move || {
        loop {
            while !bg_enabled.load(Ordering::SeqCst) {
                match rx.recv() {
                    Ok(Cmd::Enable(_)) => {
                        while rx.try_recv().is_ok() {}
                    }
                    Err(_) => return,
                }
            }

            let Some(cfg) = default_properties_path().as_deref().and_then(load_config) else {
                let _ = wait_or_cmd(&rx, Duration::from_secs(5));
                continue;
            };

            let wait = match subscribe_once(&cfg, &bg_enabled, &bg_stream, &post) {
                StreamOutcome::Closed(retry) => retry,
                // Token might have been rotated; wait 5s and re-read properties file.
                StreamOutcome::AuthError => Duration::from_secs(5),
            };
            post(Event::Disconnected);

            if bg_enabled.load(Ordering::SeqCst) {
                let _ = wait_or_cmd(&rx, wait);
            }
        }
    });

    Handle { tx, enabled, stream }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn parses_java_properties_file() {
        let raw = "#SPW Lyrics Local API settings\n#Thu Dec 24 17:22:57 CST 2026\nport=47831\ntoken=abcdefghijklmnopqrstuvwxyz0123456789_-ABCD\n";
        let cfg = parse_properties(raw).unwrap();
        assert_eq!(cfg.port, 47831);
        assert_eq!(cfg.token, "abcdefghijklmnopqrstuvwxyz0123456789_-ABCD");

        assert!(parse_properties("port=47831\ntoken=too_short\n").is_none());
    }

    #[test]
    fn decodes_chunked_sse_events() {
        let sse = "retry: 2500\n\n: heartbeat\n\nevent: snapshot\ndata: {\"a\":1}\n\nevent: playback\ndata: {\"b\":2}\n\n";
        let chunked = format!("{:x}\r\n{}\r\n0\r\n\r\n", sse.len(), sse);
        let reader = BufReader::new(ChunkedReader::new(BufReader::new(Cursor::new(chunked.into_bytes()))));
        let received = Arc::new(Mutex::new(Vec::new()));
        let sink = received.clone();
        let post: Post<Event> = Arc::new(move |ev| sink.lock().unwrap().push(ev));
        let enabled = AtomicBool::new(true);
        let retry = parse_sse_stream(reader, &enabled, &post);
        assert_eq!(retry, Duration::from_millis(2500));
        let got = received.lock().unwrap();
        assert_eq!(
            *got,
            vec![
                Event::Snapshot { json: "{\"a\":1}".into(), reset_baseline: true },
                Event::Playback("{\"b\":2}".into()),
            ]
        );
    }
}
