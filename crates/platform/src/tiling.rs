//! The thread that keeps windows arranged.
//! Recovery always runs first: `tiling-before.json` is written atomically before any window is moved.
use crate::opening::{put, screens, seen};
use crate::util::{self, hwnd, id as wid};
use crate::wins;
use bar_core::hotkey::Hotkey;
use bar_core::opening::{Area, Screen};
use bar_core::store;
use bar_core::tiling::{BeforeFile, Board, Do, Facts, Layout, SavedLayout, SavedWindow, TilingCfg, Why};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, UNIX_EPOCH};
use windows::core::{s, w, BOOL, GUID, HSTRING};
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentThreadId};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, VK_CONTROL};
use windows::Win32::UI::Shell::{IVirtualDesktopManager, VirtualDesktopManager};
use windows::Win32::UI::WindowsAndMessaging::*;

const BEFORE_FILE: &str = "tiling-before.json";
const LAYOUTS_FILE: &str = "tiling.json";
const MAX_LAYOUTS: usize = 64;
const WAKE_MSG: u32 = WM_APP + 1;
const STOP_MSG: u32 = WM_APP + 2;
const MEASURE_TIMER: usize = 1;
const MEASURE_MS: u32 = 150;
const DRAG_THROTTLE: Duration = Duration::from_millis(33);
const REFUSE_WINDOW: Duration = Duration::from_secs(2);
const REFUSE_LIMIT: usize = 3;
const FANCY_EXE: &str = "PowerToys.FancyZones.exe";

/// Commands sent from the shell thread to the tiling thread.
pub enum Cmd {
    Look(Vec<(isize, String)>),
    Config(TilingCfg),
    Do(Do),
    Float(isize),
    Hold(bool),
    Screens,
}

/// Snapshot of what the tiling thread reports back to the UI.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Now {
    pub free: Vec<(isize, Why)>,
    pub taken: Vec<Do>,
    pub held: bool,
    pub paused: bool,
    pub fancy: bool,
    pub other: bool,
    pub no_backup: bool,
}

/// Handle to a running tiling thread.
pub struct Handle {
    tx: Sender<Cmd>,
    thread_id: u32,
    done: Mutex<Option<Receiver<()>>>,
}
impl Handle {
    pub fn send(&self, c: Cmd) {
        if self.tx.send(c).is_ok() {
            unsafe {
                let _ = PostThreadMessageW(self.thread_id, WAKE_MSG, WPARAM(0), LPARAM(0));
            }
        }
    }
    /// Stops the thread cleanly: restores untouched windows, deletes `tiling-before.json`, waits up to `wait`.
    pub fn stop(self, wait: Duration) -> bool {
        unsafe {
            let _ = PostThreadMessageW(self.thread_id, STOP_MSG, WPARAM(0), LPARAM(0));
        }
        let Some(rx) = self.done.lock().unwrap().take() else { return true };
        rx.recv_timeout(wait).is_ok()
    }
}

/// Starts the tiling thread if possible.
pub fn start(cfg: TilingCfg, post: impl Fn(Now) + Send + 'static) -> Option<Handle> {
    let (tx, rx) = mpsc::channel();
    let (tid_tx, tid_rx) = mpsc::channel();
    let (done_tx, done_rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("tiling".into())
        .spawn(move || {
            let tid = unsafe { GetCurrentThreadId() };
            unsafe {
                // Force creation of the thread message queue before sending its ID.
                let _ = PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE);
            }
            let _ = tid_tx.send(tid);
            unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            }
            let mut engine = Engine::new(cfg, post, None);
            engine.run(rx);
            unsafe {
                CoUninitialize();
            }
            let _ = done_tx.send(());
        })
        .ok()?;
    let thread_id = tid_rx.recv_timeout(Duration::from_secs(2)).ok()?;
    Some(Handle { tx, thread_id, done: Mutex::new(Some(done_rx)) })
}

/// Restores any windows left behind in `tiling-before.json` after a crash or killed copy.
/// Called by the guard and at startup before starting a new copy.
pub fn restore_left() {
    restore_left_in(&util::data_dir().join(BEFORE_FILE));
}

fn restore_left_in(path: &Path) {
    if !path.exists() {
        return;
    }
    let file: BeforeFile = store::load(path);
    for entry in &file.windows {
        if matches_process(entry) {
            restore_window(entry);
        }
    }
    let _ = std::fs::remove_file(path);
}

fn matches_process(entry: &SavedWindow) -> bool {
    if !wins::exists(entry.hwnd) {
        return false;
    }
    let pid = wins::pid(hwnd(entry.hwnd));
    if pid != entry.pid {
        return false;
    }
    match started_ms(pid) {
        Some(ms) => ms == entry.started,
        None => entry.started == 0,
    }
}

fn started_ms(pid: u32) -> Option<u64> {
    util::started(pid).and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64)
}

