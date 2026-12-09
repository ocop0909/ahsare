//! Lightweight OS-TCP HTTP/1.1 server for `ahsare-net`.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::NetError;

const MAX_HEADER_BYTES: usize = 64 * 1024;
const MAX_BODY_BYTES: usize = 16 * 1024 * 1024;
const ACCEPT_POLL_INTERVAL: Duration = Duration::from_millis(2);
const STREAM_IO_TIMEOUT: Duration = Duration::from_secs(5);

/// Recorded telemetry entry for a single HTTP request handled by [`AhsareHttpServer`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpLogEntry {
    /// HTTP request method (e.g. `"GET"`, `"POST"`).
    pub method: String,
    /// Request target path (e.g. `"/health"`).
    pub path: String,
    /// HTTP response status code (e.g. `200`).
    pub status: u16,
    /// Request handling latency in microseconds.
    pub latency_us: u64,
}

/// Request handler callback taking `(method, path, body)` and returning
/// `(status_code, content_type, response_body)`.
pub type RouteHandler = Arc<dyn Fn(&str, &str, &str) -> (u16, String, String) + Send + Sync>;

/// Embedded HTTP/1.1 server backed by a real OS [`TcpListener`] and background worker thread.
pub struct AhsareHttpServer {
    local_addr: SocketAddr,
    logs: Arc<Mutex<Vec<HttpLogEntry>>>,
    shutdown: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl AhsareHttpServer {
    /// Binds a TCP listener to `bind_addr` and spawns a background thread to serve HTTP/1.1
    /// requests using `handler`.
    pub fn start(bind_addr: &str, handler: RouteHandler) -> Result<Self, NetError> {
        let listener = TcpListener::bind(bind_addr)?;
        listener.set_nonblocking(true)?;
        let local_addr = listener.local_addr()?;

        let logs = Arc::new(Mutex::new(Vec::new()));
        let shutdown = Arc::new(AtomicBool::new(false));

        let worker_logs = Arc::clone(&logs);
        let worker_shutdown = Arc::clone(&shutdown);

        let worker = thread::Builder::new()
            .name("ahsare-http-server".to_string())
            .spawn(move || {
                accept_loop(listener, handler, worker_logs, worker_shutdown);
            })?;

        Ok(Self {
            local_addr,
            logs,
            shutdown,
            worker: Some(worker),
        })
    }

    /// Returns the local [`SocketAddr`] the server is bound to.
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// Returns the base HTTP URL for this server (`http://<ip>:<port>`).
    pub fn url(&self) -> String {
        format!("http://{}", self.local_addr)
    }

    /// Returns a snapshot of all [`HttpLogEntry`] records captured so far.
    pub fn logs(&self) -> Vec<HttpLogEntry> {
        self.logs
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    /// Signals the background accept loop to stop and joins its thread cleanly.
    ///
    /// This method is idempotent and is also invoked automatically on [`Drop`].
    pub fn shutdown(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for AhsareHttpServer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn accept_loop(
    listener: TcpListener,
    handler: RouteHandler,
    logs: Arc<Mutex<Vec<HttpLogEntry>>>,
    shutdown: Arc<AtomicBool>,
) {
    while !shutdown.load(Ordering::Acquire) {
        match listener.accept() {
            Ok((stream, _)) => {
                let _ = handle_connection(stream, &handler, &logs);
            }
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(ACCEPT_POLL_INTERVAL);
            }
            Err(_) => {
                if shutdown.load(Ordering::Acquire) {
                    break;
                }
                thread::sleep(ACCEPT_POLL_INTERVAL);
            }
        }
    }
}

struct ParsedRequest {
    method: String,
    path: String,
    body: String,
}

fn handle_connection(
    mut stream: TcpStream,
    handler: &RouteHandler,
    logs: &Arc<Mutex<Vec<HttpLogEntry>>>,
) -> std::io::Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(STREAM_IO_TIMEOUT))?;
    stream.set_write_timeout(Some(STREAM_IO_TIMEOUT))?;

    let started = Instant::now();

    let (status, content_type, response_body, method, path) = match read_http_request(&mut stream) {
        Ok(Some(req)) => {
            let (status, content_type, body) = handler(&req.method, &req.path, &req.body);
            (status, content_type, body, req.method, req.path)
        }
        Ok(None) => return Ok(()),
        Err(msg) => (
            400,
            "text/plain; charset=utf-8".to_string(),
            msg,
            "INVALID".to_string(),
            "/".to_string(),
        ),
    };

    let latency_us = started.elapsed().as_micros() as u64;
    if let Ok(mut guard) = logs.lock() {
        guard.push(HttpLogEntry {
            method,
            path,
            status,
            latency_us,
        });
    }

    write_http_response(&mut stream, status, &content_type, &response_body)
}

fn read_http_request(stream: &mut TcpStream) -> Result<Option<ParsedRequest>, String> {
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];

