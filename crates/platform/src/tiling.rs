//! The thread that keeps windows arranged.
//! Recovery always runs first: `tiling-before.json` is written atomically before any window is moved.
use crate::opening::{put, screens, seen};
use crate::util::{self, hwnd, id as wid};
use crate::wins;
use bar_core::hotkey::Hotkey;
use bar_core::opening::{Area, Screen};
use bar_core::store;
use bar_core::tiling::{Answer, Ask, BeforeFile, Board, Do, Facts, Layout, PutBy, SavedLayout, SavedWindow, TilingCfg, Why};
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
use windows::Win32::UI::HiDpi::{SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, VK_CONTROL};
use windows::Win32::UI::Shell::{IVirtualDesktopManager, VirtualDesktopManager};
use windows::Win32::UI::WindowsAndMessaging::*;

const BEFORE_FILE: &str = "tiling-before.json";
const LAYOUTS_FILE: &str = "tiling.json";
const MAX_LAYOUTS: usize = 64;
const WAKE_MSG: u32 = WM_APP + 1;
const STOP_MSG: u32 = WM_APP + 2;
const EVENT_MSG: u32 = WM_APP + 3;
const MEASURE_TIMER: usize = 1;
const MEASURE_MS: u32 = 150;
/// A window still where it was so long after it was asked to go has answered.
const LEAVE_WAIT: Duration = Duration::from_millis(600);
/// A minimum is learned only after the visible rectangle has stopped changing.
const STABLE_MEASURE: Duration = Duration::from_millis(300);
/// A window that is still in motion gets this long before it is freed and sent home.
const MOVE_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a window is watched after it was asked to go somewhere. Not there by then, it is left alone.
const SETTLE_WAIT: Duration = Duration::from_millis(1800);
/// How long a stop may take to see every window back at its place. The shell waits a second for all of it.
const HOME_WAIT: Duration = Duration::from_millis(700);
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
                // Same context as the program. A thread that does not have it reports made-up places on a screen whose scale differs.
                SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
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
    bring_home(file.windows.into_iter().filter(matches_process).collect());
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

fn is_home(entry: &SavedWindow) -> bool {
    seen(entry.hwnd) == Some(entry.seen) || entry.maximized && unsafe { IsZoomed(hwnd(entry.hwnd)).as_bool() }
}

/// Puts them back and looks whether they have got there. One that comes from a screen with another scale changes its size and
/// its invisible frame on the way, so it can need to be told again.
fn bring_home(entries: Vec<SavedWindow>) {
    if entries.is_empty() {
        return;
    }
    for entry in &entries {
        restore_window(entry);
    }
    let end = Instant::now() + HOME_WAIT;
    let mut calm = 0;
    // Twice in a row: a move from before can still be on its way.
    while calm < 2 && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
        calm += 1;
        for entry in entries.iter().filter(|e| wins::exists(e.hwnd) && !wins::hung(e.hwnd) && !is_home(e)) {
            restore_window(entry);
            calm = 0;
        }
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
        Some(Facts { id: h, app, desk, screen, at, put_by: PutBy::Others, owned, sizable, topmost, dialog, elevated, small, minimized, maximized, arranged, full, hung })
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
    /// With the place it was at.
    MoveSizeStart(HWND, Area),
    /// With the visible rectangle, mouse position and Ctrl state captured at the event.
    MoveSizeEnd(HWND, Option<Area>, i32, i32, bool),
    Location(HWND, Option<Area>),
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
        EVENT_SYSTEM_MOVESIZESTART => match seen(wid(h)) {
            Some(at) => WinEv::MoveSizeStart(h, at),
            None => return,
        },
        EVENT_SYSTEM_MOVESIZEEND => {
            let (x, y) = util::cursor();
            WinEv::MoveSizeEnd(h, seen(wid(h)), x, y, util::pressed(VK_CONTROL))
        }
        EVENT_OBJECT_LOCATIONCHANGE => WinEv::Location(h, seen(wid(h))),
        _ => return,
    };
    tell(ev);
}
/// Windows calls back while the thread waits for a message, and that alone does not end the wait. What the user does with a
/// window must be known before the next look at the windows, or that one puts it back into its cell.
fn tell(ev: WinEv) {
    let first = EVENTS.with_borrow_mut(|q| {
        q.push(ev);
        q.len() == 1
    });
    if first {
        unsafe {
            let _ = PostThreadMessageW(GetCurrentThreadId(), EVENT_MSG, WPARAM(0), LPARAM(0));
        }
    }
}
/// An edge was pulled: the opposite one has stayed. A window that is only moved also gets another size, from a screen with
/// another scale.
fn pulled(from: Area, to: Area) -> bool {
    let sized = (to.w - from.w).abs() >= 2 || (to.h - from.h).abs() >= 2;
    sized && (to.x == from.x || to.right() == from.right()) && (to.y == from.y || to.bottom() == from.bottom())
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
    moved: bool,
    resizing: bool,
    last_apply: Instant,
}

/// All that is known of a window Bar has touched. There is one from before its first move until it is back at its place, or
/// until the user takes it.
struct Track {
    /// Its place before Bar touched it. Nothing Bar does ever changes it.
    home: SavedWindow,
    /// Where it was last asked to go, and when. Nothing once somebody else has put it where it is.
    ask: Option<(Ask, Instant)>,
    /// Last visible rectangle and when it became stable enough to measure.
    stable: Option<(Area, Instant)>,
    /// That is its home. The track ends there.
    returning: bool,
}
impl Track {
    fn answer(&self, got: Area) -> Option<Answer> {
        self.ask.as_ref().map(|(a, since)| a.answer(got, since.elapsed() >= LEAVE_WAIT))
    }
    fn young(&self) -> bool {
        self.ask.as_ref().is_some_and(|(_, since)| since.elapsed() < SETTLE_WAIT)
    }
    /// Bar has put it where it is, or it is on its way.
    fn ours(&self, got: Option<Area>) -> bool {
        let Some(got) = got else { return self.ask.is_some() };
        self.answer(got).is_some_and(|a| a != Answer::Elsewhere) || self.ask.as_ref().is_some_and(|(a, _)| !a.landed)
    }
}

