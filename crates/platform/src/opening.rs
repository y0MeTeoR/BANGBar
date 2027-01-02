//! Puts windows of other programs where they are wanted, as they are seen: without the invisible edges Windows adds.
use crate::desks::Desks;
use crate::util::{hwnd, monitor_names, monitors, sha256};
use crate::Post;
use bar_core::opening::{browser_kind, claim, fit, site, title_mentions_file, Area, BrowserKind, DeskRef, Fail, Item, OnDesk, Screen, Seen, Show, Spot, Target, Want};
use std::collections::HashMap;
use std::path::Path;
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::core::{w, Interface, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED, ERROR_CANCELLED, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, HWND, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IServiceProvider, CLSCTX_ALL, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Threading::GetProcessId;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// The screens there are now, each with the room it has for windows.
pub fn screens() -> Vec<Screen> {
    let names = monitor_names();
    let all = monitors().into_iter().filter_map(|m| {
        let (l, t, r, b) = crate::taskbar::work_area(m.id)?;
        let name = names.get(&m.name);
        Some(Screen {
            id: m.id,
            key: name.map_or_else(|| m.name.clone(), |n| n.path.clone()),
            label: name.map_or(String::new(), |n| n.label.clone()),
            room: Area::new(l, t, r - l, b - t),
            scale: m.scale,
            primary: m.primary,
        })
    });
    all.collect()
}
/// How far the window reaches beyond what is seen of it: left, top, right, bottom. They depend on the program and on the
/// scale of the screen, so they are read each time.
pub fn margins(h: isize) -> [i32; 4] {
    edges(hwnd(h)).unwrap_or_default()
}
fn edges(w: HWND) -> Option<[i32; 4]> {
    unsafe {
        let (mut r, mut q) = (RECT::default(), RECT::default());
        GetWindowRect(w, &mut r).ok()?;
        DwmGetWindowAttribute(w, DWMWA_EXTENDED_FRAME_BOUNDS, &mut q as *mut _ as _, size_of::<RECT>() as u32).ok()?;
        Some([q.left - r.left, q.top - r.top, r.right - q.right, r.bottom - q.bottom].map(|e| e.max(0)))
    }
}
/// Where it is seen, unless it is minimized.
pub fn seen(h: isize) -> Option<Area> {
    crate::wins::place(h).map(|[x, y, w, h]| Area::new(x as i32, y as i32, w as i32, h as i32))
}
/// Have it seen there. Does not wait for the program, and neither brings the window to the front nor gives it the keyboard.
/// `false` when Windows does not allow it, as with a program that runs as administrator. A maximized or minimized window has
/// to be an ordinary one before.
pub fn put(h: isize, at: Area) -> bool {
    let [l, t, r, b] = margins(h);
    let flags = SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
    unsafe {
        let w = hwnd(h);
        // On a screen with another scale it changes its size by itself, so it is told twice.
        for _ in 0..2 {
            if SetWindowPos(w, None, at.x - l, at.y - t, at.w + l + r, at.h + t + b, flags).is_err() {
                return false;
            }
        }
        true
    }
}

/// Place a window at the visible `at` area, restoring out of maximized/minimized first and applying `show` after.
pub fn place(h: isize, at: Area, show: Show) -> bool {
    let w = hwnd(h);
    unsafe {
        if !IsWindow(Some(w)).as_bool() {
            return false;
        }
        let was_zoomed = IsZoomed(w).as_bool();
        let was_iconic = IsIconic(w).as_bool();
        if was_zoomed || was_iconic {
            let [l, t, r, b] = margins(h);
            let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            let _ = GetWindowPlacement(w, &mut p);
            p.flags = WPF_ASYNCWINDOWPLACEMENT;
            p.showCmd = SW_SHOWNOACTIVATE.0 as u32;
            p.rcNormalPosition = RECT { left: at.x - l, top: at.y - t, right: at.right() + r, bottom: at.bottom() + b };
            if SetWindowPlacement(w, &p).is_err() {
                return false;
            }
        }
        // Told twice so a window moving across mixed-DPI screens settles at the requested visible size.
        if !put(h, at) {
            return false;
        }
        let _ = put(h, at);
        match show {
            Show::Maximized => {
                let _ = ShowWindowAsync(w, SW_MAXIMIZE);
            }
            Show::Minimized => {
                let _ = ShowWindowAsync(w, SW_SHOWMINNOACTIVE);
            }
            Show::Normal => {}
        }
        true
    }
}

/// First 8 bytes (16 hex chars) of a salted SHA-256 of a window title.
pub fn title_mark(title: &str, salt: &str) -> String {
    if title.is_empty() {
        return String::new();
    }
    let sum = sha256(format!("{salt}\0{title}").as_bytes());
    sum.chars().take(16).collect()
}

/// A fresh salt stored inside a sealed JSON file.
pub fn random_salt() -> String {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let pid = std::process::id();
    let seed = format!("{now}-{pid}-{n}-{:?}", std::thread::current().id());
    sha256(seed.as_bytes()).chars().take(32).collect()
}

/// Capture the visible spot of `h` relative to its screen's work area.
pub fn spot(h: isize, desks: &Desks) -> Option<Spot> {
    let w = hwnd(h);
    unsafe {
        if !IsWindow(Some(w)).as_bool() {
            return None;
        }
        let show = if IsZoomed(w).as_bool() {
            Show::Maximized
        } else if IsIconic(w).as_bool() {
            Show::Minimized
        } else {
            Show::Normal
        };
        let mon = MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST);
        let mon_id = mon.0 as isize;
        let all = screens();
        let scr = all.iter().find(|s| s.id == mon_id).or_else(|| all.iter().find(|s| s.primary)).or_else(|| all.first())?;
        let abs = if show == Show::Normal {
            seen(h)?
        } else {
            // `rcNormalPosition` is in workspace coordinates; shift back by `rcWork - rcMonitor`.
            let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            GetWindowPlacement(w, &mut p).ok()?;
            let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let (ox, oy) = if GetMonitorInfoW(mon, &mut mi).as_bool() { (mi.rcWork.left - mi.rcMonitor.left, mi.rcWork.top - mi.rcMonitor.top) } else { (0, 0) };
            let [ml, mt, mr, mb] = margins(h);
            let nr = p.rcNormalPosition;
            let x = nr.left + ox + ml;
            let y = nr.top + oy + mt;
            let width = (nr.right - nr.left - ml - mr).max(120);
            let height = (nr.bottom - nr.top - mt - mb).max(80);
            Area::new(x, y, width, height)
        };
        let at = Area::new(abs.x - scr.room.x, abs.y - scr.room.y, abs.w, abs.h);
        let desk = window_desk(w, desks);
        Some(Spot { screen: scr.key.clone(), label: scr.label.clone(), room: [scr.room.w, scr.room.h], scale: scr.scale, at, show, desk })
    }
}

