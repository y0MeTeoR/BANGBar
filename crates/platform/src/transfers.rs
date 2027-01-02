//! Watches downloads that are still coming: local/network folders, browser records, Steam manifests, and qBittorrent.
use crate::apps::{known_dir, steam_libs};
use crate::downloads::changes;
use crate::sqlite::Db;
use crate::util::{data_dir, process_path, thread};
use crate::vault;
use crate::web::ask_local;
use crate::Post;
use bar_core::transfers::{
    browser_label, download_dir, file_name, firefox, firefox_dir, firefox_profiles, merge_records, norm_path, parent_dir, partial, qbit, steam, strip_partial, unconfirmed, Seen, Source, Tracker,
    Transfer, TransfersCfg,
};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::{CloseHandle, ERROR_IO_PENDING, ERROR_NOTIFY_ENUM_DIR, GENERIC_READ, HANDLE, WAIT_OBJECT_0};
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6};
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::{CreateEventW, ResetEvent, SetEvent, WaitForMultipleObjects, INFINITE};
use windows::Win32::System::IO::{CancelIo, GetOverlappedResult, OVERLAPPED};
use windows::Win32::UI::Shell::{FOLDERID_Downloads, FileOpenDialog, IFileDialog, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, SIGDN_FILESYSPATH};

const MAX_LOCAL_DIRS: usize = 16;
const QBIT_LIMIT: usize = 1 << 20;
const RECORD_LIMIT: u64 = 4 << 20;
const ACF_LIMIT: u64 = 256 << 10;
const SEAL_MARK: &[u8] = b"Bar sealed 1\n";
const KEY_FILE: &str = "transfers.key";
const DRIVE_REMOTE: u32 = 4;
/// Delays (seconds) for re-reading browser records after a new partial or icon progress appears.
const RECORD_RETRY_SECS: [u64; 3] = [2, 12, 30];