    let (header_end, separator_len) = loop {
        if let Some((pos, sep_len)) = find_header_end(&buf) {
            break (pos, sep_len);
        }
        if buf.len() >= MAX_HEADER_BYTES {
            return Err("HTTP headers exceed maximum allowed size".to_string());
        }
        match stream.read(&mut chunk) {
            Ok(0) => {
                if buf.is_empty() {
                    return Ok(None);
                }
                return Err("incomplete HTTP request headers".to_string());
            }
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(err) => return Err(format!("failed reading HTTP request: {err}")),
        }
    };

    let header_bytes = &buf[..header_end];
    let header_str = std::str::from_utf8(header_bytes)
        .map_err(|_| "HTTP headers contain invalid UTF-8".to_string())?;

    let mut lines = header_str.split("\r\n").flat_map(|l| l.split('\n'));
    let request_line = lines
        .next()
        .ok_or_else(|| "missing HTTP request line".to_string())?
        .trim();

    let mut parts = request_line.split_whitespace();
    let method = parts
        .next()
        .ok_or_else(|| "missing HTTP method".to_string())?
        .to_string();
    let path = parts
        .next()
        .ok_or_else(|| "missing HTTP path".to_string())?
        .to_string();
    let version = parts
        .next()
        .ok_or_else(|| "missing HTTP version".to_string())?;
    if !version.starts_with("HTTP/1.") {
        return Err(format!("unsupported HTTP version: {version}"));
    }

    let mut content_length: usize = 0;
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            if name.trim().eq_ignore_ascii_case("content-length") {
                content_length = value
                    .trim()
                    .parse::<usize>()
                    .map_err(|_| "invalid Content-Length header".to_string())?;
            }
        }
    }

    if content_length > MAX_BODY_BYTES {
        return Err("HTTP body exceeds maximum allowed size".to_string());
    }

    let body_start = header_end + separator_len;
    let mut body_bytes = Vec::with_capacity(content_length);
    if buf.len() > body_start {
        let already = &buf[body_start..];
        let take = already.len().min(content_length);
        body_bytes.extend_from_slice(&already[..take]);
    }

    while body_bytes.len() < content_length {
        let remaining = content_length - body_bytes.len();
        let to_read = remaining.min(chunk.len());
        match stream.read(&mut chunk[..to_read]) {
            Ok(0) => return Err("unexpected EOF while reading HTTP body".to_string()),
            Ok(n) => body_bytes.extend_from_slice(&chunk[..n]),
            Err(err) => return Err(format!("failed reading HTTP body: {err}")),
        }
    }

    let body = String::from_utf8_lossy(&body_bytes).into_owned();
    Ok(Some(ParsedRequest { method, path, body }))
}

fn find_header_end(buf: &[u8]) -> Option<(usize, usize)> {
    if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
        return Some((pos, 4));
    }
    buf.windows(2).position(|w| w == b"\n\n").map(|pos| (pos, 2))
}

fn write_http_response(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &str,
) -> std::io::Result<()> {
    let reason = reason_phrase(status);
    let headers = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(headers.as_bytes())?;
    stream.write_all(body.as_bytes())?;
    stream.flush()
}

fn reason_phrase(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        202 => "Accepted",
        204 => "No Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        413 => "Payload Too Large",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "OK",
    }
}
