//! Windows and screens in whole pixels, shared by whatever puts windows in their places.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}
impl Area {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Area {
        Area { x, y, w, h }
    }
    pub fn right(self) -> i32 {
        self.x + self.w
    }
    pub fn bottom(self) -> i32 {
        self.y + self.h
    }
    pub fn holds(self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
    pub fn overlaps(self, o: Area) -> bool {
        self.x < o.right() && o.x < self.right() && self.y < o.bottom() && o.y < self.bottom()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    /// The handle Windows has for it right now.
    pub id: isize,
    /// Names the device and where it is plugged in, and survives a restart.
    pub key: String,
    /// What it calls itself. May be empty.
    pub label: String,
    /// The part of it that is there for windows.
    pub room: Area,
    pub scale: f32,
    pub primary: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "what", rename_all = "kebab-case")]
pub enum Target {
    App {
        id: String,
        #[serde(default)]
        args: String,
    },
    Profile {
        app: String,
        program: String,
        #[serde(default)]
        args: Vec<String>,
    },
    Folder {
        path: String,
    },
    File {
        path: String,
    },
    Sites {
        urls: Vec<String>,
    },
}
impl Target {
    /// The app id this target belongs to when matching windows, if any.
    pub fn app_id(&self) -> &str {
        match self {
            Target::App { id, .. } => id,
            Target::Profile { app, .. } => app,
            Target::Folder { .. } | Target::File { .. } | Target::Sites { .. } => "",
        }
    }
    /// Whether this target represents user-typed program arguments.
    pub fn args(&self) -> &str {
        match self {
            Target::App { args, .. } => args,
            _ => "",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Show {
    #[default]
    Normal,
    Maximized,
    Minimized,
}

/// Which virtual desktop a space opens on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OnDesk {
    #[default]
    Here,
    New,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DeskRef {
    pub id: String,
    pub name: String,
    pub index: usize,
}

/// `at`: visible area, counted from the top-left corner of its screen's work area.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Spot {
    pub screen: String,
    #[serde(default)]
    pub label: String,
    pub room: [i32; 2],
    pub scale: f32,
    pub at: Area,
    #[serde(default)]
    pub show: Show,
    #[serde(default)]
    pub desk: DeskRef,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: u32,
    pub target: Target,
    pub name: String,
    #[serde(default)]
    pub spot: Option<Spot>,
    /// First 8 bytes (16 hex chars) of a salted SHA-256 of the window title. Never the title itself.
    #[serde(default)]
    pub mark: String,
    /// True when the window belonged to an elevated (administrator) process.
    #[serde(default)]
    pub elevated: bool,
}

/// Snapshot of a visible window sent to `claim`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    pub hwnd: isize,
    pub pid: u32,
    pub app: String,
    pub folder: String,
    pub title: String,
    pub mark: String,
    pub new: bool,
}

/// A pending item during launch/restore.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Want {
    pub item: usize,
    pub app: String,
    pub pids: Vec<u32>,
    pub launched: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fail {
    Missing,
    Refused,
    NoWindow,
    Elevated,
    OtherDesk,
    Stopped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrowserKind {
    Chromium,
    Firefox,
}

const MIN_WIN_W: i32 = 120;
const MIN_WIN_H: i32 = 80;

/// Compute the target screen index, visible rectangle in virtual desktop coordinates, and whether the original screen was found.
pub fn fit(s: &Spot, all: &[Screen]) -> Option<(usize, Area, bool)> {
    if all.is_empty() {
        return None;
    }
    let by_key = !s.screen.is_empty();
    let idx = (by_key.then(|| all.iter().position(|c| c.key.eq_ignore_ascii_case(&s.screen))).flatten())
        .or_else(|| (!s.label.is_empty()).then(|| all.iter().position(|c| c.label.eq_ignore_ascii_case(&s.label))).flatten())
        .or_else(|| all.iter().position(|c| c.primary))
        .unwrap_or(0);
    let scr = &all[idx];
    let exact_screen = by_key && scr.key.eq_ignore_ascii_case(&s.screen);
    let r = scr.room;
    if r.w <= 0 || r.h <= 0 {
        return Some((idx, r, exact_screen));
    }
    let same_room = s.room[0] == r.w && s.room[1] == r.h;
    let same_scale = (scr.scale - s.scale).abs() < 0.01;
    let (mut x, mut y, mut w, mut h) = if exact_screen && same_room && same_scale {
        (r.x + s.at.x, r.y + s.at.y, s.at.w, s.at.h)
    } else if s.room[0] > 0 && s.room[1] > 0 {
        let kx = r.w as f64 / s.room[0] as f64;
        let ky = r.h as f64 / s.room[1] as f64;
        (r.x + (s.at.x as f64 * kx).round() as i32, r.y + (s.at.y as f64 * ky).round() as i32, (s.at.w as f64 * kx).round() as i32, (s.at.h as f64 * ky).round() as i32)
    } else {
        (r.x + s.at.x, r.y + s.at.y, s.at.w, s.at.h)
    };
    w = w.clamp(MIN_WIN_W.min(r.w), r.w);
    h = h.clamp(MIN_WIN_H.min(r.h), r.h);
    x = x.clamp(r.x, r.right() - w);
    y = y.clamp(r.y, r.bottom() - h);
    Some((idx, Area::new(x, y, w, h), exact_screen))
}

/// Normalize a filesystem path for case-insensitive comparison.
pub fn path_key(p: &str) -> String {
    let mut s = p.trim().replace('/', "\\");
    while s.len() > 3 && s.ends_with('\\') {
        s.pop();
    }
    s.to_lowercase()
}

pub fn same_app(a: &str, b: &str) -> bool {
    !a.is_empty() && !b.is_empty() && a.eq_ignore_ascii_case(b)
}

/// Whether a window title contains the file name (or a distinctive stem) of `path`.
pub fn title_mentions_file(title: &str, path: &str) -> bool {
    let t = title.to_lowercase();
    let name = path.rsplit(['\\', '/']).next().unwrap_or("").trim();
    if name.is_empty() {
        return false;
    }
    if t.contains(&name.to_lowercase()) {
        return true;
    }
    let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
    stem.chars().count() >= 4 && t.contains(&stem.to_lowercase())
}

/// Suggest a recently opened document whose name appears in a window title.
pub fn suggest_recent(title: &str, recent: &[(String, String)]) -> Option<(String, String)> {
    recent.iter().find(|(name, path)| (!name.is_empty() && title_mentions_file(title, name)) || title_mentions_file(title, path)).cloned()
}

/// Match pending items to open windows, from most certain proof to least. Each window and each item is used at most once.
pub fn claim(items: &[Item], wants: &[Want], seen: &[Seen], taken: &[isize]) -> Vec<(usize, isize)> {
    let mut claimed_items = vec![false; wants.len()];
    let mut claimed_hwnds: Vec<isize> = taken.to_vec();
    let mut out = Vec::new();
    let push = |wi: usize, hwnd: isize, ci: &mut [bool], ch: &mut Vec<isize>, o: &mut Vec<(usize, isize)>| {
        ci[wi] = true;
        ch.push(hwnd);
        o.push((wants[wi].item, hwnd));
    };

    // 1. New window of the launched process or one of its descendants.
    for (wi, w) in wants.iter().enumerate() {
        if !w.launched || w.pids.is_empty() || w.item >= items.len() {
            continue;
        }
        if let Some(s) = seen.iter().find(|s| s.new && !claimed_hwnds.contains(&s.hwnd) && w.pids.contains(&s.pid)) {
            push(wi, s.hwnd, &mut claimed_items, &mut claimed_hwnds, &mut out);
        }
    }

    // 2. Folder: same path; File: same app (if known) and file name in title.
    for (wi, w) in wants.iter().enumerate() {
        if claimed_items[wi] {
            continue;
        }
        let Some(item) = items.get(w.item) else { continue };
        let found = match &item.target {
            Target::Folder { path } => {
                let want_p = path_key(path);
                if want_p.is_empty() {
                    None
                } else {
                    seen.iter().find(|s| !claimed_hwnds.contains(&s.hwnd) && !s.folder.is_empty() && path_key(&s.folder) == want_p)
                }
            }
            Target::File { path } => seen.iter().find(|s| !claimed_hwnds.contains(&s.hwnd) && (w.app.is_empty() || same_app(&s.app, &w.app)) && title_mentions_file(&s.title, path)),
            _ => None,
        };
        if let Some(s) = found {
            push(wi, s.hwnd, &mut claimed_items, &mut claimed_hwnds, &mut out);
        }
    }

    // 3. Same app and same salted title mark.
    for (wi, w) in wants.iter().enumerate() {
        if claimed_items[wi] {
            continue;
        }
        let Some(item) = items.get(w.item) else { continue };
        if item.mark.is_empty() {
            continue;
        }
        let app = if w.app.is_empty() { item.target.app_id() } else { w.app.as_str() };
        if let Some(s) = seen.iter().find(|s| !claimed_hwnds.contains(&s.hwnd) && !s.mark.is_empty() && s.mark == item.mark && (app.is_empty() || same_app(&s.app, app))) {
            push(wi, s.hwnd, &mut claimed_items, &mut claimed_hwnds, &mut out);
        }
    }

    // 4. New window of the same app, in launch order.
    for (wi, w) in wants.iter().enumerate() {
        if claimed_items[wi] {
            continue;
        }
        let Some(item) = items.get(w.item) else { continue };
        if matches!(item.target, Target::Folder { .. } | Target::File { .. }) {
            continue;
        }
        let app = if w.app.is_empty() { item.target.app_id() } else { w.app.as_str() };
        if app.is_empty() {
            continue;
        }
        if let Some(s) = seen.iter().find(|s| s.new && !claimed_hwnds.contains(&s.hwnd) && same_app(&s.app, app)) {
            push(wi, s.hwnd, &mut claimed_items, &mut claimed_hwnds, &mut out);
        }
    }

    // 5. Already-open window of the same app (decides "already open" for apps and profiles).
    for (wi, w) in wants.iter().enumerate() {
        if claimed_items[wi] {
            continue;
        }
        let Some(item) = items.get(w.item) else { continue };
        if !matches!(item.target, Target::App { .. } | Target::Profile { .. }) {
            continue;
        }
        let app = if w.app.is_empty() { item.target.app_id() } else { w.app.as_str() };
        if app.is_empty() {
            continue;
        }
        if let Some(s) = seen.iter().find(|s| !s.new && !claimed_hwnds.contains(&s.hwnd) && same_app(&s.app, app)) {
            push(wi, s.hwnd, &mut claimed_items, &mut claimed_hwnds, &mut out);
        }
    }

    out
}

/// Split a command-line string respecting double quotes.
pub fn split_args(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut chars = raw.chars().peekable();
    let mut in_token = false;
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                quoted = !quoted;
                in_token = true;
            }
            '\\' if quoted && chars.peek() == Some(&'"') => {
                cur.push('"');
                chars.next();
            }
            c if c.is_whitespace() && !quoted => {
                if in_token {
                    out.push(std::mem::take(&mut cur));
                    in_token = false;
                }
            }
            _ => {
                cur.push(c);
                in_token = true;
            }
        }
    }
    if in_token {
        out.push(cur);
    }
    out
}