pub enum Cmd {
    Config(TransfersCfg, Option<String>),
    Icon(String, Option<u8>),
    Card(bool),
    Resume,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Finished {
    pub name: String,
    pub path: Option<String>,
    pub folder: Option<String>,
    pub bytes: Option<u64>,
    pub source: Source,
    /// True when the finished file lives directly in the default Downloads folder.
    pub in_downloads: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QbitError {
    WrongProgram,
    Unauthorized,
    Unreachable,
    BadPort,
}

#[derive(Clone, Debug, Default)]
pub struct Now {
    pub list: Vec<Transfer>,
    pub done: Vec<Finished>,
    pub qbit_error: Option<QbitError>,
}

struct Wake(HANDLE);
unsafe impl Send for Wake {}
unsafe impl Sync for Wake {}
impl Wake {
    fn set(&self) {
        unsafe {
            let _ = SetEvent(self.0);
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

fn read_up_to(path: &Path, most: u64) -> Option<String> {
    let meta = path.metadata().ok()?;
    if meta.len() > most {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

pub struct Handle {
    tx: Sender<Cmd>,
    stop: Arc<AtomicBool>,
    wake: Arc<Wake>,
    join: Option<std::thread::JoinHandle<()>>,
}

impl Handle {
    pub fn send(&self, c: Cmd) {
        let _ = self.tx.send(c);
        self.wake.set();
    }
    pub fn stop(mut self) {
        self.stop.store(true, Relaxed);
        self.wake.set();
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        self.wake.set();
    }
}

fn key_path() -> PathBuf {
    data_dir().join(KEY_FILE)
}

/// Seals the qBittorrent API key with DPAPI (`vault::seal_strict`).
/// Returns `Ok(true)` if written sealed to disk, `Ok(false)` if kept in memory only (`BAR_HOME` or DPAPI unavailable).
pub fn save_key(key: &str) -> std::io::Result<bool> {
    save_key_at(&key_path(), key)
}

fn save_key_at(path: &Path, key: &str) -> std::io::Result<bool> {
    save_key_with(path, key, vault::seal_strict)
}

fn save_key_with(path: &Path, key: &str, seal: impl FnOnce(&[u8]) -> Option<Vec<u8>>) -> std::io::Result<bool> {
    let key = key.trim();
    if key.is_empty() || !key.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(std::io::Error::from(std::io::ErrorKind::InvalidInput));
    }
    let Some(sealed) = seal(key.as_bytes()) else {
        return Ok(false);
    };
    bar_core::store::write_atomic(path, &sealed)?;
    Ok(true)
}

/// Loads the sealed qBittorrent API key. Refuses plaintext files without the sealed header.
pub fn load_key() -> Option<String> {
    load_key_at(&key_path())
}

fn load_key_at(path: &Path) -> Option<String> {
    let raw = std::fs::read(path).ok()?;
    if !raw.starts_with(SEAL_MARK) {
        return None;
    }
    let plain = vault::unseal(raw).ok()?;
    let s = String::from_utf8(plain).ok()?;
    let trimmed = s.trim();
    (!trimmed.is_empty() && trimmed.bytes().all(|b| b.is_ascii_graphic())).then(|| trimmed.to_string())
}

pub fn forget_key() {
    let _ = std::fs::remove_file(key_path());
}

/// Opens a folder picker dialog on the calling thread (call from a worker thread).
pub fn pick_folder() -> Option<String> {
    unsafe {
        CoUninitialize();
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let d: IFileDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL).ok()?;
        let opts = d.GetOptions().ok()?;
        d.SetOptions(opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).ok()?;
        d.Show(None).ok()?;
        d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok().map(crate::util::take)
    }
}

pub fn start(cfg: TransfersCfg, qbit_key: Option<String>, post: Post<Now>) -> Handle {
    let (tx, rx) = channel();
    let stop = Arc::new(AtomicBool::new(false));
    let event = unsafe { CreateEventW(None, true, false, None) }.expect("transfers wake event");
    let wake = Arc::new(Wake(event));
    let (stop_t, wake_t) = (stop.clone(), wake.clone());
    let join = std::thread::Builder::new()
        .name("transfers".into())
        .stack_size(1024 * 1024)
        .spawn(move || unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
            let mut w = Worker::new(cfg, qbit_key, post, stop_t, wake_t);
            w.run(rx);
        })
        .expect("transfers thread");
    Handle { tx, stop, wake, join: Some(join) }
}

/// Returns true if a path is on a network share (UNC or mapped network drive).
fn is_remote(path: &Path) -> bool {
    let s = path.to_string_lossy();
    if s.starts_with(r"\\") && !s.starts_with(r"\\?\") {
        return true;
    }
    let trimmed = s.strip_prefix(r"\\?\").unwrap_or(&s);
    if trimmed.len() >= 2 && trimmed.as_bytes()[1] == b':' {
        let root = HSTRING::from(format!("{}\\", &trimmed[..2]));
        return unsafe { GetDriveTypeW(&root) } == DRIVE_REMOTE;
    }
    false
}

/// Reads the current file size via `GetFileInformationByHandleEx(FileStandardInfo)` with full sharing, closing the handle right away.
fn file_size(path: &Path) -> Option<u64> {
    let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
    let h = unsafe { CreateFileW(&HSTRING::from(path.as_os_str()), GENERIC_READ.0, share, None, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, None) }.ok()?;
    let mut info = FILE_STANDARD_INFO::default();
    let ok = unsafe { GetFileInformationByHandleEx(h, FileStandardInfo, (&mut info as *mut FILE_STANDARD_INFO).cast(), size_of::<FILE_STANDARD_INFO>() as u32) }.is_ok();
    unsafe {
        let _ = CloseHandle(h);
    }
    (ok && info.EndOfFile >= 0).then_some(info.EndOfFile as u64)
}

/// Lists partial download files currently in a directory.
fn scan_partials(dir: &Path) -> HashMap<String, PathBuf> {
    let mut out = HashMap::new();
    let Ok(rd) = std::fs::read_dir(dir) else { return out };
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !partial(&name) {
            continue;
        }
        let path = entry.path();
        if path.is_file() {
            out.insert(norm_path(&path.to_string_lossy()), path);
        }
    }
    out
}

/// Overlapped `ReadDirectoryChangesW` watcher for one local folder.
struct DirWatch {
    dir: PathBuf,
    folder: HANDLE,
    event: HANDLE,
    buf: Box<[u32; 4096]>,
    ov: Box<OVERLAPPED>,
    armed: bool,
}
impl DirWatch {
    fn open(dir: PathBuf) -> Option<Self> {
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
        let folder = unsafe { CreateFileW(&HSTRING::from(dir.as_os_str()), FILE_LIST_DIRECTORY.0, share, None, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED, None) }.ok()?;
        let Ok(event) = (unsafe { CreateEventW(None, true, false, None) }) else {
            unsafe {
                let _ = CloseHandle(folder);
            }
            return None;
        };
        let mut w = Self { dir, folder, event, buf: Box::new([0u32; 4096]), ov: Box::new(OVERLAPPED::default()), armed: false };
        if !w.arm() {
            return None;
        }
        Some(w)
    }
    fn arm(&mut self) -> bool {
        unsafe {
            let _ = ResetEvent(self.event);
            *self.ov = OVERLAPPED { hEvent: self.event, ..Default::default() };
            let r = ReadDirectoryChangesW(
                self.folder,
                self.buf.as_mut_ptr().cast(),
                size_of_val(&self.buf[..]) as u32,
                false,
                FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_SIZE | FILE_NOTIFY_CHANGE_LAST_WRITE,
                None,
                Some(&mut *self.ov),
                None,
            );
            match r {
                Ok(()) => {
                    self.armed = true;
                    true
                }
                Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => {
                    self.armed = true;
                    true
                }
                Err(_) => {
                    self.armed = false;
                    false
                }
            }
        }
    }
    /// Reads completed directory events. Returns `(rescan_needed, completed_renames)`.
    fn drain(&mut self) -> Option<(bool, Vec<(String, PathBuf)>)> {
        let mut n = 0u32;
        let res = unsafe { GetOverlappedResult(self.folder, &*self.ov, &mut n, false) };
        self.armed = false;
        let rescan = match res {
            Ok(()) => n == 0,
            Err(e) if e.code() == ERROR_NOTIFY_ENUM_DIR.to_hresult() => true,
            Err(_) => return None,
        };
        let mut renamed = vec![];
        let mut needs_scan = rescan;
        if n > 0 {
            let bytes: Vec<u8> = self.buf.iter().flat_map(|w| w.to_le_bytes()).take(n as usize).collect();
            let mut from = String::new();
            for (action, name) in changes(&bytes) {
                match action {
                    FILE_ACTION_ADDED | FILE_ACTION_REMOVED => needs_scan = true,
                    FILE_ACTION_RENAMED_OLD_NAME => {
                        needs_scan = true;
                        from = name;
                    }
                    FILE_ACTION_RENAMED_NEW_NAME => {
                        needs_scan = true;
                        if bar_core::downloads::complete(&std::mem::take(&mut from), &name) {
                            renamed.push((name.clone(), self.dir.join(name)));
                        }
                    }
                    _ => {}
                }
            }
        }
        self.arm().then_some((needs_scan, renamed))
    }
}
impl Drop for DirWatch {
    fn drop(&mut self) {
        unsafe {
            if self.armed {
                let _ = CancelIo(self.folder);
            }
            let _ = CloseHandle(self.event);
            let _ = CloseHandle(self.folder);
        }
    }
}

/// Registry watcher for `HKCU\Software\Valve\Steam\Apps`.
struct SteamWatch {
    key: HKEY,
    event: HANDLE,
}
impl SteamWatch {
    fn open() -> Option<Self> {
        let mut key = HKEY::default();
        if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, w!(r"Software\Valve\Steam\Apps"), None, KEY_NOTIFY, &mut key) }.is_err() {
            return None;
        }
        let Ok(event) = (unsafe { CreateEventW(None, true, false, None) }) else {
            unsafe {
                let _ = RegCloseKey(key);
            }
            return None;
        };
        let w = Self { key, event };
        w.arm().then_some(w)
    }
    fn arm(&self) -> bool {
        unsafe {
            let _ = ResetEvent(self.event);
            RegNotifyChangeKeyValue(self.key, true, REG_NOTIFY_CHANGE_LAST_SET | REG_NOTIFY_CHANGE_NAME, Some(self.event), true).is_ok()
        }
    }
}
impl Drop for SteamWatch {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.key);
            let _ = CloseHandle(self.event);
        }
    }
}

