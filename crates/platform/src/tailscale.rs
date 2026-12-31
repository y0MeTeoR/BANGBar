//! Lightweight HTTP bridge over Tailscale for iPhone notifications, clipboard sync, and file drops (no Wi-Fi / KDE Connect needed).
use crate::Post;
use smooth_core::config::PhoneCfg;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// Incoming notification pushed from iPhone (e.g. via iOS Shortcuts / webhook over Tailscale).
    Notify { app: String, title: String, body: String },
    /// Clipboard text pushed from iPhone.
    Clipboard(String),
    /// File uploaded from iPhone and saved locally.
    File(PathBuf),
}

pub struct Handle {
    stop: Arc<AtomicBool>,
}
impl Handle {
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Detect the local Tailscale IPv4 address (`100.x.y.z`) if `tailscale` CLI is installed and connected.
pub fn detect_ip() -> Option<String> {
    let out = Command::new("tailscale").args(["ip", "-4"]).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let ip = String::from_utf8_lossy(&out.stdout).lines().next()?.trim().to_string();
    (!ip.is_empty() && ip.starts_with("100.")).then_some(ip)
}

/// Generate a random 24-char hex token for authenticating iOS Shortcuts requests.
pub fn generate_token() -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    let mut s = String::with_capacity(24);
    for i in 0..3u64 {
        let mut h = RandomState::new().build_hasher();
        h.write_u64(i);
        h.write_u64(crate::util::now() as u64);
        s.push_str(&format!("{:08x}", (h.finish() & 0xffff_ffff) as u32));
    }
    s
}

/// Start the Tailscale HTTP bridge on a background thread.
pub fn start(cfg: PhoneCfg, post: Post<Event>) -> Option<Handle> {
    if !cfg.enabled {
        return None;
    }
    let bind = if cfg.bind.trim().is_empty() { "0.0.0.0" } else { cfg.bind.trim() };
    let addr = format!("{bind}:{}", cfg.port.max(1024));
    let listener = TcpListener::bind(&addr).ok()?;
    let _ = listener.set_nonblocking(true);
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    crate::util::thread("tailscale-bridge", move || {
        while !flag.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
                    handle_client(stream, &cfg, &post);
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(80));
                }
                Err(_) => break,
            }
        }
    });
    Some(Handle { stop })
}

#[derive(Debug, PartialEq)]
struct Request {
    method: String,
    path: String,
    token: Option<String>,
    filename: Option<String>,
    body: Vec<u8>,
}

fn parse_request(raw: &[u8]) -> Option<Request> {
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = std::str::from_utf8(&raw[..split]).ok()?;
    let mut lines = head.lines();
    let first = lines.next()?;
    let mut parts = first.split_whitespace();
    let method = parts.next()?.to_ascii_uppercase();
    let path = parts.next()?.split('?').next()?.to_string();
    let mut token = None;
    let mut filename = None;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let k = k.trim().to_ascii_lowercase();
            let v = v.trim();
            if k == "x-smooth-token" {
                token = Some(v.to_string());
            } else if k == "authorization" {
                if let Some(b) = v.strip_prefix("Bearer ").or_else(|| v.strip_prefix("bearer ")) {
                    token = Some(b.trim().to_string());
                }
            } else if k == "x-filename" {
                filename = Some(v.to_string());
            }
        }
    }
    Some(Request { method, path, token, filename, body: raw[split + 4..].to_vec() })
}

fn authorized(cfg: &PhoneCfg, req: &Request) -> bool {
    cfg.token.trim().is_empty() || req.token.as_deref() == Some(cfg.token.trim())
}

fn read_http(stream: &mut TcpStream) -> Option<Vec<u8>> {
    let mut buf = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];
    let mut content_len: Option<usize> = None;
    let mut head_end: Option<usize> = None;
    const MAX: usize = 16 * 1024 * 1024;
    loop {
        let n = match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => n,
            Err(_) => break,
        };
        buf.extend_from_slice(&chunk[..n]);
        if buf.len() > MAX {
            return None;
        }
        if head_end.is_none() {
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                head_end = Some(pos + 4);
                if let Ok(h) = std::str::from_utf8(&buf[..pos]) {
                    for line in h.lines() {
                        if let Some((k, v)) = line.split_once(':') {
                            if k.trim().eq_ignore_ascii_case("content-length") {
                                content_len = v.trim().parse().ok();
                            }
                        }
                    }
                }
            }
        }
        if let Some(he) = head_end {
            let need = content_len.unwrap_or(0);
            if buf.len() >= he + need {
                buf.truncate(he + need);
                break;
            }
        }
    }
    (!buf.is_empty()).then_some(buf)
}