/// Restores one window to its exact saved visible rectangle (never passes `rcNormalPosition` to `SetWindowPos`).
fn restore_window(entry: &SavedWindow) -> bool {
    let w = hwnd(entry.hwnd);
    unsafe {
        if !IsWindow(Some(w)).as_bool() {
            return false;
        }
        // If minimized, maximized, or arranged by Windows, return it to normal state first without activating.
        if IsIconic(w).as_bool() || IsZoomed(w).as_bool() || is_arranged(w) {
            let mut wp = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            if GetWindowPlacement(w, &mut wp).is_ok() {
                wp.flags = WPF_ASYNCWINDOWPLACEMENT;
                wp.showCmd = SW_SHOWNOACTIVATE.0 as u32;
                let _ = SetWindowPlacement(w, &wp);
            } else {
                let _ = ShowWindowAsync(w, SW_SHOWNOACTIVATE);
            }
        }
        let ok = put(entry.hwnd, entry.seen);
        if entry.maximized {
            let _ = ShowWindowAsync(w, SW_MAXIMIZE);
        }
        ok
    }
}

/// Checks `IsWindowArranged` dynamically via `GetProcAddress` so Bar runs on Windows versions before 1903 too.
fn is_arranged(w: HWND) -> bool {
    type FnArranged = unsafe extern "system" fn(HWND) -> BOOL;
    static FN: OnceLock<Option<FnArranged>> = OnceLock::new();
    let f = *FN.get_or_init(|| unsafe {
        let m = GetModuleHandleW(w!("user32.dll")).ok()?;
        let p = GetProcAddress(m, s!("IsWindowArranged"))?;
        Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, FnArranged>(p))
    });
    f.is_some_and(|func| unsafe { func(w).as_bool() })
}

fn before_path() -> PathBuf {
    util::data_dir().join(BEFORE_FILE)
}
fn layouts_path() -> PathBuf {
    util::data_dir().join(LAYOUTS_FILE)
}

fn load_layouts(path: &Path) -> BTreeMap<(String, String), Layout> {
    let entries: Vec<SavedLayout> = store::load(path);
    entries.into_iter().take(MAX_LAYOUTS).map(|e| ((e.screen, e.desk), e.layout)).collect()
}
fn save_layouts(path: &Path, map: &BTreeMap<(String, String), Layout>) {
    let entries: Vec<SavedLayout> = map.iter().take(MAX_LAYOUTS).map(|((s, d), l)| SavedLayout { screen: s.clone(), desk: d.clone(), layout: *l }).collect();
    let _ = store::save(path, &entries);
}

fn acquire_mutex() -> Option<HANDLE> {
    let id = util::data_dir().to_string_lossy().to_lowercase().bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
    let name = HSTRING::from(format!("Local\\BarTiling-{id:016x}"));
    unsafe {
        let m = CreateMutexW(None, false, &name).ok()?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(m);
            None
        } else {
            Some(m)
        }
    }
}

/// Whether PowerToys FancyZones is currently running.
pub fn fancy_running() -> bool {
    util::running(FANCY_EXE).is_some()
}

fn guid_text(g: GUID) -> String {
    format!(
        "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        g.data1, g.data2, g.data3, g.data4[0], g.data4[1], g.data4[2], g.data4[3], g.data4[4], g.data4[5], g.data4[6], g.data4[7]
    )
}

fn area_close(a: Area, b: Area, tol: i32) -> bool {
    (a.x - b.x).abs() <= tol && (a.y - b.y).abs() <= tol && (a.w - b.w).abs() <= tol && (a.h - b.h).abs() <= tol
}

fn facts_of(h: isize, app: String, d: Option<&IVirtualDesktopManager>, scr_list: &[Screen], self_elevated: bool) -> Option<Facts> {
    let w = hwnd(h);
    unsafe {
        if !IsWindow(Some(w)).as_bool() || !IsWindowVisible(w).as_bool() {
            return None;
        }
        let pid = wins::pid(w);
        if pid == 0 {
            return None;
        }
        let minimized = IsIconic(w).as_bool();
        let maximized = IsZoomed(w).as_bool();
        let arranged = is_arranged(w);
        let style = WINDOW_STYLE(GetWindowLongW(w, GWL_STYLE) as u32);
        let ex = WINDOW_EX_STYLE(GetWindowLongW(w, GWL_EXSTYLE) as u32);
        let sizable = style.contains(WS_THICKFRAME);
        let topmost = ex.contains(WS_EX_TOPMOST);
        let owned = GetWindow(w, GW_OWNER).ok().is_some_and(|o| !o.is_invalid());
        let cls = wins::class(w);
        let dialog = cls == "#32770" || ex.contains(WS_EX_DLGMODALFRAME);
        let elevated = !self_elevated && wins::elevated(pid);
        let hung = wins::hung(h);
        let full = !minimized && wins::fullscreen(h).is_some();
        let at = if minimized { Area::default() } else { seen(h)? };
        let small = !minimized && !maximized && (at.w < 240 || at.h < 160);
        let mon = wins::monitor_of(h);
        let screen = scr_list.iter().find(|s| s.id == mon).or_else(|| scr_list.first()).map(|s| s.key.clone()).unwrap_or_default();
        // Desktop GUID via public IVirtualDesktopManager only. Zeroed GUID means pinned to all desktops.
        let desk = match d {
            Some(mgr) => match mgr.GetWindowDesktopId(w) {
                Ok(g) if g != GUID::zeroed() => guid_text(g),
                _ => return None,
            },
            None => "default".into(),
        };
        Some(Facts { id: h, app, desk, screen, at, owned, sizable, topmost, dialog, elevated, small, minimized, maximized, arranged, full, hung })
    }
}