type NetSnapshot = HashMap<String, (PathBuf, Option<u64>)>;

/// Dedicated polling thread for network folders so a hung share never blocks local watching or the UI.
struct NetWatcher {
    stop: Arc<AtomicBool>,
    rx: Receiver<(PathBuf, NetSnapshot)>,
}
impl NetWatcher {
    fn start(dirs: Vec<PathBuf>, wake: Arc<Wake>) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = channel();
        let stop_t = stop.clone();
        thread("transfers-net", move || {
            while !stop_t.load(Relaxed) {
                for dir in &dirs {
                    if stop_t.load(Relaxed) {
                        break;
                    }
                    let mut found = HashMap::new();
                    for (k, p) in scan_partials(dir) {
                        let sz = file_size(&p);
                        found.insert(k, (p, sz));
                    }
                    if tx.send((dir.clone(), found)).is_err() {
                        return;
                    }
                }
                wake.set();
                for _ in 0..50 {
                    if stop_t.load(Relaxed) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        });
        Self { stop, rx }
    }
}
impl Drop for NetWatcher {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

/// Finds the PID listening on `127.0.0.1:port` (or `0.0.0.0` / `::1` / `::`).
fn tcp_listener_pid(port: u16) -> Option<u32> {
    if let Some(pid) = tcp_v4_listener_pid(port) {
        return Some(pid);
    }
    tcp_v6_listener_pid(port)
}

fn tcp_v4_listener_pid(port: u16) -> Option<u32> {
    let mut size = 0u32;
    unsafe {
        let _ = GetExtendedTcpTable(None, &mut size, false, AF_INET.0 as u32, TCP_TABLE_OWNER_PID_LISTENER, 0);
        if size == 0 {
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        if GetExtendedTcpTable(Some(buf.as_mut_ptr().cast()), &mut size, false, AF_INET.0 as u32, TCP_TABLE_OWNER_PID_LISTENER, 0) != 0 {
            return None;
        }
        let table = &*(buf.as_ptr() as *const MIB_TCPTABLE_OWNER_PID);
        let rows = std::slice::from_raw_parts(table.table.as_ptr(), table.dwNumEntries as usize);
        for row in rows {
            let p = u16::from_be(row.dwLocalPort as u16);
            // 127.0.0.1 in little-endian u32 is 0x0100_007F; 0.0.0.0 is 0.
            let is_local = row.dwLocalAddr == 0 || row.dwLocalAddr == 0x0100_007F;
            if p == port && is_local {
                return Some(row.dwOwningPid);
            }
        }
    }
    None
}

fn tcp_v6_listener_pid(port: u16) -> Option<u32> {
    let mut size = 0u32;
    unsafe {
        let _ = GetExtendedTcpTable(None, &mut size, false, AF_INET6.0 as u32, TCP_TABLE_OWNER_PID_LISTENER, 0);
        if size == 0 {
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        if GetExtendedTcpTable(Some(buf.as_mut_ptr().cast()), &mut size, false, AF_INET6.0 as u32, TCP_TABLE_OWNER_PID_LISTENER, 0) != 0 {
            return None;
        }
        let table = &*(buf.as_ptr() as *const MIB_TCP6TABLE_OWNER_PID);
        let rows = std::slice::from_raw_parts(table.table.as_ptr(), table.dwNumEntries as usize);
        let loopback = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1];
        for row in rows {
            let p = u16::from_be(row.dwLocalPort as u16);
            let is_local = row.ucLocalAddr == [0u8; 16] || row.ucLocalAddr == loopback;
            if p == port && is_local {
                return Some(row.dwOwningPid);
            }
        }
    }
    None
}

fn is_qbittorrent_pid(pid: u32) -> bool {
    process_path(pid).and_then(|p| file_name(&p)).is_some_and(|n| n.eq_ignore_ascii_case("qbittorrent.exe"))
}

/// Queries qBittorrent's local web API ONLY after verifying `qbittorrent.exe` owns the listening port.
fn fetch_qbit(port: u16, key: Option<&str>, pid_check: impl Fn(u32) -> bool) -> std::result::Result<Vec<Seen>, QbitError> {
    if port == 0 {
        return Err(QbitError::BadPort);
    }
    let Some(pid) = tcp_listener_pid(port) else {
        return Err(QbitError::Unreachable);
    };
    if !pid_check(pid) {
        return Err(QbitError::WrongProgram);
    }
    let Some(k) = key.filter(|k| !k.is_empty()) else {
        return Err(QbitError::Unauthorized);
    };
    let (code, body) = ask_local(port, "/api/v2/torrents/info?filter=downloading", k, None, QBIT_LIMIT).map_err(|_| QbitError::Unreachable)?;
    match code {
        200 => Ok(qbit(&String::from_utf8_lossy(&body))),
        401 | 403 => Err(QbitError::Unauthorized),
        _ => Err(QbitError::Unreachable),
    }
}

/// Reads active Chromium downloads from a single `History` SQLite database in-place (`open_frozen`).
/// Only reads `current_path, target_path, received_bytes, total_bytes WHERE state=0` — never URLs or visits.
fn read_chromium_db(path: &Path, browser: &str) -> Vec<Seen> {
    let Some(db) = Db::open_frozen(path) else { return vec![] };
    let Some(rows) = db.rows(c"SELECT current_path,target_path,received_bytes,total_bytes FROM downloads WHERE state=0", 0) else { return vec![] };
    rows.into_iter()
        .filter_map(|r| {
            if r.len() < 4 {
                return None;
            }
            let current = r[0].trim();
            let target = r[1].trim();
            if current.is_empty() || !Path::new(current).is_file() {
                return None;
            }
            let received = r[2].trim().parse::<i64>().ok().and_then(|v| (v >= 0).then_some(v as u64));
            let total = r[3].trim().parse::<i64>().ok().and_then(|v| (v > 0).then_some(v as u64));
            // Reject inconsistent received > total.
            if let (Some(d), Some(t)) = (received, total) {
                if d > t {
                    return None;
                }
            }
            let name = file_name(if !target.is_empty() { target } else { current }).filter(|n| !unconfirmed(n));
            let folder = parent_dir(if !target.is_empty() { target } else { current });
            Some(Seen {
                key: norm_path(current),
                source: Source::Chromium,
                name,
                done: received,
                total,
                speed: None,
                left: None,
                folder,
                path: Some(current.to_string()),
                paused: false,
                failed: false,
                confirmed: true,
                browser: Some(browser.to_string()),
            })
        })
        .collect()
}

/// Discovers Chromium `User Data` profile folders and Opera folders.
fn chromium_profiles() -> Vec<(PathBuf, &'static str)> {
    let mut out = vec![];
    if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        let roots = [
            (r"Google\Chrome\User Data", "Chrome"),
            (r"Microsoft\Edge\User Data", "Edge"),
            (r"BraveSoftware\Brave-Browser\User Data", "Brave"),
            (r"Vivaldi\User Data", "Vivaldi"),
            (r"Chromium\User Data", "Chromium"),
        ];
        for (rel, label) in roots {
            let root = local.join(rel);
            let Ok(rd) = std::fs::read_dir(&root) else { continue };
            for entry in rd.flatten() {
                let p = entry.path();
                if p.is_dir() && p.join("History").is_file() {
                    out.push((p, label));
                }
            }
        }
    }
    if let Some(roaming) = std::env::var_os("APPDATA").map(PathBuf::from) {
        for (rel, label) in [(r"Opera Software\Opera Stable", "Opera"), (r"Opera Software\Opera GX Stable", "Opera GX")] {
            let p = roaming.join(rel);
            if p.join("History").is_file() {
                out.push((p, label));
            }
        }
    }
    out
}

/// Discovers Firefox profile folders via `profiles.ini` (classic and Microsoft Store package).
fn firefox_profile_dirs() -> Vec<PathBuf> {
    let mut bases = vec![];
    if let Some(roaming) = std::env::var_os("APPDATA").map(PathBuf::from) {
        bases.push(roaming.join(r"Mozilla\Firefox"));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        if let Ok(rd) = std::fs::read_dir(local.join("Packages")) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if name.starts_with("Mozilla.Firefox_") {
                    bases.push(e.path().join(r"LocalCache\Roaming\Mozilla\Firefox"));
                }
            }
        }
    }
    let mut out = vec![];
    let mut seen = HashSet::new();
    for base in bases {
        let Some(ini) = read_up_to(&base.join("profiles.ini"), 64 << 10) else { continue };
        for (rel, is_rel) in firefox_profiles(&ini) {
            let p = if is_rel { base.join(rel.replace('/', "\\")) } else { PathBuf::from(rel) };
            if p.is_dir() && seen.insert(norm_path(&p.to_string_lossy())) {
                out.push(p);
            }
        }
    }
    out
}

