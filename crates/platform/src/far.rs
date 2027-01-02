//! The way to an OpenBot on another computer: `ssh`, which the user has set up already, carries one port of this PC to a socket there.
//! It runs only while somebody wants to know, and Windows ends it together with this program.
use crate::ask::Job;
use crate::util;
use bar_core::office::{self, Far};
use std::io::{BufRead, BufReader, Read};
use std::net::{Ipv4Addr, TcpListener};
use std::os::windows::process::CommandExt;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::channel;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

/// What the user wants to see instead of the agents on this PC. Without this file it is those.
pub fn wanted() -> Option<Far> {
    office::far(&util::read(util::data_dir().join("openbot-far.json"))?)
}

/// Ends when it is dropped.
struct Way {
    process: Child,
    /// What listens there ends as soon as nobody can say anything more.
    _mouth: ChildStdin,
    _job: Job,
    to: Far,
    port: u16,
    key: String,
}
impl Drop for Way {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}
struct Kept {
    way: Option<Way>,
    began: Option<Instant>,
}
static KEPT: Mutex<Kept> = Mutex::new(Kept { way: None, began: None });

/// The port on this PC and the key for what is behind it. Makes the way if there is none, which takes a moment.
pub fn door(to: &Far) -> Option<(u16, String)> {
    /// A computer that is not there is not asked all the time.
    const PAUSE: Duration = Duration::from_secs(30);
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(w) = &mut kept.way {
        if w.to == *to && matches!(w.process.try_wait(), Ok(None)) {
            return Some((w.port, w.key.clone()));
        }
        kept.way = None;
    }
    if kept.began.is_some_and(|t| t.elapsed() < PAUSE) {
        return None;
    }
    kept.began = Some(Instant::now());
    kept.way = start(to);
    kept.way.as_ref().map(|w| (w.port, w.key.clone()))
}
/// It is not needed any more, or does not lead anywhere. Never waits for somebody who is just making it.
pub fn end() {
    if let Ok(mut kept) = KEPT.try_lock() {
        kept.way = None;
    }
}

/// What `ssh` is told. The key comes out of it first and is never written down here; then it stays until nobody listens.
fn args(to: &Far, port: u16) -> Vec<String> {
    let mut v = vec!["-T".to_string()];
    for o in ["BatchMode=yes", "ExitOnForwardFailure=yes", "ConnectTimeout=8", "ServerAliveInterval=15", "ServerAliveCountMax=2", "StreamLocalBindMask=0177"] {
        v.extend(["-o".into(), o.into()]);
    }
    let folder = to.folder.trim_end_matches('/');
    v.extend(["-L".into(), format!("127.0.0.1:{port}:{folder}/barre.sock"), to.host.clone(), format!("cat {folder}/cle && exec cat")]);
    v
}
fn start(to: &Far) -> Option<Way> {
    /// As long as somebody who is there takes at most.
    const PATIENCE: Duration = Duration::from_secs(12);
    // One that is free. If another program is faster, `ssh` gives up, and there is no key for that program.
    let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).ok()?.local_addr().ok()?.port();
    let job = Job::new().ok()?;
    let mut c = Command::new(util::system(r"OpenSSH\ssh.exe"));
    c.args(args(to, port)).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut process = c.creation_flags(CREATE_NO_WINDOW.0).spawn().ok()?;
    let parts = (process.stdin.take(), process.stdout.take());
    let (Some(mouth), Some(out), Ok(())) = (parts.0, parts.1, job.take(&process)) else {
        let _ = process.kill();
        return None;
    };
    let mut way = Way { process, _mouth: mouth, _job: job, to: to.clone(), port, key: String::new() };
    let (tx, rx) = channel();
    util::thread("far", move || {
        let mut line = String::new();
        let _ = BufReader::new(out.take(200)).read_line(&mut line);
        let _ = tx.send(line);
    });
    way.key = rx.recv_timeout(PATIENCE).ok()?.trim().to_string();
    (!way.key.is_empty()).then_some(way)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ssh_gets_one_port_and_one_folder() {
        let to = Far { host: "me@box".into(), folder: "/a/b/".into(), server: "s".into(), tell: vec![] };
        let v = args(&to, 1234);
        assert_eq!(v[v.len() - 3..], ["127.0.0.1:1234:/a/b/barre.sock", "me@box", "cat /a/b/cle && exec cat"]);
        assert!(v.iter().any(|o| o == "BatchMode=yes"), "it never asks for a password");
    }
}