fn mods_of(h: Hotkey) -> HOT_KEY_MODIFIERS {
    let mut m = MOD_NOREPEAT;
    if h.win {
        m |= MOD_WIN;
    }
    if h.ctrl {
        m |= MOD_CONTROL;
    }
    if h.alt {
        m |= MOD_ALT;
    }
    if h.shift {
        m |= MOD_SHIFT;
    }
    m
}

// Thread-local event queue pushed by WinEvent hooks running on the tiling thread.
enum WinEv {
    Foreground(HWND),
    MoveSizeStart(HWND),
    MoveSizeEnd(HWND),
    Location(HWND),
}
thread_local! {
    static EVENTS: RefCell<Vec<WinEv>> = const { RefCell::new(vec![]) };
    static FOLLOW_HOOK: RefCell<Option<HWINEVENTHOOK>> = const { RefCell::new(None) };
}

unsafe extern "system" fn win_event_cb(_: HWINEVENTHOOK, event: u32, h: HWND, obj: i32, child: i32, _: u32, _: u32) {
    if obj != OBJID_WINDOW.0 || child != 0 || h.is_invalid() {
        return;
    }
    let ev = match event {
        EVENT_SYSTEM_FOREGROUND => WinEv::Foreground(h),
        EVENT_SYSTEM_MOVESIZESTART => WinEv::MoveSizeStart(h),
        EVENT_SYSTEM_MOVESIZEEND => WinEv::MoveSizeEnd(h),
        EVENT_OBJECT_LOCATIONCHANGE => WinEv::Location(h),
        _ => return,
    };
    EVENTS.with(|q| q.borrow_mut().push(ev));
}

fn follow_foreground_thread(h: HWND) {
    unsafe {
        FOLLOW_HOOK.with(|slot| {
            if let Some(old) = slot.borrow_mut().take() {
                let _ = UnhookWinEvent(old);
            }
            let thread = GetWindowThreadProcessId(h, None);
            if thread != 0 {
                let hook = SetWinEventHook(EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE, None, Some(win_event_cb), 0, thread, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS);
                if !hook.is_invalid() {
                    *slot.borrow_mut() = Some(hook);
                }
            }
        });
    }
}

struct DragState {
    hwnd: isize,
    start: Area,
    last: Area,
    resizing: bool,
    last_apply: Instant,
}

struct Engine {
    cfg: TilingCfg,
    board: Board,
    post: Box<dyn Fn(Now) + Send>,
    mutex: Option<HANDLE>,
    desktops: Option<IVirtualDesktopManager>,
    self_elevated: bool,
    scr_list: Vec<Screen>,
    windows: Vec<(isize, String)>,
    before: BTreeMap<isize, SavedWindow>,
    asked: HashMap<isize, Area>,
    external_moves: HashMap<isize, VecDeque<Instant>>,
    registered: BTreeMap<u32, Do>,
    taken: Vec<Do>,
    held: bool,
    fancy: bool,
    other: bool,
    no_backup: bool,
    measure_armed: bool,
    drag: Option<DragState>,
    before_path: PathBuf,
    layouts_path: PathBuf,
    scope: Option<Vec<isize>>,
    last_now: Option<Now>,
}

impl Engine {
    fn new(cfg: TilingCfg, post: impl Fn(Now) + Send + 'static, scope: Option<Vec<isize>>) -> Engine {
        let mutex = if scope.is_some() { None } else { acquire_mutex() };
        let other = scope.is_none() && mutex.is_none();
        let desktops = unsafe { CoCreateInstance(&VirtualDesktopManager, None, CLSCTX_INPROC_SERVER).ok() };
        let layouts_path = layouts_path();
        let mut board = Board::new();
        board.set_desk_layouts(load_layouts(&layouts_path));
        Engine {
            cfg,
            board,
            post: Box::new(post),
            mutex,
            desktops,
            self_elevated: wins::elevated(std::process::id()),
            scr_list: screens(),
            windows: vec![],
            before: BTreeMap::new(),
            asked: HashMap::new(),
            external_moves: HashMap::new(),
            registered: BTreeMap::new(),
            taken: vec![],
            held: false,
            fancy: fancy_running(),
            other,
            no_backup: false,
            measure_armed: false,
            drag: None,
            before_path: before_path(),
            layouts_path,
            scope,
            last_now: None,
        }
    }