fn read_firefox_json(path: &Path) -> Vec<Seen> {
    let Some(text) = read_up_to(path, RECORD_LIMIT) else { return vec![] };
    firefox(&text).into_iter().filter(|r| r.path.as_deref().is_some_and(|p| Path::new(p).is_file())).collect()
}

fn read_steam_all() -> Vec<Seen> {
    let mut out = vec![];
    let mut seen = HashSet::new();
    for lib in steam_libs() {
        let dir = lib.join("steamapps");
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !(name.starts_with("appmanifest_") && name.ends_with(".acf")) {
                continue;
            }
            let Some(text) = read_up_to(&entry.path(), ACF_LIMIT) else { continue };
            if let Some(s) = steam(&text) {
                if seen.insert(s.key.clone()) {
                    out.push(s);
                }
            }
        }
    }
    out
}

struct Worker {
    cfg: TransfersCfg,
    qbit_key: Option<String>,
    post: Post<Now>,
    stop: Arc<AtomicBool>,
    wake: Arc<Wake>,
    card_open: bool,
    tracker: Tracker,
    default_downloads: Option<PathBuf>,
    local_watches: Vec<DirWatch>,
    missing_local: Vec<PathBuf>,
    net_watcher: Option<NetWatcher>,
    net_partials: HashMap<PathBuf, NetSnapshot>,
    steam_watch: Option<SteamWatch>,
    /// Map norm_path -> PathBuf for currently known partial files in watched folders.
    partials: HashMap<String, PathBuf>,
    /// Known final target path from browser records, keyed by partial norm_path.
    record_targets: HashMap<String, String>,
    /// Last browser records read.
    records: Vec<Seen>,
    records_dirs: Vec<PathBuf>,
    records_schedule: Vec<Instant>,
    last_records: Option<Instant>,
    steam_items: Vec<Seen>,
    qbit_items: Vec<Seen>,
    qbit_error: Option<QbitError>,
    next_qbit: Instant,
    next_measure: Option<Instant>,
    next_reopen: Instant,
    next_steam: Option<Instant>,
    last_sent: Vec<Transfer>,
    last_qbit_err: Option<QbitError>,
    /// Keys of Steam/qBit items currently active, for completion detection.
    prev_external: HashMap<String, (String, Option<String>, Option<u64>, Source)>,
    /// Keys of folder partials previously seen (non-seeded/active), for completion detection.
    prev_partials: HashMap<String, (PathBuf, Option<String>, Option<u64>)>,
}

impl Worker {
    fn new(cfg: TransfersCfg, qbit_key: Option<String>, post: Post<Now>, stop: Arc<AtomicBool>, wake: Arc<Wake>) -> Self {
        let now = Instant::now();
        let default_downloads = known_dir(&FOLDERID_Downloads);
        let mut w = Self {
            cfg,
            qbit_key,
            post,
            stop,
            wake,
            card_open: false,
            tracker: Tracker::default(),
            default_downloads,
            local_watches: vec![],
            missing_local: vec![],
            net_watcher: None,
            net_partials: HashMap::new(),
            steam_watch: None,
            partials: HashMap::new(),
            record_targets: HashMap::new(),
            records: vec![],
            records_dirs: vec![],
            records_schedule: vec![],
            last_records: None,
            steam_items: vec![],
            qbit_items: vec![],
            qbit_error: None,
            next_qbit: now,
            next_measure: None,
            next_reopen: now + Duration::from_secs(30),
            next_steam: None,
            last_sent: vec![],
            last_qbit_err: None,
            prev_external: HashMap::new(),
            prev_partials: HashMap::new(),
        };
        w.setup_sources(true);
        w
    }

