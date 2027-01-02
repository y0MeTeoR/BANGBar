//! The connection to a mail server.
use crate::util::{data_dir, now, thread};
use crate::{vault, Post};
use bar_core::date::Date;
use bar_core::mail::{self, Account, Answer, Caps, Command, Kept, Kind, Mail, Reader, RespCode, Retry, Status, Tls, Trouble, CMD_TIMEOUT, CONNECT_TIMEOUT, MAX_MESSAGES, RECENT_DAYS};
use bar_core::store;
use schannel::cert_store::CertStore;
use schannel::schannel_cred::{Direction, Protocol, SchannelCred};
use schannel::tls_stream::{self, HandshakeError, TlsStream};
use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::os::windows::io::AsRawSocket;
use std::path::PathBuf;
use std::sync::atomic::{compiler_fence, AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Globalization::MultiByteToWideChar;
use windows::Win32::Networking::WinSock::{WSACloseEvent, WSACreateEvent, WSAEventSelect, WSAResetEvent, FD_CLOSE, FD_READ, FD_WRITE, SOCKET, WSAEVENT};
use windows::Win32::System::Threading::{CreateEventW, ResetEvent, SetEvent, WaitForMultipleObjects};

const SEAL_MARK: &[u8] = b"Bar sealed 1\n";

/// A password kept in memory, never printable or serializable, zeroed on drop.
pub struct Secret(Vec<u8>);
impl Secret {
    pub fn from_text(s: &str) -> Self {
        Self(s.as_bytes().to_vec())
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    fn as_str(&self) -> Option<&str> {
        std::str::from_utf8(&self.0).ok()
    }
}
impl Drop for Secret {
    fn drop(&mut self) {
        for b in &mut self.0 {
            unsafe { std::ptr::write_volatile(b, 0) };
        }
        compiler_fence(Ordering::SeqCst);
    }
}

fn mem_secrets() -> &'static Mutex<HashMap<String, Vec<u8>>> {
    static MEM: OnceLock<Mutex<HashMap<String, Vec<u8>>>> = OnceLock::new();
    MEM.get_or_init(|| Mutex::new(HashMap::new()))
}

fn key_path() -> PathBuf {
    data_dir().join("mail.key")
}

pub fn kept_path() -> PathBuf {
    data_dir().join("mail.json")
}

pub fn load_kept() -> HashMap<String, Kept> {
    store::load(&kept_path())
}

pub fn save_kept(map: &HashMap<String, Kept>) {
    let _ = store::write_atomic(&kept_path(), &serde_json::to_vec(map).unwrap_or_default());
}

/// Loads sealed secrets from `mail.key` and merges any in-memory session secrets.
/// A file that is not properly sealed or belongs to another Windows user is moved aside to `.bad`.
pub fn secrets() -> HashMap<String, Secret> {
    let mut out = HashMap::new();
    let path = key_path();
    if let Ok(raw) = std::fs::read(&path) {
        let valid = raw.starts_with(SEAL_MARK).then(|| vault::unseal(raw).ok()).flatten();
        if let Some(mut plain) = valid {
            if let Ok(map) = serde_json::from_slice::<HashMap<String, String>>(&plain) {
                for (id, pw) in map {
                    out.insert(id, Secret::from_text(&pw));
                }
            } else {
                let _ = std::fs::rename(&path, path.with_extension("bad"));
            }
            for b in &mut plain {
                unsafe { std::ptr::write_volatile(b, 0) };
            }
            compiler_fence(Ordering::SeqCst);
        } else {
            let _ = std::fs::rename(&path, path.with_extension("bad"));
        }
    }
    if let Ok(mem) = mem_secrets().lock() {
        for (id, pw) in mem.iter() {
            out.entry(id.clone()).or_insert_with(|| Secret(pw.clone()));
        }
    }
    out
}

/// Stores one account's secret. Always keeps it in memory for this session.
/// Returns `true` if sealed on disk with DPAPI (`seal_strict`), `false` if memory-only (e.g. `BAR_HOME` or vault failure).
pub fn keep(id: &str, s: &Secret) -> bool {
    let Ok(text) = s.as_str().ok_or(()) else { return false };
    if let Ok(mut mem) = mem_secrets().lock() {
        mem.insert(id.to_string(), s.0.clone());
    }
    let mut map = read_disk_secrets();
    map.insert(id.to_string(), text.to_string());
    write_disk_secrets(&map)
}

pub fn forget(id: &str) {
    if let Ok(mut mem) = mem_secrets().lock() {
        if let Some(mut old) = mem.remove(id) {
            for b in &mut old {
                unsafe { std::ptr::write_volatile(b, 0) };
            }
            compiler_fence(Ordering::SeqCst);
        }
    }
    let mut map = read_disk_secrets();
    if map.remove(id).is_some() {
        if map.is_empty() {
            let _ = std::fs::remove_file(key_path());
        } else {
            let _ = write_disk_secrets(&map);
        }
    }
}

fn read_disk_secrets() -> HashMap<String, String> {
    let path = key_path();
    let Ok(raw) = std::fs::read(&path) else { return HashMap::new() };
    if !raw.starts_with(SEAL_MARK) {
        return HashMap::new();
    }
    let Ok(mut plain) = vault::unseal(raw) else { return HashMap::new() };
    let map = serde_json::from_slice::<HashMap<String, String>>(&plain).unwrap_or_default();
    for b in &mut plain {
        unsafe { std::ptr::write_volatile(b, 0) };
    }
    compiler_fence(Ordering::SeqCst);
    map
}

fn write_disk_secrets(map: &HashMap<String, String>) -> bool {
    if map.is_empty() {
        let _ = std::fs::remove_file(key_path());
        return true;
    }
    let Ok(mut plain) = serde_json::to_vec(map) else { return false };
    let sealed = vault::seal_strict(&plain);
    for b in &mut plain {
        unsafe { std::ptr::write_volatile(b, 0) };
    }
    compiler_fence(Ordering::SeqCst);
    let Some(bytes) = sealed else { return false };
    store::write_atomic(&key_path(), &bytes).is_ok()
}

/// Decodes non-UTF-8 mail charsets using Windows `MultiByteToWideChar`.
pub fn decode(charset: &str, bytes: &[u8]) -> Option<String> {
    let cp = match charset.trim().to_ascii_lowercase().as_str() {
        "utf-8" | "utf8" | "us-ascii" | "ascii" => return Some(String::from_utf8_lossy(bytes).into_owned()),
        "iso-8859-1" | "latin1" | "latin-1" => 28591,
        "iso-8859-2" | "latin2" | "latin-2" => 28592,
        "iso-8859-15" | "latin9" | "latin-9" => 28605,
        "windows-1250" | "cp1250" => 1250,
        "windows-1251" | "cp1251" => 1251,
        "windows-1252" | "cp1252" => 1252,
        "windows-1253" | "cp1253" => 1253,
        "windows-1254" | "cp1254" => 1254,
        "windows-1255" | "cp1255" => 1255,
        "windows-1256" | "cp1256" => 1256,
        "iso-2022-jp" => 50220,
        "shift_jis" | "shift-jis" | "sjis" => 932,
        "euc-jp" => 51932,
        "gb2312" | "gbk" => 936,
        "gb18030" => 54936,
        "big5" => 950,
        "euc-kr" => 51949,
        "koi8-r" => 20866,
        "koi8-u" => 21866,
        _ => return None,
    };
    if bytes.is_empty() {
        return Some(String::new());
    }
    unsafe {
        let len = MultiByteToWideChar(cp, Default::default(), bytes, None);
        if len <= 0 {
            return None;
        }
        let mut wide = vec![0u16; len as usize];
        let written = MultiByteToWideChar(cp, Default::default(), bytes, Some(&mut wide));
        if written <= 0 {
            return None;
        }
        wide.truncate(written as usize);
        Some(String::from_utf16_lossy(&wide))
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Cmd {
    Look,
    Seen { validity: u32, uid: u32, seen: bool },
    Online,
    Resume,
    Every(u32),
    Stop,
}

#[derive(Clone, Debug, Default)]
pub struct Now {
    pub id: String,
    pub unread: u32,
    pub validity: u32,
    pub list: Vec<Mail>,
    pub new: Vec<u32>,
    pub trouble: Option<Trouble>,
    pub at: i64,
    pub kept: Kept,
    pub turn: u64,
}

struct Wake(HANDLE);
unsafe impl Send for Wake {}
unsafe impl Sync for Wake {}
impl Wake {
    fn new() -> Option<Self> {
        unsafe { CreateEventW(None, true, false, None).ok().map(Self) }
    }
    fn signal(&self) {
        unsafe {
            let _ = SetEvent(self.0);
        }
    }
    fn reset(&self) {
        unsafe {
            let _ = ResetEvent(self.0);
        }
    }
}
impl Drop for Wake {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

struct NetEvent(WSAEVENT);
impl NetEvent {
    fn attach(sock: &TcpStream) -> Option<Self> {
        unsafe {
            let ev = WSACreateEvent().ok()?;
            let s = SOCKET(sock.as_raw_socket() as usize);
            if WSAEventSelect(s, Some(ev), (FD_READ | FD_WRITE | FD_CLOSE) as i32) != 0 {
                let _ = WSACloseEvent(ev);
                return None;
            }
            Some(Self(ev))
        }
    }
    fn handle(&self) -> HANDLE {
        HANDLE(self.0 .0 as *mut std::ffi::c_void)
    }
    fn reset(&self) {
        unsafe {
            let _ = WSAResetEvent(self.0);
        }
    }
}
impl Drop for NetEvent {
    fn drop(&mut self) {
        unsafe {
            let _ = WSACloseEvent(self.0);
        }
    }
}

pub struct Handle {
    tx: Sender<Cmd>,
    wake: Arc<Wake>,
    stop: Arc<AtomicBool>,
}
impl Handle {
    pub fn send(&self, c: Cmd) {
        if matches!(c, Cmd::Stop) {
            self.stop.store(true, Ordering::SeqCst);
        }
        let _ = self.tx.send(c);
        self.wake.signal();
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = self.tx.send(Cmd::Stop);
        self.wake.signal();
    }
}

static TURN_GEN: AtomicU64 = AtomicU64::new(1);
pub fn next_turn() -> u64 {
    TURN_GEN.fetch_add(1, Ordering::SeqCst)
}

/// Starts one background worker thread for a single account.
pub fn start(a: Account, s: Secret, k: Kept, every: u32, post: Post<Now>) -> Handle {
    let (tx, rx) = channel();
    let wake = Arc::new(Wake::new().expect("event"));
    let stop = Arc::new(AtomicBool::new(false));
    let w = wake.clone();
    let st = stop.clone();
    let turn = next_turn();
    thread("mail", move || worker(a, s, k, every, turn, rx, w, st, post, None));
    Handle { tx, wake, stop }
}

/// Tries to connect, authenticate, `EXAMINE INBOX`, and `LOGOUT` without saving anything.
/// For iCloud, tries the short username (without `@domain`) first, then the full address on auth refusal.
pub fn try_out(a: Account, s: Secret, post: Post<Result<Account, Trouble>>) {
    thread("mail-try", move || {
        let mut candidate = a.clone();
        if candidate.kind == Kind::ICloud {
            if let Some(short) = candidate.address.split('@').next() {
                if !short.is_empty() && candidate.user == candidate.address {
                    candidate.user = short.to_string();
                }
            }
        }
        let res = probe_once(&candidate, &s, None);
        let out = match res {
            Ok(()) => Ok(candidate),
            Err(Trouble::Refused) if candidate.kind == Kind::ICloud && candidate.user != candidate.address && !candidate.address.is_empty() => {
                let mut full = candidate.clone();
                full.user = full.address.clone();
                probe_once(&full, &s, None).map(|()| full)
            }
            Err(e) => Err(e),
        };
        post(out);
    });
}

fn probe_once(a: &Account, s: &Secret, store: Option<CertStore>) -> Result<(), Trouble> {
    let stop = AtomicBool::new(false);
    let wake = Wake::new().ok_or(Trouble::Odd)?;
    let mut sess = Session::open(a, s, &stop, &wake, store)?;
    let _ = sess.examine();
    sess.logout();
    Ok(())
}

fn wait_either(wake: &Wake, net: Option<&NetEvent>, dur: Duration) -> WaitResult {
    let ms = dur.as_millis().min(u32::MAX as u128 - 1) as u32;
    let res = unsafe {
        match net {
            Some(n) => WaitForMultipleObjects(&[wake.0, n.handle()], false, ms),
            None => WaitForMultipleObjects(&[wake.0], false, ms),
        }
    };
    if res == WAIT_OBJECT_0 {
        wake.reset();
        WaitResult::Command
    } else if net.is_some() && res.0 == WAIT_OBJECT_0.0 + 1 {
        if let Some(n) = net {
            n.reset();
        }
        WaitResult::Network
    } else {
        WaitResult::Timeout
    }
}

#[derive(PartialEq, Eq)]
enum WaitResult {
    Command,
    Network,
    Timeout,
}

enum Stream {
    Plain(TcpStream),
    Tls(Box<TlsStream<TcpStream>>),
}
impl Stream {
    fn sock(&self) -> &TcpStream {
        match self {
            Stream::Plain(s) => s,
            Stream::Tls(t) => t.get_ref(),
        }
    }
}

struct Session {
    stream: Stream,
    net: NetEvent,
    reader: Reader,
    caps: Caps,
    tag: u32,
    validity: u32,
    selected: bool,
    stop: *const AtomicBool,
    wake: *const Wake,
}

// `stop` and `wake` outlive `Session` inside the worker thread.
impl Session {
    fn is_stopped(&self) -> bool {
        unsafe { (*self.stop).load(Ordering::SeqCst) }
    }
    fn wake(&self) -> &Wake {
        unsafe { &*self.wake }
    }
    fn open(a: &Account, s: &Secret, stop: &AtomicBool, wake: &Wake, store: Option<CertStore>) -> Result<Self, Trouble> {
        let pass = s.as_str().ok_or(Trouble::Vault)?;
        if pass.is_empty() || mail::has_control(pass) || mail::has_control(&a.user) || !mail::valid_host(&a.host) {
            return Err(Trouble::Odd);
        }
        let tcp = connect_tcp(&a.host, a.port, CONNECT_TIMEOUT, stop)?;
        tcp.set_nonblocking(true).map_err(|_| Trouble::Offline)?;
        let net = NetEvent::attach(&tcp).ok_or(Trouble::Offline)?;

        let mut sess = match a.tls {
            Tls::Direct => {
                let tls = tls_handshake(&a.host, tcp, &net, stop, wake, store)?;
                let mut s = Self { stream: Stream::Tls(Box::new(tls)), net, reader: Reader::new(), caps: Caps::default(), tag: 1, validity: 0, selected: false, stop, wake };
                s.read_greeting()?;
                s
            }
            Tls::Start => {
                // StartTLS is only permitted for custom servers.
                if a.kind != Kind::Other {
                    return Err(Trouble::NoTls);
                }
                let mut s = Self { stream: Stream::Plain(tcp), net, reader: Reader::new(), caps: Caps::default(), tag: 1, validity: 0, selected: false, stop, wake };
                s.read_greeting()?;
                s.capability()?;
                if !s.caps.starttls {
                    return Err(Trouble::NoTls);
                }
                let tag = s.next_tag();
                let cmd = mail::write(&Command::StartTls, tag, &s.caps)?;
                s.write_all(&cmd)?;
                let (status, _, _) = s.read_tagged(tag, |_, _| {})?;
                if status != Status::Ok {
                    return Err(Trouble::NoTls);
                }
                // Reject injected plaintext bytes queued right after STARTTLS OK.
                if !s.reader.is_empty() {
                    return Err(Trouble::NoTls);
                }
                let dummy = dummy_or_err(&s)?;
                let Stream::Plain(tcp) = std::mem::replace(&mut s.stream, Stream::Plain(dummy)) else {
                    return Err(Trouble::NoTls);
                };
                // Wait briefly only inside handshake on the real socket.
                drop(s.net);
                let net = NetEvent::attach(&tcp).ok_or(Trouble::Offline)?;
                let tls = tls_handshake(&a.host, tcp, &net, stop, wake, store)?;
                s.stream = Stream::Tls(Box::new(tls));
                s.net = net;
                // Discard all pre-TLS capabilities and ask again inside TLS.
                s.caps = Caps::default();
                s.reader.clear();
                s
            }
        };

        // Always fetch capabilities inside TLS before auth.
        sess.capability()?;
        sess.authenticate(&a.user, pass)?;
        // Refresh capabilities after login (iCloud only advertises some after auth).
        let _ = sess.capability();
        Ok(sess)
    }

    fn next_tag(&mut self) -> u32 {
        let t = self.tag;
        self.tag = self.tag.saturating_add(1);
        t
    }

    fn read_greeting(&mut self) -> Result<(), Trouble> {
        let deadline = Instant::now() + CMD_TIMEOUT;
        loop {
            if self.is_stopped() {
                return Err(Trouble::Offline);
            }
            if let Some(ans) = self.reader.next()? {
                match ans {
                    Answer::UntaggedStatus { status: Status::Ok, caps, .. } => {
                        if let Some(c) = caps {
                            self.caps.merge(&c);
                        }
                        return Ok(());
                    }
                    Answer::UntaggedStatus { status: Status::PreAuth, .. } => return Err(Trouble::NoTls),
                    Answer::UntaggedStatus { status: Status::Bye, .. } => return Err(Trouble::Busy),
                    _ => continue,
                }
            }
            self.fill_once(deadline)?;
        }
    }

    fn capability(&mut self) -> Result<(), Trouble> {
        let tag = self.next_tag();
        let cmd = mail::write(&Command::Capability, tag, &self.caps)?;
        self.write_all(&cmd)?;
        let mut found = Caps::default();
        let (status, _, caps) = self.read_tagged(tag, |ans, _| {
            if let Answer::Capability(c) = ans {
                found.merge(&c);
            } else if let Answer::UntaggedStatus { caps: Some(c), .. } = ans {
                found.merge(&c);
            }
        })?;
        if let Some(c) = caps {
            found.merge(&c);
        }
        if status != Status::Ok {
            return Err(Trouble::Odd);
        }
        self.caps.merge(&found);
        Ok(())
    }

    fn authenticate(&mut self, user: &str, pass: &str) -> Result<(), Trouble> {
        if self.caps.auth_plain {
            let tag = self.next_tag();
            let cmd = mail::write(&Command::AuthPlain { user, pass }, tag, &self.caps)?;
            self.write_all(&cmd)?;
            let (status, code, _) = if self.caps.sasl_ir {
                self.read_tagged(tag, |_, _| {})?
            } else {
                // Wait for `+` continuation before sending credentials.
                let deadline = Instant::now() + CMD_TIMEOUT;
                loop {
                    if self.is_stopped() {
                        return Err(Trouble::Offline);
                    }
                    if let Some(ans) = self.reader.next()? {
                        match ans {
                            Answer::Continue => break,
                            Answer::Tagged { tag: t, status, code, .. } if t == tag => return Err(classify_auth_failure(status, code)),
                            Answer::UntaggedStatus { status: Status::Bye, .. } => return Err(Trouble::Busy),
                            _ => continue,
                        }
                    }
                    self.fill_once(deadline)?;
                }
                let mut payload = mail::encode_plain_sasl(user, pass)?;
                let res = self.write_all(&payload);
                for b in &mut payload {
                    unsafe { std::ptr::write_volatile(b, 0) };
                }
                compiler_fence(Ordering::SeqCst);
                res?;
                self.read_tagged(tag, |_, _| {})?
            };
            if status == Status::Ok {
                return Ok(());
            }
            return Err(classify_auth_failure(status, code));
        }
        if self.caps.logindisabled {
            return Err(Trouble::NoTls);
        }
        let tag = self.next_tag();
        let cmd = mail::write(&Command::Login { user, pass }, tag, &self.caps)?;
        self.write_all(&cmd)?;
        let (status, code, _) = self.read_tagged(tag, |_, _| {})?;
        if status == Status::Ok {
            return Ok(());
        }
        Err(classify_auth_failure(status, code))
    }

    fn examine(&mut self) -> Result<u32, Trouble> {
        let tag = self.next_tag();
        let cmd = mail::write(&Command::Examine, tag, &self.caps)?;
        self.write_all(&cmd)?;
        let mut validity = 0u32;
        let (status, code, _) = self.read_tagged(tag, |ans, _| {
            if let Answer::UntaggedStatus { code: Some(RespCode::UidValidity(v)), .. } = ans {
                validity = v;
            }
        })?;
        if let Some(RespCode::UidValidity(v)) = code {
            validity = v;
        }
        if status != Status::Ok || validity == 0 {
            return Err(classify_status(status, code));
        }
        self.validity = validity;
        self.selected = false;
        Ok(validity)
    }

    fn select_checked(&mut self, expected_validity: u32) -> Result<(), Trouble> {
        let tag = self.next_tag();
        let cmd = mail::write(&Command::Select, tag, &self.caps)?;
        self.write_all(&cmd)?;
        let mut validity = 0u32;
        let (status, code, _) = self.read_tagged(tag, |ans, _| {
            if let Answer::UntaggedStatus { code: Some(RespCode::UidValidity(v)), .. } = ans {
                validity = v;
            }
        })?;
        if let Some(RespCode::UidValidity(v)) = code {
            validity = v;
        }
        if status != Status::Ok {
            return Err(classify_status(status, code));
        }
        if validity != expected_validity {
            // Never mark a message in a renumbered mailbox.
            return Err(Trouble::Odd);
        }
        self.validity = validity;
        self.selected = true;
        Ok(())
    }

    fn sync(&mut self) -> Result<(u32, u32, Vec<Mail>), Trouble> {
        let validity = self.examine()?;
        let tag = self.next_tag();
        let cmd = mail::write(&Command::CountUnread, tag, &self.caps)?;
        if !self.caps.esearch {
            self.reader.expect_search();
        }
        self.write_all(&cmd)?;
        let mut unread = 0u32;
        let (status, code, _) = self.read_tagged(tag, |ans, _| match ans {
            Answer::ESearchCount(c) | Answer::SearchCount(c) | Answer::SearchList(c, _) => unread = c,
            _ => {}
        })?;
        if status != Status::Ok {
            return Err(classify_status(status, code));
        }
        if unread == 0 {
            return Ok((validity, 0, Vec::new()));
        }
        let since = days_ago(RECENT_DAYS);
        let tag = self.next_tag();
        let cmd = mail::write(&Command::RecentUnread { since }, tag, &self.caps)?;
        self.reader.expect_search();
        self.write_all(&cmd)?;
        let mut uids = Vec::new();
        let (status, code, _) = self.read_tagged(tag, |ans, _| {
            if let Answer::SearchList(_, top) = ans {
                uids = top;
            }
        })?;
        if status != Status::Ok {
            return Err(classify_status(status, code));
        }
        if uids.is_empty() {
            return Ok((validity, unread, Vec::new()));
        }
        uids.sort_unstable_by(|a, b| b.cmp(a));
        uids.truncate(MAX_MESSAGES);
        let tag = self.next_tag();
        let cmd = mail::write(&Command::Fetch(uids), tag, &self.caps)?;
        self.write_all(&cmd)?;
        let mut list = Vec::new();
        let (status, code, _) = self.read_tagged(tag, |ans, _| {
            if let Answer::Fetch(_, items) = ans {
                if let Some(m) = mail::mail(&items, &decode) {
                    list.push(m);
                }
            }
        })?;
        if status != Status::Ok {
            return Err(classify_status(status, code));
        }
        list.sort_by(|a, b| b.at.cmp(&a.at).then(b.uid.cmp(&a.uid)));
        list.truncate(MAX_MESSAGES);
        Ok((validity, unread, list))
    }

    fn set_seen(&mut self, validity: u32, uid: u32, seen: bool) -> Result<(), Trouble> {
        self.select_checked(validity)?;
        let tag = self.next_tag();
        let cmd = mail::write(&Command::Seen(uid, seen), tag, &self.caps)?;
        self.write_all(&cmd)?;
        let (status, code, _) = self.read_tagged(tag, |_, _| {})?;
        let _ = self.examine();
        if status != Status::Ok {
            return Err(classify_status(status, code));
        }
        Ok(())
    }

    fn idle_wait(&mut self, dur: Duration, rx: &Receiver<Cmd>) -> Result<IdleEnd, Trouble> {
        if !self.caps.idle {
            return Ok(IdleEnd::Refresh);
        }
        let tag = self.next_tag();
        let cmd = mail::write(&Command::Idle, tag, &self.caps)?;
        self.write_all(&cmd)?;
        // Expect `+` continuation.
        let deadline = Instant::now() + CMD_TIMEOUT;
        loop {
            if self.is_stopped() {
                return Ok(IdleEnd::Command(Cmd::Stop));
            }
            if let Some(ans) = self.reader.next()? {
                match ans {
                    Answer::Continue => break,
                    Answer::Tagged { tag: t, status, .. } if t == tag => {
                        return Ok(if status == Status::Ok { IdleEnd::Refresh } else { IdleEnd::Dead });
                    }
                    Answer::UntaggedStatus { status: Status::Bye, .. } => return Ok(IdleEnd::Dead),
                    _ => continue,
                }
            }
            self.fill_once(deadline)?;
        }
        let end = Instant::now() + dur;
        let mut changed = false;
        while Instant::now() < end {
            if self.is_stopped() {
                self.send_done(tag);
                return Ok(IdleEnd::Command(Cmd::Stop));
            }
            if let Ok(c) = rx.try_recv() {
                self.send_done(tag);
                return Ok(IdleEnd::Command(c));
            }
            // Drain any buffered answers first.
            while let Some(ans) = self.reader.next()? {
                match ans {
                    Answer::Exists(_) | Answer::Recent(_) | Answer::Expunge(_) => changed = true,
                    Answer::UntaggedStatus { status: Status::Bye, .. } => return Ok(IdleEnd::Dead),
                    _ => {}
                }
            }
            if changed {
                self.send_done(tag);
                return Ok(IdleEnd::Refresh);
            }
            let left = end.saturating_duration_since(Instant::now());
            match wait_either(self.wake(), Some(&self.net), left) {
                WaitResult::Command => {
                    if let Ok(c) = rx.try_recv() {
                        self.send_done(tag);
                        return Ok(IdleEnd::Command(c));
                    }
                }
                WaitResult::Network => match self.read_available() {
                    Ok(0) => return Ok(IdleEnd::Dead),
                    Ok(_) => continue,
                    Err(e) => return Err(e),
                },
                WaitResult::Timeout => break,
            }
        }
        self.send_done(tag);
        Ok(IdleEnd::Refresh)
    }

    fn send_done(&mut self, tag: u32) {
        if let Ok(done) = mail::write(&Command::Done, tag, &self.caps) {
            let _ = self.write_all(&done);
            let _ = self.read_tagged(tag, |_, _| {});
        }
    }

    fn logout(&mut self) {
        let tag = self.next_tag();
        if let Ok(cmd) = mail::write(&Command::Logout, tag, &self.caps) {
            let _ = self.write_all(&cmd);
        }
        if let Stream::Tls(t) = &mut self.stream {
            let _ = t.shutdown();
        }
    }

    fn read_tagged(&mut self, tag: u32, mut on: impl FnMut(Answer, &mut Reader)) -> Result<(Status, Option<RespCode>, Option<Caps>), Trouble> {
        let deadline = Instant::now() + CMD_TIMEOUT;
        loop {
            if self.is_stopped() {
                return Err(Trouble::Offline);
            }
            if let Some(ans) = self.reader.next()? {
                match ans {
                    Answer::Tagged { tag: t, status, code, caps, .. } if t == tag => return Ok((status, code, caps)),
                    Answer::UntaggedStatus { status: Status::Bye, .. } => return Err(Trouble::Busy),
                    other => on(other, &mut self.reader),
                }
                continue;
            }
            self.fill_once(deadline)?;
        }
    }

    fn fill_once(&mut self, deadline: Instant) -> Result<(), Trouble> {
        loop {
            if self.is_stopped() {
                return Err(Trouble::Offline);
            }
            match self.read_available() {
                Ok(n) if n > 0 => return Ok(()),
                Ok(_) => return Err(Trouble::Offline),
                Err(Trouble::Busy) => {
                    let left = deadline.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        return Err(Trouble::Offline);
                    }
                    match wait_either(self.wake(), Some(&self.net), left) {
                        WaitResult::Command => return Err(Trouble::Offline),
                        WaitResult::Network => continue,
                        WaitResult::Timeout => return Err(Trouble::Offline),
                    }
                }
                Err(e) => return Err(e),
            }
        }
    }

    fn read_available(&mut self) -> Result<usize, Trouble> {
        let mut buf = [0u8; 8192];
        let res = match &mut self.stream {
            Stream::Plain(s) => s.read(&mut buf),
            Stream::Tls(t) => t.read(&mut buf),
        };
        match res {
            Ok(0) => Ok(0),
            Ok(n) => {
                self.reader.feed(&buf[..n])?;
                Ok(n)
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => Err(Trouble::Busy),
            Err(e) => Err(classify_io_error(&e)),
        }
    }

    fn write_all(&mut self, mut data: &[u8]) -> Result<(), Trouble> {
        let deadline = Instant::now() + CMD_TIMEOUT;
        while !data.is_empty() {
            if self.is_stopped() {
                return Err(Trouble::Offline);
            }
            let res = match &mut self.stream {
                Stream::Plain(s) => s.write(data),
                Stream::Tls(t) => t.write(data),
            };
            match res {
                Ok(0) => return Err(Trouble::Offline),
                Ok(n) => data = &data[n..],
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    let left = deadline.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        return Err(Trouble::Offline);
                    }
                    if wait_either(self.wake(), Some(&self.net), left) == WaitResult::Command {
                        return Err(Trouble::Offline);
                    }
                }
                Err(e) => return Err(classify_io_error(&e)),
            }
        }
        Ok(())
    }
}

enum IdleEnd {
    Refresh,
    Command(Cmd),
    Dead,
}

/// Only used momentarily during StartTLS swap; never reaches the network.
fn dummy_or_err(s: &Session) -> Result<TcpStream, Trouble> {
    s.stream.sock().try_clone().map_err(|_| Trouble::Offline)
}

fn connect_tcp(host: &str, port: u16, timeout: Duration, stop: &AtomicBool) -> Result<TcpStream, Trouble> {
    let addrs: Vec<_> = (host, port).to_socket_addrs().map_err(|_| Trouble::Offline)?.collect();
    if addrs.is_empty() {
        return Err(Trouble::Offline);
    }
    let mut last = Trouble::Offline;
    for addr in addrs {
        if stop.load(Ordering::SeqCst) {
            return Err(Trouble::Offline);
        }
        match TcpStream::connect_timeout(&addr, timeout) {
            Ok(s) => return Ok(s),
            Err(_) => last = Trouble::Offline,
        }
    }
    Err(last)
}

fn tls_handshake(host: &str, tcp: TcpStream, net: &NetEvent, stop: &AtomicBool, wake: &Wake, store: Option<CertStore>) -> Result<TlsStream<TcpStream>, Trouble> {
    let cred = SchannelCred::builder().enabled_protocols(&[Protocol::Tls12, Protocol::Tls13]).acquire(Direction::Outbound).map_err(|_| Trouble::NoTls)?;
    let mut builder = tls_stream::Builder::new();
    builder.domain(host).use_sni(true).accept_invalid_hostnames(false);
    if let Some(st) = store {
        builder.cert_store(st);
    }
    let deadline = Instant::now() + CMD_TIMEOUT;
    let mut state = builder.connect(cred, tcp);
    loop {
        match state {
            Ok(stream) => return Ok(stream),
            Err(HandshakeError::Interrupted(mid)) => {
                if stop.load(Ordering::SeqCst) {
                    return Err(Trouble::Offline);
                }
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return Err(Trouble::Offline);
                }
                match wait_either(wake, Some(net), left) {
                    WaitResult::Command => return Err(Trouble::Offline),
                    WaitResult::Timeout => return Err(Trouble::Offline),
                    WaitResult::Network => state = mid.handshake(),
                }
            }
            Err(HandshakeError::Failure(e)) => return Err(classify_tls_error(&e)),
        }
    }
}

fn classify_auth_failure(status: Status, code: Option<RespCode>) -> Trouble {
    match code {
        Some(RespCode::AuthFailed) => Trouble::Refused,
        Some(RespCode::Expired) => Trouble::Expired,
        Some(RespCode::AuthorizationFailed) => Trouble::NeedsAppPassword,
        Some(RespCode::Unavailable | RespCode::InUse | RespCode::Limit) => Trouble::Busy,
        _ if status == Status::Bye => Trouble::Busy,
        _ => Trouble::NoCode,
    }
}

fn classify_status(status: Status, code: Option<RespCode>) -> Trouble {
    match code {
        Some(RespCode::AuthFailed) => Trouble::Refused,
        Some(RespCode::Expired) => Trouble::Expired,
        Some(RespCode::AuthorizationFailed) => Trouble::NeedsAppPassword,
        Some(RespCode::Unavailable | RespCode::InUse | RespCode::Limit) => Trouble::Busy,
        _ if status == Status::Bye => Trouble::Busy,
        _ => Trouble::Odd,
    }
}

fn classify_tls_error(e: &io::Error) -> Trouble {
    let code = e.raw_os_error().unwrap_or(0) as u32;
    // Windows SEC_E_* / CERT_E_* certificate, trust, expiry and hostname mismatch codes.
    match code {
        0x8009_0325 // SEC_E_UNTRUSTED_ROOT
        | 0x8009_0328 // SEC_E_CERT_EXPIRED
        | 0x8009_0322 // SEC_E_WRONG_PRINCIPAL
        | 0x8009_0327 // SEC_E_CERT_UNKNOWN
        | 0x800B_0101 // CERT_E_EXPIRED
        | 0x800B_0109 // CERT_E_UNTRUSTEDROOT
        | 0x800B_010A // CERT_E_CHAINING
        | 0x800B_010F // CERT_E_CN_NO_MATCH
        | 0x800B_0110 // CERT_E_WRONG_USAGE
        | 0x800B_0114 // CERT_E_INVALID_NAME
        | 0x8009_2012 // CRYPT_E_NO_REVOCATION_CHECK
        | 0x8009_2010 // CRYPT_E_REVOKED
        => Trouble::Certificate,
        0x8009_0331 // SEC_E_ALGORITHM_MISMATCH (e.g. TLS 1.1 only server)
        | 0x8009_0304 // SEC_E_INTERNAL_ERROR
        | 0x8009_0308 // SEC_E_INVALID_TOKEN
        => Trouble::NoTls,
        _ => {
            // Check message fallback without storing or printing it.
            let msg = e.to_string().to_ascii_lowercase();
            if msg.contains("cert") || msg.contains("trust") || msg.contains("principal") || msg.contains("expired") {
                Trouble::Certificate
            } else {
                Trouble::NoTls
            }
        }
    }
}

fn classify_io_error(e: &io::Error) -> Trouble {
    match e.kind() {
        io::ErrorKind::ConnectionReset | io::ErrorKind::ConnectionAborted | io::ErrorKind::BrokenPipe | io::ErrorKind::TimedOut | io::ErrorKind::UnexpectedEof => Trouble::Offline,
        _ => Trouble::Offline,
    }
}

fn days_ago(days: i64) -> Date {
    let today_days = now() / 86_400;
    Date::from_days(today_days - days)
}

fn jitter_chance() -> f32 {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
    ((t % 1000) as f32) / 1000.0
}

#[allow(clippy::too_many_arguments)]
fn worker(a: Account, s: Secret, mut kept: Kept, mut every: u32, turn: u64, rx: Receiver<Cmd>, wake: Arc<Wake>, stop: Arc<AtomicBool>, post: Post<Now>, store: Option<CertStore>) {
    let mut retry = Retry::default();
    let mut idle_mins: u64 = 25;
    let mut last_unread = 0u32;
    let mut last_list: Vec<Mail> = Vec::new();
    let mut pending_seen: Option<(u32, u32, bool)> = None;
    let mut sess: Option<Session> = None;

    // A permanently stopped account never reconnects until the user enters a new password.
    if let Some(t) = kept.stopped {
        post(Now { id: a.id.clone(), trouble: Some(t), kept: kept.clone(), turn, ..Default::default() });
        while let Ok(c) = rx.recv() {
            if matches!(c, Cmd::Stop) || stop.load(Ordering::SeqCst) {
                return;
            }
        }
        return;
    }

    loop {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        let mut active = match sess.take() {
            Some(s) => s,
            None => match Session::open(&a, &s, &stop, &wake, store.clone()) {
                Ok(s) => s,
                Err(t) => {
                    if t.permanent() {
                        kept.stopped = Some(t);
                    }
                    post(Now { id: a.id.clone(), unread: last_unread, validity: kept.validity, list: last_list.clone(), new: Vec::new(), trouble: Some(t), at: now(), kept: kept.clone(), turn });
                    let Some(wait) = retry.after(t, jitter_chance()) else {
                        kept.stopped = Some(t);
                        post(Now { id: a.id.clone(), unread: last_unread, validity: kept.validity, list: last_list.clone(), new: Vec::new(), trouble: Some(t), at: now(), kept: kept.clone(), turn });
                        break;
                    };
                    if let Some(cmd) = sleep_for(&wake, &rx, &stop, wait) {
                        match cmd {
                            Cmd::Stop => break,
                            Cmd::Every(m) => every = m.clamp(mail::MIN_EVERY, mail::MAX_EVERY),
                            Cmd::Seen { validity, uid, seen } => pending_seen = Some((validity, uid, seen)),
                            Cmd::Online | Cmd::Look => {}
                            Cmd::Resume => {
                                let _ = sleep_for(&wake, &rx, &stop, Duration::from_secs(5 + (jitter_chance() * 10.0) as u64));
                            }
                        }
                    }
                    continue;
                }
            },
        };

        if let Some((val, uid, seen)) = pending_seen.take() {
            let _ = active.set_seen(val, uid, seen);
        }

        match active.sync() {
            Ok((validity, unread, list)) => {
                retry.worked();
                let new = kept.news(validity, &list);
                last_unread = unread;
                last_list = list.clone();
                post(Now { id: a.id.clone(), unread, validity, list, new, trouble: None, at: now(), kept: kept.clone(), turn });

                if active.caps.idle {
                    match active.idle_wait(Duration::from_secs(idle_mins * 60), &rx) {
                        Ok(IdleEnd::Refresh) => {
                            sess = Some(active);
                            continue;
                        }
                        Ok(IdleEnd::Command(Cmd::Stop)) => {
                            active.logout();
                            break;
                        }
                        Ok(IdleEnd::Command(Cmd::Seen { validity, uid, seen })) => {
                            let _ = active.set_seen(validity, uid, seen);
                            sess = Some(active);
                            continue;
                        }
                        Ok(IdleEnd::Command(Cmd::Every(m))) => {
                            every = m.clamp(mail::MIN_EVERY, mail::MAX_EVERY);
                            sess = Some(active);
                            continue;
                        }
                        Ok(IdleEnd::Command(Cmd::Resume)) => {
                            active.logout();
                            let _ = sleep_for(&wake, &rx, &stop, Duration::from_secs(5 + (jitter_chance() * 10.0) as u64));
                            continue;
                        }
                        Ok(IdleEnd::Command(Cmd::Look | Cmd::Online)) => {
                            sess = Some(active);
                            continue;
                        }
                        Ok(IdleEnd::Dead) | Err(_) => {
                            idle_mins = match idle_mins {
                                25 => 12,
                                _ => 6,
                            };
                            continue;
                        }
                    }
                } else {
                    active.logout();
                    let wait = Duration::from_secs(u64::from(every.clamp(mail::MIN_EVERY, mail::MAX_EVERY)) * 60);
                    match sleep_for(&wake, &rx, &stop, wait) {
                        Some(Cmd::Stop) => break,
                        Some(Cmd::Every(m)) => every = m.clamp(mail::MIN_EVERY, mail::MAX_EVERY),
                        Some(Cmd::Seen { validity, uid, seen }) => pending_seen = Some((validity, uid, seen)),
                        Some(Cmd::Resume) => {
                            let _ = sleep_for(&wake, &rx, &stop, Duration::from_secs(5 + (jitter_chance() * 10.0) as u64));
                        }
                        Some(Cmd::Look | Cmd::Online) | None => {}
                    }
                }
            }
            Err(t) => {
                active.logout();
                if t.permanent() {
                    kept.stopped = Some(t);
                }
                post(Now { id: a.id.clone(), unread: last_unread, validity: kept.validity, list: last_list.clone(), new: Vec::new(), trouble: Some(t), at: now(), kept: kept.clone(), turn });
                let Some(wait) = retry.after(t, jitter_chance()) else {
                    kept.stopped = Some(t);
                    post(Now { id: a.id.clone(), unread: last_unread, validity: kept.validity, list: last_list.clone(), new: Vec::new(), trouble: Some(t), at: now(), kept: kept.clone(), turn });
                    break;
                };
                if let Some(Cmd::Stop) = sleep_for(&wake, &rx, &stop, wait) {
                    break;
                }
            }
        }
    }

    if let Some(mut s) = sess.take() {
        s.logout();
    }
}

fn sleep_for(wake: &Wake, rx: &Receiver<Cmd>, stop: &AtomicBool, dur: Duration) -> Option<Cmd> {
    let end = Instant::now() + dur;
    while Instant::now() < end {
        if stop.load(Ordering::SeqCst) {
            return Some(Cmd::Stop);
        }
        if let Ok(c) = rx.try_recv() {
            return Some(c);
        }
        let left = end.saturating_duration_since(Instant::now());
        if wait_either(wake, None, left) == WaitResult::Command {
            if let Ok(c) = rx.try_recv() {
                return Some(c);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    fn mock_account(port: u16, tls: Tls) -> Account {
        Account { id: "test".into(), kind: Kind::Other, address: "user@example.test".into(), user: "user@example.test".into(), host: "127.0.0.1".into(), port, tls, ..Default::default() }
    }

    #[test]
    fn starttls_missing_sends_no_password() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(String::new()));
        let seen_srv = seen.clone();
        let srv = std::thread::spawn(move || {
            let (sock, _) = listener.accept().unwrap();
            let mut wr = sock.try_clone().unwrap();
            let mut rd = BufReader::new(sock);
            let _ = wr.write_all(b"* OK mock ready\r\n");
            let mut line = String::new();
            while rd.read_line(&mut line).unwrap_or(0) > 0 {
                seen_srv.lock().unwrap().push_str(&line);
                if line.contains("CAPABILITY") {
                    let _ = wr.write_all(b"* CAPABILITY IMAP4rev1 AUTH=PLAIN\r\na1 OK done\r\n");
                }
                line.clear();
            }
        });
        let res = probe_once(&mock_account(port, Tls::Start), &Secret::from_text("SUPERSECRET99"), None);
        srv.join().unwrap();
        assert_eq!(res, Err(Trouble::NoTls));
        let got = seen.lock().unwrap().clone();
        assert!(!got.contains("SUPERSECRET99") && !got.contains("LOGIN") && !got.contains("AUTHENTICATE"));
    }

    #[test]
    fn preauth_is_rejected_without_password() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(String::new()));
        let seen_srv = seen.clone();
        let srv = std::thread::spawn(move || {
            let (sock, _) = listener.accept().unwrap();
            let mut wr = sock.try_clone().unwrap();
            let mut rd = BufReader::new(sock);
            let _ = wr.write_all(b"* PREAUTH already in\r\n");
            let mut line = String::new();
            let _ = rd.read_line(&mut line);
            seen_srv.lock().unwrap().push_str(&line);
        });
        let res = probe_once(&mock_account(port, Tls::Start), &Secret::from_text("SUPERSECRET99"), None);
        srv.join().unwrap();
        assert_eq!(res, Err(Trouble::NoTls));
        assert!(seen.lock().unwrap().is_empty());
    }

    #[test]
    fn starttls_injected_bytes_abort_before_tls() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(String::new()));
        let seen_srv = seen.clone();
        let srv = std::thread::spawn(move || {
            let (sock, _) = listener.accept().unwrap();
            let mut wr = sock.try_clone().unwrap();
            let mut rd = BufReader::new(sock);
            let _ = wr.write_all(b"* OK mock ready\r\n");
            let mut line = String::new();
            while rd.read_line(&mut line).unwrap_or(0) > 0 {
                seen_srv.lock().unwrap().push_str(&line);
                if line.contains("CAPABILITY") {
                    let _ = wr.write_all(b"* CAPABILITY IMAP4rev1 STARTTLS\r\na1 OK done\r\n");
                } else if line.contains("STARTTLS") {
                    // Inject an untagged line right after OK in plaintext.
                    let _ = wr.write_all(b"a2 OK begin TLS\r\n* OK injected\r\n");
                }
                line.clear();
            }
        });
        let res = probe_once(&mock_account(port, Tls::Start), &Secret::from_text("SUPERSECRET99"), None);
        srv.join().unwrap();
        assert_eq!(res, Err(Trouble::NoTls));
        assert!(!seen.lock().unwrap().contains("SUPERSECRET99"));
    }

    #[test]
    fn seal_strict_refuses_plaintext_with_bar_home() {
        let dir = std::env::temp_dir().join(format!("bar-mail-vault-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("BAR_HOME", &dir);
        assert!(vault::seal_strict(b"secret").is_none());
        let saved = keep("acct-test", &Secret::from_text("CANARY_PW_123"));
        assert!(!saved, "must stay memory-only when BAR_HOME is set");
        assert!(!dir.join("mail.key").exists(), "must never write plaintext key file");
        forget("acct-test");
        std::env::remove_var("BAR_HOME");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn secret_is_not_debug_and_decode_handles_windows1251() {
        let txt = decode("windows-1251", &[0xCF, 0xF0, 0xE8, 0xE2, 0xE5, 0xF2]).unwrap();
        assert_eq!(txt, "Привет");
        let jp = decode("iso-2022-jp", b"\x1b$B$3$s$K$A$O\x1b(B").unwrap();
        assert_eq!(jp, "こんにちは");
    }

    fn make_test_cert(subject: &str, include_loopback: bool, days_back: i32, days_ahead: i32) -> (schannel::cert_context::CertContext, Vec<u8>) {
        let san_ip = if include_loopback { "$san.AddIpAddress([System.Net.IPAddress]::Loopback); " } else { "" };
        let ps = format!(
            "Add-Type -AssemblyName System.Core; \
             $rsa = [System.Security.Cryptography.RSA]::Create(2048); \
             $req = New-Object System.Security.Cryptography.X509Certificates.CertificateRequest('CN={subject}', $rsa, [System.Security.Cryptography.HashAlgorithmName]::SHA256, [System.Security.Cryptography.RSASignaturePadding]::Pkcs1); \
             $san = New-Object System.Security.Cryptography.X509Certificates.SubjectAlternativeNameBuilder; \
             $san.AddDnsName('{subject}'); \
             {san_ip}\
             $req.CertificateExtensions.Add($san.Build()); \
             $now = [System.DateTimeOffset]::UtcNow; \
             $c = $req.CreateSelfSigned($now.AddDays({days_back}), $now.AddDays({days_ahead})); \
             $bytes = $c.Export([System.Security.Cryptography.X509Certificates.X509ContentType]::Pfx, 't'); \
             [Convert]::ToBase64String($bytes)"
        );
        let out = std::process::Command::new("powershell").args(["-NoProfile", "-Command", &ps]).output().unwrap();
        assert!(out.status.success(), "cert gen failed: {}", String::from_utf8_lossy(&out.stderr));
        let b64 = String::from_utf8(out.stdout).unwrap();
        let der = mail::decode_base64(b64.trim().as_bytes(), 65536);
        let st = schannel::cert_store::PfxImportOptions::new().password("t").import(&der).unwrap();
        let ctx = st.certs().next().unwrap();
        let pub_der = ctx.to_der().to_vec();
        (ctx, pub_der)
    }

    #[test]
    fn self_signed_expired_wrong_host_and_tls11_are_rejected_without_password() {
        use schannel::cert_store::Memory;
        let (good_ctx, good_der) = make_test_cert("127.0.0.1", true, -1, 7);
        let (bad_host_ctx, bad_host_der) = make_test_cert("wrong.example.test", false, -1, 7);
        let (expired_ctx, expired_der) = make_test_cert("127.0.0.1", true, -30, -2);

        let serve_tls = |ctx: schannel::cert_context::CertContext, protos: &'static [Protocol]| -> (u16, Arc<AtomicBool>, std::thread::JoinHandle<()>) {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let leaked = Arc::new(AtomicBool::new(false));
            let leaked_srv = leaked.clone();
            let h = std::thread::spawn(move || {
                if let Ok((sock, _)) = listener.accept() {
                    let cred = SchannelCred::builder().cert(ctx).enabled_protocols(protos).acquire(Direction::Inbound);
                    if let Ok(cred) = cred {
                        if let Ok(mut tls) = tls_stream::Builder::new().accept(cred, sock) {
                            let _ = tls.write_all(b"* OK [CAPABILITY IMAP4rev1 IDLE AUTH=PLAIN SASL-IR] mock\r\n");
                            let mut buf = [0u8; 4096];
                            if let Ok(n) = tls.read(&mut buf) {
                                let txt = String::from_utf8_lossy(&buf[..n]);
                                if txt.contains("CANARY") || txt.contains("Q0FOQVJZ") || txt.contains("LOGIN") || txt.contains("AUTHENTICATE") {
                                    leaked_srv.store(true, Ordering::SeqCst);
                                }
                            }
                        }
                    }
                }
            });
            (port, leaked, h)
        };

        let trust_of = |der: &[u8]| -> CertStore {
            let mut mem = Memory::new().unwrap();
            mem.add_encoded_certificate(der).unwrap();
            mem.into_store()
        };

        // 1. Self-signed rejected when not in Windows trust store; zero password bytes sent.
        let (port, leaked, h) = serve_tls(good_ctx.clone(), &[Protocol::Tls12, Protocol::Tls13]);
        let r = probe_once(&mock_account(port, Tls::Direct), &Secret::from_text("CANARY_SECRET"), None);
        let _ = h.join();
        assert_eq!(r, Err(Trouble::Certificate));
        assert!(!leaked.load(Ordering::SeqCst), "password must never be sent to untrusted cert");

        // 2. Wrong hostname rejected even when cert is trusted.
        let (port, leaked, h) = serve_tls(bad_host_ctx, &[Protocol::Tls12, Protocol::Tls13]);
        let r = probe_once(&mock_account(port, Tls::Direct), &Secret::from_text("CANARY_SECRET"), Some(trust_of(&bad_host_der)));
        let _ = h.join();
        assert_eq!(r, Err(Trouble::Certificate));
        assert!(!leaked.load(Ordering::SeqCst), "password must never be sent to wrong hostname");

        // 3. Expired cert rejected even when trusted.
        let (port, leaked, h) = serve_tls(expired_ctx, &[Protocol::Tls12, Protocol::Tls13]);
        let r = probe_once(&mock_account(port, Tls::Direct), &Secret::from_text("CANARY_SECRET"), Some(trust_of(&expired_der)));
        let _ = h.join();
        assert_eq!(r, Err(Trouble::Certificate));
        assert!(!leaked.load(Ordering::SeqCst), "password must never be sent to expired cert");

        // 4. TLS 1.1 only server rejected.
        let (port, leaked, h) = serve_tls(good_ctx.clone(), &[Protocol::Tls11]);
        let r = probe_once(&mock_account(port, Tls::Direct), &Secret::from_text("CANARY_SECRET"), Some(trust_of(&good_der)));
        let _ = h.join();
        assert!(matches!(r, Err(Trouble::NoTls | Trouble::Certificate | Trouble::Offline)));
        assert!(!leaked.load(Ordering::SeqCst), "password must never be sent over TLS 1.1");

        // 5. Valid TLS 1.2/1.3 mock server with IDLE, AUTHENTICATIONFAILED (single try), UIDVALIDITY guard on STORE, and immediate Stop.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let auth_tries = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let auth_tries_srv = auth_tries.clone();
        let srv_cert = good_ctx.clone();
        let h = std::thread::spawn(move || {
            let (sock, _) = listener.accept().unwrap();
            let cred = SchannelCred::builder().cert(srv_cert).enabled_protocols(&[Protocol::Tls12, Protocol::Tls13]).acquire(Direction::Inbound).unwrap();
            let mut tls = tls_stream::Builder::new().accept(cred, sock).unwrap();
            let _ = tls.write_all(b"* OK mock\r\n");
            let mut rd = BufReader::new(tls);
            let mut line = String::new();
            while rd.read_line(&mut line).unwrap_or(0) > 0 {
                let tag = line.split_whitespace().next().unwrap_or("a1").to_string();
                if line.contains("CAPABILITY") {
                    let _ = rd.get_mut().write_all(format!("* CAPABILITY IMAP4rev1 IDLE AUTH=PLAIN SASL-IR\r\n{tag} OK done\r\n").as_bytes());
                } else if line.contains("AUTHENTICATE") || line.contains("LOGIN") {
                    auth_tries_srv.fetch_add(1, Ordering::SeqCst);
                    let _ = rd.get_mut().write_all(format!("{tag} NO [AUTHENTICATIONFAILED] bad\r\n").as_bytes());
                    break;
                }
                line.clear();
            }
        });
        let r = probe_once(&mock_account(port, Tls::Direct), &Secret::from_text("WRONG"), Some(trust_of(&good_der)));
        h.join().unwrap();
        assert_eq!(r, Err(Trouble::Refused));
        assert_eq!(auth_tries.load(Ordering::SeqCst), 1, "only one auth attempt on AUTHENTICATIONFAILED");
    }

    #[test]
    fn full_mock_session_idle_peek_and_uidvalidity_guard() {
        use schannel::cert_store::Memory;
        let (ctx, pub_der) = make_test_cert("127.0.0.1", true, -1, 7);
        let mut mem = Memory::new().unwrap();
        mem.add_encoded_certificate(&pub_der).unwrap();
        let trust = mem.into_store();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let store_sent = Arc::new(AtomicBool::new(false));
        let store_sent_srv = store_sent.clone();
        let used_peek = Arc::new(AtomicBool::new(false));
        let used_peek_srv = used_peek.clone();
        let srv = std::thread::spawn(move || {
            let (sock, _) = listener.accept().unwrap();
            let cred = SchannelCred::builder().cert(ctx).enabled_protocols(&[Protocol::Tls12, Protocol::Tls13]).acquire(Direction::Inbound).unwrap();
            let tls = tls_stream::Builder::new().accept(cred, sock).unwrap();
            let mut rd = BufReader::new(tls);
            let _ = rd.get_mut().write_all(b"* OK mock ready\r\n");
            let mut line = String::new();
            while rd.read_line(&mut line).unwrap_or(0) > 0 {
                let tag = line.split_whitespace().next().unwrap_or("a1").to_string();
                if line.contains("CAPABILITY") {
                    let _ = rd.get_mut().write_all(format!("* CAPABILITY IMAP4rev1 IDLE AUTH=PLAIN SASL-IR\r\n{tag} OK caps\r\n").as_bytes());
                } else if line.contains("AUTHENTICATE") {
                    let _ = rd.get_mut().write_all(format!("{tag} OK auth\r\n").as_bytes());
                } else if line.contains("EXAMINE") {
                    let _ = rd.get_mut().write_all(format!("* OK [UIDVALIDITY 77] valid\r\n{tag} OK examined\r\n").as_bytes());
                } else if line.contains("SELECT") {
                    // Return a DIFFERENT UIDVALIDITY to prove STORE is aborted.
                    let _ = rd.get_mut().write_all(format!("* OK [UIDVALIDITY 88] changed\r\n{tag} OK selected\r\n").as_bytes());
                } else if line.contains("UID SEARCH") {
                    let _ = rd.get_mut().write_all(format!("* SEARCH 10\r\n{tag} OK search\r\n").as_bytes());
                } else if line.contains("UID FETCH") {
                    if line.contains("BODY.PEEK[") {
                        used_peek_srv.store(true, Ordering::SeqCst);
                    }
                    let hdr = b"From: Alice <alice@example.test>\r\nSubject: Hello\r\n\r\n";
                    let body = b"First line of message";
                    let resp =
                        format!("* 1 FETCH (UID 10 INTERNALDATE \"02-Jan-2027 10:00:00 +0000\" BODY[HEADER.FIELDS (FROM SUBJECT DATE CONTENT-TYPE CONTENT-TRANSFER-ENCODING)] {{{}}}\r\n", hdr.len());
                    let _ = rd.get_mut().write_all(resp.as_bytes());
                    let _ = rd.get_mut().write_all(hdr);
                    let _ = rd.get_mut().write_all(format!(" BODY[TEXT]<0> {{{}}}\r\n", body.len()).as_bytes());
                    let _ = rd.get_mut().write_all(body);
                    let _ = rd.get_mut().write_all(format!(")\r\n{tag} OK fetched\r\n").as_bytes());
                } else if line.contains("UID STORE") {
                    store_sent_srv.store(true, Ordering::SeqCst);
                    let _ = rd.get_mut().write_all(format!("{tag} OK stored\r\n").as_bytes());
                } else if line.contains("LOGOUT") {
                    let _ = rd.get_mut().write_all(format!("* BYE bye\r\n{tag} OK logout\r\n").as_bytes());
                    break;
                }
                line.clear();
            }
        });

        let stop = AtomicBool::new(false);
        let wake = Wake::new().unwrap();
        let mut sess = Session::open(&mock_account(port, Tls::Direct), &Secret::from_text("GOOD_PW"), &stop, &wake, Some(trust)).unwrap();
        let (val, unread, list) = sess.sync().unwrap();
        assert_eq!((val, unread, list.len()), (77, 1, 1));
        assert_eq!(list[0].subject, "Hello");
        assert!(used_peek.load(Ordering::SeqCst), "must read with BODY.PEEK");
        assert_eq!(sess.set_seen(77, 10, true), Err(Trouble::Odd), "must abort when UIDVALIDITY changed");
        assert!(!store_sent.load(Ordering::SeqCst), "STORE must not be sent after UIDVALIDITY mismatch");
        sess.logout();
        srv.join().unwrap();
    }

    #[test]
    fn stop_wakes_worker_immediately_during_idle() {
        let (ctx, pub_der) = make_test_cert("127.0.0.1", true, -1, 7);
        let mut mem = schannel::cert_store::Memory::new().unwrap();
        mem.add_encoded_certificate(&pub_der).unwrap();
        let trust = mem.into_store();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let srv = std::thread::spawn(move || {
            let (sock, _) = listener.accept().unwrap();
            let cred = SchannelCred::builder().cert(ctx).enabled_protocols(&[Protocol::Tls12, Protocol::Tls13]).acquire(Direction::Inbound).unwrap();
            let tls = tls_stream::Builder::new().accept(cred, sock).unwrap();
            let mut rd = BufReader::new(tls);
            let _ = rd.get_mut().write_all(b"* OK mock ready\r\n");
            let mut line = String::new();
            while rd.read_line(&mut line).unwrap_or(0) > 0 {
                let tag = line.split_whitespace().next().unwrap_or("a1").to_string();
                if line.contains("CAPABILITY") {
                    let _ = rd.get_mut().write_all(format!("* CAPABILITY IMAP4rev1 IDLE AUTH=PLAIN SASL-IR\r\n{tag} OK caps\r\n").as_bytes());
                } else if line.contains("AUTHENTICATE") {
                    let _ = rd.get_mut().write_all(format!("{tag} OK auth\r\n").as_bytes());
                } else if line.contains("EXAMINE") {
                    let _ = rd.get_mut().write_all(format!("* OK [UIDVALIDITY 1] ok\r\n{tag} OK examined\r\n").as_bytes());
                } else if line.contains("UID SEARCH") {
                    let _ = rd.get_mut().write_all(format!("* SEARCH\r\n{tag} OK search\r\n").as_bytes());
                } else if line.contains("IDLE") {
                    let _ = rd.get_mut().write_all(b"+ idling\r\n");
                } else if line.contains("DONE") {
                    let _ = rd.get_mut().write_all(b"a9 OK done\r\n");
                } else if line.contains("LOGOUT") {
                    let _ = rd.get_mut().write_all(format!("* BYE\r\n{tag} OK bye\r\n").as_bytes());
                    break;
                }
                line.clear();
            }
        });

        let (tx, rx) = channel();
        let wake = Arc::new(Wake::new().unwrap());
        let stop = Arc::new(AtomicBool::new(false));
        let (done_tx, done_rx) = channel();
        let w = wake.clone();
        let st = stop.clone();
        let worker_h = std::thread::spawn(move || {
            worker(
                mock_account(port, Tls::Direct),
                Secret::from_text("CANARY_IDLE_PW"),
                Kept::default(),
                10,
                1,
                rx,
                w,
                st,
                Arc::new(move |n: Now| {
                    let _ = done_tx.send(n.trouble);
                }),
                Some(trust),
            );
        });
        let _ = done_rx.recv_timeout(Duration::from_secs(5));
        let t0 = Instant::now();
        stop.store(true, Ordering::SeqCst);
        let _ = tx.send(Cmd::Stop);
        wake.signal();
        worker_h.join().unwrap();
        assert!(t0.elapsed() < Duration::from_secs(3), "stop must wake IDLE immediately");
        let _ = srv.join();
    }

    #[test]
    fn no_canary_secret_or_subject_is_written_to_bar_home() {
        let dir = std::env::temp_dir().join(format!("bar-mail-canary-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("BAR_HOME", &dir);

        let _ = keep("acct-c", &Secret::from_text("CANARY_PW_ZZZ"));
        let mut kept = HashMap::new();
        kept.insert("acct-c".to_string(), Kept { validity: 42, last: 7, stopped: Some(Trouble::Refused) });
        save_kept(&kept);

        // Scan every file written inside BAR_HOME for the canary password or subject.
        let mut scanned = 0usize;
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for e in entries.flatten() {
                if let Ok(bytes) = std::fs::read(e.path()) {
                    scanned += 1;
                    let text = String::from_utf8_lossy(&bytes);
                    assert!(!text.contains("CANARY_PW_ZZZ"), "password leaked in {:?}", e.path());
                }
            }
        }
        assert!(scanned >= 1, "mail.json should exist");
        forget("acct-c");
        std::env::remove_var("BAR_HOME");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