    fn run(&mut self, rx: Receiver<Cmd>) {
        // Never touch anything if another copy is already tiling.
        if !self.other && self.scope.is_none() {
            self.register_hotkeys();
        }
        let mut hooks = vec![];
        if !self.other {
            unsafe {
                for (a, b) in [(EVENT_SYSTEM_MOVESIZESTART, EVENT_SYSTEM_MOVESIZEEND), (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND)] {
                    let hk = SetWinEventHook(a, b, None, Some(win_event_cb), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS);
                    if !hk.is_invalid() {
                        hooks.push(hk);
                    }
                }
                follow_foreground_thread(GetForegroundWindow());
            }
        }
        self.emit();

        let mut msg = MSG::default();
        loop {
            let ret = unsafe { GetMessageW(&mut msg, None, 0, 0).0 };
            if ret <= 0 {
                break;
            }
            match msg.message {
                WAKE_MSG => {
                    while let Ok(cmd) = rx.try_recv() {
                        self.handle_cmd(cmd);
                    }
                }
                STOP_MSG => {
                    break;
                }
                WM_HOTKEY => {
                    if let Some(&d) = self.registered.get(&(msg.wParam.0 as u32)) {
                        self.handle_do(d);
                    }
                }
                WM_TIMER if msg.wParam.0 == MEASURE_TIMER => {
                    self.disarm_measure();
                    self.on_measure();
                }
                _ => unsafe {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                },
            }
            self.drain_events();
        }

        self.disarm_measure();
        self.unregister_hotkeys();
        unsafe {
            for hk in hooks {
                let _ = UnhookWinEvent(hk);
            }
            FOLLOW_HOOK.with(|slot| {
                if let Some(old) = slot.borrow_mut().take() {
                    let _ = UnhookWinEvent(old);
                }
            });
        }
        // Clean stop: restore windows that the user didn't move themselves.
        self.restore_clean();
        if let Some(m) = self.mutex.take() {
            unsafe {
                let _ = CloseHandle(m);
            }
        }
    }

    fn handle_cmd(&mut self, cmd: Cmd) {
        if self.other {
            return;
        }
        match cmd {
            Cmd::Look(list) => {
                self.windows = list;
                self.refresh();
            }
            Cmd::Config(cfg) => {
                self.cfg = cfg;
                self.fancy = fancy_running();
                if self.scope.is_none() {
                    self.register_hotkeys();
                }
                self.refresh();
            }
            Cmd::Do(d) => self.handle_do(d),
            Cmd::Float(h) => {
                self.board.set_floating(h, true);
                self.restore_one_if_saved(h, false);
                self.apply(false);
                self.emit();
            }
            Cmd::Hold(hold) => {
                if self.held != hold {
                    self.held = hold;
                    if self.scope.is_none() {
                        self.register_hotkeys();
                    }
                    if !hold {
                        self.refresh();
                    }
                    self.emit();
                }
            }
            Cmd::Screens => {
                self.scr_list = screens();
                self.refresh();
            }
        }
    }

    fn handle_do(&mut self, d: Do) {
        let front = wins::foreground();
        let changed = self.board.act(d, front, &self.cfg);
        if !changed {
            return;
        }
        match d {
            Do::Pause => {
                if self.scope.is_none() {
                    self.register_hotkeys();
                }
                if !self.board.paused {
                    self.refresh();
                }
            }
            Do::Next => {
                save_layouts(&self.layouts_path, self.board.desk_layouts());
                self.apply(true);
            }
            Do::Float => {
                if self.board.is_floating(front) {
                    self.restore_one_if_saved(front, false);
                }
                self.refresh();
            }
            _ => {
                self.apply(true);
            }
        }
        self.emit();
    }

    fn register_hotkeys(&mut self) {
        self.unregister_hotkeys();
        self.taken.clear();
        if self.held || !self.cfg.on {
            return;
        }
        let mut id = 1u32;
        for d in Do::ALL {
            // While paused, only the Pause shortcut stays active so the user can resume.
            if self.board.paused && d != Do::Pause {
                continue;
            }
            let Some(h) = self.cfg.hotkey(d) else { continue };
            let ok = unsafe { RegisterHotKey(None, id as i32, mods_of(h), h.key as u32).is_ok() };
            if ok {
                self.registered.insert(id, d);
            } else {
                self.taken.push(d);
            }
            id += 1;
        }
    }

