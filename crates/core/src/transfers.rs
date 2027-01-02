//! Downloads that are still coming: settings, pure parsers, progress tracker and display helpers.
use crate::feeds::vdf;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

const PARTIAL_EXTS: [&str; 7] = [".crdownload", ".part", ".partial", ".opdownload", ".download", ".!ut", ".!qb"];
const SPEED_WINDOW: Duration = Duration::from_secs(10);
const ETA_MIN: Duration = Duration::from_secs(5);
const STALL_AFTER: Duration = Duration::from_secs(15);
const DROP_AFTER: Duration = Duration::from_secs(120);
const JUMP_MIN_BYTES: u64 = 50 * 1024 * 1024;
const JUMP_MAX_DT: f64 = 2.5;
const JUMP_RATE: f64 = 300_000_000.0;
const MAX_EXTRA: usize = 16;
const QBIT_ETA_UNKNOWN: i64 = 8_640_000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TransfersCfg {
    pub on: bool,
    pub folders: bool,
    pub records: bool,
    pub steam: bool,
    pub qbit: bool,
    pub qbit_port: u16,
    pub extra: Vec<String>,
}
impl Default for TransfersCfg {
    fn default() -> Self {
        Self { on: false, folders: true, records: false, steam: true, qbit: false, qbit_port: 8080, extra: vec![] }
    }
}
impl TransfersCfg {
    /// Brings what somebody wrote into the file by hand back to what can be used.
    pub fn repair(&mut self) {
        if self.qbit_port == 0 {
            self.qbit_port = 8080;
        }
        let mut seen = HashSet::new();
        self.extra.retain_mut(|s| {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                return false;
            }
            if trimmed.len() != s.len() {
                *s = trimmed.to_string();
            }
            seen.insert(norm_path(s))
        });
        self.extra.truncate(MAX_EXTRA);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    Folder,
    Chromium,
    Firefox,
    Steam,
    Qbit,
    Icon,
}
impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Source::Folder => "Folder",
            Source::Chromium | Source::Firefox | Source::Icon => "Browser",
            Source::Steam => "Steam",
            Source::Qbit => "qBittorrent",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Going,
    Stalled,
    Paused,
    Failed,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Seen {
    pub key: String,
    pub source: Source,
    pub name: Option<String>,
    pub done: Option<u64>,
    pub total: Option<u64>,
    pub speed: Option<u64>,
    pub left: Option<u64>,
    pub folder: Option<String>,
    pub path: Option<String>,
    pub paused: bool,
    pub failed: bool,
    /// True when the filename is confirmed safe to show in the pill (browser record, Steam, qBittorrent).
    pub confirmed: bool,
    /// Known browser label (e.g. "Chrome") for icon progress correlation.
    pub browser: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Transfer {
    pub key: String,
    pub source: Source,
    pub name: Option<String>,
    pub done: Option<u64>,
    pub total: Option<u64>,
    pub percent: Option<u8>,
    pub speed: Option<u64>,
    pub left: Option<u64>,
    pub folder: Option<String>,
    pub path: Option<String>,
    pub state: State,
    pub confirmed: bool,
    /// For `Source::Icon`, how many active downloads this browser progress covers (0 = unknown count).
    pub count: u32,
}

/// Never invents a percentage: `None` when total is absent, zero, or smaller than `done`.
pub fn percent(done: Option<u64>, total: Option<u64>) -> Option<u8> {
    let (d, t) = (done?, total?);
    if t == 0 || d > t {
        return None;
    }
    Some(((d as u128 * 100) / t as u128).min(100) as u8)
}

pub fn partial(name: &str) -> bool {
    let low = name.to_lowercase();
    PARTIAL_EXTS.iter().any(|e| low.ends_with(e))
}

/// Strips a trailing partial-download extension (`.crdownload`, `.part`, etc.).
pub fn strip_partial(name: &str) -> String {
    let low = name.to_lowercase();
    for ext in PARTIAL_EXTS {
        if low.ends_with(ext) {
            return name[..name.len() - ext.len()].to_string();
        }
    }
    name.to_string()
}

/// True for placeholder names created before a browser confirms the final filename.
pub fn unconfirmed(name: &str) -> bool {
    let base = strip_partial(name.trim());
    let low = base.trim().to_lowercase();
    low.is_empty() || low.starts_with("unconfirmed ") || low.starts_with("non confirmé ") || low.starts_with('.')
}

/// Normalizes a Windows path for deduplication and matching across sources.
pub fn norm_path(p: &str) -> String {
    p.trim().replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

/// Returns the filename component of a Windows or POSIX path.
pub fn file_name(path: &str) -> Option<String> {
    let p = path.trim().replace('/', "\\");
    let name = p.rsplit('\\').next()?.trim();
    (!name.is_empty()).then(|| name.to_string())
}

/// Returns the parent directory of a Windows or POSIX path.
pub fn parent_dir(path: &str) -> Option<String> {
    let p = path.trim().replace('/', "\\");
    let trimmed = p.trim_end_matches('\\');
    let idx = trimmed.rfind('\\')?;
    let dir = &trimmed[..idx];
    if dir.ends_with(':') {
        Some(format!("{dir}\\"))
    } else if !dir.is_empty() {
        Some(dir.to_string())
    } else {
        None
    }
}

/// Maps a browser executable name or path to a short display label.
pub fn browser_label(exe: &str) -> Option<&'static str> {
    let name = file_name(exe)?.to_lowercase();
    match name.as_str() {
        "chrome.exe" => Some("Chrome"),
        "msedge.exe" => Some("Edge"),
        "firefox.exe" => Some("Firefox"),
        "brave.exe" => Some("Brave"),
        "vivaldi.exe" => Some("Vivaldi"),
        "opera.exe" => Some("Opera"),
        "opera_gx.exe" => Some("Opera GX"),
        "chromium.exe" => Some("Chromium"),
        "zen.exe" => Some("Zen"),
        "waterfox.exe" => Some("Waterfox"),
        "librewolf.exe" => Some("LibreWolf"),
        "arc.exe" => Some("Arc"),
        _ => None,
    }
}

/// Truncates a long filename in the middle so the extension stays visible.
pub fn shorten_middle(name: &str, max_chars: usize) -> String {
    let chars: Vec<char> = name.chars().collect();
    if chars.len() <= max_chars || max_chars < 8 {
        return name.to_string();
    }
    let ext_len = name.rfind('.').map(|i| name[i..].chars().count()).filter(|&n| (2..=12).contains(&n) && n + 4 < max_chars).unwrap_or(0);
    let tail_len = (ext_len + 4).min(max_chars / 2);
    let head_len = max_chars.saturating_sub(tail_len + 1);
    let mut out: String = chars[..head_len].iter().collect();
    out.push('…');
    out.extend(&chars[chars.len() - tail_len..]);
    out
}

/// Parses Firefox `downloads.json` keeping only target paths, state and totalBytes (never source URLs).
pub fn firefox(json: &str) -> Vec<Seen> {
    #[derive(Deserialize)]
    struct FfFile {
        #[serde(default)]
        list: Vec<FfEntry>,
    }
    #[derive(Deserialize)]
    struct FfEntry {
        #[serde(default)]
        target: FfTarget,
        #[serde(default, rename = "totalBytes")]
        total_bytes: Option<i64>,
        #[serde(default)]
        succeeded: bool,
        #[serde(default)]
        canceled: bool,
        #[serde(default)]
        stopped: bool,
        #[serde(default)]
        error: Option<serde_json::Value>,
        #[serde(default, rename = "hasPartialData")]
        has_partial_data: bool,
    }
    #[derive(Default, Deserialize)]
    struct FfTarget {
        #[serde(default)]
        path: String,
        #[serde(default, rename = "partFilePath")]
        part_file_path: String,
    }

    let Ok(parsed) = serde_json::from_str::<FfFile>(json) else { return vec![] };
    parsed
        .list
        .into_iter()
        .filter_map(|e| {
            if e.succeeded || e.canceled || e.target.path.trim().is_empty() {
                return None;
            }
            let total = e.total_bytes.and_then(|v| (v > 0).then_some(v as u64));
            let active_path = if !e.target.part_file_path.trim().is_empty() { e.target.part_file_path.trim() } else { e.target.path.trim() };
            let name = file_name(&e.target.path).filter(|n| !unconfirmed(n));
            let folder = parent_dir(&e.target.path);
            let failed = e.error.as_ref().is_some_and(|v| !v.is_null());
            let paused = !failed && e.stopped && e.has_partial_data;
            Some(Seen {
                key: norm_path(active_path),
                source: Source::Firefox,
                name,
                done: None,
                total,
                speed: None,
                left: None,
                folder,
                path: Some(active_path.to_string()),
                paused,
                failed,
                confirmed: true,
                browser: Some("Firefox".into()),
            })
        })
        .collect()
}

/// Parses a Steam `appmanifest_*.acf` file. Returns `Some` only when an install or update is active.
/// The caller's `Tracker` still hides Steam percentage unless `BytesDownloaded` actually moves.
pub fn steam(acf: &str) -> Option<Seen> {
    const UPDATE_RUNNING: u32 = 256;
    const UPDATE_PAUSED: u32 = 512;
    const UPDATE_STARTED: u32 = 1024;
    const UNINSTALLING: u32 = 2048;
    const DOWNLOADING: u32 = 131_072;
    const STAGING: u32 = 262_144;
    const COMMITTING: u32 = 524_288;
    const ACTIVE_MASK: u32 = UPDATE_RUNNING | UPDATE_PAUSED | UPDATE_STARTED | DOWNLOADING | STAGING | COMMITTING;

    let id = vdf(acf, "appid").into_iter().next()?.trim().to_string();
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let flags: u32 = vdf(acf, "StateFlags").into_iter().next()?.trim().parse().ok()?;
    if flags & UNINSTALLING != 0 || flags & ACTIVE_MASK == 0 {
        return None;
    }
    let name = vdf(acf, "name").into_iter().next().unwrap_or_default().trim().to_string();
    if name.is_empty() || name.starts_with("Steamworks") {
        return None;
    }
    let num = |k: &str| vdf(acf, k).into_iter().next().and_then(|s| s.trim().parse::<u64>().ok());
    let total = num("BytesToDownload").filter(|&v| v > 0);
    let done = num("BytesDownloaded").filter(|&d| total.is_some_and(|t| d <= t));
    let paused = flags & UPDATE_PAUSED != 0;
    Some(Seen {
        key: format!("steam:{id}"),
        source: Source::Steam,
        name: Some(name),
        done,
        total,
        speed: None,
        left: None,
        folder: None,
        path: None,
        paused,
        failed: false,
        confirmed: true,
        browser: None,
    })
}

/// Parses qBittorrent `/api/v2/torrents/info?filter=downloading` JSON.
/// Drops tracker/magnet fields and treats `eta >= 8640000` (or negative) as unknown.
pub fn qbit(json: &str) -> Vec<Seen> {
    #[derive(Deserialize)]
    struct QbTorrent {
        #[serde(default)]
        hash: String,
        #[serde(default)]
        name: String,
        #[serde(default)]
        completed: Option<u64>,
        #[serde(default)]
        size: Option<u64>,
        #[serde(default)]
        total_size: Option<u64>,
        #[serde(default)]
        amount_left: Option<u64>,
        #[serde(default)]
        dlspeed: Option<i64>,
        #[serde(default)]
        eta: Option<i64>,
        #[serde(default)]
        save_path: String,
        #[serde(default)]
        state: String,
    }

    let Ok(items) = serde_json::from_str::<Vec<QbTorrent>>(json) else { return vec![] };
    items
        .into_iter()
        .filter_map(|t| {
            let hash = t.hash.trim();
            if hash.is_empty() {
                return None;
            }
            let total = t.size.filter(|&v| v > 0).or_else(|| t.total_size.filter(|&v| v > 0));
            let done = t.completed.filter(|&d| total.is_none_or(|tot| d <= tot)).or_else(|| total.zip(t.amount_left).and_then(|(tot, left)| tot.checked_sub(left)));
            let speed = t.dlspeed.and_then(|s| (s >= 0).then_some(s as u64));
            let left = t.eta.and_then(|e| (0..QBIT_ETA_UNKNOWN).contains(&e).then_some(e as u64));
            let paused = matches!(t.state.as_str(), "pausedDL" | "stoppedDL" | "queuedDL");
            let failed = matches!(t.state.as_str(), "error" | "missingFiles");
            let name = (!t.name.trim().is_empty()).then(|| t.name.trim().to_string());
            let folder = (!t.save_path.trim().is_empty()).then(|| t.save_path.trim().to_string());
            Some(Seen { key: format!("qbit:{}", hash.to_lowercase()), source: Source::Qbit, name, done, total, speed, left, folder, path: None, paused, failed, confirmed: true, browser: None })
        })
        .collect()
}

/// Reads `download.default_directory` from a Chromium `Preferences` JSON file.
pub fn download_dir(chromium_prefs: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(chromium_prefs).ok()?;
    let dir = v.get("download")?.get("default_directory")?.as_str()?.trim();
    (!dir.is_empty()).then(|| dir.to_string())
}

/// Reads `browser.download.dir` from a Firefox `prefs.js` file.
pub fn firefox_dir(prefs_js: &str) -> Option<String> {
    for line in prefs_js.lines() {
        let rest = line.trim().strip_prefix("user_pref(")?;
        let rest = rest.trim_start().strip_prefix("\"browser.download.dir\"")?;
        let rest = rest.trim_start().strip_prefix(',')?;
        let rest = rest.trim_start().strip_suffix(");")?;
        let val: String = serde_json::from_str(rest.trim()).ok()?;
        let trimmed = val.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    None
}

/// Extracts `(path, is_relative)` entries from a Firefox `profiles.ini` file.
pub fn firefox_profiles(profiles_ini: &str) -> Vec<(String, bool)> {
    let mut out = vec![];
    let mut in_profile = false;
    let mut path: Option<String> = None;
    let mut is_relative = true;
    let flush = |out: &mut Vec<(String, bool)>, path: &mut Option<String>, is_relative: &mut bool| {
        if let Some(p) = path.take().filter(|s| !s.trim().is_empty()) {
            out.push((p, *is_relative));
        }
        *is_relative = true;
    };
    for line in profiles_ini.lines() {
        let line = line.trim();
        if line.starts_with('[') && line.ends_with(']') {
            if in_profile {
                flush(&mut out, &mut path, &mut is_relative);
            }
            in_profile = line[1..line.len() - 1].starts_with("Profile");
        } else if in_profile {
            if let Some(v) = line.strip_prefix("Path=") {
                path = Some(v.trim().to_string());
            } else if let Some(v) = line.strip_prefix("IsRelative=") {
                is_relative = v.trim() != "0";
            }
        }
    }
    if in_profile {
        flush(&mut out, &mut path, &mut is_relative);
    }
    out
}

/// Pure helper to merge Chromium/Firefox records with live folder partial files.
/// When `records` is enabled:
/// - Matching folder partials adopt the record's confirmed name, total, browser and (for Chromium) received_bytes.
/// - Unmatched folder partials lose their filename (`name: None`, `confirmed: false`) to protect private browsing.
pub fn merge_records(partials: Vec<Seen>, records: &[Seen]) -> Vec<Seen> {
    let mut by_path: HashMap<String, &Seen> = HashMap::new();
    for r in records {
        if let Some(p) = &r.path {
            by_path.insert(norm_path(p), r);
        }
        if let (Some(dir), Some(name)) = (&r.folder, &r.name) {
            let full = format!("{}\\{}", dir.trim_end_matches('\\'), name);
            by_path.entry(norm_path(&full)).or_insert(r);
        }
    }
    partials
        .into_iter()
        .map(|mut p| {
            let found = p.path.as_deref().and_then(|path| by_path.get(&norm_path(path)).copied());
            match found {
                Some(r) => {
                    p.source = r.source;
                    p.name = r.name.clone();
                    p.confirmed = r.name.is_some();
                    p.browser = r.browser.clone();
                    p.paused = r.paused;
                    p.failed = r.failed;
                    if let Some(tot) = r.total.filter(|&t| t > 0) {
                        // Prefer Chromium's received_bytes over disk size (parallel downloads pre-allocate).
                        let done = r.done.or(p.done);
                        if done.is_none_or(|d| d <= tot) {
                            p.total = Some(tot);
                            p.done = done;
                        }
                    } else if let Some(d) = r.done {
                        p.done = Some(d);
                    }
                    if r.folder.is_some() {
                        p.folder = r.folder.clone();
                    }
                }
                None => {
                    // With records enabled, an unmatched partial may come from private browsing: hide its name.
                    p.name = None;
                    p.confirmed = false;
                }
            }
            p
        })
        .collect()
}

struct Entry {
    seen: Seen,
    first_seen: Instant,
    first_done: Option<u64>,
    samples: VecDeque<(Instant, u64)>,
    last_growth: Instant,
    ever_grew: bool,
    seeded: bool,
    hidden_size: bool,
    steam_moved: bool,
}

#[derive(Default)]
pub struct Tracker {
    entries: HashMap<String, Entry>,
    icons: HashMap<String, (u8, Instant)>,
    out: Vec<Transfer>,
}

impl Tracker {
    /// Seeds pre-existing folder partials at startup so stale leftovers are hidden until they actually grow.
    pub fn seed(&mut self, now: Instant, existing: Vec<Seen>) {
        for seen in existing {
            let done = seen.done;
            self.entries.entry(seen.key.clone()).or_insert(Entry {
                seen,
                first_seen: now,
                first_done: done,
                samples: VecDeque::new(),
                last_growth: now,
                ever_grew: false,
                seeded: true,
                hidden_size: false,
                steam_moved: false,
            });
        }
    }

    /// Clears rolling speed samples after wake from sleep so elapsed sleep time never corrupts speeds.
    pub fn resume(&mut self, now: Instant) {
        for e in self.entries.values_mut() {
            e.samples.clear();
            e.last_growth = now;
            e.first_seen = now;
            if let Some(d) = e.seen.done {
                e.samples.push_back((now, d));
            }
        }
        self.rebuild(now);
    }

    /// Updates browser taskbar icon progress. `exe` is e.g. `"chrome.exe"`.
    pub fn icon(&mut self, now: Instant, exe: &str, pct: Option<u8>) -> bool {
        let Some(label) = browser_label(exe) else { return false };
        let prev = self.icons.get(label).map(|x| x.0);
        match pct {
            Some(p) => {
                self.icons.insert(label.to_string(), (p.min(100), now));
            }
            None => {
                self.icons.remove(label);
            }
        }
        if prev != pct.map(|p| p.min(100)) {
            self.rebuild(now);
            true
        } else {
            false
        }
    }

    /// Feeds the complete latest snapshot of active downloads. Returns `true` if the visible list changed.
    pub fn saw(&mut self, now: Instant, all: Vec<Seen>) -> bool {
        let present: HashSet<String> = all.iter().map(|s| s.key.clone()).collect();
        self.entries.retain(|k, _| present.contains(k));

        for s in all {
            match self.entries.get_mut(&s.key) {
                Some(e) => {
                    let prev_done = e.seen.done;
                    let prev_source = e.seen.source;
                    // Record-confirmed bytes cancel a previous folder-size parallel-jump guard.
                    if matches!(s.source, Source::Chromium) && s.done.is_some() {
                        e.hidden_size = false;
                    }
                    if let Some(d) = s.done {
                        match prev_done {
                            Some(p) if d > p => {
                                let last_t = e.samples.back().map_or(e.last_growth, |x| x.0);
                                let dt = now.saturating_duration_since(last_t).as_secs_f64();
                                let delta = d - p;
                                // Parallel downloads (e.g. Edge) can enlarge a partial file far ahead of real reception.
                                if s.source == Source::Folder && prev_source == Source::Folder && delta > JUMP_MIN_BYTES && dt > 0.0 && dt <= JUMP_MAX_DT && (delta as f64 / dt) > JUMP_RATE {
                                    e.hidden_size = true;
                                    e.samples.clear();
                                } else if !e.hidden_size {
                                    e.samples.push_back((now, d));
                                }
                                e.ever_grew = true;
                                e.last_growth = now;
                                if s.source == Source::Steam && e.first_done.is_some_and(|fd| d > fd) {
                                    e.steam_moved = true;
                                }
                            }
                            Some(p) if d < p => {
                                // Restarted or truncated download: reset measurements from new baseline.
                                e.samples.clear();
                                e.samples.push_back((now, d));
                                e.hidden_size = false;
                                e.first_done = Some(d);
                                e.last_growth = now;
                                e.steam_moved = false;
                            }
                            None => {
                                e.samples.push_back((now, d));
                                e.first_done = Some(d);
                            }
                            _ => {}
                        }
                    }
                    while e.samples.front().is_some_and(|(t, _)| now.saturating_duration_since(*t) > SPEED_WINDOW) {
                        e.samples.pop_front();
                    }
                    // Keep the newest anchor point right before window expiry so speed stays smooth.
                    if e.samples.is_empty() {
                        if let Some(d) = s.done.filter(|_| !e.hidden_size) {
                            e.samples.push_back((now, d));
                        }
                    }
                    e.seen = s;
                }
                None => {
                    let mut samples = VecDeque::new();
                    let done = s.done;
                    if let Some(d) = done {
                        samples.push_back((now, d));
                    }
                    self.entries.insert(
                        s.key.clone(),
                        Entry { seen: s, first_seen: now, first_done: done, samples, last_growth: now, ever_grew: false, seeded: false, hidden_size: false, steam_moved: false },
                    );
                }
            }
        }

        let before = self.out.clone();
        self.rebuild(now);
        self.out != before
    }

    pub fn list(&self) -> &[Transfer] {
        &self.out
    }

    fn rebuild(&mut self, now: Instant) {
        let mut items: Vec<(Option<String>, Transfer)> = vec![];
        for e in self.entries.values() {
            let s = &e.seen;
            // Hide stale leftovers that existed before startup unless they grew or a record confirmed them.
            if e.seeded && !e.ever_grew && s.source == Source::Folder && !s.confirmed {
                continue;
            }
            let idle = now.saturating_duration_since(e.last_growth);
            // Drop abandoned folder partials after 2 minutes without growth.
            if s.source == Source::Folder && !s.paused && !s.failed && idle >= DROP_AFTER {
                continue;
            }
            let state = if s.failed {
                State::Failed
            } else if s.paused {
                State::Paused
            } else if matches!(s.source, Source::Folder | Source::Chromium | Source::Firefox) && idle >= STALL_AFTER && (e.ever_grew || now.saturating_duration_since(e.first_seen) >= STALL_AFTER) {
                State::Stalled
            } else {
                State::Going
            };

            let (done, total, pct) = if e.hidden_size && s.source == Source::Folder {
                (None, None, None)
            } else if s.source == Source::Steam && !e.steam_moved {
                // Never show a frozen .acf percentage until BytesDownloaded moves.
                (None, s.total, None)
            } else if s.source == Source::Folder {
                // Folder partial alone NEVER has a percentage.
                (s.done, None, None)
            } else {
                (s.done, s.total, percent(s.done, s.total))
            };

            let (speed, left) = if state != State::Going || (e.hidden_size && s.source == Source::Folder) {
                (None, None)
            } else if s.source == Source::Qbit {
                (s.speed, s.left)
            } else if let (Some(sp), Some(eta)) = (s.speed, s.left) {
                (Some(sp), Some(eta))
            } else {
                let measured = measured_speed(&e.samples);
                let eta = match (measured, done, total, e.samples.front(), e.samples.back()) {
                    (Some(sp), Some(d), Some(t), Some((t0, _)), Some((t1, _))) if sp > 0 && d < t && t1.saturating_duration_since(*t0) >= ETA_MIN => Some((t - d) / sp),
                    _ => None,
                };
                (measured, eta)
            };

            items.push((
                s.browser.clone(),
                Transfer {
                    key: s.key.clone(),
                    source: s.source,
                    name: s.name.clone(),
                    done,
                    total,
                    percent: pct,
                    speed,
                    left,
                    folder: s.folder.clone(),
                    path: s.path.clone(),
                    state,
                    confirmed: s.confirmed,
                    count: 1,
                },
            ));
        }

        // Correlate browser taskbar icon progress:
        // attach ONLY when that browser has a single active download; otherwise add a summary row.
        let mut icon_rows = vec![];
        let mut icon_keys: Vec<_> = self.icons.keys().cloned().collect();
        icon_keys.sort();
        for label in icon_keys {
            let Some(&(pct, _)) = self.icons.get(&label) else { continue };
            let matching: Vec<usize> = items.iter().enumerate().filter(|(_, (b, _))| b.as_deref() == Some(label.as_str())).map(|(i, _)| i).collect();
            if matching.len() == 1 {
                let tr = &mut items[matching[0]].1;
                if tr.percent.is_none() {
                    tr.percent = Some(pct);
                }
            } else {
                icon_rows.push(Transfer {
                    key: format!("icon:{label}"),
                    source: Source::Icon,
                    name: Some(label),
                    done: None,
                    total: None,
                    percent: Some(pct),
                    speed: None,
                    left: None,
                    folder: None,
                    path: None,
                    state: State::Going,
                    confirmed: true,
                    count: matching.len() as u32,
                });
            }
        }

        let mut list: Vec<Transfer> = items.into_iter().map(|(_, t)| t).collect();
        list.extend(icon_rows);
        list.sort_by(|a, b| {
            let rank = |s: Source| match s {
                Source::Icon => 1,
                _ => 0,
            };
            rank(a.source).cmp(&rank(b.source)).then_with(|| a.state_rank().cmp(&b.state_rank())).then_with(|| a.key.cmp(&b.key))
        });
        self.out = list;
    }
}

impl Transfer {
    fn state_rank(&self) -> u8 {
        match self.state {
            State::Going => 0,
            State::Paused => 1,
            State::Stalled => 2,
            State::Failed => 3,
        }
    }
}

fn measured_speed(samples: &VecDeque<(Instant, u64)>) -> Option<u64> {
    let (t0, d0) = samples.front()?;
    let (t1, d1) = samples.back()?;
    let dt = t1.saturating_duration_since(*t0).as_secs_f64();
    if dt < 0.25 || d1 <= d0 {
        return None;
    }
    Some(((d1 - d0) as f64 / dt).round() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder_seen(key: &str, name: &str, done: u64) -> Seen {
        Seen {
            key: key.into(),
            source: Source::Folder,
            name: Some(name.into()),
            done: Some(done),
            total: None,
            speed: None,
            left: None,
            folder: Some(r"C:\Downloads".into()),
            path: Some(format!(r"C:\Downloads\{name}.crdownload")),
            paused: false,
            failed: false,
            confirmed: false,
            browser: None,
        }
    }

    #[test]
    fn nothing_is_on_by_itself() {
        let cfg = TransfersCfg::default();
        assert!(!cfg.on);
        assert!(cfg.folders);
        assert!(!cfg.records);
        assert!(cfg.steam);
        assert!(!cfg.qbit);
        assert_eq!(cfg.qbit_port, 8080);
        assert!(cfg.extra.is_empty());
    }

    #[test]
    fn repair_fixes_port_and_dedups_extra() {
        let mut cfg = TransfersCfg { qbit_port: 0, extra: vec!["  D:\\DL\\ ".into(), "".into(), "d:/dl".into(), "E:\\Games".into()], ..Default::default() };
        cfg.repair();
        assert_eq!(cfg.qbit_port, 8080);
        assert_eq!(cfg.extra, ["D:\\DL\\", "E:\\Games"]);
    }

    #[test]
    fn percent_never_invents_a_value() {
        assert_eq!(percent(None, Some(100)), None);
        assert_eq!(percent(Some(50), None), None);
        assert_eq!(percent(Some(50), Some(0)), None);
        assert_eq!(percent(Some(101), Some(100)), None);
        assert_eq!(percent(Some(0), Some(100)), Some(0));
        assert_eq!(percent(Some(42), Some(100)), Some(42));
        assert_eq!(percent(Some(100), Some(100)), Some(100));
    }

    #[test]
    fn partial_and_unconfirmed_names() {
        for p in ["a.crdownload", "b.PART", "c.opdownload", "d.!ut", "e.!qb", "f.partial", "g.download"] {
            assert!(partial(p), "{p}");
        }
        assert!(!partial("archive.zip") && !partial("report.pdf"));
        assert_eq!(strip_partial("setup.exe.crdownload"), "setup.exe");
        assert!(unconfirmed("Unconfirmed 482913.crdownload"));
        assert!(unconfirmed(".part"));
        assert!(!unconfirmed("ubuntu.iso.part"));
    }

    #[test]
    fn shorten_middle_keeps_extension() {
        let s = shorten_middle("a-very-long-archive-filename-for-testing.tar.gz", 24);
        assert!(s.ends_with(".gz") && s.contains('…') && s.chars().count() <= 24, "{s}");
        assert_eq!(shorten_middle("short.zip", 24), "short.zip");
    }

    #[test]
    fn firefox_parser_drops_source_urls_and_bad_totals() {
        let json = r#"{
            "list": [
                {
                    "source": {"url": "https://secret.example/private?token=123"},
                    "target": {"path": "C:\\DL\\video.mp4", "partFilePath": "C:\\DL\\video.xYz.mp4.part"},
                    "totalBytes": 1000,
                    "succeeded": false,
                    "canceled": false,
                    "stopped": false,
                    "hasPartialData": true
                },
                {
                    "source": {"url": "https://done.example/a"},
                    "target": {"path": "C:\\DL\\done.zip"},
                    "totalBytes": 50,
                    "succeeded": true
                },
                {
                    "source": {"url": "https://unknown.example/b"},
                    "target": {"path": "C:\\DL\\stream.bin", "partFilePath": "C:\\DL\\stream.bin.part"},
                    "totalBytes": -1,
                    "stopped": true,
                    "hasPartialData": true
                }
            ]
        }"#;
        let out = firefox(json);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].name.as_deref(), Some("video.mp4"));
        assert_eq!(out[0].total, Some(1000));
        assert!(!out[0].paused && out[0].confirmed);
        assert_eq!(out[1].name.as_deref(), Some("stream.bin"));
        assert_eq!(out[1].total, None);
        assert!(out[1].paused);
        assert!(!format!("{out:?}").contains("secret.example"));
        assert!(firefox("{truncated").is_empty());
    }

    #[test]
    fn steam_parser_checks_flags_and_handles_bad_input() {
        let installed = "\"AppState\" { \"appid\" \"440\"\n \"name\" \"Team Fortress 2\"\n \"StateFlags\" \"4\"\n \"BytesDownloaded\" \"100\"\n \"BytesToDownload\" \"100\" }";
        assert!(steam(installed).is_none());

        let updating = "\"AppState\"\n{\n\"appid\" \"570\"\n\"name\" \"Dota 2\"\n\"StateFlags\" \"1026\"\n\"BytesDownloaded\" \"50\"\n\"BytesToDownload\" \"200\"\n}";
        let s = steam(updating).unwrap();
        assert_eq!(s.name.as_deref(), Some("Dota 2"));
        assert_eq!((s.done, s.total, s.paused), (Some(50), Some(200), false));

        let paused = "\"AppState\"\n{\n\"appid\" \"570\"\n\"name\" \"Dota 2\"\n\"StateFlags\" \"512\"\n\"BytesDownloaded\" \"500\"\n\"BytesToDownload\" \"200\"\n}";
        let s = steam(paused).unwrap();
        assert!(s.paused && s.done.is_none(), "done > total must be rejected");

        assert!(steam("corrupt").is_none());
    }

    #[test]
    fn qbit_parser_handles_unknown_eta_and_drops_trackers() {
        let json = r#"[
            {"hash":"ABC","name":"linux.iso","completed":500,"size":1000,"amount_left":500,"dlspeed":100,"eta":5,"save_path":"D:\\ISO","state":"downloading","tracker":"http://secret.tracker/announce"},
            {"hash":"DEF","name":"big.tar","completed":10,"size":1000,"dlspeed":0,"eta":8640000,"state":"pausedDL"},
            {"hash":"","name":"skip"}
        ]"#;
        let out = qbit(json);
        assert_eq!(out.len(), 2);
        assert_eq!((out[0].done, out[0].total, out[0].speed, out[0].left, out[0].paused), (Some(500), Some(1000), Some(100), Some(5), false));
        assert_eq!((out[1].left, out[1].paused), (None, true));
        assert!(!format!("{out:?}").contains("secret.tracker"));
        assert!(qbit("not json").is_empty());
    }

    #[test]
    fn browser_download_dirs() {
        assert_eq!(download_dir(r#"{"download":{"default_directory":"D:\\MyDL"}}"#).as_deref(), Some(r"D:\MyDL"));
        assert_eq!(download_dir("{}"), None);
        assert_eq!(firefox_dir("user_pref(\"browser.download.dir\", \"D:\\\\FF\\\\DL\");\n").as_deref(), Some(r"D:\FF\DL"));
        assert_eq!(firefox_dir("user_pref(\"other\", 1);"), None);
        let ini = "[General]\nStartWithLastProfile=1\n[Profile0]\nName=default\nIsRelative=1\nPath=Profiles/abc\n[Profile1]\nIsRelative=0\nPath=E:\\FF\n";
        assert_eq!(firefox_profiles(ini), vec![("Profiles/abc".into(), true), ("E:\\FF".into(), false)]);
    }

    #[test]
    fn stale_seeded_partial_is_hidden_until_it_grows() {
        let t0 = Instant::now();
        let mut tr = Tracker::default();
        tr.seed(t0, vec![folder_seen("old", "old.bin", 1000)]);
        assert!(!tr.saw(t0 + Duration::from_secs(1), vec![folder_seen("old", "old.bin", 1000)]));
        assert!(tr.list().is_empty());
        assert!(tr.saw(t0 + Duration::from_secs(2), vec![folder_seen("old", "old.bin", 2000)]));
        assert_eq!(tr.list().len(), 1);
        assert_eq!(tr.list()[0].percent, None, "folder partial never has a percent");
    }

    #[test]
    fn parallel_jump_hides_size_and_speed_and_resume_resets() {
        let t0 = Instant::now();
        let mut tr = Tracker::default();
        tr.saw(t0, vec![folder_seen("p", "edge.iso", 1024)]);
        tr.saw(t0 + Duration::from_secs(1), vec![folder_seen("p", "edge.iso", 1024 + 400 * 1024 * 1024)]);
        assert_eq!(tr.list()[0].done, None);
        assert_eq!(tr.list()[0].speed, None);
        assert_eq!(tr.list()[0].percent, None);

        // Normal download -> speed, ETA only when total known and stable for 5s, reset on resume.
        let mut tr2 = Tracker::default();
        let steam_seen = |done| Seen {
            key: "steam:1".into(),
            source: Source::Steam,
            name: Some("Game".into()),
            done: Some(done),
            total: Some(1000),
            speed: None,
            left: None,
            folder: None,
            path: None,
            paused: false,
            failed: false,
            confirmed: true,
            browser: None,
        };
        tr2.saw(t0, vec![steam_seen(100)]);
        assert_eq!(tr2.list()[0].percent, None, "frozen steam acf must not show percent");
        tr2.saw(t0 + Duration::from_secs(1), vec![steam_seen(200)]);
        assert_eq!(tr2.list()[0].percent, Some(20), "moving steam acf shows percent");
        assert_eq!(tr2.list()[0].left, None, "needs 5s of stable samples for ETA");
        tr2.saw(t0 + Duration::from_secs(6), vec![steam_seen(700)]);
        assert!(tr2.list()[0].speed.unwrap() > 0);
        assert!(tr2.list()[0].left.is_some());
        tr2.resume(t0 + Duration::from_secs(600));
        assert_eq!(tr2.list()[0].speed, None);
        assert_eq!(tr2.list()[0].left, None);
    }

    #[test]
    fn stall_and_drop_timers() {
        let t0 = Instant::now();
        let mut tr = Tracker::default();
        tr.saw(t0, vec![folder_seen("a", "file.bin", 100)]);
        tr.saw(t0 + Duration::from_secs(16), vec![folder_seen("a", "file.bin", 100)]);
        assert_eq!(tr.list()[0].state, State::Stalled);
        assert_eq!(tr.list()[0].speed, None);
        tr.saw(t0 + Duration::from_secs(121), vec![folder_seen("a", "file.bin", 100)]);
        assert!(tr.list().is_empty());
    }

    #[test]
    fn icon_progress_attaches_only_to_single_download() {
        let t0 = Instant::now();
        let mut tr = Tracker::default();
        let rec = |k: &str| Seen {
            key: k.into(),
            source: Source::Chromium,
            name: Some(format!("{k}.zip")),
            done: None,
            total: None,
            speed: None,
            left: None,
            folder: None,
            path: None,
            paused: false,
            failed: false,
            confirmed: true,
            browser: Some("Chrome".into()),
        };
        tr.saw(t0, vec![rec("a")]);
        tr.icon(t0, "chrome.exe", Some(42));
        assert_eq!(tr.list().len(), 1);
        assert_eq!(tr.list()[0].percent, Some(42));

        tr.saw(t0 + Duration::from_secs(1), vec![rec("a"), rec("b")]);
        assert_eq!(tr.list().len(), 3, "two downloads -> separate icon summary row");
        assert_eq!(tr.list()[0].percent, None);
        assert_eq!(tr.list()[1].percent, None);
        assert_eq!(tr.list()[2].source, Source::Icon);
        assert_eq!(tr.list()[2].percent, Some(42));
        assert_eq!(tr.list()[2].count, 2);
    }

    #[test]
    fn merge_records_hides_unmatched_partials() {
        let p_pub = folder_seen(r"c:\downloads\a.crdownload", "a", 500);
        let p_priv = folder_seen(r"c:\downloads\b.crdownload", "secret-private", 200);
        let rec = Seen {
            key: r"c:\downloads\a.crdownload".into(),
            source: Source::Chromium,
            name: Some("public.iso".into()),
            done: Some(300),
            total: Some(1000),
            speed: None,
            left: None,
            folder: Some(r"C:\Downloads".into()),
            path: Some(r"C:\Downloads\a.crdownload".into()),
            paused: false,
            failed: false,
            confirmed: true,
            browser: Some("Chrome".into()),
        };
        let merged = merge_records(vec![p_pub, p_priv], &[rec]);
        assert_eq!(merged[0].name.as_deref(), Some("public.iso"));
        assert_eq!(merged[0].done, Some(300), "prefers Chromium received_bytes");
        assert_eq!(merged[0].total, Some(1000));
        assert!(merged[0].confirmed);
        assert_eq!(merged[1].name, None, "unmatched partial must hide name");
        assert!(!merged[1].confirmed);
    }
}