fn window_desk(w: HWND, desks: &Desks) -> DeskRef {
    let id = unsafe {
        CoCreateInstance::<_, IVirtualDesktopManager>(&VirtualDesktopManager, None, CLSCTX_INPROC_SERVER)
            .and_then(|m| m.GetWindowDesktopId(w))
            .ok()
            .filter(|g| *g != windows::core::GUID::zeroed())
            .map(|g| format!("{{{g:?}}}"))
    };
    if let Some(id) = id {
        if let Some((idx, d)) = desks.all.iter().enumerate().find(|(_, d)| d.id.eq_ignore_ascii_case(&id)) {
            return DeskRef { id: d.id.clone(), name: d.name.clone(), index: idx };
        }
    }
    let idx = desks.shown.min(desks.all.len().saturating_sub(1));
    desks.all.get(idx).map(|d| DeskRef { id: d.id.clone(), name: d.name.clone(), index: idx }).unwrap_or_default()
}

/// Open Explorer folders as `(hwnd, path, title)`. Call off the UI thread.
pub fn folders() -> Vec<(isize, String, String)> {
    let mut best: HashMap<isize, (String, String, bool)> = HashMap::new();
    unsafe {
        let Ok(shell): windows::core::Result<IShellWindows> = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL) else {
            return vec![];
        };
        let Ok(count) = shell.Count() else { return vec![] };
        for i in 0..count {
            let Ok(disp) = shell.Item(&VARIANT::from(i)) else { continue };
            let Ok(app): windows::core::Result<IWebBrowserApp> = disp.cast() else { continue };
            let Ok(shwnd) = app.HWND() else { continue };
            let h = shwnd.0;
            if h == 0 {
                continue;
            }
            let path = browser_folder_path(&disp);
            let Some(path) = path.filter(|p| !p.is_empty()) else { continue };
            let win_title = crate::wins::title(h);
            let matches_title = title_mentions_file(&win_title, &path);
            let replace = match best.get(&h) {
                None => true,
                Some((_, _, prev_match)) => !*prev_match && matches_title,
            };
            if replace {
                best.insert(h, (path, win_title, matches_title));
            }
        }
    }
    best.into_iter().map(|(h, (path, title, _))| (h, path, title)).collect()
}