    fn unregister_hotkeys(&mut self) {
        for id in self.registered.keys().copied().collect::<Vec<_>>() {
            unsafe {
                let _ = UnregisterHotKey(None, id as i32);
            }
        }
        self.registered.clear();
    }

    fn refresh(&mut self) {
        if self.held || self.board.paused || self.no_backup {
            return;
        }
        // Pause silently while "Show desktop" has hidden windows behind the desktop.
        if self.scope.is_none() && !wins::behind_desktop().is_empty() {
            return;
        }
        self.scr_list = screens();
        let desktop_ref = if self.scope.is_some() { None } else { self.desktops.as_ref() };
        let mut now = Vec::with_capacity(self.windows.len());
        for (h, app) in &self.windows {
            if let Some(ref only) = self.scope {
                if !only.contains(h) {
                    continue;
                }
            }
            if let Some(f) = facts_of(*h, app.clone(), desktop_ref, &self.scr_list, self.self_elevated) {
                now.push(f);
            }
        }
        // Only apply on the active desktop.
        let front = wins::foreground();
        self.board.sync(&now, |id| !wins::exists(id), front, &self.scr_list, &self.cfg);
        self.apply(true);
        self.emit();
    }

    /// Saves original state of any window we haven't touched yet.
    /// Returns `false` if `tiling-before.json` could not be written (refuse to move anything without a backup!).
    fn ensure_backup(&mut self, targets: &[(isize, Area)]) -> bool {
        let mut dirty = false;
        for &(h, _) in targets {
            if self.before.contains_key(&h) {
                continue;
            }
            let w = hwnd(h);
            let Some(rect) = seen(h) else { continue };
            let pid = wins::pid(w);
            let started = started_ms(pid).unwrap_or(0);
            let maximized = unsafe { IsZoomed(w).as_bool() };
            let arranged = is_arranged(w);
            self.before.insert(h, SavedWindow { hwnd: h, pid, started, seen: rect, maximized, arranged, last_put: None });
            dirty = true;
        }
        if dirty && !self.persist_before() {
            self.no_backup = true;
            self.emit();
            return false;
        }
        true
    }

    fn persist_before(&self) -> bool {
        if self.before.is_empty() {
            let _ = std::fs::remove_file(&self.before_path);
            return true;
        }
        let file = BeforeFile { windows: self.before.values().cloned().collect() };
        store::save(&self.before_path, &file).is_ok()
    }

    fn apply(&mut self, arm_measure: bool) {
        if self.held || self.board.paused || self.no_backup || self.drag.is_some() {
            return;
        }
        let active_desk = self.current_desk();
        let targets = match active_desk {
            Some(ref d) => self.board.places_on_desk(&self.scr_list, d, &self.cfg),
            None => self.board.places(&self.scr_list, &self.cfg),
        };
        if targets.is_empty() {
            return;
        }
        if !self.ensure_backup(&targets) {
            return;
        }
        let mut moved_any = false;
        let mut backup_dirty = false;
        for &(h, to) in &targets {
            if let Some(cur) = seen(h) {
                if area_close(cur, to, 1) {
                    continue;
                }
            }
            if put(h, to) {
                self.asked.insert(h, to);
                if let Some(b) = self.before.get_mut(&h) {
                    b.last_put = Some(to);
                    backup_dirty = true;
                }
                moved_any = true;
            } else {
                // Refused (e.g. elevated or access denied): float it.
                self.board.mark_refuses(h);
            }
        }
        if backup_dirty {
            let _ = self.persist_before();
        }
        if moved_any && arm_measure {
            self.arm_measure();
        }
    }

    fn current_desk(&self) -> Option<String> {
        if self.scope.is_some() {
            return Some("default".into());
        }
        let mgr = self.desktops.as_ref()?;
        let front = wins::foreground();
        if front != 0 {
            if let Ok(g) = unsafe { mgr.GetWindowDesktopId(hwnd(front)) } {
                if g != GUID::zeroed() {
                    return Some(guid_text(g));
                }
            }
        }
        None
    }

    fn arm_measure(&mut self) {
        if !self.measure_armed {
            unsafe {
                let _ = SetTimer(None, MEASURE_TIMER, MEASURE_MS, None);
            }
            self.measure_armed = true;
        }
    }

    fn disarm_measure(&mut self) {
        if self.measure_armed {
            unsafe {
                let _ = KillTimer(None, MEASURE_TIMER);
            }
            self.measure_armed = false;
        }
    }

    fn on_measure(&mut self) {
        let mut recalc = false;
        for (h, asked) in std::mem::take(&mut self.asked) {
            let Some(got) = seen(h) else { continue };
            let mon = wins::monitor_of(h);
            let scale = self.scr_list.iter().find(|s| s.id == mon).map_or(1.0, |s| s.scale);
            if self.board.measured(h, asked, got, scale) {
                recalc = true;
            }
        }
        if recalc {
            // Re-apply once without re-arming endlessly.
            self.apply(false);
            self.emit();
        }
    }