fn respond(stream: &mut TcpStream, status: &str, body: &str) {
    let resp = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(resp.as_bytes());
}

fn handle_client(mut stream: TcpStream, cfg: &PhoneCfg, post: &Post<Event>) {
    let Some(raw) = read_http(&mut stream) else {
        return respond(&mut stream, "400 Bad Request", r#"{"ok":false,"error":"bad request"}"#);
    };
    let Some(req) = parse_request(&raw) else {
        return respond(&mut stream, "400 Bad Request", r#"{"ok":false,"error":"malformed http"}"#);
    };
    if !authorized(cfg, &req) {
        return respond(&mut stream, "401 Unauthorized", r#"{"ok":false,"error":"invalid token"}"#);
    }
    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/status") => respond(&mut stream, "200 OK", r#"{"ok":true,"app":"Smooth","bridge":"tailscale"}"#),
        ("POST", "/notify") => {
            let text = String::from_utf8_lossy(&req.body);
            let (app, title, body) = parse_notify_payload(&text);
            if title.is_empty() && body.is_empty() {
                return respond(&mut stream, "400 Bad Request", r#"{"ok":false,"error":"empty notification"}"#);
            }
            post(Event::Notify { app, title, body });
            respond(&mut stream, "200 OK", r#"{"ok":true}"#);
        }
        ("POST", "/clipboard") if cfg.clipboard => {
            let text = String::from_utf8_lossy(&req.body);
            let val = serde_json::from_str::<serde_json::Value>(&text)
                .ok()
                .and_then(|v| v.get("text").and_then(|t| t.as_str()).map(str::to_string))
                .unwrap_or_else(|| text.trim().to_string());
            if !val.is_empty() {
                crate::clipboard::write(0, &crate::clipboard::Clip::Text(val.clone()));
                post(Event::Clipboard(val));
            }
            respond(&mut stream, "200 OK", r#"{"ok":true}"#);
        }
        ("POST", "/file") if cfg.files => {
            let name = sanitize_filename(req.filename.as_deref().unwrap_or("iphone-file.bin"));
            let dir = dirs_downloads().join("Smooth-iPhone");
            let _ = std::fs::create_dir_all(&dir);
            let path = dir.join(name);
            if std::fs::write(&path, &req.body).is_ok() {
                post(Event::File(path));
                respond(&mut stream, "200 OK", r#"{"ok":true}"#);
            } else {
                respond(&mut stream, "500 Internal Server Error", r#"{"ok":false,"error":"write failed"}"#);
            }
        }
        _ => respond(&mut stream, "404 Not Found", r#"{"ok":false,"error":"not found"}"#),
    }
}

fn dirs_downloads() -> PathBuf {
    std::env::var_os("USERPROFILE").map(|u| PathBuf::from(u).join("Downloads")).unwrap_or_else(crate::util::data_dir)
}

fn sanitize_filename(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("file.bin");
    let clean: String = base.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ') { c } else { '_' }).collect();
    if clean.trim().is_empty() || clean.starts_with('.') {
        format!("iphone-{}.bin", crate::util::now())
    } else {
        clean
    }
}

fn parse_notify_payload(raw: &str) -> (String, String, String) {
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(raw) {
        let app = v.get("app").and_then(|x| x.as_str()).unwrap_or("iPhone").trim().to_string();
        let title = v.get("title").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
        let body = v.get("body").or_else(|| v.get("message")).and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
        return (if app.is_empty() { "iPhone".into() } else { app }, title, body);
    }
    ("iPhone".into(), "iPhone".into(), raw.trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_http_request_and_checks_token() {
        let raw = b"POST /notify HTTP/1.1\r\nHost: 100.64.0.1:38421\r\nX-Smooth-Token: secret123\r\n\r\n{\"app\":\"WhatsApp\",\"title\":\"Alice\",\"body\":\"Salut!\"}";
        let req = parse_request(raw).unwrap();
        assert_eq!(req.method, "POST");
        assert_eq!(req.path, "/notify");
        assert_eq!(req.token.as_deref(), Some("secret123"));
        let mut cfg = PhoneCfg::default();
        cfg.token = "secret123".into();
        assert!(authorized(&cfg, &req));
        cfg.token = "other".into();
        assert!(!authorized(&cfg, &req));
        let (app, title, body) = parse_notify_payload(std::str::from_utf8(&req.body).unwrap());
        assert_eq!((app.as_str(), title.as_str(), body.as_str()), ("WhatsApp", "Alice", "Salut!"));
    }

    #[test]
    fn sanitizes_uploaded_filenames() {
        assert_eq!(sanitize_filename("../../evil/photo.jpg"), "photo.jpg");
        assert_eq!(sanitize_filename("note:1?.txt"), "note_1_.txt");
    }
}