fn browser_folder_path(disp: &windows::Win32::System::Com::IDispatch) -> Option<String> {
    unsafe {
        let sp: IServiceProvider = disp.cast().ok()?;
        let sb: IShellBrowser = sp.QueryService(&SID_STopLevelBrowser).ok()?;
        let sv: IShellView = sb.QueryActiveShellView().ok()?;
        let fv: IFolderView = sv.cast().ok()?;
        let pf: IPersistFolder2 = fv.GetFolder().ok()?;
        let pidl = pf.GetCurFolder().ok()?;
        let res = SHGetNameFromIDList(pidl, SIGDN_FILESYSPATH);
        CoTaskMemFree(Some(pidl as *const _));
        let pw = res.ok()?;
        let s = pw.to_string().ok();
        CoTaskMemFree(Some(pw.0 as *const _));
        s
    }
}

/// Default executable associated with `https` links, if known.
fn default_browser() -> Option<String> {
    unsafe {
        let mut len = 0u32;
        let _ = AssocQueryStringW(ASSOCF_IS_PROTOCOL, ASSOCSTR_EXECUTABLE, w!("https"), None, None, &mut len);
        if len == 0 {
            return None;
        }
        let mut buf = vec![0u16; len as usize];
        if AssocQueryStringW(ASSOCF_IS_PROTOCOL, ASSOCSTR_EXECUTABLE, w!("https"), None, Some(PWSTR(buf.as_mut_ptr())), &mut len).is_err() {
            return None;
        }
        let s = crate::util::text(&buf);
        (!s.is_empty()).then_some(s)
    }
}

fn quote_arg(a: &str) -> String {
    if a.is_empty() || a.contains([' ', '\t', '"']) {
        format!("\"{}\"", a.replace('"', "\\\""))
    } else {
        a.to_string()
    }
}

fn shell_exec(file: &str, args: &str) -> Result<Option<u32>, Fail> {
    let dir = Path::new(file).parent().filter(|p| p.is_dir()).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let file_w = HSTRING::from(file);
    let args_w = HSTRING::from(args);
    let dir_w = HSTRING::from(dir);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("open"),
        lpFile: PCWSTR(file_w.as_ptr()),
        lpParameters: if args.is_empty() { PCWSTR::null() } else { PCWSTR(args_w.as_ptr()) },
        lpDirectory: if dir_w.is_empty() { PCWSTR::null() } else { PCWSTR(dir_w.as_ptr()) },
        nShow: SW_SHOWNOACTIVATE.0,
        ..Default::default()
    };
    unsafe {
        if ShellExecuteExW(&mut info).is_err() {
            let err = windows::Win32::Foundation::GetLastError();
            return Err(match err {
                ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Fail::Missing,
                ERROR_ACCESS_DENIED | ERROR_CANCELLED => Fail::Refused,
                _ => Fail::Refused,
            });
        }
        let pid = (!info.hProcess.is_invalid()).then(|| {
            let p = GetProcessId(info.hProcess);
            let _ = CloseHandle(info.hProcess);
            (p != 0).then_some(p)
        });
        Ok(pid.flatten())
    }
}

/// Launch a target without showing Windows error dialogs. Returns its process id when Windows reports one.
pub fn launch(t: &Target) -> Result<Option<u32>, Fail> {
    match t {
        Target::App { id, args } => {
            if id.starts_with("steam:") {
                return if crate::util::open(id) { Ok(None) } else { Err(Fail::Refused) };
            }
            if id.contains('!') && !id.contains('\\') {
                return crate::apps::activate(id, args).map(Some).map_err(|_| Fail::Refused);
            }
            if id.contains(":\\") {
                if !Path::new(id).exists() {
                    return Err(Fail::Missing);
                }
                return shell_exec(id, args);
            }
            let (target, own) = crate::apps::behind(id);
            if !target.is_empty() {
                if !Path::new(&target).exists() {
                    return Err(Fail::Missing);
                }
                let combined = match (own.trim().is_empty(), args.trim().is_empty()) {
                    (true, true) => String::new(),
                    (false, true) => own,
                    (true, false) => args.clone(),
                    (false, false) => format!("{own} {args}"),
                };
                return shell_exec(&target, &combined);
            }
            shell_exec(&format!("shell:AppsFolder\\{id}"), args)
        }
        Target::Profile { program, args, .. } => {
            if !Path::new(program).exists() {
                return Err(Fail::Missing);
            }
            let joined = args.iter().map(|a| quote_arg(a)).collect::<Vec<_>>().join(" ");
            shell_exec(program, &joined)
        }
        Target::Folder { path } => {
            if !Path::new(path).exists() {
                return Err(Fail::Missing);
            }
            shell_exec(&crate::util::explorer(), &format!("\"{path}\""))
        }
        Target::File { path } => {
            if !Path::new(path).exists() {
                return Err(Fail::Missing);
            }
            shell_exec(path, "")
        }
        Target::Sites { urls } => {
            let safe: Vec<String> = urls.iter().filter_map(|u| site(u)).collect();
            if safe.is_empty() {
                return Err(Fail::Missing);
            }
            if let Some(browser) = default_browser().filter(|p| Path::new(p).exists()) {
                let flag = match browser_kind(&browser) {
                    Some(BrowserKind::Chromium) => Some("--new-window"),
                    Some(BrowserKind::Firefox) => Some("-new-window"),
                    None => None,
                };
                if let Some(flag) = flag {
                    let args = std::iter::once(flag.to_string()).chain(safe.iter().map(|u| quote_arg(u))).collect::<Vec<_>>().join(" ");
                    return shell_exec(&browser, &args);
                }
            }
            for u in &safe {
                if !crate::util::open(u) {
                    return Err(Fail::Refused);
                }
            }
            Ok(None)
        }
    }
}