    fn drain_events(&mut self) {
        let evs = EVENTS.with(|q| std::mem::take(&mut *q.borrow_mut()));
        for ev in evs {
            match ev {
                WinEv::Foreground(h) => {
                    follow_foreground_thread(h);
                }
                WinEv::MoveSizeStart(h) => {
                    let id = wid(h);
                    if self.before.contains_key(&id) && !self.board.is_floating(id) && !self.held && !self.board.paused {
                        if let Some(start) = seen(id) {
                            self.drag = Some(DragState { hwnd: id, start, last: start, resizing: false, last_apply: Instant::now() });
                        }
                    }
                }
                WinEv::Location(h) => {
                    let id = wid(h);
                    if let Some(ref mut d) = self.drag {
                        if d.hwnd == id {
                            if let Some(cur) = seen(id) {
                                if (cur.w - d.start.w).abs() >= 2 || (cur.h - d.start.h).abs() >= 2 {
                                    d.resizing = true;
                                    if d.last_apply.elapsed() >= DRAG_THROTTLE {
                                        let from = d.last;
                                        d.last = cur;
                                        d.last_apply = Instant::now();
                                        if self.board.resized(id, from, cur, &self.scr_list, &self.cfg) {
                                            self.apply_neighbors(id);
                                        }
                                    }
                                }
                            }
                            continue;
                        }
                    }
                    // Outside a drag: detect apps / FancyZones repeatedly fighting our placement.
                    if let Some(b) = self.before.get(&id) {
                        if let Some(expected) = b.last_put {
                            if let Some(cur) = seen(id) {
                                if !area_close(cur, expected, 8) && !self.held && !self.board.paused {
                                    let now = Instant::now();
                                    let q = self.external_moves.entry(id).or_default();
                                    while q.front().is_some_and(|t| now.duration_since(*t) > REFUSE_WINDOW) {
                                        q.pop_front();
                                    }
                                    if q.back().is_none_or(|t| now.duration_since(*t) > Duration::from_millis(200)) {
                                        q.push_back(now);
                                    }
                                    if q.len() >= REFUSE_LIMIT {
                                        self.board.mark_refuses(id);
                                        q.clear();
                                        self.emit();
                                    }
                                }
                            }
                        }
                    }
                }
                WinEv::MoveSizeEnd(h) => {
                    let id = wid(h);
                    let Some(d) = self.drag.take() else { continue };
                    if d.hwnd != id {
                        continue;
                    }
                    if d.resizing {
                        if let Some(cur) = seen(id) {
                            self.board.resized(id, d.last, cur, &self.scr_list, &self.cfg);
                        }
                        self.apply(true);
                    } else if self.cfg.drag {
                        let (cx, cy) = util::cursor();
                        let ctrl = util::pressed(VK_CONTROL);
                        let arranged = is_arranged(h);
                        self.board.dropped(id, cx, cy, ctrl || arranged, &self.scr_list, &self.cfg);
                        if ctrl || arranged {
                            self.restore_one_if_saved(id, true);
                        } else {
                            self.apply(true);
                        }
                    }
                    self.emit();
                }
            }
        }
    }

    /// Moves only neighbors during a live border drag (never the dragged window itself).
    fn apply_neighbors(&mut self, dragged: isize) {
        let active_desk = self.current_desk();
        let targets = match active_desk {
            Some(ref d) => self.board.places_on_desk(&self.scr_list, d, &self.cfg),
            None => self.board.places(&self.scr_list, &self.cfg),
        };
        for &(h, to) in &targets {
            if h == dragged {
                continue;
            }
            if let Some(cur) = seen(h) {
                if area_close(cur, to, 1) {
                    continue;
                }
            }
            if put(h, to) {
                if let Some(b) = self.before.get_mut(&h) {
                    b.last_put = Some(to);
                }
            }
        }
    }

    fn restore_one_if_saved(&mut self, h: isize, keep_where_user_put: bool) {
        if let Some(entry) = self.before.remove(&h) {
            if !keep_where_user_put && matches_process(&entry) {
                restore_window(&entry);
            }
            let _ = self.persist_before();
        }
    }

    /// Clean stop: restores windows that are still where Bar placed them.
    /// Windows moved manually by the user remain where the user left them.
    fn restore_clean(&mut self) {
        for entry in self.before.values() {
            if !matches_process(entry) {
                continue;
            }
            let untouched = match (entry.last_put, seen(entry.hwnd)) {
                (Some(last), Some(now)) => area_close(now, last, 4),
                (None, _) => false,
                _ => true,
            };
            if untouched {
                restore_window(entry);
            }
        }
        self.before.clear();
        let _ = std::fs::remove_file(&self.before_path);
    }