/// An ordinary window that answers. Maximized, arranged and minimized ones have a size Windows gave them.
fn answers(h: isize) -> bool {
    let w = hwnd(h);
    unsafe { !IsIconic(w).as_bool() && !IsZoomed(w).as_bool() && !is_arranged(w) && !wins::hung(h) }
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
    tracks: BTreeMap<isize, Track>,
    external_moves: HashMap<isize, VecDeque<Instant>>,
    registered: BTreeMap<u32, Do>,
    taken: Vec<Do>,
    held: bool,
    fancy: bool,
    other: bool,
    no_backup: bool,
    timer: usize,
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
            tracks: BTreeMap::new(),
            external_moves: HashMap::new(),
            registered: BTreeMap::new(),
            taken: vec![],
            held: false,
            fancy: fancy_running(),
            other,
            no_backup: false,
            timer: 0,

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
            if !self.take(&msg, &rx) {
                break;
            }
        }
        self.disarm();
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

    /// One message. `false` when it was the last.
    fn take(&mut self, msg: &MSG, rx: &Receiver<Cmd>) -> bool {
        // First what has happened before it.
        self.drain_events();
        match msg.message {
            WAKE_MSG => {
                while let Ok(cmd) = rx.try_recv() {
                    self.handle_cmd(cmd);
                }
            }
            STOP_MSG => return false,
            EVENT_MSG => {}
            WM_HOTKEY => {
                if let Some(&d) = self.registered.get(&(msg.wParam.0 as u32)) {
                    self.handle_do(d);
                }
            }
            WM_TIMER if self.timer != 0 && msg.wParam.0 == self.timer => self.on_timer(),
            _ => unsafe {
                let _ = TranslateMessage(msg);
                DispatchMessageW(msg);
            },
        }
        self.drain_events();
        true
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
                self.send_home(h);
                self.apply();
                self.emit();
            }
            Cmd::Hold(hold) => {
                if self.held != hold {
                    self.held = hold;
                    if self.scope.is_none() {
                        self.register_hotkeys();
                    }
                    if hold {
                        // Meanwhile others move the windows: a space that opens, Windows when a screen goes. That is no refusal.
                        self.disarm();
                        self.external_moves.clear();
                    } else {
                        self.find_moved();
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

    /// The hold is over. Those that are not where we put them have been moved by somebody else.
    fn find_moved(&mut self) {
        self.tracks.retain(|&h, t| {
            let Some(now) = seen(h) else { return true };
            if let Some((a, since)) = &mut t.ask {
                let arrived = matches!(a.answer(now, false), Answer::There | Answer::Grew);
                if !arrived && since.elapsed() >= LEAVE_WAIT {
                    t.ask = None;
                }
            }
            // Sent home before it, and then put somewhere else.
            !t.returning || t.ask.is_some()
        });
        self.persist();
    }
    /// Who has put it where it is now.
    fn put_by(&self, h: isize, at: Area) -> PutBy {
        match self.tracks.get(&h).and_then(|t| t.ask.as_ref()) {
            None => PutBy::Others,
            Some((a, _)) if a.leaving(at) => PutBy::Leaving,
            // An unanswered Bar placement can be between monitors during a DPI/minimum-size
            // transition. Only an explicit user drag/drop removes its track; keep this answer
            // owned by Bar until it lands, returns home, or times out.
            Some(_) => PutBy::Us,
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
                self.apply();
            }
            Do::Float => {
                if self.board.is_floating(front) {
                    self.send_home(front);
                }
                self.refresh();
            }
            _ => {
                self.apply();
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
            if let Some(mut f) = facts_of(*h, app.clone(), desktop_ref, &self.scr_list, self.self_elevated) {
                f.put_by = self.put_by(*h, f.at);
                now.push(f);
            }
        }
        // Only apply on the active desktop.
        let front = wins::foreground();
        self.board.sync(&now, |id| !wins::exists(id), front, &self.scr_list, &self.cfg);
        self.apply();
        self.emit();
    }

    /// Saves original state of any window we haven't touched yet.
    /// Returns `false` if `tiling-before.json` could not be written (refuse to move anything without a backup!).
    fn ensure_backup(&mut self, targets: &[(isize, Area)]) -> bool {
        let mut dirty = false;
        for &(h, _) in targets {
            let w = hwnd(h);
            let Some(rect) = seen(h) else { continue };
            let pid = wins::pid(w);
            let started = started_ms(pid).unwrap_or(0);
            // Also on its way home: that is still its place, not where it is passing by.
            if let Some(t) = self.tracks.get_mut(&h).filter(|t| (t.home.pid, t.home.started) == (pid, started)) {
                t.returning = false;
                continue;
            }
            let home = SavedWindow { hwnd: h, pid, started, seen: rect, maximized: unsafe { IsZoomed(w).as_bool() }, arranged: is_arranged(w), last_put: None };
            self.tracks.insert(h, Track { home, ask: None, stable: None, returning: false });
            dirty = true;
        }
        if dirty && !self.persist() {
            self.no_backup = true;
            self.emit();
            return false;
        }
        true
    }

    fn persist(&self) -> bool {
        if self.tracks.is_empty() {
            let _ = std::fs::remove_file(&self.before_path);
            return true;
        }
        let file = BeforeFile { windows: self.tracks.values().map(|t| SavedWindow { last_put: t.ask.as_ref().map(|(a, _)| a.to), ..t.home.clone() }).collect() };
        store::save(&self.before_path, &file).is_ok()
    }

    /// What the windows we have asked have answered so far. `true` when one of them needs more room than it was given.
    fn listen(&mut self) -> bool {
        let mut learned = false;
        let dragged = self.drag.as_ref().map(|d| d.hwnd);
        for (&h, t) in &mut self.tracks {
            if Some(h) == dragged || !answers(h) {
                continue;
            }
            let Some(got) = seen(h) else { continue };
            let Some(answer) = t.answer(got) else { continue };
            let Some((ask, _)) = &mut t.ask else { continue };
            let now = Instant::now();
            match &mut t.stable {
                Some((last, _)) if area_close(*last, got, 1) => {}
                Some((last, since)) => {
                    *last = got;
                    *since = now;
                    continue;
                }
                None => {
                    t.stable = Some((got, now));
                    continue;
                }
            }
            ask.landed |= matches!(answer, Answer::There | Answer::Grew);
            if answer == Answer::Grew && !t.returning && t.stable.is_some_and(|(_, since)| now.duration_since(since) >= STABLE_MEASURE) {
                let scale = self.board.owner_screen(h).and_then(|key| self.scr_list.iter().find(|s| s.key == key)).map_or(1.0, |s| s.scale);
                learned |= self.board.measured(h, ask.to, got, scale);
            }
        }
        learned
    }

    fn targets(&self) -> Vec<(isize, Area)> {
        match self.current_desk() {
            Some(ref d) => self.board.places_on_desk(&self.scr_list, d, &self.cfg),
            None => self.board.places(&self.scr_list, &self.cfg),
        }
    }

    /// Asks a window we have a track of to go to its cell. `false` when Windows does not allow it.
    fn send(&mut self, h: isize, to: Area) -> bool {
        let (Some(t), cur) = (self.tracks.get_mut(&h), seen(h)) else { return true };
        let same = t.ask.as_ref().is_some_and(|(a, _)| a.to == to);
        if same && cur.is_some_and(|cur| t.answer(cur) != Some(Answer::Elsewhere) && (area_close(cur, to, 1) || t.young())) {
            return true;
        }
        let there = cur.is_some_and(|cur| area_close(cur, to, 1));
        // Told again what it did not do: its time goes on.
        if !(same && t.young()) {
            let last = t.ask.take().map(|(a, _)| a);
            t.ask = Some((Ask::new(to, cur.unwrap_or(t.home.seen), last), Instant::now()));
            t.stable = None;
        }
        self.arm();
        there || put(h, to)
    }

    fn apply(&mut self) {
        if self.held || self.board.paused || self.no_backup || self.drag.is_some() {
            return;
        }
        self.listen();
        let targets = self.targets();
        if !targets.is_empty() {
            if !self.ensure_backup(&targets) {
                return;
            }
            for &(h, to) in &targets {
                if !self.send(h, to) {
                    // Refused (e.g. elevated or access denied): float it.
                    self.board.mark_refuses(h);
                    self.tracks.remove(&h);
                }
            }
            self.persist();
        }
        // A window dropped because its real minimum does not fit is put back. The cell it could not
        // keep was not a move the user made.
        for h in self.board.crowded_out(&self.scr_list, self.current_desk().as_deref(), &self.cfg) {
            if self.tracks.get(&h).is_some_and(|t| !t.returning && t.ours(seen(h))) {
                self.send_home(h);
            }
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

    fn arm(&mut self) {
        if self.timer == 0 {
            // With no window, Windows picks the timer id. The value passed in is not the one that comes back.
            self.timer = unsafe { SetTimer(None, MEASURE_TIMER, MEASURE_MS, None) };
        }
    }

    fn disarm(&mut self) {
        if self.timer != 0 {
            unsafe {
                let _ = KillTimer(None, self.timer);
            }
            self.timer = 0;
        }
    }

    /// Looks at the windows that were asked to go somewhere, until each is there or has had its time.
    fn on_timer(&mut self) {
        self.tracks.retain(|&h, _| wins::exists(h));
        if self.listen() {
            self.apply();
            self.emit();
        }
        let mut late = vec![];
        let mut unsettled = vec![];
        let mut back = vec![];
        let mut wait = false;
        for (&h, t) in &self.tracks {
            let Some((_, since)) = &t.ask else { continue };
            let hung = wins::hung(h);
            if t.returning {
                if is_home(&t.home) || !hung && since.elapsed() >= SETTLE_WAIT || unsafe { IsIconic(hwnd(h)).as_bool() } {
                    back.push(h);
                } else {
                    // A screen with another scale changes its size on the way, so once may not be enough.
                    if !hung {
                        restore_window(&t.home);
                    }
                    wait = true;
                }
            } else if t.young() || hung {
                wait = true;
            } else if answers(h) {
                if let Some(got) = seen(h) {
                    match t.answer(got) {
                        Some(Answer::Elsewhere) if since.elapsed() >= SETTLE_WAIT => late.push(h),
                        Some(Answer::OnWay) if since.elapsed() >= MOVE_TIMEOUT => unsettled.push(h),
                        Some(Answer::OnWay) => wait = true,
                        _ => {}
                    }
                }
            }
        }
        if !back.is_empty() {
            for h in back {
                self.tracks.remove(&h);
            }
            self.persist();
        }
        if self.drag.is_none() && !late.is_empty() {
            for h in late {
                self.board.mark_refuses(h);
                self.send_home(h);
            }
            // The others have its room.
            self.apply();
            self.emit();
            wait = true;
        }
        if self.drag.is_none() && !unsettled.is_empty() {
            for h in unsettled {
                self.board.mark_unsettled(h);
                self.send_home(h);
            }
            self.apply();
            self.emit();
            wait = true;
        }
        if !wait {
            self.disarm();
        }
    }
    fn drain_events(&mut self) {
        let evs = EVENTS.with(|q| std::mem::take(&mut *q.borrow_mut()));
        for ev in evs {
            let event_id = match &ev {
                WinEv::Foreground(h) | WinEv::MoveSizeStart(h, _) | WinEv::MoveSizeEnd(h, _, _, _, _) | WinEv::Location(h, _) => wid(*h),
            };
            if self.scope.as_ref().is_some_and(|only| !only.contains(&event_id)) {
                continue;
            }
            match ev {
                WinEv::Foreground(h) => {
                    follow_foreground_thread(h);
                }
                WinEv::MoveSizeStart(h, start) => {
                    let id = wid(h);
                    let Some(t) = self.tracks.get(&id) else { continue };
                    if t.returning {
                        // The user has it now.
                        self.tracks.remove(&id);
                        self.persist();
                    } else if !self.held && !self.board.paused {
                        self.drag = Some(DragState { hwnd: id, start, last: start, moved: false, resizing: false, last_apply: Instant::now() });
                    }
                }
                WinEv::Location(h, at) => {
                    let id = wid(h);
                    if let Some(ref mut d) = self.drag {
                        if d.hwnd == id {
                            if let Some(cur) = at {
                                if !area_close(d.start, cur, 4) {
                                    d.last = cur;
                                    d.moved = true;
                                }
                                if pulled(d.start, cur) {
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
                    // Outside a drag: a window that only grew in its cell hit its minimum.
                    // Anything else, repeatedly, is the program fighting the placement.
                    // While its placement is still being measured, the burst is ours.
                    if self.held || self.board.paused || !answers(id) {
                        continue;
                    }
                    let Some(answer) = self.tracks.get(&id).filter(|t| !t.returning && !t.young()).and_then(|t| t.answer(seen(id)?)) else { continue };
                    if answer == Answer::Grew {
                        if self.listen() {
                            self.apply();
                            self.emit();
                        }
                    } else if answer == Answer::Elsewhere {
                        let now = Instant::now();
                        let q = self.external_moves.entry(id).or_default();
                        while q.front().is_some_and(|t| now.duration_since(*t) > REFUSE_WINDOW) {
                            q.pop_front();
                        }
                        if q.back().is_none_or(|t| now.duration_since(*t) > Duration::from_millis(200)) {
                            q.push_back(now);
                        }
                        if q.len() >= REFUSE_LIMIT {
                            q.clear();
                            self.board.mark_refuses(id);
                            self.send_home(id);
                            self.emit();
                        }
                    }
                }
                WinEv::MoveSizeEnd(h, at, x, y, ctrl) => self.let_go(wid(h), at, x, y, ctrl),
            }
        }
    }

    /// The user has let go of a window they moved or sized, with the mouse at `(x, y)`.
    fn let_go(&mut self, id: isize, at: Option<Area>, x: i32, y: i32, ctrl: bool) {
        let drag = self.drag.take().filter(|d| d.hwnd == id);
        let Some(observed) = at.or_else(|| seen(id)) else { return };
        let Some(track) = self.tracks.get_mut(&id) else { return };
        let cell = track.ask.take();
        let Some(d) = drag else { return };
        // Location events can be handled after Bar has snapped the live window back to its cell.
        // Keep the last rectangle observed during the user's drag in that case.
        let now = if ctrl && d.moved && cell.as_ref().is_some_and(|(a, _)| area_close(observed, a.to, 8)) { d.last } else { observed };
        if d.resizing && pulled(d.start, now) {
            self.board.resized(id, d.last, now, &self.scr_list, &self.cfg);
            self.apply();
        } else if self.cfg.drag {
            let arranged = is_arranged(hwnd(id));
            if ctrl && !arranged && cell.as_ref().is_some_and(|(a, _)| area_close(now, a.to, 8)) {
                // It has not moved, or went back by itself, as with Escape. It is still ours.
                track.ask = cell;
            } else {
                if ctrl || arranged {
                    // SetWindowPos from earlier layout passes can still be queued on the app's thread.
                    // Queue the user's final rectangle after them before dropping our tracking.
                    let _ = put(id, now);
                } else {
                    // Look stores rectangles, and a hotkey move does not look again. The pointer is compared with those,
                    // so after a swap the point still sits in the dragged window's old column.
                    self.board.note_live(seen);
                }
                self.board.dropped(id, x, y, ctrl || arranged, &self.scr_list, &self.cfg);
                if ctrl || arranged {
                    // It stays where the user has put it, also when tiling stops. That is its place from now on.
                    self.tracks.remove(&id);
                    self.persist();
                }
            }
            self.apply();
        }
        self.emit();
    }
    /// Moves only neighbors during a live border drag (never the dragged window itself).
    fn apply_neighbors(&mut self, dragged: isize) {
        for (h, to) in self.targets() {
            if h != dragged {
                self.send(h, to);
            }
        }
    }

    /// Puts a window back to where it was before Bar touched it. Its track ends when it is seen there.
    fn send_home(&mut self, h: isize) {
        let Some(t) = self.tracks.get_mut(&h) else { return };
        if !matches_process(&t.home) {
            self.tracks.remove(&h);
        } else {
            let last = t.ask.take().map(|(a, _)| a);
            t.ask = Some((Ask::new(t.home.seen, seen(h).unwrap_or(t.home.seen), last), Instant::now()));
            t.stable = None;
            t.returning = true;
            restore_window(&t.home);
            self.arm();
        }
        self.persist();
    }

    /// Clean stop: restores windows that are still where Bar placed them, or on their way.
    /// Windows moved manually by the user remain where the user left them.
    fn restore_clean(&mut self) {
        // Held, somebody else may have moved those that should have been there by now.
        let (held, all) = (self.held, std::mem::take(&mut self.tracks));
        let ours = |t: &Track| t.ours(seen(t.home.hwnd)) && !(held && t.returning && !t.young());
        bring_home(all.into_values().filter(|t| matches_process(&t.home) && ours(t)).map(|t| t.home).collect());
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
    use windows::Win32::Foundation::{COLORREF, LRESULT, RECT};
    use windows::Win32::UI::HiDpi::{GetDpiForWindow, SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};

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
        // It has asked for the way back. This thread still has to go it.
        pump(100);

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
        let wake = || {
            let _ = tx.send(Cmd::Look(vec![(h1, "wide1.exe".into()), (h2, "wide2.exe".into())]));
            unsafe {
                let _ = PostThreadMessageW(tid, WAKE_MSG, WPARAM(0), LPARAM(0));
            }
        };
        wake();
        // Let the first placement land and the minimum clamp on this thread, then look again so the
        // measure timer sees the real size. One timer armed before the clamp would miss it.
        pump(300);
        wake();
        pump(500);
        let (mid1, mid2) = (seen(h1), seen(h2));
        let already_home = (mid1 == Some(orig1)) as u8 + (mid2 == Some(orig2)) as u8;
        assert!(already_home >= 1, "a window that cannot fit should already be back: {mid1:?} {mid2:?} originals {orig1:?} {orig2:?}");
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
        pump(100);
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

    /// Six windows, each wider than a spiral slice. The ones that do not fit must already be home
    /// while tiling is still on, and the ones that stay must not cover each other.
    #[test]
    fn windows_that_do_not_fit_return_while_tiling_stays_on() {
        const MIN_W: i32 = 1200;
        const MIN_H: i32 = 400;
        const N: usize = 6;
        unsafe extern "system" fn min_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            if m == WM_GETMINMAXINFO {
                let info = unsafe { &mut *(l.0 as *mut MINMAXINFO) };
                info.ptMinTrackSize.x = MIN_W;
                info.ptMinTrackSize.y = MIN_H;
                return LRESULT(0);
            }
            unsafe { DefWindowProcW(h, m, w, l) }
        }
        let wins: Vec<HWND> = unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let wc = WNDCLASSW { lpfnWndProc: Some(min_proc), lpszClassName: w!("BarTilingSix"), ..Default::default() };
            RegisterClassW(&wc);
            (0..N)
                .map(|i| {
                    let win = CreateWindowExW(
                        WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                        w!("BarTilingSix"),
                        w!("Bar tiling six"),
                        WS_OVERLAPPEDWINDOW,
                        40 + i as i32 * 24,
                        40 + i as i32 * 24,
                        700,
                        420,
                        None,
                        None,
                        None,
                        None,
                    )
                    .unwrap();
                    let _ = ShowWindow(win, SW_SHOWNOACTIVATE);
                    win
                })
                .collect()
        };
        let ids: Vec<isize> = wins.iter().copied().map(wid).collect();
        let orig: Vec<Area> = ids.iter().map(|h| seen(*h).unwrap()).collect();
        let (tx, rx) = mpsc::channel();
        let (tid_tx, tid_rx) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel();
        let cfg = TilingCfg { on: true, gap: 8, edge_gap: 8, ..Default::default() };
        let before_path = std::env::temp_dir().join(format!("bar-tiling-six-{}.json", std::process::id()));
        let layouts_path = std::env::temp_dir().join(format!("bar-tiling-six-layouts-{}.json", std::process::id()));
        let path_for_thread = before_path.clone();
        let layouts_for_thread = layouts_path.clone();
        let scope = ids.clone();
        std::thread::spawn(move || {
            unsafe {
                SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
                let _ = PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE);
            }
            let _ = tid_tx.send(unsafe { GetCurrentThreadId() });
            let mut eng = Engine::new(cfg, |_| {}, Some(scope));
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
        let look: Vec<(isize, String)> = ids.iter().enumerate().map(|(i, h)| (*h, format!("six{i}.exe"))).collect();
        let _ = tx.send(Cmd::Look(look));
        unsafe {
            let _ = PostThreadMessageW(tid, WAKE_MSG, WPARAM(0), LPARAM(0));
        }
        // One look. The clamp arrives after the first measure, on this thread.
        pump(2000);
        let mid: Vec<Option<Area>> = ids.iter().map(|h| seen(*h)).collect();
        // Back home: same corner. The minimum may keep the saved size from coming back exactly.
        let mut placed = Vec::new();
        let mut at_home = 0usize;
        for (m, o) in mid.iter().zip(&orig) {
            let Some(a) = *m else { continue };
            if (a.x - o.x).abs() <= 16 && (a.y - o.y).abs() <= 16 {
                at_home += 1;
            } else {
                placed.push(a);
            }
        }
        for i in 0..placed.len() {
            for j in (i + 1)..placed.len() {
                assert!(!placed[i].overlaps(placed[j]), "tiled windows still overlap: {placed:?} all {mid:?}");
            }
        }
        assert!(at_home >= 1, "a window that cannot fit should already be home: {mid:?} originals {orig:?}");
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
        let back: Vec<Option<Area>> = ids.iter().map(|h| seen(*h)).collect();
        unsafe {
            for w in wins {
                let _ = DestroyWindow(w);
            }
        }
        let _ = std::fs::remove_file(&before_path);
        let _ = std::fs::remove_file(&layouts_path);
        assert!(done, "tiling thread should stop cleanly");
        for (i, (b, o)) in back.iter().zip(&orig).enumerate() {
            if mid[i] == Some(*o) {
                assert_eq!(*b, Some(*o), "window {i} should stay home");
            }
        }
    }

    /// The program later rejects its cell and stays smaller than requested. It must be restored
    /// rather than left as a band after measurement retries are exhausted.
    #[test]
    fn a_rejected_cell_is_restored_while_tiling_stays_on() {
        const N: usize = 6;
        unsafe extern "system" fn late_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            unsafe { DefWindowProcW(h, m, w, l) }
        }
        let wins: Vec<HWND> = unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let wc = WNDCLASSW { lpfnWndProc: Some(late_proc), lpszClassName: w!("BarTilingLate"), ..Default::default() };
            RegisterClassW(&wc);
            (0..N)
                .map(|i| {
                    let win = CreateWindowExW(
                        WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                        w!("BarTilingLate"),
                        w!("Bar tiling late"),
                        WS_OVERLAPPEDWINDOW,
                        40 + i as i32 * 24,
                        40 + i as i32 * 24,
                        720,
                        440,
                        None,
                        None,
                        None,
                        None,
                    )
                    .unwrap();
                    let _ = ShowWindow(win, SW_SHOWNOACTIVATE);
                    win
                })
                .collect()
        };
        let ids: Vec<isize> = wins.iter().copied().map(wid).collect();
        let orig: Vec<Area> = ids.iter().map(|h| seen(*h).unwrap()).collect();
        let (tx, rx) = mpsc::channel();
        let (tid_tx, tid_rx) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel();
        let cfg = TilingCfg { on: true, gap: 8, edge_gap: 8, ..Default::default() };
        let before_path = std::env::temp_dir().join(format!("bar-tiling-late-{}.json", std::process::id()));
        let layouts_path = std::env::temp_dir().join(format!("bar-tiling-late-layouts-{}.json", std::process::id()));
        let path_for_thread = before_path.clone();
        let layouts_for_thread = layouts_path.clone();
        let scope = ids.clone();
        std::thread::spawn(move || {
            unsafe {
                SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
                let _ = PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE);
            }
            let _ = tid_tx.send(unsafe { GetCurrentThreadId() });
            let mut eng = Engine::new(cfg, |_| {}, Some(scope));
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
        let look: Vec<(isize, String)> = ids.iter().enumerate().map(|(i, h)| (*h, format!("late{i}.exe"))).collect();
        let _ = tx.send(Cmd::Look(look));
        unsafe {
            let _ = PostThreadMessageW(tid, WAKE_MSG, WPARAM(0), LPARAM(0));
        }
        let wait_placed = Instant::now();
        while Instant::now() < wait_placed + Duration::from_secs(2) {
            pump(50);
            if ids.iter().any(|h| seen(*h).is_some_and(|a| a.w < 580)) {
                break;
            }
        }
        // Let the first sample match the cell, then have the program replace it with a smaller rect.
        pump(500);
        let mut rejected = Vec::new();
        for (i, w) in wins.iter().enumerate() {
            let id = wid(*w);
            if let Some(a) = seen(id) {
                if a.w < 580 && a.h > 124 {
                    rejected.push((id, orig[i]));
                    unsafe {
                        let _ = SetWindowPos(*w, None, a.x + 30, a.y + 40, a.w - 40, 108, SWP_NOZORDER | SWP_NOACTIVATE);
                    }
                }
            }
        }
        assert!(!rejected.is_empty(), "the spiral should produce at least one narrow cell");
        pump(2000);
        let mid: Vec<Option<Area>> = ids.iter().map(|h| seen(*h)).collect();
        let mut placed = Vec::new();
        for (got, o) in mid.iter().zip(&orig) {
            let Some(a) = *got else { continue };
            let home = (a.x - o.x).abs() <= 16 && (a.y - o.y).abs() <= 16;
            if !home {
                assert!(a.h >= 200, "still in a short band: {a:?} all {mid:?}");
                placed.push(a);
            }
        }
        for (id, home) in &rejected {
            let current = seen(*id).unwrap();
            assert!(area_close(current, *home, 16), "refused window {id} was not restored while tiling is on: {current:?}");
        }
        for i in 0..placed.len() {
            for j in (i + 1)..placed.len() {
                assert!(!placed[i].overlaps(placed[j]), "tiled windows still overlap: {placed:?} all {mid:?}");
            }
        }
        unsafe {
            let _ = PostThreadMessageW(tid, STOP_MSG, WPARAM(0), LPARAM(0));
        }
        let end = Instant::now() + Duration::from_secs(3);
        while Instant::now() < end {
            pump(15);
            if done_rx.try_recv().is_ok() {
                break;
            }
        }
        unsafe {
            for w in wins {
                let _ = DestroyWindow(w);
            }
        }
        let _ = std::fs::remove_file(&before_path);
        let _ = std::fs::remove_file(&layouts_path);
    }

    /// What a crowd of windows did: their places before, while tiling was on and after it stopped, and why each one was left free.
    struct Crowd {
        before: Vec<Area>,
        tiled: Vec<Area>,
        after: Vec<Area>,
        free: Vec<Why>,
    }

    /// `n` windows that cannot get narrower than a quarter of the screen but accept any height, like a terminal.
    /// The shell looks at them `looks` times. Nobody sees them: they are fully transparent.
    /// Like one, they also take the size Windows proposes on a screen with another scale, and their minimum goes by it.
    fn crowd(home: &Screen, n: usize, looks: usize, apart: u64) -> Crowd {
        unsafe extern "system" fn min_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            unsafe {
                match m {
                    WM_GETMINMAXINFO => {
                        let info = &mut *(l.0 as *mut MINMAXINFO);
                        info.ptMinTrackSize.x = GetWindowLongPtrW(h, GWLP_USERDATA) as i32 * GetDpiForWindow(h) as i32 / 96;
                        info.ptMinTrackSize.y = 40;
                        LRESULT(0)
                    }
                    WM_DPICHANGED => {
                        let r = &*(l.0 as *const RECT);
                        let _ = SetWindowPos(h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                        LRESULT(0)
                    }
                    _ => DefWindowProcW(h, m, w, l),
                }
            }
        }
        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let room = home.room;
        let min_w = (room.w as f32 / 4.0 / home.scale) as isize;
        let wins: Vec<HWND> = (0..n as i32)
            .map(|i| unsafe {
                let wc = WNDCLASSW { lpfnWndProc: Some(min_proc), lpszClassName: w!("BarTilingCrowd"), ..Default::default() };
                RegisterClassW(&wc);
                let (x, y) = (room.x + 30 + i % 8 * 24, room.y + 30 + i % 8 * 18);
                let ex = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED;
                let win = CreateWindowExW(ex, w!("BarTilingCrowd"), w!("Bar tiling crowd"), WS_OVERLAPPEDWINDOW, x, y, room.w * 2 / 5, room.h / 2, None, None, None, None).unwrap();
                SetWindowLongPtrW(win, GWLP_USERDATA, min_w);
                let _ = SetLayeredWindowAttributes(win, COLORREF(0), 0, LWA_ALPHA);
                let _ = ShowWindow(win, SW_SHOWNOACTIVATE);
                win
            })
            .collect();
        let ids: Vec<isize> = wins.iter().copied().map(wid).collect();
        let places = || ids.iter().map(|h| seen(*h).unwrap()).collect::<Vec<_>>();
        let before = places();
        let (tx, rx) = mpsc::channel();
        let (tid_tx, tid_rx) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel();
        let (now_tx, now_rx) = mpsc::channel();
        let file = |what: &str| std::env::temp_dir().join(format!("bar-tiling-crowd-{what}-{n}-{looks}-{}-{}.json", home.id, std::process::id()));
        let (before_path, layouts_path) = (file("before"), file("layouts"));
        let (b, l, scope) = (before_path.clone(), layouts_path.clone(), ids.clone());
        std::thread::spawn(move || {
            unsafe {
                SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
                let _ = PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE);
            }
            let _ = tid_tx.send(unsafe { GetCurrentThreadId() });
            let cfg = TilingCfg { on: true, gap: 8, edge_gap: 8, ..Default::default() };
            let mut eng = Engine::new(
                cfg,
                move |now| {
                    let _ = now_tx.send(now);
                },
                Some(scope),
            );
            eng.before_path = b;
            eng.layouts_path = l;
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
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let tid = tid_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        for _ in 0..looks {
            let _ = tx.send(Cmd::Look(ids.iter().map(|h| (*h, "crowd.exe".into())).collect()));
            unsafe {
                let _ = PostThreadMessageW(tid, WAKE_MSG, WPARAM(0), LPARAM(0));
            }
            pump(apart);
        }
        // Longer than all the measuring there is.
        pump(SETTLE_WAIT.as_millis() as u64 + 600);
        let tiled = places();
        let free = now_rx.try_iter().last().map(|now| now.free.into_iter().map(|(_, why)| why).collect()).unwrap_or_default();
        unsafe {
            let _ = PostThreadMessageW(tid, STOP_MSG, WPARAM(0), LPARAM(0));
        }
        let end = Instant::now() + Duration::from_secs(5);
        while Instant::now() < end && done_rx.try_recv().is_err() {
            pump(15);
        }
        pump(100);
        let after = places();
        for w in wins {
            unsafe {
                let _ = DestroyWindow(w);
            }
        }
        let _ = std::fs::remove_file(&before_path);
        let _ = std::fs::remove_file(&layouts_path);
        Crowd { before, tiled, after, free }
    }

    /// Each window is in a cell of its own or back at its place, and all are back once tiling stops.
    fn nobody_is_stuck(n: usize, looks: usize, apart: u64) {
        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        nobody_is_stuck_on(&screens().into_iter().find(|s| s.primary).unwrap(), n, looks, apart);
    }
    fn nobody_is_stuck_on(home: &Screen, n: usize, looks: usize, apart: u64) {
        let c = crowd(home, n, looks, apart);
        let placed: Vec<(usize, Area)> = (0..n).filter(|&i| !area_close(c.tiled[i], c.before[i], 2)).map(|i| (i, c.tiled[i])).collect();
        let over = placed.iter().enumerate().flat_map(|(k, a)| placed[k + 1..].iter().filter(move |b| a.1.overlaps(b.1)).map(move |b| (a, b)));
        let over: Vec<_> = over.collect();
        assert!(over.is_empty(), "{n} windows, {looks} looks: left on top of each other: {over:?}, free: {:?}", c.free);
        assert!(!placed.is_empty() && placed.len() < n, "{n} windows, {looks} looks: some fit and some do not: {placed:?}");
        for (i, at) in &placed {
            assert!(home.room.holds(at.x, at.y), "window {i} of {n} has gone to another screen: {at:?}, free: {:?}", c.free);
            assert!(at.w >= (240.0 * home.scale) as i32 && at.h >= (160.0 * home.scale) as i32, "window {i} of {n} is in a band: {at:?}");
        }
        for (i, (a, b)) in c.after.iter().zip(&c.before).enumerate() {
            assert!(area_close(*a, *b, 2), "window {i} is not back: {a:?} instead of {b:?}");
        }
    }
    /// Three windows that a space puts at its own places while tiling is on, the way `opening` does it. `tiled`: they were there
    /// before, and had their cells. Their places in the space are large, and they cover each other. Nobody sees them.
    fn opened_by_a_space(tiled: bool) -> (Vec<Area>, Vec<Why>) {
        unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            unsafe { DefWindowProcW(h, m, w, l) }
        }
        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let room = screens().into_iter().find(|s| s.primary).unwrap().room;
        let wins: Vec<HWND> = (0..3)
            .map(|_| unsafe {
                let wc = WNDCLASSW { lpfnWndProc: Some(proc), lpszClassName: w!("BarTilingSpace"), ..Default::default() };
                RegisterClassW(&wc);
                let ex = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED;
                let win = CreateWindowExW(ex, w!("BarTilingSpace"), w!("Bar tiling space"), WS_OVERLAPPEDWINDOW, room.x + 120, room.y + 120, 700, 480, None, None, None, None).unwrap();
                let _ = SetLayeredWindowAttributes(win, COLORREF(0), 0, LWA_ALPHA);
                let _ = ShowWindow(win, SW_SHOWNOACTIVATE);
                win
            })
            .collect();
        let ids: Vec<isize> = wins.iter().copied().map(wid).collect();
        let spots: Vec<Area> = (0..3).map(|i| Area::new(room.x + 60 + i * 50, room.y + 40 + i * 40, room.w * 7 / 10, room.h * 7 / 10)).collect();
        let (tx, rx) = mpsc::channel();
        let (tid_tx, tid_rx) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel();
        let (now_tx, now_rx) = mpsc::channel();
        let file = |what: &str| std::env::temp_dir().join(format!("bar-tiling-space-{what}-{tiled}-{}.json", std::process::id()));
        let (before_path, layouts_path) = (file("before"), file("layouts"));
        let (b, l, scope) = (before_path.clone(), layouts_path.clone(), ids.clone());
        std::thread::spawn(move || {
            unsafe {
                SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
                let _ = PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE);
            }
            let _ = tid_tx.send(unsafe { GetCurrentThreadId() });
            let cfg = TilingCfg { on: true, gap: 8, edge_gap: 8, ..Default::default() };
            let mut eng = Engine::new(
                cfg,
                move |now| {
                    let _ = now_tx.send(now);
                },
                Some(scope),
            );
            eng.before_path = b;
            eng.layouts_path = l;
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
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let tid = tid_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        let tell = |c: Cmd| {
            let _ = tx.send(c);
            unsafe {
                let _ = PostThreadMessageW(tid, WAKE_MSG, WPARAM(0), LPARAM(0));
            }
        };
        let look = || Cmd::Look(ids.iter().map(|h| (*h, "space.exe".into())).collect());
        if tiled {
            tell(look());
            pump(700);
        }
        tell(Cmd::Hold(true));
        tell(look());
        pump(500);
        let arrange = || {
            for (h, at) in ids.iter().zip(&spots) {
                if seen(*h).is_some_and(|now| !area_close(now, *at, 4)) {
                    crate::opening::place(*h, *at, bar_core::opening::Show::Normal);
                }
            }
        };
        arrange();
        pump(300);
        arrange();
        // Longer than a window may take to get to its cell.
        pump(SETTLE_WAIT.as_millis() as u64 + 300);
        tell(Cmd::Hold(false));
        pump(SETTLE_WAIT.as_millis() as u64 + 600);
        let at = ids.iter().map(|h| seen(*h).unwrap()).collect();
        let free = now_rx.try_iter().last().map(|now| now.free.into_iter().map(|(_, why)| why).collect()).unwrap_or_default();
        unsafe {
            let _ = PostThreadMessageW(tid, STOP_MSG, WPARAM(0), LPARAM(0));
        }
        let end = Instant::now() + Duration::from_secs(5);
        while Instant::now() < end && done_rx.try_recv().is_err() {
            pump(15);
        }
        for w in wins {
            unsafe {
                let _ = DestroyWindow(w);
            }
        }
        let _ = std::fs::remove_file(&before_path);
        let _ = std::fs::remove_file(&layouts_path);
        (at, free)
    }
    fn a_space_ends_in_cells(tiled: bool) {
        let (at, free) = opened_by_a_space(tiled);
        assert!(free.is_empty(), "left free: {free:?}, at {at:?}");
        assert!((0..3).all(|i| (i + 1..3).all(|j| !at[i].overlaps(at[j]))), "on top of each other: {at:?}");
    }
    #[test]
    fn what_a_space_has_opened_is_tiled_afterwards() {
        a_space_ends_in_cells(false);
    }
    #[test]
    fn windows_a_space_has_moved_go_back_to_their_cells() {
        a_space_ends_in_cells(true);
    }

    /// A window too wide for its cell reaches onto the screen next to its own, which has another scale. It stays on its own.
    /// Nothing to see with one screen only.
    #[test]
    fn a_crowd_next_to_another_screen_stays_on_its_own() {
        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let all = screens();
        for home in all.iter().filter(|s| all.iter().any(|o| o.id != s.id && (o.room.x >= s.room.right() || o.room.y >= s.room.bottom()))) {
            for (looks, apart) in [(1, 250), (6, 250), (30, 30)] {
                nobody_is_stuck_on(home, 12, looks, apart);
            }
        }
    }
    /// Three tiled windows, and the user lets go of the second one somewhere. Nobody sees them, and the mouse is not used: the
    /// engine is told what Windows would tell it. `to`: where the window is then, `None` if it never left its cell.
    /// The places before, once it is let go, and after a stop.
    fn let_go_of_one(to: Option<(i32, i32)>, ctrl: bool) -> [Vec<Area>; 4] {
        unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            unsafe { DefWindowProcW(h, m, w, l) }
        }
        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let room = screens().into_iter().find(|s| s.primary).unwrap().room;
        let wins: Vec<HWND> = (0..3)
            .map(|i| unsafe {
                let wc = WNDCLASSW { lpfnWndProc: Some(proc), lpszClassName: w!("BarTilingDrop"), ..Default::default() };
                RegisterClassW(&wc);
                let ex = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED;
                let win =
                    CreateWindowExW(ex, w!("BarTilingDrop"), w!("Bar tiling drop"), WS_OVERLAPPEDWINDOW, room.x + 150 + 200 * i, room.y + 150 + 100 * i, 800, 500, None, None, None, None).unwrap();
                let _ = SetLayeredWindowAttributes(win, COLORREF(0), 0, LWA_ALPHA);
                let _ = ShowWindow(win, SW_SHOWNOACTIVATE);
                win
            })
            .collect();
        let ids: Vec<isize> = wins.iter().copied().map(wid).collect();
        let places = || ids.iter().map(|h| seen(*h).unwrap()).collect::<Vec<_>>();
        let before = places();
        let pump = |ms: u64| {
            let end = Instant::now() + Duration::from_millis(ms);
            let mut m = MSG::default();
            while Instant::now() < end {
                unsafe {
                    while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                        DispatchMessageW(&m);
                    }
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let file = |what: &str| std::env::temp_dir().join(format!("bar-tiling-drop-{what}-{ctrl}-{}-{}.json", to.is_some(), std::process::id()));
        let (b, l, scope) = (file("before"), file("layouts"), ids.clone());
        let (go_tx, go_rx) = mpsc::channel::<()>();
        let (done_tx, done_rx) = mpsc::channel();
        let second = ids[1];
        std::thread::spawn(move || {
            unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
            let cfg = TilingCfg { on: true, gap: 8, edge_gap: 8, new_at: bar_core::tiling::NewAt::End, ..Default::default() };
            let mut eng = Engine::new(cfg, |_| {}, Some(scope.clone()));
            (eng.before_path, eng.layouts_path) = (b.clone(), l);
            let look = || Cmd::Look(scope.iter().map(|h| (*h, "drop.exe".into())).collect());
            eng.handle_cmd(look());
            let _ = done_tx.send(());
            go_rx.recv().unwrap();
            eng.on_timer();
            // Both are still unheard when the next look at the windows comes.
            tell(WinEv::MoveSizeStart(hwnd(second), seen(second).unwrap()));
            let mut msg = MSG::default();
            assert!(unsafe { PeekMessageW(&mut msg, None, EVENT_MSG, EVENT_MSG, PM_REMOVE).as_bool() }, "the engine wakes up for it");
            let _ = done_tx.send(());
            go_rx.recv().unwrap();
            let (x, y) = to.unwrap_or_default();
            let dropped_at = seen(second);
            if ctrl && to.is_some() {
                if let Some(at) = dropped_at {
                    tell(WinEv::Location(hwnd(second), Some(at)));
                    let tile = eng.tracks.get(&second).and_then(|t| t.ask.as_ref().map(|(a, _)| a.to)).expect("the second window has a cell");
                    let _ = put(second, tile);
                    pump(50);
                }
            }
            tell(WinEv::MoveSizeEnd(hwnd(second), dropped_at, x + 150, y + 14, ctrl));
            let (tx, rx) = mpsc::channel();
            tx.send(look()).unwrap();
            assert!(eng.take(&MSG { message: WAKE_MSG, ..Default::default() }, &rx));
            let _ = done_tx.send(());
            go_rx.recv().unwrap();
            eng.on_timer();
            eng.restore_clean();
            let _ = std::fs::remove_file(b);
            let _ = done_tx.send(());
        });
        let wait = || {
            while done_rx.try_recv().is_err() {
                pump(10);
            }
            pump(300);
        };
        wait();
        let tiled = places();
        let _ = go_tx.send(());
        wait();
        if let Some((x, y)) = to {
            put(second, Area { x, y, ..tiled[1] });
            pump(100);
        }
        let _ = go_tx.send(());
        wait();
        let dropped = places();
        let _ = go_tx.send(());
        wait();
        let after = places();
        for w in wins {
            unsafe {
                let _ = DestroyWindow(w);
            }
        }
        [before, tiled, dropped, after]
    }
    #[test]
    fn a_window_that_changes_its_size_on_another_screen_was_only_moved() {
        let from = Area::new(1285, 689, 1265, 668);
        assert!(pulled(from, Area::new(1285, 689, 1100, 668)) && pulled(from, Area::new(1200, 600, 1350, 757)));
        assert!(!pulled(from, Area::new(550, 586, 1265, 668)) && !pulled(from, Area::new(2700, 500, 1012, 534)));
    }
    #[test]
    fn let_go_with_ctrl_it_stays_there_and_the_others_take_its_room() {
        let [before, tiled, dropped, after] = let_go_of_one(Some((700, 600)), true);
        assert_eq!(dropped[1], Area { x: 700, y: 600, ..tiled[1] });
        assert!(!dropped[0].overlaps(dropped[2]) && dropped[2].h > tiled[2].h, "{tiled:?} {dropped:?}");
        assert_eq!(after, [before[0], dropped[1], before[2]]);
    }
    #[test]
    fn let_go_in_its_cell_it_keeps_its_place_from_before() {
        // As with Escape while Ctrl is down: it has never left.
        let [before, tiled, dropped, after] = let_go_of_one(None, true);
        assert_eq!((dropped, after), (tiled, before));
    }
    #[test]
    fn let_go_without_ctrl_it_goes_to_a_cell_and_home_at_the_end() {
        let [before, tiled, dropped, after] = let_go_of_one(Some((700, 600)), false);
        let sorted = |mut a: Vec<Area>| {
            a.sort_by_key(|a| (a.x, a.y));
            a
        };
        assert_eq!(sorted(dropped), sorted(tiled));
        assert_eq!(after, before);
    }

    /// drag601: after SWAP RIGHT the pointer is let go in the middle column.
    /// The cached rectangles are still the ones from before that swap. The windows on screen are not.
    /// The columns sit in the primary work area. A runner with one small screen cannot host the
    /// original left-monitor coordinates, and Windows then clamps the height.
    #[test]
    fn let_go_at_the_left_screen_point_swaps_despite_stale_rects() {
        unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            unsafe { DefWindowProcW(h, m, w, l) }
        }
        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let home = screens().into_iter().find(|s| s.primary).expect("a primary screen");
        let room = home.room;
        let edge = 8;
        assert!(room.w >= 240 * 3 + edge * 4 && room.h >= 160 + edge * 2, "the screen is too small for three columns: {room:?}");
        let col_w = (room.w - edge * 4) / 3;
        let col_h = room.h - edge * 2;
        let col = |i: i32| Area::new(room.x + edge + i * (col_w + edge), room.y + edge, col_w, col_h);
        // Live, after the swap: the dragged window is the right column, the pointer is in the middle one.
        let (gamma_live, beta_live, alpha_live) = (col(0), col(1), col(2));
        let point = (beta_live.x + beta_live.w / 2, beta_live.y + beta_live.h / 2);
        let (alpha_stale, beta_stale, gamma_stale) = (beta_live, alpha_live, gamma_live);
        assert!(beta_live.holds(point.0, point.1) && !alpha_live.holds(point.0, point.1), "the recorded point is the middle column");
        assert!(alpha_stale.holds(point.0, point.1) && !beta_stale.holds(point.0, point.1), "before the swap that column was the dragged window");
        let wins: Vec<HWND> = [alpha_live, beta_live, gamma_live]
            .into_iter()
            .map(|at| unsafe {
                let wc = WNDCLASSW { lpfnWndProc: Some(proc), lpszClassName: w!("BarTilingDropLeft"), ..Default::default() };
                RegisterClassW(&wc);
                let ex = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED;
                let win = CreateWindowExW(ex, w!("BarTilingDropLeft"), w!("Bar tiling drop"), WS_OVERLAPPEDWINDOW, at.x, at.y, at.w, at.h, None, None, None, None).unwrap();
                let _ = SetLayeredWindowAttributes(win, COLORREF(0), 0, LWA_ALPHA);
                let _ = ShowWindow(win, SW_SHOWNOACTIVATE);
                win
            })
            .collect();
        struct Close(Vec<HWND>);
        impl Drop for Close {
            fn drop(&mut self) {
                for w in &self.0 {
                    unsafe {
                        let _ = DestroyWindow(*w);
                    }
                }
            }
        }
        let _close = Close(wins.clone());
        let ids: Vec<isize> = wins.iter().copied().map(wid).collect();
        for (h, at) in ids.iter().zip([alpha_live, beta_live, gamma_live]) {
            assert!(put(*h, at), "place {h}");
            let got = seen(*h).unwrap_or_default();
            assert!(area_close(got, at, 8), "seen {got:?} is not {at:?}");
        }
        assert!(seen(ids[1]).is_some_and(|r| r.holds(point.0, point.1)), "live middle rectangle and the point are one frame");
        assert!(seen(ids[0]).is_some_and(|r| !r.holds(point.0, point.1)), "the dragged window is the right column");
        let mut facts = Vec::new();
        for (i, at) in [alpha_stale, beta_stale, gamma_stale].into_iter().enumerate() {
            facts.push(Facts {
                id: ids[i],
                app: format!("qa{i}.exe"),
                desk: "default".into(),
                screen: home.key.clone(),
                at,
                put_by: PutBy::Us,
                owned: false,
                sizable: true,
                topmost: false,
                dialog: false,
                elevated: false,
                small: false,
                minimized: false,
                maximized: false,
                arranged: false,
                full: false,
                hung: false,
            });
        }
        let cfg = TilingCfg { on: true, layout: Layout::Columns, gap: 8, edge_gap: 8, new_at: bar_core::tiling::NewAt::End, ..Default::default() };
        let mut eng = Engine::new(cfg, |_| {}, Some(ids.clone()));
        let dir = std::env::temp_dir();
        eng.before_path = dir.join(format!("bar-tiling-left-before-{}.json", std::process::id()));
        eng.layouts_path = dir.join(format!("bar-tiling-left-layouts-{}.json", std::process::id()));
        eng.scr_list = vec![home];
        eng.board.sync(&facts, |_| false, 0, &eng.scr_list, &eng.cfg);
        let rank = |eng: &Engine| eng.board.places_on_desk(&eng.scr_list, "default", &eng.cfg).into_iter().map(|p| p.0).collect::<Vec<_>>();
        assert_eq!(rank(&eng), ids, "rank before the drop");
        for &h in &ids {
            let w = hwnd(h);
            let pid = wins::pid(w);
            let home = SavedWindow { hwnd: h, pid, started: started_ms(pid).unwrap_or(0), seen: seen(h).unwrap(), maximized: false, arranged: false, last_put: None };
            eng.tracks.insert(h, Track { home, ask: None, stable: None, returning: false });
        }
        let start = alpha_live;
        eng.drag = Some(DragState { hwnd: ids[0], start, last: start, moved: true, resizing: false, last_apply: Instant::now() });
        eng.let_go(ids[0], seen(ids[0]), point.0, point.1, false);
        assert_eq!(rank(&eng), vec![ids[1], ids[0], ids[2]], "dropping on the middle column swaps the two windows");
        let _ = std::fs::remove_file(&eng.before_path);
        let _ = std::fs::remove_file(&eng.layouts_path);
    }

    #[test]
    fn a_crowd_of_12_leaves_nobody_stuck() {
        nobody_is_stuck(12, 6, 250);
    }
    #[test]
    fn a_crowd_of_64_leaves_nobody_stuck() {
        nobody_is_stuck(64, 12, 80);
    }
    #[test]
    fn a_crowd_seen_once_leaves_nobody_stuck() {
        nobody_is_stuck(12, 1, 250);
        nobody_is_stuck(48, 1, 250);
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