/// Dialog helpers for adding items to a space. Always call on a worker thread.
fn dialog(folders: bool, title: &str, filter: Option<(&str, PCWSTR)>) -> Option<String> {
    unsafe {
        CoUninitialize();
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let d: IFileDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL).ok()?;
        let t = HSTRING::from(title);
        let _ = d.SetTitle(&t);
        if folders {
            let opts = d.GetOptions().unwrap_or_default();
            let _ = d.SetOptions(opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM);
        }
        if let Some((name, spec)) = filter {
            let n = HSTRING::from(name);
            let _ = d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: PCWSTR(n.as_ptr()), pszSpec: spec }]);
        }
        d.Show(None).ok()?;
        d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok().map(crate::util::take)
    }
}
pub fn pick_app(title: &str, filter: &str) -> Option<String> {
    dialog(false, title, Some((filter, w!("*.exe;*.lnk"))))
}
pub fn pick_folder(title: &str) -> Option<String> {
    dialog(true, title, None)
}
pub fn pick_file(title: &str) -> Option<String> {
    dialog(false, title, None)
}

#[derive(Clone, Debug)]
pub enum Cmd {
    Seen(Vec<Seen>),
    Stop,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said {
    Done(u32, isize),
    Failed(u32, Fail),
    /// Whether it is about to move windows. Not while it only waits for a program that is late.
    Moving(bool),
    /// The last one, always.
    Over {
        start_desk: bool,
    },
}
#[derive(Clone, Copy, Debug)]
pub struct How {
    pub desk: OnDesk,
    pub move_open: bool,
}
pub struct Handle(Sender<Cmd>);
impl Handle {
    pub fn send(&self, c: Cmd) {
        let _ = self.0.send(c);
    }
    pub fn stop(&self) {
        let _ = self.0.send(Cmd::Stop);
    }
}

enum LaunchMsg {
    Result(usize, Result<Option<u32>, Fail>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Waiting,
    Launched,
    Settling(Instant),
    Check(Instant, u8),
    Done,
}

struct Entry {
    item: Item,
    stage: Stage,
    pids: Vec<u32>,
    hwnd: Option<isize>,
    expected: Option<Area>,
}

/// For so long it waits with everything else for the programs it has started. What comes later is put in its place alone.
const ACTIVE: Duration = Duration::from_secs(30);

/// Start opening a space on a dedicated thread that exits when done or stopped. From now on it may move windows.
pub fn start(items: Vec<Item>, open: Vec<Seen>, how: How, post: Post<Said>) -> Handle {
    let (tx, rx) = channel();
    let handle = Handle(tx);
    let failed = post.clone();
    let started = std::thread::Builder::new().name("opening".into()).stack_size(512 * 1024).spawn(move || unsafe {
        let _ = CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        run_opening(items, open, how, rx, post, ACTIVE);
    });
    if started.is_err() {
        failed(Said::Over { start_desk: false });
    }
    handle
}

fn run_opening(mut items: Vec<Item>, open: Vec<Seen>, how: How, rx: std::sync::mpsc::Receiver<Cmd>, post: Post<Said>, active_limit: Duration) {
    // Launch elevated apps last so any UAC prompt doesn't interrupt ordinary windows.
    items.sort_by_key(|it| it.elevated);
    let mut start_desk = true;
    if how.desk == OnDesk::New {
        if !crate::desks::add() {
            start_desk = false;
        } else {
            std::thread::sleep(Duration::from_millis(250));
        }
    }
    let mut entries: Vec<Entry> = items.into_iter().map(|item| Entry { item, stage: Stage::Waiting, pids: vec![], hwnd: None, expected: None }).collect();
    let mut seen_now = open;
    let mut taken: Vec<isize> = vec![];
    let (ltx, lrx) = channel::<LaunchMsg>();
    let mut in_flight = 0usize;
    let mut last_launch: Option<Instant> = None;
    let started = Instant::now();
    let mut moving = true;
    let late_limit = Duration::from_secs(180);

    // Match items that are already open.
    let core_items: Vec<Item> = entries.iter().map(|e| e.item.clone()).collect();
    let wants: Vec<Want> = entries.iter().enumerate().map(|(i, e)| Want { item: i, app: e.item.target.app_id().to_string(), pids: vec![], launched: false }).collect();
    let pre = claim(&core_items, &wants, &seen_now, &taken);
    if how.move_open && !pre.is_empty() {
        // The tiling was told just now to leave the windows alone.
        std::thread::sleep(Duration::from_millis(50));
    }
    for (idx, h) in pre {
        taken.push(h);
        entries[idx].hwnd = Some(h);
        if how.move_open {
            if let Some((at, show, elevated)) = entries[idx].item.spot.as_ref().and_then(|s| fit(s, &screens()).map(|(_, at, _)| (at, s.show, entries[idx].item.elevated))) {
                entries[idx].expected = Some(at);
                if !place(h, at, show) && elevated {
                    post(Said::Failed(entries[idx].item.id, Fail::Elevated));
                    entries[idx].stage = Stage::Done;
                    continue;
                }
                entries[idx].stage = Stage::Check(Instant::now() + Duration::from_millis(300), 1);
                continue;
            }
        }
        post(Said::Done(entries[idx].item.id, h));
        entries[idx].stage = Stage::Done;
    }

    loop {
        while let Ok(LaunchMsg::Result(idx, res)) = lrx.try_recv() {
            in_flight = in_flight.saturating_sub(1);
            match res {
                Ok(pid) => {
                    if let Some(p) = pid {
                        entries[idx].pids.push(p);
                    }
                    entries[idx].stage = Stage::Launched;
                }
                Err(fail) => {
                    post(Said::Failed(entries[idx].item.id, fail));
                    entries[idx].stage = Stage::Done;
                }
            }
        }

        // Launch up to 3 items in parallel, spaced by 300ms.
        let can_launch = in_flight < 3 && last_launch.is_none_or(|t| t.elapsed() >= Duration::from_millis(300));
        if can_launch {
            if let Some(idx) = entries.iter().position(|e| e.stage == Stage::Waiting) {
                let target = entries[idx].item.target.clone();
                let ltx = ltx.clone();
                entries[idx].stage = Stage::Launched;
                in_flight += 1;
                last_launch = Some(Instant::now());
                std::thread::Builder::new()
                    .name("launch".into())
                    .stack_size(512 * 1024)
                    .spawn(move || unsafe {
                        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                        let res = launch(&target);
                        let _ = ltx.send(LaunchMsg::Result(idx, res));
                    })
                    .ok();
            }
        }

        // Match newly launched items against open windows.
        let core_items: Vec<Item> = entries.iter().map(|e| e.item.clone()).collect();
        let pending: Vec<Want> = entries
            .iter()
            .enumerate()
            .filter(|(_, e)| e.stage == Stage::Launched && e.hwnd.is_none())
            .map(|(i, e)| Want { item: i, app: e.item.target.app_id().to_string(), pids: e.pids.clone(), launched: true })
            .collect();
        if !pending.is_empty() {
            for (idx, h) in claim(&core_items, &pending, &seen_now, &taken) {
                taken.push(h);
                entries[idx].hwnd = Some(h);
                entries[idx].stage = Stage::Settling(Instant::now() + Duration::from_millis(500));
            }
        }

        let now = Instant::now();
        for e in &mut entries {
            match e.stage {
                Stage::Settling(at) if now >= at => {
                    let Some(h) = e.hwnd else {
                        e.stage = Stage::Launched;
                        continue;
                    };
                    if !crate::wins::exists(h) {
                        taken.retain(|x| *x != h);
                        e.hwnd = None;
                        e.stage = Stage::Launched;
                        continue;
                    }
                    if let Some(s) = &e.item.spot {
                        if let Some((_, area, _)) = fit(s, &screens()) {
                            e.expected = Some(area);
                            if !place(h, area, s.show) {
                                post(Said::Failed(e.item.id, if crate::wins::elevated(crate::wins::pid(hwnd(h))) { Fail::Elevated } else { Fail::Refused }));
                                e.stage = Stage::Done;
                                continue;
                            }
                            e.stage = Stage::Check(now + Duration::from_millis(300), 1);
                            continue;
                        }
                    }
                    post(Said::Done(e.item.id, h));
                    e.stage = Stage::Done;
                }
                Stage::Check(at, tries) if now >= at => {
                    let Some(h) = e.hwnd else {
                        e.stage = Stage::Done;
                        continue;
                    };
                    if !crate::wins::exists(h) {
                        if now.duration_since(started) < Duration::from_secs(10) {
                            taken.retain(|x| *x != h);
                            e.hwnd = None;
                            e.stage = Stage::Launched;
                        } else {
                            post(Said::Failed(e.item.id, Fail::NoWindow));
                            e.stage = Stage::Done;
                        }
                        continue;
                    }
                    if let (Some(exp), Some(cur), Some(s)) = (e.expected, seen(h), &e.item.spot) {
                        let moved = (cur.x - exp.x).abs() > 4 || (cur.y - exp.y).abs() > 4 || (cur.w - exp.w).abs() > 8 || (cur.h - exp.h).abs() > 8;
                        // Also when it is off by the invisible frame, which has another size on a screen with another scale: it was
                        // measured before the window got there, and the error would be saved with the space and grow each time.
                        if s.show == Show::Normal && cur != exp && tries < 2 {
                            let _ = place(h, exp, s.show);
                            e.stage = Stage::Check(now + Duration::from_millis(if moved { 1500 } else { 300 }), tries + 1);
                            continue;
                        }
                    }
                    post(Said::Done(e.item.id, h));
                    e.stage = Stage::Done;
                }
                Stage::Launched if e.hwnd.is_none() && now.duration_since(started) >= late_limit && in_flight == 0 => {
                    post(Said::Failed(e.item.id, Fail::NoWindow));
                    e.stage = Stage::Done;
                }
                _ => {}
            }
        }

        if entries.iter().all(|e| e.stage == Stage::Done) && in_flight == 0 {
            break;
        }
        let moves = started.elapsed() < active_limit || entries.iter().any(|e| matches!(e.stage, Stage::Settling(_) | Stage::Check(..)));
        if moves != moving {
            moving = moves;
            post(Said::Moving(moving));
        }
        let wait = next_wait(&entries, last_launch, in_flight, started, active_limit, late_limit);
        match rx.recv_timeout(wait) {
            Ok(Cmd::Seen(list)) => {
                // Expand descendant PIDs when we have new windows.
                seen_now = list;
            }
            Ok(Cmd::Stop) | Err(RecvTimeoutError::Disconnected) => {
                for e in &entries {
                    if e.stage != Stage::Done {
                        post(Said::Failed(e.item.id, Fail::Stopped));
                    }
                }
                if entries.iter().any(|e| matches!(e.stage, Stage::Check(..))) {
                    // Windows that were told to move a moment ago are still on their way.
                    std::thread::sleep(Duration::from_millis(300));
                }
                break;
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
    post(Said::Over { start_desk });
}

fn next_wait(entries: &[Entry], last_launch: Option<Instant>, in_flight: usize, started: Instant, active: Duration, late: Duration) -> Duration {
    let now = Instant::now();
    let mut soon = Duration::from_millis(250);
    if in_flight < 3 && entries.iter().any(|e| e.stage == Stage::Waiting) {
        let gap = last_launch.map_or(Duration::ZERO, |t| Duration::from_millis(300).saturating_sub(t.elapsed()));
        soon = soon.min(gap.max(Duration::from_millis(10)));
    }
    for e in entries {
        match e.stage {
            Stage::Settling(at) | Stage::Check(at, _) => soon = soon.min(at.saturating_duration_since(now).max(Duration::from_millis(10))),
            Stage::Launched if e.hwnd.is_none() => {
                let target = if now.duration_since(started) < active { active } else { late };
                soon = soon.min(target.saturating_sub(now.duration_since(started)).min(Duration::from_millis(500)).max(Duration::from_millis(20)));
            }
            _ => {}
        }
    }
    soon
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use windows::core::w;
    use windows::Win32::UI::HiDpi::{SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
    #[test]
    fn a_window_is_seen_where_it_was_put() {
        unsafe {
            // As in the program. Otherwise Windows tells made-up places on a screen with another scale.
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let w = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("STATIC"), w!("Bar test"), WS_OVERLAPPEDWINDOW, 40, 40, 300, 200, None, None, None, None).unwrap();
            let _ = ShowWindow(w, SW_SHOWNOACTIVATE);
            let (h, to) = (w.0 as isize, Area::new(80, 90, 420, 260));
            assert!(put(h, to));
            let is = seen(h);
            let _ = DestroyWindow(w);
            assert_eq!(is, Some(to));
        }
        assert!(screens().iter().all(|s| !s.key.is_empty() && s.room.w > 0));
    }
    #[test]
    fn spot_and_place_round_trip() {
        unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let w = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("STATIC"), w!("Bar spot test"), WS_OVERLAPPEDWINDOW, 100, 100, 320, 220, None, None, None, None).unwrap();
            let _ = ShowWindow(w, SW_SHOWNOACTIVATE);
            let h = w.0 as isize;
            let s = spot(h, &Desks::default()).expect("spot");
            assert_eq!(s.show, Show::Normal);
            let to = Area::new(140, 120, 380, 240);
            assert!(place(h, to, Show::Normal));
            let got = seen(h);
            let _ = DestroyWindow(w);
            assert_eq!(got, Some(to));
        }
    }
    #[test]
    fn missing_file_returns_missing_without_dialog() {
        let missing = Target::File { path: r"C:\__bar_definitely_missing__\nope.txt".into() };
        assert_eq!(launch(&missing), Err(Fail::Missing));
        let missing_dir = Target::Folder { path: r"C:\__bar_definitely_missing__".into() };
        assert_eq!(launch(&missing_dir), Err(Fail::Missing));
        let missing_app = Target::App { id: r"C:\__bar_definitely_missing__\nope.exe".into(), args: String::new() };
        assert_eq!(launch(&missing_app), Err(Fail::Missing));
    }
    #[test]
    fn worker_stops_cleanly_after_stop() {
        let (tx, rx) = channel();
        let tx = std::sync::Mutex::new(tx);
        let item = Item { id: 7, target: Target::App { id: "nonexistent.app.id".into(), args: String::new() }, name: "Test".into(), spot: None, mark: String::new(), elevated: false };
        let h = start(vec![item], vec![], How { desk: OnDesk::Here, move_open: false }, Arc::new(move |s| _ = tx.lock().unwrap().send(s)));
        h.stop();
        let mut over = false;
        while let Ok(msg) = rx.recv_timeout(Duration::from_secs(5)) {
            if matches!(msg, Said::Over { .. }) {
                over = true;
                break;
            }
        }
        assert!(over);
    }
    /// The tiling waits for whoever moves windows, and no longer than that: not for a program that never shows a window.
    #[test]
    fn a_program_that_never_comes_does_not_keep_the_tiling_waiting() {
        let (tx, rx) = channel();
        let said = std::sync::Mutex::new(tx);
        let post: Post<Said> = Arc::new(move |s| _ = said.lock().unwrap().send(s));
        // Found at once, so nothing is started, but its window is gone and it waits for another one.
        let app = r"C:\__bar_definitely_missing__\late.exe";
        let spot = Spot { screen: String::new(), label: String::new(), room: [1000, 1000], scale: 1.0, at: Area::new(10, 10, 300, 200), show: Show::Normal, desk: DeskRef::default() };
        let item = Item { id: 7, target: Target::App { id: app.into(), args: String::new() }, name: "Late".into(), spot: Some(spot), mark: String::new(), elevated: false };
        let gone = Seen { hwnd: 1, app: app.into(), ..Default::default() };
        let (cmd, cmds) = channel();
        cmd.send(Cmd::Seen(vec![])).unwrap();
        let t = std::thread::spawn(move || run_opening(vec![item], vec![gone], How { desk: OnDesk::Here, move_open: true }, cmds, post, Duration::from_millis(900)));
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Ok(Said::Moving(false)));
        cmd.send(Cmd::Stop).unwrap();
        t.join().unwrap();
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), [Said::Failed(7, Fail::Stopped), Said::Over { start_desk: true }]);
    }
    /// From one screen to another with another scale and back, saved and opened again each time. Nothing to see where all are alike.
    #[test]
    fn a_space_puts_a_window_exactly_where_it_was_on_every_screen() {
        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let all = screens();
        let Some((a, b)) = all.iter().find_map(|a| Some((a, all.iter().find(|b| b.scale != a.scale)?))) else { return };
        let app = r"C:\__bar_test__\space.exe";
        let w = unsafe {
            let ex = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED;
            let w = CreateWindowExW(ex, w!("STATIC"), w!("Bar space test"), WS_OVERLAPPEDWINDOW, a.room.x + 200, a.room.y + 200, 700, 450, None, None, None, None).unwrap();
            let _ = SetLayeredWindowAttributes(w, windows::Win32::Foundation::COLORREF(0), 0, LWA_ALPHA);
            let _ = ShowWindow(w, SW_SHOWNOACTIVATE);
            w
        };
        let h = w.0 as isize;
        let mut got = vec![];
        for to in [b, a, b, a, b, a, b, a] {
            let at = Area::new(147, 140, 686, 443);
            let spot = Spot { screen: to.key.clone(), label: String::new(), room: [to.room.w, to.room.h], scale: to.scale, at, show: Show::Normal, desk: DeskRef::default() };
            let item = Item { id: 7, target: Target::App { id: app.into(), args: String::new() }, name: "Space".into(), spot: Some(spot), mark: String::new(), elevated: false };
            let (_cmd, cmds) = channel();
            let open = Seen { hwnd: h, app: app.into(), ..Default::default() };
            let t = std::thread::spawn(move || {
                unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
                run_opening(vec![item], vec![open], How { desk: OnDesk::Here, move_open: true }, cmds, Arc::new(|_| ()), ACTIVE)
            });
            while !t.is_finished() {
                let mut m = MSG::default();
                unsafe {
                    while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                        DispatchMessageW(&m);
                    }
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            got.push((Area::new(to.room.x + at.x, to.room.y + at.y, at.w, at.h), seen(h)));
        }
        unsafe {
            let _ = DestroyWindow(w);
        }
        assert!(got.iter().all(|(want, is)| Some(*want) == *is), "{got:?}");
    }
    /// A real Notepad we started, then closed. Skipped when Notepad is already on screen, so a window we did not open stays open.
    #[test]
    fn notepad_we_opened_can_be_placed_and_closed() {
        use windows::Win32::UI::WindowsAndMessaging::{GetWindowTextW, IsWindowVisible, PostMessageW, WM_CLOSE};
        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let titled = || -> Vec<(isize, String)> {
            crate::wins::all()
                .into_iter()
                .filter_map(|h| {
                    if !unsafe { IsWindowVisible(h).as_bool() } {
                        return None;
                    }
                    let mut b = [0u16; 512];
                    let n = unsafe { GetWindowTextW(h, &mut b) };
                    (n > 0).then(|| (h.0 as isize, String::from_utf16_lossy(&b[..n as usize])))
                })
                .collect()
        };
        // Another Notepad is already on screen: do not add a tab to it, and do not close it.
        if titled().iter().any(|(_, t)| {
            let t = t.to_lowercase();
            t.contains("notepad") || t.contains("bloc-notes") || t.contains("sans titre")
        }) {
            return;
        }
        let dir = std::env::temp_dir().join("bar-espace-smoke");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("bar-espace-note.txt");
        std::fs::write(&path, "bar espace smoke\n").unwrap();
        let before: std::collections::HashSet<isize> = titled().into_iter().map(|t| t.0).collect();
        let launched = launch(&Target::App { id: r"C:\Windows\System32\notepad.exe".into(), args: path.display().to_string() });
        assert!(launched.is_ok(), "{launched:?}");
        let mut hwnd = 0isize;
        for _ in 0..40 {
            std::thread::sleep(Duration::from_millis(100));
            hwnd = titled().into_iter().find(|(h, t)| !before.contains(h) && t.to_lowercase().contains("bar-espace-note")).map(|t| t.0).unwrap_or(0);
            if hwnd != 0 {
                break;
            }
        }
        assert_ne!(hwnd, 0, "notepad did not open a new window");
        let to = Area::new(200, 180, 500, 320);
        assert!(place(hwnd, to, Show::Normal));
        std::thread::sleep(Duration::from_millis(400));
        let got = seen(hwnd);
        unsafe {
            let _ = PostMessageW(Some(crate::util::hwnd(hwnd)), WM_CLOSE, Default::default(), Default::default());
        }
        std::thread::sleep(Duration::from_millis(400));
        assert!(got.is_some(), "the window had no visible place");
        let got = got.unwrap();
        assert!((got.x - to.x).abs() <= 8 && (got.y - to.y).abs() <= 8, "moved to {got:?}, wanted {to:?}");
    }
    #[test]
    fn title_mark_is_salted_and_short() {
        let a = title_mark("Secret doc", "salt1");
        let b = title_mark("Secret doc", "salt2");
        assert_eq!(a.len(), 16);
        assert_ne!(a, b);
        assert!(title_mark("", "salt1").is_empty());
    }
}