    fn emit(&mut self) {
        let now = Now { free: self.board.freed(), taken: self.taken.clone(), held: self.held, paused: self.board.paused, fancy: self.fancy, other: self.other, no_backup: self.no_backup };
        if self.last_now.as_ref() != Some(&now) {
            self.last_now = Some(now.clone());
            (self.post)(now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::LRESULT;
    use windows::Win32::UI::HiDpi::{SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};

    fn make_test_window(x: i32, y: i32, w: i32, h: i32) -> HWND {
        unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let win = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("STATIC"), w!("Bar tiling test"), WS_OVERLAPPEDWINDOW, x, y, w, h, None, None, None, None).unwrap();
            let _ = ShowWindow(win, SW_SHOWNOACTIVATE);
            win
        }
    }

    #[test]
    fn backup_restore_and_pid_mismatch() {
        let w = make_test_window(60, 60, 320, 220);
        let h = wid(w);
        let orig = Area::new(70, 80, 360, 240);
        assert!(put(h, orig));
        let pid = wins::pid(w);
        let started = started_ms(pid).unwrap_or(0);

        let path = std::env::temp_dir().join(format!("bar-tiling-before-{pid}.json"));
        // Write backup, move window elsewhere, then restore_left_in puts it back and deletes file.
        let file = BeforeFile {
            windows: vec![
                SavedWindow { hwnd: h, pid, started, seen: orig, maximized: false, arranged: false, last_put: Some(orig) },
                // Wrong PID entry must be ignored without crashing.
                SavedWindow { hwnd: h, pid: pid.wrapping_add(99999), started, seen: Area::new(10, 10, 100, 100), maximized: false, arranged: false, last_put: None },
            ],
        };
        store::save(&path, &file).unwrap();
        assert!(put(h, Area::new(200, 180, 420, 300)));
        restore_left_in(&path);
        let after = seen(h);
        unsafe {
            let _ = DestroyWindow(w);
        }
        assert_eq!(after, Some(orig));
        assert!(!path.exists(), "backup file should be removed after recovery");
    }

    #[test]
    fn scoped_engine_tiles_only_created_windows_and_restores_on_stop() {
        let w1 = make_test_window(50, 50, 300, 220);
        let w2 = make_test_window(90, 90, 300, 220);
        let (h1, h2) = (wid(w1), wid(w2));
        let (orig1, orig2) = (seen(h1).unwrap(), seen(h2).unwrap());

        let (tx, rx) = mpsc::channel();
        let (tid_tx, tid_rx) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel();
        let cfg = TilingCfg { on: true, gap: 0, edge_gap: 0, ..Default::default() };
        let before_path = std::env::temp_dir().join(format!("bar-tiling-scoped-{}.json", std::process::id()));
        let layouts_path = std::env::temp_dir().join(format!("bar-tiling-layouts-{}.json", std::process::id()));
        let path_for_thread = before_path.clone();
        let layouts_for_thread = layouts_path.clone();

        std::thread::spawn(move || {
            unsafe {
                SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
                let _ = PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE);
            }
            let _ = tid_tx.send(unsafe { GetCurrentThreadId() });
            let mut eng = Engine::new(cfg, |_| {}, Some(vec![h1, h2]));
            eng.before_path = path_for_thread;
            eng.layouts_path = layouts_for_thread;
            eng.run(rx);
            let _ = done_tx.send(());
        });

        let pump = |ms: u64| {
            let end = Instant::now() + Duration::from_millis(ms);
            let mut m = MSG::default();
            while Instant::now() < end {
                unsafe {
                    while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                        let _ = TranslateMessage(&m);
                        DispatchMessageW(&m);
                    }
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        };

        let tid = tid_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        let _ = tx.send(Cmd::Look(vec![(h1, "test1.exe".into()), (h2, "test2.exe".into())]));
        unsafe {
            let _ = PostThreadMessageW(tid, WAKE_MSG, WPARAM(0), LPARAM(0));
        }
        pump(250);

        let tiled1 = seen(h1).unwrap();
        let tiled2 = seen(h2).unwrap();
        assert_ne!(tiled1, orig1, "window 1 should have been tiled");
        assert_ne!(tiled2, orig2, "window 2 should have been tiled");
        assert!(!tiled1.overlaps(tiled2), "tiled windows must not overlap");

        unsafe {
            let _ = PostThreadMessageW(tid, STOP_MSG, WPARAM(0), LPARAM(0));
        }
        let end = Instant::now() + Duration::from_secs(3);
        let mut done = false;
        while Instant::now() < end {
            pump(15);
            if done_rx.try_recv().is_ok() {
                done = true;
                break;
            }
        }
        assert!(done, "tiling thread should stop cleanly");

        let back1 = seen(h1).unwrap();
        let back2 = seen(h2).unwrap();
        unsafe {
            let _ = DestroyWindow(w1);
            let _ = DestroyWindow(w2);
        }
        let _ = std::fs::remove_file(&before_path);
        let _ = std::fs::remove_file(&layouts_path);
        assert_eq!(back1, orig1, "window 1 should return to its original place");
        assert_eq!(back2, orig2, "window 2 should return to its original place");
    }

    /// Two windows whose real minimum is wider than half the screen. The one that cannot fit must come back
    /// on stop: a cell Windows refuses is not a move the user made.
    #[test]
    fn a_window_clamped_by_its_minimum_is_restored_on_stop() {
        const MIN_W: i32 = 1800;
        unsafe extern "system" fn min_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            if m == WM_GETMINMAXINFO {
                let info = unsafe { &mut *(l.0 as *mut MINMAXINFO) };
                info.ptMinTrackSize.x = MIN_W;
                info.ptMinTrackSize.y = 400;
                return LRESULT(0);
            }
            unsafe { DefWindowProcW(h, m, w, l) }
        }
        let (w1, w2) = unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let wc = WNDCLASSW { lpfnWndProc: Some(min_proc), lpszClassName: w!("BarTilingMin"), ..Default::default() };
            RegisterClassW(&wc);
            let make = |x, y| {
                let win = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("BarTilingMin"), w!("Bar tiling min"), WS_OVERLAPPEDWINDOW, x, y, 1900, 500, None, None, None, None).unwrap();
                let _ = ShowWindow(win, SW_SHOWNOACTIVATE);
                win
            };
            (make(60, 60), make(80, 80))
        };
        let (h1, h2) = (wid(w1), wid(w2));
        let (orig1, orig2) = (seen(h1).unwrap(), seen(h2).unwrap());
        let (tx, rx) = mpsc::channel();
        let (tid_tx, tid_rx) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel();
        let cfg = TilingCfg { on: true, gap: 8, edge_gap: 8, ..Default::default() };
        let before_path = std::env::temp_dir().join(format!("bar-tiling-min-{}.json", std::process::id()));
        let layouts_path = std::env::temp_dir().join(format!("bar-tiling-min-layouts-{}.json", std::process::id()));
        let path_for_thread = before_path.clone();
        let layouts_for_thread = layouts_path.clone();
        std::thread::spawn(move || {
            unsafe {
                SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
                let _ = PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE);
            }
            let _ = tid_tx.send(unsafe { GetCurrentThreadId() });
            let mut eng = Engine::new(cfg, |_| {}, Some(vec![h1, h2]));
            eng.before_path = path_for_thread;
            eng.layouts_path = layouts_for_thread;
            eng.run(rx);
            let _ = done_tx.send(());
        });
        let pump = |ms: u64| {
            let end = Instant::now() + Duration::from_millis(ms);
            let mut m = MSG::default();
            while Instant::now() < end {
                unsafe {
                    while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                        let _ = TranslateMessage(&m);
                        DispatchMessageW(&m);
                    }
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        let tid = tid_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        let _ = tx.send(Cmd::Look(vec![(h1, "wide1.exe".into()), (h2, "wide2.exe".into())]));
        unsafe {
            let _ = PostThreadMessageW(tid, WAKE_MSG, WPARAM(0), LPARAM(0));
        }
        // The measure timer is 150 ms, and the minimum is applied on this thread.
        pump(800);
        unsafe {
            let _ = PostThreadMessageW(tid, STOP_MSG, WPARAM(0), LPARAM(0));
        }
        let end = Instant::now() + Duration::from_secs(3);
        let mut done = false;
        while Instant::now() < end {
            pump(15);
            if done_rx.try_recv().is_ok() {
                done = true;
                break;
            }
        }
        let back1 = seen(h1);
        let back2 = seen(h2);
        unsafe {
            let _ = DestroyWindow(w1);
            let _ = DestroyWindow(w2);
        }
        let _ = std::fs::remove_file(&before_path);
        let _ = std::fs::remove_file(&layouts_path);
        assert!(done, "tiling thread should stop cleanly");
        assert_eq!(back1, Some(orig1), "window 1 should return to its original place");
        assert_eq!(back2, Some(orig2), "window 2 should return to its original place");
    }

    #[test]
    fn hotkey_already_taken_is_reported() {
        // Reserve a harmless Ctrl+Alt+Shift+F19 combination on this thread first.
        let vk = 0x82u32; // F19
        let mods = MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT;
        let first_ok = unsafe { RegisterHotKey(None, 9001, mods, vk).is_ok() };
        if !first_ok {
            return; // Environment already holds F19.
        }
        let second_ok = unsafe { RegisterHotKey(None, 9002, mods, vk).is_ok() };
        unsafe {
            let _ = UnregisterHotKey(None, 9001);
            if second_ok {
                let _ = UnregisterHotKey(None, 9002);
            }
        }
        assert!(!second_ok, "RegisterHotKey should report conflict");
    }
}