/// Filter browser profile launch arguments against a closed allowlist.
/// Returns `None` if any argument is unknown or looks like a URL/injected flag.
pub fn profile_args(raw: &str) -> Option<Vec<String>> {
    let tokens = split_args(raw.trim());
    if tokens.is_empty() {
        return Some(vec![]);
    }
    const FLAGS: [&str; 4] = ["--profile-directory", "--app-id", "-p", "-profile"];
    let mut out = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        let tok = &tokens[i];
        let low = tok.to_ascii_lowercase();
        if let Some((flag, val)) = tok.split_once('=') {
            let fl = flag.to_ascii_lowercase();
            if !FLAGS.contains(&fl.as_str()) || !safe_profile_value(val) {
                return None;
            }
            out.push(format!("{flag}={val}"));
            i += 1;
        } else if FLAGS.contains(&low.as_str()) {
            let val = tokens.get(i + 1)?;
            if val.starts_with('-') || !safe_profile_value(val) {
                return None;
            }
            out.push(tok.clone());
            out.push(val.clone());
            i += 2;
        } else {
            return None;
        }
    }
    Some(out)
}

fn safe_profile_value(v: &str) -> bool {
    !v.is_empty() && !v.contains("://") && !v.chars().any(char::is_control)
}

/// Whether a program makes sense to reopen automatically without its original command line.
pub fn can_restart(exe: &str) -> bool {
    let norm = exe.trim().replace('/', "\\").to_lowercase();
    if norm.is_empty() {
        return true;
    }
    if norm.contains("\\temp\\") || norm.contains("\\tmp\\") || norm.ends_with(".tmp") {
        return false;
    }
    let file = norm.rsplit('\\').next().unwrap_or(&norm);
    const HOSTS: &[&str] = &[
        "cmd.exe",
        "powershell.exe",
        "pwsh.exe",
        "conhost.exe",
        "wscript.exe",
        "cscript.exe",
        "mshta.exe",
        "rundll32.exe",
        "regsvr32.exe",
        "mmc.exe",
        "java.exe",
        "javaw.exe",
        "python.exe",
        "pythonw.exe",
        "node.exe",
        "deno.exe",
        "bun.exe",
        "wsl.exe",
        "bash.exe",
        "sh.exe",
        "msiexec.exe",
        "setup.exe",
        "installer.exe",
        "unins000.exe",
        "uninstall.exe",
        "update.exe",
        "updater.exe",
        "crashpad_handler.exe",
        "elevate.exe",
        "consent.exe",
        "sihost.exe",
        "dwm.exe",
        "csrss.exe",
        "taskhostw.exe",
        "runtimebroker.exe",
        "searchhost.exe",
        "startmenuexperiencehost.exe",
        "shellexperiencehost.exe",
        "lockapp.exe",
        "applicationframehost.exe",
        "dllhost.exe",
        "svchost.exe",
        "smartscreen.exe",
        "werfault.exe",
    ];
    if HOSTS.contains(&file) {
        return false;
    }
    let stem = file.strip_suffix(".exe").unwrap_or(file);
    !(stem.starts_with("unins") || stem.ends_with("_setup") || stem.ends_with("-setup") || stem.ends_with("_installer") || stem.ends_with("-installer"))
}