    fn desired_dirs(&self) -> Vec<PathBuf> {
        let mut out = vec![];
        let mut seen = HashSet::new();
        let mut push = |p: PathBuf| {
            let k = norm_path(&p.to_string_lossy());
            if !k.is_empty() && seen.insert(k) {
                out.push(p);
            }
        };
        if self.cfg.folders {
            if let Some(d) = &self.default_downloads {
                push(d.clone());
            }
        }
        for e in &self.cfg.extra {
            push(PathBuf::from(e));
        }
        if self.cfg.records {
            for d in &self.records_dirs {
                push(d.clone());
            }
        }
        out
    }

    fn discover_record_dirs(&mut self) {
        self.records_dirs.clear();
        if !self.cfg.records {
            return;
        }
        for (prof, _) in chromium_profiles() {
            if let Some(t) = read_up_to(&prof.join("Preferences"), 2 << 20) {
                if let Some(d) = download_dir(&t) {
                    self.records_dirs.push(PathBuf::from(d));
                }
            }
        }
        for prof in firefox_profile_dirs() {
            if let Some(t) = read_up_to(&prof.join("prefs.js"), 512 << 10) {
                if let Some(d) = firefox_dir(&t) {
                    self.records_dirs.push(PathBuf::from(d));
                }
            }
        }
    }

    fn setup_sources(&mut self, seed: bool) {
        self.local_watches.clear();
        self.missing_local.clear();
        self.net_watcher = None;
        self.net_partials.clear();
        self.steam_watch = None;
        self.partials.clear();
        self.record_targets.clear();
        self.records.clear();
        self.steam_items.clear();
        self.qbit_items.clear();
        self.qbit_error = None;
        self.records_schedule.clear();

        self.discover_record_dirs();

        let mut net_dirs = vec![];
        for dir in self.desired_dirs() {
            if is_remote(&dir) {
                net_dirs.push(dir);
            } else if self.local_watches.len() < MAX_LOCAL_DIRS {
                match DirWatch::open(dir.clone()) {
                    Some(w) => {
                        self.partials.extend(scan_partials(&w.dir));
                        self.local_watches.push(w);
                    }
                    None => self.missing_local.push(dir),
                }
            }
        }
        if !net_dirs.is_empty() {
            self.net_watcher = Some(NetWatcher::start(net_dirs, self.wake.clone()));
        }
        if self.cfg.steam {
            self.steam_watch = SteamWatch::open();
            self.steam_items = read_steam_all();
        }
        if self.cfg.records {
            self.read_records();
        }
        if self.cfg.qbit {
            self.next_qbit = Instant::now();
        }
        if seed {
            let now = Instant::now();
            let existing: Vec<Seen> = self.partials.iter().map(|(k, p)| self.folder_seen(k, p, file_size(p))).collect();
            self.tracker.seed(now, existing);
        }
        self.measure(vec![]);
    }

    fn folder_seen(&self, key: &str, path: &Path, size: Option<u64>) -> Seen {
        let fname = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let name = (!unconfirmed(&fname)).then(|| strip_partial(&fname));
        let folder = path.parent().map(|p| p.to_string_lossy().into_owned());
        Seen {
            key: key.to_string(),
            source: Source::Folder,
            name,
            done: size,
            total: None,
            speed: None,
            left: None,
            folder,
            path: Some(path.to_string_lossy().into_owned()),
            paused: false,
            failed: false,
            confirmed: false,
            browser: None,
        }
    }

    fn schedule_record_reads(&mut self, now: Instant) {
        if !self.cfg.records {
            return;
        }
        self.records_schedule = RECORD_RETRY_SECS.iter().map(|s| now + Duration::from_secs(*s)).collect();
    }

    fn read_records(&mut self) {
        if !self.cfg.records {
            self.records.clear();
            return;
        }
        let mut all = vec![];
        for (prof, label) in chromium_profiles() {
            all.extend(read_chromium_db(&prof.join("History"), label));
        }
        for prof in firefox_profile_dirs() {
            all.extend(read_firefox_json(&prof.join("downloads.json")));
        }
        for r in &all {
            if let (Some(part), Some(name), Some(dir)) = (&r.path, &r.name, &r.folder) {
                let target = PathBuf::from(dir).join(name);
                self.record_targets.insert(norm_path(part), target.to_string_lossy().into_owned());
            }
        }
        self.records = all;
        self.last_records = Some(Instant::now());
    }

    fn in_default_downloads(&self, path: &Path) -> bool {
        let Some(dl) = &self.default_downloads else { return false };
        let Some(parent) = path.parent() else { return false };
        norm_path(&parent.to_string_lossy()) == norm_path(&dl.to_string_lossy())
    }

    fn rescan_local(&mut self, dir: &Path) {
        let prefix = norm_path(&dir.to_string_lossy());
        self.partials.retain(|_, p| p.parent().is_none_or(|par| norm_path(&par.to_string_lossy()) != prefix));
        self.partials.extend(scan_partials(dir));
    }

    fn measure(&mut self, renamed: Vec<(String, PathBuf)>) {
        let now = Instant::now();
        let mut done = vec![];
        let mut renamed_keys = HashSet::new();

        // Direct rename completions from ReadDirectoryChangesW.
        for (name, path) in renamed {
            if let Some(sz) = file_size(&path).filter(|&s| s > 0) {
                let in_dl = self.in_default_downloads(&path);
                renamed_keys.insert(norm_path(&path.to_string_lossy()));
                done.push(Finished {
                    name,
                    path: Some(path.to_string_lossy().into_owned()),
                    folder: path.parent().map(|p| p.to_string_lossy().into_owned()),
                    bytes: Some(sz),
                    source: Source::Folder,
                    in_downloads: in_dl,
                });
            }
        }

        // Gather live folder partials (local + remote cache).
        let mut all_partials: Vec<(String, PathBuf, Option<u64>)> = vec![];
        for (k, p) in &self.partials {
            all_partials.push((k.clone(), p.clone(), file_size(p)));
        }
        for map in self.net_partials.values() {
            for (k, (p, sz)) in map {
                all_partials.push((k.clone(), p.clone(), *sz));
            }
        }
        let current_keys: HashSet<String> = all_partials.iter().map(|x| x.0.clone()).collect();

        // Check vanished partials that weren't reported via rename (e.g. network poll, or record target).
        let vanished: Vec<_> = self.prev_partials.iter().filter(|(k, _)| !current_keys.contains(*k)).map(|(k, v)| (k.clone(), v.clone())).collect();
        for (k, (old_path, old_name, _)) in vanished {
            let candidate = self.record_targets.remove(&k).map(PathBuf::from).or_else(|| {
                let fname = old_path.file_name()?.to_string_lossy().into_owned();
                let final_name = strip_partial(&fname);
                (final_name != fname && !unconfirmed(&final_name)).then(|| old_path.parent().map(|d| d.join(final_name))).flatten()
            });
            if let Some(final_path) = candidate {
                let fk = norm_path(&final_path.to_string_lossy());
                if !renamed_keys.contains(&fk) {
                    if let Some(sz) = file_size(&final_path).filter(|&s| s > 0) {
                        let name = old_name.or_else(|| final_path.file_name().map(|n| n.to_string_lossy().into_owned())).unwrap_or_default();
                        let in_dl = self.in_default_downloads(&final_path);
                        done.push(Finished {
                            name,
                            path: Some(final_path.to_string_lossy().into_owned()),
                            folder: final_path.parent().map(|p| p.to_string_lossy().into_owned()),
                            bytes: Some(sz),
                            source: Source::Folder,
                            in_downloads: in_dl,
                        });
                    }
                }
            }
        }

        let mut folder_seen: Vec<Seen> = all_partials.iter().map(|(k, p, sz)| self.folder_seen(k, p, *sz)).collect();
        if self.cfg.records {
            folder_seen = merge_records(folder_seen, &self.records);
        }

        // Track new partials to trigger record reads.
        let has_new_partial = current_keys.iter().any(|k| !self.prev_partials.contains_key(k));
        if has_new_partial && self.cfg.records {
            self.read_records();
            folder_seen = merge_records(all_partials.iter().map(|(k, p, sz)| self.folder_seen(k, p, *sz)).collect(), &self.records);
            self.schedule_record_reads(now);
        }

        // Remember active partials that are actually shown (not stale leftovers).
        let mut next_prev_partials = HashMap::new();
        for (k, p, sz) in &all_partials {
            let name = folder_seen.iter().find(|s| s.key == *k).and_then(|s| s.name.clone());
            next_prev_partials.insert(k.clone(), (p.clone(), name, *sz));
        }
        self.prev_partials = next_prev_partials;

        let mut combined = folder_seen;
        combined.extend(self.steam_items.iter().cloned());
        combined.extend(self.qbit_items.iter().cloned());

        self.tracker.saw(now, combined);
        let list = self.tracker.list().to_vec();

        // Detect completed Steam / qBittorrent items (disappeared from active list).
        let active_ext: HashMap<String, (String, Option<String>, Option<u64>, Source)> = list
            .iter()
            .filter(|t| matches!(t.source, Source::Steam | Source::Qbit))
            .map(|t| (t.key.clone(), (t.name.clone().unwrap_or_default(), t.folder.clone(), t.total.or(t.done), t.source)))
            .collect();
        for (k, (name, folder, bytes, source)) in &self.prev_external {
            if !active_ext.contains_key(k) && !name.is_empty() && !matches!(source, Source::Qbit) {
                done.push(Finished { name: name.clone(), path: folder.clone(), folder: folder.clone(), bytes: *bytes, source: *source, in_downloads: false });
            }
        }
        self.prev_external = active_ext;

        let active = !list.is_empty() || !all_partials.is_empty();
        self.next_measure = active.then(|| now + Duration::from_secs(if self.card_open { 1 } else { 2 }));
        if !self.steam_items.is_empty() {
            self.next_steam = Some(now + Duration::from_secs(if self.card_open { 2 } else { 5 }));
        } else {
            self.next_steam = None;
        }

        if list != self.last_sent || !done.is_empty() || self.qbit_error != self.last_qbit_err {
            self.last_sent = list.clone();
            self.last_qbit_err = self.qbit_error;
            (self.post)(Now { list, done, qbit_error: self.qbit_error });
        }
    }