/// Validate a web address for a space: `http` or `https` only, with no embedded username or password.
pub fn site(text: &str) -> Option<String> {
    let t = text.trim();
    if t.is_empty() || t.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let (scheme, rest) = t.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    let host = authority.split(':').next().unwrap_or("");
    if host.is_empty() {
        return None;
    }
    Some(format!("{scheme}://{rest}"))
}

/// Recognise browsers whose `--new-window` / `-new-window` flag is documented.
pub fn browser_kind(exe: &str) -> Option<BrowserKind> {
    let name = exe.rsplit(['\\', '/']).next().unwrap_or(exe).to_ascii_lowercase();
    match name.as_str() {
        "chrome.exe" | "msedge.exe" | "brave.exe" | "vivaldi.exe" | "chromium.exe" | "arc.exe" | "opera.exe" => Some(BrowserKind::Chromium),
        "firefox.exe" | "librewolf.exe" | "waterfox.exe" | "floorp.exe" => Some(BrowserKind::Firefox),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scr(key: &str, label: &str, room: Area, scale: f32, primary: bool) -> Screen {
        Screen { id: 0, key: key.into(), label: label.into(), room, scale, primary }
    }
    fn spot(screen: &str, label: &str, room: [i32; 2], scale: f32, at: Area) -> Spot {
        Spot { screen: screen.into(), label: label.into(), room, scale, at, show: Show::Normal, desk: DeskRef::default() }
    }
    fn item(id: u32, target: Target, mark: &str) -> Item {
        Item { id, target, name: format!("Item {id}"), spot: None, mark: mark.into(), elevated: false }
    }

    #[test]
    fn neighbours_do_not_overlap() {
        let (a, b) = (Area::new(-100, 0, 100, 50), Area::new(0, 0, 100, 50));
        assert!(!a.overlaps(b) && a.overlaps(Area::new(-1, 0, 10, 10)));
        assert!(a.holds(-100, 0) && !a.holds(0, 0) && b.holds(0, 49));
    }

    #[test]
    fn fit_exact_scaled_lost_negative_and_top_bar() {
        let main = scr("mon-1", "Main", Area::new(0, 48, 1920, 1032), 1.0, true);
        let side = scr("mon-2", "Side", Area::new(-1920, 0, 1920, 1080), 1.5, false);
        // Identical screen, room, scale -> exact pixel.
        let s = spot("mon-1", "Main", [1920, 1032], 1.0, Area::new(100, 20, 800, 600));
        assert_eq!(fit(&s, &[main.clone(), side.clone()]), Some((0, Area::new(100, 68, 800, 600), true)));
        // Different scale -> scaled/clamped inside room.
        let s_dpi = spot("mon-1", "Main", [1920, 1032], 1.5, Area::new(100, 20, 800, 600));
        let (i, a, same) = fit(&s_dpi, std::slice::from_ref(&main)).unwrap();
        assert_eq!((i, same, a), (0, true, Area::new(100, 68, 800, 600)));
        // Lost screen -> proportional on primary, marked not exact.
        let lost = spot("gone", "Old", [1280, 720], 1.0, Area::new(640, 0, 640, 360));
        let (i, a, same) = fit(&lost, std::slice::from_ref(&main)).unwrap();
        assert_eq!((i, same), (0, false));
        assert_eq!(a, Area::new(960, 48, 960, 516));
        // Negative origin preserved.
        let neg = spot("mon-2", "Side", [1920, 1080], 1.5, Area::new(0, 100, 500, 400));
        assert_eq!(fit(&neg, &[main.clone(), side]), Some((1, Area::new(-1920, 100, 500, 400), true)));
        // Never leaves screen even if saved out of bounds.
        let wild = spot("mon-1", "Main", [1920, 1032], 1.0, Area::new(5000, 5000, 3000, 2000));
        let (_, a, _) = fit(&wild, &[main]).unwrap();
        assert_eq!(a, Area::new(0, 48, 1920, 1032));
        assert_eq!(fit(&wild, &[]), None);
    }

    #[test]
    fn claim_ranks_proofs_and_never_reuses_window() {
        let items = vec![
            item(1, Target::App { id: "a".into(), args: String::new() }, "m1"),
            item(2, Target::App { id: "a".into(), args: String::new() }, "m2"),
            item(3, Target::Folder { path: r"C:\Work\Docs".into() }, ""),
            item(4, Target::File { path: r"C:\Work\report.txt".into() }, ""),
            item(5, Target::Profile { app: "chrome.P2".into(), program: "chrome.exe".into(), args: vec![] }, ""),
            item(6, Target::App { id: "b".into(), args: String::new() }, ""),
        ];
        let wants = vec![
            Want { item: 0, app: "a".into(), pids: vec![10], launched: true },
            Want { item: 1, app: "a".into(), pids: vec![], launched: false },
            Want { item: 2, app: "explorer".into(), pids: vec![], launched: false },
            Want { item: 3, app: "notepad".into(), pids: vec![], launched: false },
            Want { item: 4, app: "chrome.P2".into(), pids: vec![], launched: false },
            Want { item: 5, app: "b".into(), pids: vec![99], launched: true },
        ];
        let seen = vec![
            Seen { hwnd: 100, pid: 10, app: "a".into(), folder: String::new(), title: "One".into(), mark: "m2".into(), new: true },
            Seen { hwnd: 101, pid: 20, app: "a".into(), folder: String::new(), title: "Two".into(), mark: "m2".into(), new: false },
            Seen { hwnd: 102, pid: 30, app: "explorer".into(), folder: r"c:\work\docs\".into(), title: "Docs".into(), mark: String::new(), new: false },
            Seen { hwnd: 103, pid: 40, app: "notepad".into(), folder: String::new(), title: "report.txt - Notepad".into(), mark: String::new(), new: false },
            Seen { hwnd: 104, pid: 50, app: "chrome.P1".into(), folder: String::new(), title: "Main".into(), mark: String::new(), new: true },
            Seen { hwnd: 105, pid: 60, app: "chrome.P2".into(), folder: String::new(), title: "Work".into(), mark: String::new(), new: true },
            Seen { hwnd: 106, pid: 70, app: "b".into(), folder: String::new(), title: "Old B".into(), mark: String::new(), new: false },
            Seen { hwnd: 107, pid: 80, app: "b".into(), folder: String::new(), title: "Taken".into(), mark: String::new(), new: true },
        ];
        let got = claim(&items, &wants, &seen, &[107]);
        assert!(got.contains(&(0, 100)), "pid match wins");
        assert!(got.contains(&(1, 101)), "mark match picks twin");
        assert!(got.contains(&(2, 102)), "folder path match");
        assert!(got.contains(&(3, 103)), "file name in title");
        assert!(got.contains(&(4, 105)), "profile does not steal another profile");
        assert!(got.contains(&(5, 106)), "already-open fallback ignores taken hwnd 107");
    }

    #[test]
    fn profile_args_and_site_reject_unsafe_values() {
        assert_eq!(profile_args(r#"--profile-directory="Profile 2""#), Some(vec!["--profile-directory=Profile 2".into()]));
        assert_eq!(profile_args("--app-id=abcdef123"), Some(vec!["--app-id=abcdef123".into()]));
        assert_eq!(profile_args("-P Work"), Some(vec!["-P".into(), "Work".into()]));
        assert_eq!(profile_args("--remote-debugging-port=9222"), None);
        assert_eq!(profile_args("https://example.com"), None);
        assert_eq!(profile_args("--profile-directory=https://evil.test"), None);
        assert_eq!(profile_args(""), Some(vec![]));

        assert_eq!(site("https://example.com/a"), Some("https://example.com/a".into()));
        assert_eq!(site("HTTP://Example.COM"), Some("http://Example.COM".into()));
        assert_eq!(site("file:///C:/secret.txt"), None);
        assert_eq!(site("javascript:alert(1)"), None);
        assert_eq!(site("https://user:pass@example.com"), None);
        assert_eq!(site("https://user@example.com"), None);
        assert_eq!(site("not a url"), None);
    }

    #[test]
    fn can_restart_filters_hosts_and_temp_files() {
        assert!(!can_restart(r"C:\Windows\System32\cmd.exe"));
        assert!(!can_restart(r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe"));
        assert!(!can_restart(r"C:\Program Files\Java\bin\javaw.exe"));
        assert!(!can_restart(r"C:\Users\A\AppData\Local\Temp\foo.exe"));
        assert!(!can_restart(r"C:\Downloads\my_setup.exe"));
        assert!(can_restart(r"C:\Program Files\Notepad++\notepad++.exe"));
        assert!(can_restart(r"C:\Windows\explorer.exe"));
    }
}