    fn run(&mut self, rx: Receiver<Cmd>) {
        while !self.stop.load(Relaxed) {
            let mut handles: Vec<HANDLE> = vec![self.wake.0];
            let local_start = handles.len();
            for w in &self.local_watches {
                handles.push(w.event);
            }
            let steam_idx = self.steam_watch.as_ref().map(|sw| {
                let i = handles.len();
                handles.push(sw.event);
                i
            });

            let timeout = self.next_timeout(Instant::now());
            let r = unsafe { WaitForMultipleObjects(&handles, false, timeout) };
            if self.stop.load(Relaxed) {
                break;
            }
            let idx = r.0.wrapping_sub(WAIT_OBJECT_0.0) as usize;
            let now = Instant::now();
            let mut changed = false;
            let mut renamed = vec![];

            if idx == 0 {
                unsafe {
                    let _ = ResetEvent(self.wake.0);
                }
                while let Ok(cmd) = rx.try_recv() {
                    match cmd {
                        Cmd::Config(cfg, key) => {
                            self.cfg = cfg;
                            self.qbit_key = key;
                            self.setup_sources(false);
                            changed = false;
                        }
                        Cmd::Icon(exe, pct) => {
                            if browser_label(&exe).is_some() {
                                if pct.is_some() {
                                    self.schedule_record_reads(now);
                                }
                                if self.tracker.icon(now, &exe, pct) {
                                    let list = self.tracker.list().to_vec();
                                    self.last_sent = list.clone();
                                    (self.post)(Now { list, done: vec![], qbit_error: self.qbit_error });
                                }
                            }
                        }
                        Cmd::Card(open) => {
                            self.card_open = open;
                            changed = true;
                        }
                        Cmd::Resume => {
                            self.tracker.resume(now);
                            self.setup_sources(false);
                            changed = false;
                        }
                    }
                }
                if let Some(nw) = &self.net_watcher {
                    while let Ok((dir, map)) = nw.rx.try_recv() {
                        self.net_partials.insert(dir, map);
                        changed = true;
                    }
                }
            } else if idx >= local_start && idx < local_start + self.local_watches.len() {
                let wi = idx - local_start;
                match self.local_watches[wi].drain() {
                    Some((rescan, ren)) => {
                        if rescan {
                            let dir = self.local_watches[wi].dir.clone();
                            self.rescan_local(&dir);
                        }
                        renamed.extend(ren);
                        changed = true;
                    }
                    None => {
                        let dead = self.local_watches.remove(wi);
                        self.missing_local.push(dead.dir.clone());
                        changed = true;
                    }
                }
            } else if Some(idx) == steam_idx {
                if let Some(sw) = &self.steam_watch {
                    if !sw.arm() {
                        self.steam_watch = None;
                    }
                }
                self.steam_items = read_steam_all();
                changed = true;
            }

            // Re-open drives that came back.
            if !self.missing_local.is_empty() && now >= self.next_reopen {
                let pending = std::mem::take(&mut self.missing_local);
                for dir in pending {
                    if self.local_watches.len() < MAX_LOCAL_DIRS {
                        match DirWatch::open(dir.clone()) {
                            Some(w) => {
                                self.partials.extend(scan_partials(&w.dir));
                                self.local_watches.push(w);
                                changed = true;
                            }
                            None => self.missing_local.push(dir),
                        }
                    }
                }
                self.next_reopen = now + Duration::from_secs(30);
            }

            // Scheduled browser record reads.
            if self.cfg.records {
                let due = self.records_schedule.iter().any(|t| now >= *t);
                let card_retry = self.card_open
                    && self.last_sent.iter().any(|t| t.total.is_none() && matches!(t.source, Source::Folder | Source::Chromium | Source::Firefox))
                    && self.last_records.is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_secs(10));
                if due || card_retry {
                    self.records_schedule.retain(|t| *t > now);
                    self.read_records();
                    changed = true;
                }
            }

            // Steam periodic check while updating.
            if self.cfg.steam && self.next_steam.is_some_and(|t| now >= t) {
                self.steam_items = read_steam_all();
                changed = true;
            }

            // qBittorrent poll.
            if self.cfg.qbit && now >= self.next_qbit {
                match fetch_qbit(self.cfg.qbit_port, self.qbit_key.as_deref(), is_qbittorrent_pid) {
                    Ok(items) => {
                        let active = !items.is_empty();
                        self.qbit_items = items;
                        self.qbit_error = None;
                        self.next_qbit = now
                            + Duration::from_secs(if active {
                                if self.card_open {
                                    2
                                } else {
                                    5
                                }
                            } else {
                                15
                            });
                    }
                    Err(e) => {
                        self.qbit_items.clear();
                        self.qbit_error = Some(e);
                        self.next_qbit = now + Duration::from_secs(60);
                    }
                }
                changed = true;
            }

            if changed || self.next_measure.is_some_and(|t| now >= t) {
                self.measure(renamed);
            }
        }
    }

    fn next_timeout(&self, now: Instant) -> u32 {
        let mut soonest: Option<Instant> = self.next_measure;
        let mut take = |t: Instant| {
            soonest = Some(match soonest {
                Some(s) => s.min(t),
                None => t,
            });
        };
        if self.cfg.qbit {
            take(self.next_qbit);
        }
        if self.cfg.steam {
            if let Some(t) = self.next_steam {
                take(t);
            }
        }
        if !self.missing_local.is_empty() {
            take(self.next_reopen);
        }
        if self.cfg.records {
            for &t in &self.records_schedule {
                take(t);
            }
            if self.card_open && self.last_sent.iter().any(|t| t.total.is_none() && matches!(t.source, Source::Folder | Source::Chromium | Source::Firefox)) {
                if let Some(last) = self.last_records {
                    take(last + Duration::from_secs(10));
                }
            }
        }
        soonest.map_or(INFINITE, |t| t.saturating_duration_since(now).as_millis().min(u32::MAX as u128 - 1) as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::{c_char, c_int, c_void, CStr, CString};
    use std::net::TcpListener;
    use std::ptr::{null, null_mut};
    use std::sync::mpsc::channel;

    #[link(name = "winsqlite3", kind = "raw-dylib")]
    extern "system" {
        fn sqlite3_open_v2(path: *const c_char, db: *mut *mut c_void, flags: c_int, vfs: *const c_char) -> c_int;
        fn sqlite3_exec(db: *mut c_void, sql: *const c_char, cb: *const c_void, arg: *mut c_void, err: *mut *mut c_char) -> c_int;
        fn sqlite3_close(db: *mut c_void) -> c_int;
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("bar-transfers-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn partial_grows_then_completes_and_stop_is_immediate() {
        let dir = temp_dir("watch");
        let (tx, rx) = channel();
        let cfg = TransfersCfg { on: true, folders: false, records: false, steam: false, qbit: false, extra: vec![dir.to_string_lossy().into_owned()], ..Default::default() };
        let handle = start(
            cfg,
            None,
            Arc::new(move |n| {
                let _ = tx.send(n);
            }),
        );
        // Let the worker finish its initial directory scan so the new file is not treated as a pre-existing leftover.
        std::thread::sleep(Duration::from_millis(200));

        let part = dir.join("setup.exe.crdownload");
        let final_file = dir.join("setup.exe");
        std::fs::write(&part, vec![1u8; 4096]).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        std::fs::write(&part, vec![1u8; 8192]).unwrap();

        let mut saw_partial = false;
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && !saw_partial {
            if let Ok(now) = rx.recv_timeout(Duration::from_millis(200)) {
                saw_partial = now.list.iter().any(|t| t.name.as_deref() == Some("setup.exe") && t.percent.is_none());
            }
        }
        assert!(saw_partial, "partial download should appear without fake percent");

        std::fs::rename(&part, &final_file).unwrap();
        let mut saw_done = false;
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && !saw_done {
            if let Ok(now) = rx.recv_timeout(Duration::from_millis(200)) {
                saw_done = now.done.iter().any(|d| d.name == "setup.exe" && d.bytes == Some(8192));
            }
        }
        assert!(saw_done, "renamed download should report completion");

        // Cancelled download disappears without announcement.
        let cancelled = dir.join("dropme.part");
        std::fs::write(&cancelled, vec![2u8; 1024]).unwrap();
        let deadline = Instant::now() + Duration::from_secs(4);
        let mut saw_cancel_part = false;
        while Instant::now() < deadline && !saw_cancel_part {
            if let Ok(now) = rx.recv_timeout(Duration::from_millis(200)) {
                saw_cancel_part = now.list.iter().any(|t| t.name.as_deref() == Some("dropme"));
            }
        }
        assert!(saw_cancel_part);
        std::fs::remove_file(&cancelled).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        while let Ok(now) = rx.try_recv() {
            assert!(!now.done.iter().any(|d| d.name.contains("dropme")), "cancelled file must not announce");
        }

        let t0 = Instant::now();
        handle.stop();
        assert!(t0.elapsed() < Duration::from_secs(2), "stop took too long: {:?}", t0.elapsed());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn key_is_never_written_in_clear_and_seal_failure_keeps_memory_only() {
        let dir = temp_dir("key");
        let file = dir.join(KEY_FILE);
        // Plaintext file must be rejected.
        std::fs::write(&file, b"plaintext-secret").unwrap();
        assert_eq!(load_key_at(&file), None);
        let _ = std::fs::remove_file(&file);

        // When sealing fails (e.g. BAR_HOME or DPAPI unavailable): must return Ok(false) and create no file.
        let saved = save_key_with(&file, "my-api-key-123", |_| None);
        assert!(!saved.unwrap());
        assert!(!file.exists(), "seal failure must not write key to disk");

        // When DPAPI sealing succeeds: file starts with sealed mark and contains no plaintext.
        if save_key_at(&file, "my-api-key-123").unwrap() {
            let raw = std::fs::read(&file).unwrap();
            assert!(raw.starts_with(SEAL_MARK));
            assert!(!raw.windows(14).any(|w| w == b"my-api-key-123"));
            assert_eq!(load_key_at(&file).as_deref(), Some("my-api-key-123"));
        }

        // Invalid keys are refused.
        assert!(save_key_at(&file, "").is_err());
        assert!(save_key_at(&file, "bad\r\nheader").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn chromium_history_reader_filters_bad_and_missing_rows() {
        let dir = temp_dir("chrom");
        let part = dir.join("ok.zip.crdownload");
        std::fs::write(&part, vec![0u8; 500]).unwrap();
        let db_path = dir.join("History");
        let p_str = CString::new(db_path.to_string_lossy().as_bytes()).unwrap();
        let mut db = null_mut();
        assert_eq!(unsafe { sqlite3_open_v2(p_str.as_ptr(), &mut db, 2 | 4, null()) }, 0);
        let sql = format!(
            "CREATE TABLE downloads (current_path TEXT, target_path TEXT, received_bytes INT, total_bytes INT, state INT); \
             INSERT INTO downloads VALUES ('{}', '{}', 250, 1000, 0); \
             INSERT INTO downloads VALUES ('{}', '{}', 1500, 1000, 0); \
             INSERT INTO downloads VALUES ('{}', '{}', 10, 100, 0); \
             INSERT INTO downloads VALUES ('{}', '{}', 50, 50, 1);",
            part.to_string_lossy().replace('\'', "''"),
            dir.join("ok.zip").to_string_lossy().replace('\'', "''"),
            part.to_string_lossy().replace('\'', "''"),
            dir.join("bad.zip").to_string_lossy().replace('\'', "''"),
            dir.join("missing.crdownload").to_string_lossy().replace('\'', "''"),
            dir.join("missing.zip").to_string_lossy().replace('\'', "''"),
            part.to_string_lossy().replace('\'', "''"),
            dir.join("done.zip").to_string_lossy().replace('\'', "''"),
        );
        let csql = CString::new(sql).unwrap();
        assert_eq!(unsafe { sqlite3_exec(db, CStr::as_ptr(&csql), null(), null_mut(), null_mut()) }, 0);
        unsafe { sqlite3_close(db) };

        let rows = read_chromium_db(&db_path, "Chrome");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].name.as_deref(), Some("ok.zip"));
        assert_eq!((rows[0].done, rows[0].total), (Some(250), Some(1000)));
        assert_eq!(rows[0].browser.as_deref(), Some("Chrome"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn qbit_refuses_to_send_key_to_other_program() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        // Our test runner is not qbittorrent.exe, so fetch_qbit must refuse BEFORE connecting.
        assert_eq!(fetch_qbit(port, Some("secret-key"), is_qbittorrent_pid), Err(QbitError::WrongProgram));
        drop(listener);
        assert_eq!(fetch_qbit(port, Some("secret-key"), is_qbittorrent_pid), Err(QbitError::Unreachable));
        assert_eq!(fetch_qbit(0, Some("secret-key"), is_qbittorrent_pid), Err(QbitError::BadPort));
    }

    #[test]
    fn qbit_accepts_mock_server_when_pid_check_passes() {
        use std::io::{Read, Write};
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let srv = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut req = [0u8; 1024];
            let n = sock.read(&mut req).unwrap();
            let text = String::from_utf8_lossy(&req[..n]);
            assert!(text.contains("Authorization: Bearer test-token"), "{text}");
            let body = r#"[{"hash":"aa","name":"arch.iso","completed":500,"size":1000,"dlspeed":50,"eta":10,"save_path":"D:\\ISO","state":"downloading"}]"#;
            let resp = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            sock.write_all(resp.as_bytes()).unwrap();
        });
        let items = fetch_qbit(port, Some("test-token"), |_| true).unwrap();
        srv.join().unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].name.as_deref(), Some("arch.iso"));
        assert_eq!((items[0].done, items[0].total, items[0].speed, items[0].left), (Some(500), Some(1000), Some(50), Some(10)));
    }
}
