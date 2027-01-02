//! Windows that arrange themselves: where each one goes, without asking Windows.
use crate::hotkey::Hotkey;
use crate::opening::{Area, Screen};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

/// How windows share a screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Layout {
    #[default]
    Spiral,
    Columns,
    Grid,
    Main,
}
impl Layout {
    pub const ALL: [Layout; 4] = [Layout::Spiral, Layout::Columns, Layout::Grid, Layout::Main];
    pub fn next(self) -> Layout {
        match self {
            Layout::Spiral => Layout::Columns,
            Layout::Columns => Layout::Grid,
            Layout::Grid => Layout::Main,
            Layout::Main => Layout::Spiral,
        }
    }
}

/// Where a newly opened window joins the order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NewAt {
    #[default]
    After,
    End,
}

/// Settings for one screen, overriding the global defaults.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScreenTiling {
    pub on: Option<bool>,
    pub layout: Option<Layout>,
}

/// Section `[tiling]` of `config.toml`.
/// Maps stay last so TOML writes scalar keys before `[tiling.screens]` and `[tiling.keys]`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TilingCfg {
    pub on: bool,
    pub layout: Layout,
    pub gap: i32,
    pub edge_gap: i32,
    pub alone_full: bool,
    pub new_at: NewAt,
    pub drag: bool,
    pub never: Vec<String>,
    pub always: Vec<String>,
    pub screens: BTreeMap<String, ScreenTiling>,
    pub keys: BTreeMap<String, String>,
}
impl Default for TilingCfg {
    fn default() -> Self {
        TilingCfg {
            on: false,
            layout: Layout::Spiral,
            gap: 8,
            edge_gap: 8,
            alone_full: true,
            new_at: NewAt::After,
            drag: true,
            never: vec![],
            always: vec![],
            screens: BTreeMap::new(),
            keys: BTreeMap::new(),
        }
    }
}
impl TilingCfg {
    pub const GAP_MIN: i32 = 0;
    pub const GAP_MAX: i32 = 48;

    /// Brings what somebody wrote into the file by hand back to what can be used.
    pub fn repair(&mut self) {
        self.gap = self.gap.clamp(Self::GAP_MIN, Self::GAP_MAX);
        self.edge_gap = self.edge_gap.clamp(Self::GAP_MIN, Self::GAP_MAX);
        self.never.retain(|s| !s.trim().is_empty());
        self.always.retain(|s| !s.trim().is_empty());
        // If an app is in both, never wins.
        let never_low: HashSet<String> = self.never.iter().map(|s| app_key(s)).collect();
        self.always.retain(|s| !never_low.contains(&app_key(s)));
        self.never.sort_by_key(|a| a.to_ascii_lowercase());
        self.never.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        self.always.sort_by_key(|a| a.to_ascii_lowercase());
        self.always.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        // Keep only known shortcut names and usable values (or "" for disabled).
        self.keys.retain(|k, v| Do::from_name(k).is_some() && (v.is_empty() || Hotkey::parse(v).is_some_and(usable)));
        // Drop empty screen entries.
        self.screens.retain(|k, v| !k.is_empty() && (v.on.is_some() || v.layout.is_some()));
    }

    /// Layout to use on this screen, or `None` if this screen is not tiled.
    pub fn on_screen(&self, screen: &str) -> Option<Layout> {
        if !self.on {
            return None;
        }
        match self.screens.get(screen) {
            Some(s) if s.on == Some(false) => None,
            Some(s) => Some(s.layout.unwrap_or(self.layout)),
            None => Some(self.layout),
        }
    }

    /// Shortcut for an action. Absent key means default; `""` means disabled.
    pub fn hotkey(&self, d: Do) -> Option<Hotkey> {
        match self.keys.get(d.name()) {
            Some(s) if s.is_empty() => None,
            Some(s) => Hotkey::parse(s).filter(|h| usable(*h)),
            None => Hotkey::parse(d.first()).filter(|h| usable(*h)),
        }
    }

    /// Whether an app matches a list entry (by exact id, lowercased exe path, or exe file name).
    pub fn app_in(list: &[String], app: &str) -> bool {
        let a = app_key(app);
        if a.is_empty() {
            return false;
        }
        list.iter().any(|entry| {
            let e = app_key(entry);
            !e.is_empty() && (e == a || (!e.contains('\\') && file_name(&a) == e))
        })
    }
}

fn app_key(s: &str) -> String {
    s.trim().to_ascii_lowercase()
}
fn file_name(path: &str) -> &str {
    path.rsplit('\\').next().unwrap_or(path)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    Left,
    Up,
    Right,
    Down,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Do {
    Swap(Side),
    First,
    Grow,
    Shrink,
    Even,
    Float,
    Next,
    Pause,
}
impl Do {
    pub const ALL: [Do; 11] = [Do::Swap(Side::Left), Do::Swap(Side::Up), Do::Swap(Side::Right), Do::Swap(Side::Down), Do::First, Do::Grow, Do::Shrink, Do::Even, Do::Float, Do::Next, Do::Pause];
    pub fn name(self) -> &'static str {
        match self {
            Do::Swap(Side::Left) => "swap-left",
            Do::Swap(Side::Up) => "swap-up",
            Do::Swap(Side::Right) => "swap-right",
            Do::Swap(Side::Down) => "swap-down",
            Do::First => "first",
            Do::Grow => "grow",
            Do::Shrink => "shrink",
            Do::Even => "even",
            Do::Float => "float",
            Do::Next => "next",
            Do::Pause => "pause",
        }
    }
    pub fn from_name(s: &str) -> Option<Do> {
        Do::ALL.into_iter().find(|d| d.name() == s)
    }
    pub fn index(self) -> u8 {
        Do::ALL.iter().position(|d| *d == self).unwrap_or(0) as u8
    }
    pub fn from_index(n: u8) -> Option<Do> {
        Do::ALL.get(n as usize).copied()
    }
    /// Default shortcut string (Win+Ctrl+Alt+...).
    pub fn first(self) -> &'static str {
        match self {
            Do::Swap(Side::Left) => "win+ctrl+alt+#25",
            Do::Swap(Side::Up) => "win+ctrl+alt+#26",
            Do::Swap(Side::Right) => "win+ctrl+alt+#27",
            Do::Swap(Side::Down) => "win+ctrl+alt+#28",
            Do::First => "win+ctrl+alt+#0d",
            Do::Grow => "win+ctrl+alt+#21",
            Do::Shrink => "win+ctrl+alt+#22",
            Do::Even => "win+ctrl+alt+r",
            Do::Float => "win+ctrl+alt+f",
            Do::Next => "win+ctrl+alt+space",
            Do::Pause => "win+ctrl+alt+p",
        }
    }
}

/// Stricter than `Hotkey::fits`: requires Win or at least two modifiers, never F12,
/// and never Ctrl+Alt without Win on a key that types a character (AltGr safety).
pub fn usable(h: Hotkey) -> bool {
    const F12: u8 = 0x7B;
    if !h.fits() || h.key == F12 {
        return false;
    }
    let mods = h.win as u8 + h.ctrl as u8 + h.alt as u8 + h.shift as u8;
    if !h.win && mods < 2 {
        return false;
    }
    // AltGr on European keyboards is Ctrl+Alt. Reject typable keys when Win is not held.
    if h.ctrl && h.alt && !h.win {
        let non_typing = matches!(h.key, 0x09 | 0x0D | 0x21..=0x2E | 0x70..=0x87);
        if !non_typing {
            return false;
        }
    }
    true
}

/// Spacing in whole pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Gaps {
    pub inner: i32,
    pub edge: i32,
}
impl Gaps {
    /// Scales configured gaps (at 96 DPI) for a monitor's DPI scale factor.
    pub fn scaled(cfg: &TilingCfg, scale: f32, count: usize) -> Gaps {
        if count <= 1 && cfg.alone_full {
            return Gaps { inner: 0, edge: 0 };
        }
        let s = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
        Gaps { inner: (cfg.gap as f32 * s).round() as i32, edge: (cfg.edge_gap as f32 * s).round() as i32 }
    }
}

/// One split of an area into `parts`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cut {
    /// `true`: side by side (left to right). `false`: stacked (top to bottom).
    pub across: bool,
    pub parts: Vec<Part>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Window(usize),
    Cut(usize),
}

/// Builds the cut tree for a layout and `n` windows. Cuts are numbered consistently so splits survive opens/closes.
pub fn cuts(l: Layout, n: usize, room: Area) -> Vec<Cut> {
    if n == 0 {
        return vec![];
    }
    if n == 1 {
        return vec![Cut { across: true, parts: vec![Part::Window(0)] }];
    }
    let wide = room.w >= room.h;
    match l {
        Layout::Spiral => {
            // n - 1 binary cuts, alternating axis, first along the longer side.
            let mut out = Vec::with_capacity(n - 1);
            for i in 0..(n - 1) {
                let across = if i % 2 == 0 { wide } else { !wide };
                let second = if i + 1 == n - 1 { Part::Window(i + 1) } else { Part::Cut(i + 1) };
                out.push(Cut { across, parts: vec![Part::Window(i), second] });
            }
            out
        }
        Layout::Columns => {
            vec![Cut { across: wide, parts: (0..n).map(Part::Window).collect() }]
        }
        Layout::Main => {
            if n == 2 {
                return vec![Cut { across: wide, parts: vec![Part::Window(0), Part::Window(1)] }];
            }
            let stack = Cut { across: !wide, parts: (1..n).map(Part::Window).collect() };
            let root = Cut { across: wide, parts: vec![Part::Window(0), Part::Cut(1)] };
            vec![root, stack]
        }
        Layout::Grid => {
            let mut cols = (n as f32).sqrt().ceil() as usize;
            let mut rows = n.div_ceil(cols);
            if !wide && cols > rows {
                std::mem::swap(&mut cols, &mut rows);
            }
            // Adjust for very wide/tall screens while staying compact.
            if room.h > 0 && room.w > room.h * 2 && n >= 3 {
                cols = cols.max((n as f32 * 0.75).ceil() as usize).min(n);
                rows = n.div_ceil(cols);
            }
            if rows == 1 {
                return vec![Cut { across: true, parts: (0..n).map(Part::Window).collect() }];
            }
            if cols == 1 {
                return vec![Cut { across: false, parts: (0..n).map(Part::Window).collect() }];
            }
            let mut out = vec![Cut { across: false, parts: Vec::with_capacity(rows) }];
            let mut next_win = 0;
            for r in 0..rows {
                let left_rows = rows - r;
                let left_wins = n - next_win;
                let take = if r + 1 == rows { left_wins } else { (left_wins / left_rows).max(1).min(cols) };
                if take == 1 {
                    out[0].parts.push(Part::Window(next_win));
                } else {
                    let idx = out.len();
                    out[0].parts.push(Part::Cut(idx));
                    out.push(Cut { across: true, parts: (next_win..next_win + take).map(Part::Window).collect() });
                }
                next_win += take;
            }
            out
        }
    }
}

/// Default shares for a layout's cut tree.
fn default_shares(l: Layout, tree: &[Cut]) -> Vec<Vec<f32>> {
    tree.iter()
        .enumerate()
        .map(|(i, c)| {
            let k = c.parts.len();
            if l == Layout::Main && i == 0 && k == 2 {
                vec![0.55, 0.45]
            } else {
                vec![1.0 / k.max(1) as f32; k]
            }
        })
        .collect()
}

/// Normalize a share vector to match `len` parts, keeping existing proportions where possible.
fn fit_shares(existing: &[f32], len: usize, defaults: &[f32]) -> Vec<f32> {
    if len == 0 {
        return vec![];
    }
    if existing.is_empty() {
        return if defaults.len() == len { defaults.to_vec() } else { vec![1.0 / len as f32; len] };
    }
    let mut v: Vec<f32> = existing.iter().take(len).copied().map(|x| if x.is_finite() && x > 0.01 { x } else { 0.01 }).collect();
    if v.len() < len {
        let avg = v.iter().sum::<f32>() / v.len().max(1) as f32;
        v.resize(len, avg);
    }
    let sum: f32 = v.iter().sum();
    if sum > 0.0 {
        for x in &mut v {
            *x /= sum;
        }
    } else {
        v.fill(1.0 / len as f32);
    }
    v
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Solved {
    pub places: Vec<Area>,
    pub left_out: usize,
}

/// Computes the minimum `(w, h)` required by each cut, bottom-up.
fn min_of_cut(cuts: &[Cut], idx: usize, inner: i32, least: &[(i32, i32)], memo: &mut [Option<(i32, i32)>]) -> (i32, i32) {
    if let Some(m) = memo[idx] {
        return m;
    }
    let c = &cuts[idx];
    let mut main = 0i32;
    let mut cross = 0i32;
    let n = c.parts.len();
    for (i, p) in c.parts.iter().enumerate() {
        let (pw, ph) = match *p {
            Part::Window(w) => least.get(w).copied().unwrap_or((1, 1)),
            Part::Cut(sub) => min_of_cut(cuts, sub, inner, least, memo),
        };
        let (pm, pc) = if c.across { (pw, ph) } else { (ph, pw) };
        main = main.saturating_add(pm);
        if i + 1 < n {
            main = main.saturating_add(inner);
        }
        cross = cross.max(pc);
    }
    let res = if c.across { (main, cross) } else { (cross, main) };
    memo[idx] = Some(res);
    res
}

/// Divides `total` integer pixels across `shares`, respecting `mins` on each part.
/// Returns `None` if even the minimums do not fit.
fn split_pixels(total: i32, shares: &[f32], mins: &[i32]) -> Option<Vec<i32>> {
    let n = shares.len();
    if n == 0 {
        return Some(vec![]);
    }
    let min_sum: i64 = mins.iter().map(|&m| m.max(1) as i64).sum();
    if min_sum > total as i64 {
        return None;
    }
    let mut locked = vec![false; n];
    let mut out = vec![0i32; n];
    loop {
        let locked_sum: i64 = (0..n).filter(|&i| locked[i]).map(|i| out[i] as i64).sum();
        let rem = total as i64 - locked_sum;
        let free_weight: f64 = (0..n).filter(|&i| !locked[i]).map(|i| shares[i].max(0.001) as f64).sum();
        if free_weight <= 0.0 {
            break;
        }
        let mut newly_locked = false;
        let mut ideal = vec![0.0f64; n];
        for i in 0..n {
            if !locked[i] {
                ideal[i] = rem as f64 * (shares[i].max(0.001) as f64 / free_weight);
                let m = mins[i].max(1);
                if ideal[i] < m as f64 {
                    locked[i] = true;
                    out[i] = m;
                    newly_locked = true;
                }
            }
        }
        if !newly_locked {
            // Largest-remainder rounding on unlocked parts so sizes sum exactly to `total`.
            let mut free_idx: Vec<usize> = (0..n).filter(|&i| !locked[i]).collect();
            let mut used = locked_sum;
            let mut fracs = Vec::with_capacity(free_idx.len());
            for &i in &free_idx {
                let m = mins[i].max(1) as f64;
                let v = ideal[i].max(m);
                let fl = v.floor() as i32;
                out[i] = fl;
                used += fl as i64;
                fracs.push((i, v - fl as f64));
            }
            let mut diff = total as i64 - used;
            if diff > 0 {
                fracs.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
                for k in 0..diff as usize {
                    out[fracs[k % fracs.len()].0] += 1;
                }
            } else if diff < 0 {
                free_idx.sort_by(|&a, &b| ideal[a].fract().total_cmp(&ideal[b].fract()).then(b.cmp(&a)));
                for &i in free_idx.iter().cycle() {
                    if diff == 0 {
                        break;
                    }
                    if out[i] > mins[i].max(1) {
                        out[i] -= 1;
                        diff += 1;
                    }
                }
            }
            break;
        }
    }
    Some(out)
}

struct FillCtx<'a> {
    cuts: &'a [Cut],
    shares: &'a [Vec<f32>],
    inner: i32,
    memo: &'a [Option<(i32, i32)>],
    least: &'a [(i32, i32)],
}

fn fill_cut(ctx: &FillCtx<'_>, idx: usize, area: Area, out: &mut [Area]) -> bool {
    let c = &ctx.cuts[idx];
    let n = c.parts.len();
    let total_gap = ctx.inner.saturating_mul(n.saturating_sub(1) as i32);
    let span = if c.across { area.w - total_gap } else { area.h - total_gap };
    if span < n as i32 {
        return false;
    }
    let part_mins: Vec<i32> = c
        .parts
        .iter()
        .map(|p| {
            let (pw, ph) = match *p {
                Part::Window(w) => ctx.least.get(w).copied().unwrap_or((1, 1)),
                Part::Cut(sub) => ctx.memo[sub].unwrap_or((1, 1)),
            };
            if c.across {
                pw
            } else {
                ph
            }
        })
        .collect();
    let def = vec![1.0 / n.max(1) as f32; n];
    let sh = fit_shares(ctx.shares.get(idx).map(Vec::as_slice).unwrap_or(&[]), n, &def);
    let Some(sizes) = split_pixels(span, &sh, &part_mins) else {
        return false;
    };
    let mut pos = if c.across { area.x } else { area.y };
    for (i, p) in c.parts.iter().enumerate() {
        let s = sizes[i];
        let sub_area = if c.across { Area::new(pos, area.y, s, area.h) } else { Area::new(area.x, pos, area.w, s) };
        match *p {
            Part::Window(w) => {
                if let Some(slot) = out.get_mut(w) {
                    *slot = sub_area;
                }
            }
            Part::Cut(sub) => {
                if !fill_cut(ctx, sub, sub_area, out) {
                    return false;
                }
            }
        }
        pos += s + ctx.inner;
    }
    true
}

/// Solves a cut tree into whole-pixel areas inside `room` minus `gaps.edge`.
/// Returns `None` if even one window does not fit.
pub fn solve(cuts: &[Cut], shares: &[Vec<f32>], room: Area, gaps: Gaps, least: &[(i32, i32)]) -> Option<Solved> {
    if cuts.is_empty() {
        return None;
    }
    let inner = Area::new(room.x + gaps.edge, room.y + gaps.edge, room.w - gaps.edge * 2, room.h - gaps.edge * 2);
    if inner.w <= 0 || inner.h <= 0 {
        return None;
    }
    let n = cuts
        .iter()
        .flat_map(|c| c.parts.iter())
        .filter_map(|p| match *p {
            Part::Window(w) => Some(w + 1),
            Part::Cut(_) => None,
        })
        .max()
        .unwrap_or(0);
    if n == 0 {
        return None;
    }
    let mut memo = vec![None; cuts.len()];
    let (mw, mh) = min_of_cut(cuts, 0, gaps.inner, least, &mut memo);
    if mw > inner.w || mh > inner.h {
        return None;
    }
    let mut places = vec![Area::default(); n];
    let ctx = FillCtx { cuts, shares, inner: gaps.inner, memo: &memo, least };
    if fill_cut(&ctx, 0, inner, &mut places) {
        Some(Solved { places, left_out: 0 })
    } else {
        None
    }
}

/// Solves `n` windows for a layout, dropping the last window(s) as `NoRoom` until the remaining ones fit.
fn solve_fitting(l: Layout, shares: &[Vec<f32>], room: Area, cfg: &TilingCfg, scale: f32, least: &[(i32, i32)]) -> Solved {
    let mut n = least.len();
    while n > 0 {
        let tree = cuts(l, n, room);
        let gaps = Gaps::scaled(cfg, scale, n);
        let defaults = default_shares(l, &tree);
        let fitted: Vec<Vec<f32>> = tree.iter().enumerate().map(|(i, c)| fit_shares(shares.get(i).map(Vec::as_slice).unwrap_or(&[]), c.parts.len(), &defaults[i])).collect();
        if let Some(mut s) = solve(&tree, &fitted, room, gaps, &least[..n]) {
            s.left_out = least.len() - n;
            return s;
        }
        n -= 1;
    }
    Solved { places: vec![], left_out: least.len() }
}

/// Everything known about a window, gathered by `platform`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Facts {
    pub id: isize,
    pub app: String,
    pub desk: String,
    pub screen: String,
    pub at: Area,
    pub owned: bool,
    pub sizable: bool,
    pub topmost: bool,
    pub dialog: bool,
    pub elevated: bool,
    pub small: bool,
    pub minimized: bool,
    pub maximized: bool,
    pub arranged: bool,
    pub full: bool,
    pub hung: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Why {
    Never,
    Dialog,
    Fixed,
    Topmost,
    Elevated,
    NoRoom,
    Refuses,
    Chosen,
}

/// Returns why a window is left free, or `None` if it should be tiled.
pub fn free(f: &Facts, cfg: &TilingCfg) -> Option<Why> {
    if TilingCfg::app_in(&cfg.never, &f.app) {
        return Some(Why::Never);
    }
    if f.elevated {
        return Some(Why::Elevated);
    }
    if f.topmost {
        return Some(Why::Topmost);
    }
    if !f.sizable {
        return Some(Why::Fixed);
    }
    if f.owned || f.dialog || f.small {
        if TilingCfg::app_in(&cfg.always, &f.app) && !f.owned && !f.dialog {
            return None;
        }
        return Some(Why::Dialog);
    }
    None
}

#[derive(Clone, Debug, Default)]
struct Group {
    order: Vec<isize>,
    layout: Option<Layout>,
    shares: Vec<Vec<f32>>,
}

/// Tracks tiled windows, order, splits, floating windows, learned minimums, and per-(screen, desktop) layouts.
#[derive(Default)]
pub struct Board {
    groups: BTreeMap<(String, String), Group>,
    /// User-chosen floating windows (via shortcut, Ctrl+drop, menu, or Windows Snap).
    floating: HashSet<isize>,
    /// Windows that repeatedly moved themselves back (3 times in 2 s).
    refuses: HashSet<isize>,
    /// Original screen for windows evacuated when a monitor was unplugged.
    origin: HashMap<isize, String>,
    /// Learned minimum sizes at 96 DPI (w, h).
    mins: HashMap<isize, (i32, i32)>,
    /// Windows currently minimized (keep rank in order, excluded from layout).
    minimized: HashSet<isize>,
    /// Windows currently maximized or full-screen (keep empty slot untouched).
    held_big: HashSet<isize>,
    /// Current screen and desktop of each known window.
    where_at: HashMap<isize, (String, String)>,
    /// Last known visible rect of each window (for neighbor swap & resize detection).
    rects: HashMap<isize, Area>,
    /// Last known room and DPI scale of each screen.
    screen_rooms: HashMap<String, (Area, f32)>,
    /// Last known freed windows and reasons.
    freed_map: HashMap<isize, Why>,
    /// Saved layouts per (screen_key, desk_guid), persisted in `tiling.json`.
    desk_layouts: BTreeMap<(String, String), Layout>,
    /// Windows that are currently hung (skipped, keep rank).
    hung: HashSet<isize>,
    /// Temporarily paused by the user.
    pub paused: bool,
}

impl Board {
    pub fn new() -> Board {
        Board::default()
    }

    pub fn desk_layouts(&self) -> &BTreeMap<(String, String), Layout> {
        &self.desk_layouts
    }
    pub fn set_desk_layouts(&mut self, map: BTreeMap<(String, String), Layout>) {
        self.desk_layouts = map;
        for ((s, d), l) in &self.desk_layouts {
            if let Some(g) = self.groups.get_mut(&(s.clone(), d.clone())) {
                g.layout = Some(*l);
            }
        }
    }

    pub fn is_floating(&self, id: isize) -> bool {
        self.floating.contains(&id)
    }
    pub fn set_floating(&mut self, id: isize, float: bool) {
        if float {
            self.floating.insert(id);
            self.remove_from_groups(id);
            self.freed_map.insert(id, Why::Chosen);
        } else {
            self.floating.remove(&id);
            self.refuses.remove(&id);
            if matches!(self.freed_map.get(&id), Some(Why::Chosen | Why::Refuses)) {
                self.freed_map.remove(&id);
            }
        }
    }
    pub fn mark_refuses(&mut self, id: isize) {
        self.refuses.insert(id);
        self.remove_from_groups(id);
        self.freed_map.insert(id, Why::Refuses);
    }
    pub fn refuses(&self, id: isize) -> bool {
        self.refuses.contains(&id)
    }

    fn remove_from_groups(&mut self, id: isize) {
        for g in self.groups.values_mut() {
            g.order.retain(|&w| w != id);
        }
        self.groups.retain(|_, g| !g.order.is_empty() || g.layout.is_some());
    }

    fn layout_of(&self, screen: &str, desk: &str, cfg: &TilingCfg) -> Option<Layout> {
        let base = cfg.on_screen(screen)?;
        let key = (screen.to_string(), desk.to_string());
        Some(self.desk_layouts.get(&key).copied().or_else(|| self.groups.get(&key).and_then(|g| g.layout)).unwrap_or(base))
    }

    fn insert_into_group(&mut self, screen: &str, desk: &str, id: isize, front: isize, cfg: &TilingCfg) {
        let key = (screen.to_string(), desk.to_string());
        let saved_layout = self.desk_layouts.get(&key).copied();
        let g = self.groups.entry(key).or_default();
        if g.layout.is_none() {
            g.layout = saved_layout;
        }
        if g.order.contains(&id) {
            return;
        }
        match cfg.new_at {
            NewAt::After => {
                if let Some(pos) = g.order.iter().position(|&w| w == front) {
                    g.order.insert(pos + 1, id);
                } else {
                    g.order.push(id);
                }
            }
            NewAt::End => g.order.push(id),
        }
    }

    /// Synchronizes the board with the current list of windows.
    /// `gone(id)` returns `true` only if the window handle no longer exists (so windows on other virtual desktops keep their rank).
    pub fn sync(&mut self, now: &[Facts], gone: impl Fn(isize) -> bool, front: isize, screens: &[Screen], cfg: &TilingCfg) {
        for s in screens {
            self.screen_rooms.insert(s.key.clone(), (s.room, s.scale));
        }
        let active_screens: HashSet<&str> = screens.iter().map(|s| s.key.as_str()).collect();
        let seen_ids: HashSet<isize> = now.iter().map(|f| f.id).collect();

        // Forget windows that are truly gone.
        let mut to_forget = vec![];
        for &id in self.where_at.keys() {
            if !seen_ids.contains(&id) && gone(id) {
                to_forget.push(id);
            }
        }
        for id in to_forget {
            self.remove_from_groups(id);
            self.where_at.remove(&id);
            self.rects.remove(&id);
            self.floating.remove(&id);
            self.refuses.remove(&id);
            self.origin.remove(&id);
            self.mins.remove(&id);
            self.minimized.remove(&id);
            self.held_big.remove(&id);
            self.hung.remove(&id);
            self.freed_map.remove(&id);
        }
        // Clean up stale freed entries for vanished windows.
        self.freed_map.retain(|id, _| seen_ids.contains(id) || !gone(*id));

        // Update state for every currently visible window.
        for f in now {
            self.rects.insert(f.id, f.at);
            if f.minimized {
                self.minimized.insert(f.id);
            } else {
                self.minimized.remove(&f.id);
            }
            if f.maximized || f.full {
                self.held_big.insert(f.id);
            } else {
                self.held_big.remove(&f.id);
            }
            if f.hung {
                self.hung.insert(f.id);
            } else {
                self.hung.remove(&f.id);
            }

            // Windows Snap gesture wins: an arranged window becomes floating.
            if f.arranged && !self.floating.contains(&f.id) {
                self.floating.insert(f.id);
            }

            if self.refuses.contains(&f.id) {
                self.remove_from_groups(f.id);
                self.freed_map.insert(f.id, Why::Refuses);
                self.where_at.insert(f.id, (f.screen.clone(), f.desk.clone()));
                continue;
            }
            if self.floating.contains(&f.id) {
                self.remove_from_groups(f.id);
                self.freed_map.insert(f.id, Why::Chosen);
                self.where_at.insert(f.id, (f.screen.clone(), f.desk.clone()));
                continue;
            }
            // A tiled window is as small as its cell. Only one that is small by itself is a little window.
            let in_cell = f.small && self.groups.values().any(|g| g.order.contains(&f.id));
            let why = if in_cell { free(&Facts { small: false, ..f.clone() }, cfg) } else { free(f, cfg) };
            if let Some(why) = why {
                self.remove_from_groups(f.id);
                self.freed_map.insert(f.id, why);
                self.where_at.insert(f.id, (f.screen.clone(), f.desk.clone()));
                continue;
            }
            // If this screen is not tiled, leave the window free without marking it Chosen.
            if cfg.on_screen(&f.screen).is_none() {
                self.remove_from_groups(f.id);
                self.freed_map.remove(&f.id);
                self.where_at.insert(f.id, (f.screen.clone(), f.desk.clone()));
                continue;
            }
            // Clear previous non-NoRoom free reason.
            if !matches!(self.freed_map.get(&f.id), Some(Why::NoRoom)) {
                self.freed_map.remove(&f.id);
            }

            // Handle monitor disconnect / reconnect memory.
            let mut target_screen = f.screen.clone();
            if let Some(orig) = self.origin.get(&f.id).cloned() {
                if active_screens.contains(orig.as_str()) {
                    // Origin monitor came back! Return window to it.
                    target_screen = orig;
                    self.origin.remove(&f.id);
                }
            } else if let Some((prev_screen, _)) = self.where_at.get(&f.id) {
                if !prev_screen.is_empty() && prev_screen != &f.screen && !active_screens.contains(prev_screen.as_str()) {
                    // Previous monitor was unplugged: remember it so it returns later.
                    self.origin.insert(f.id, prev_screen.clone());
                }
            }

            let target_key = (target_screen.clone(), f.desk.clone());
            let prev_key = self.where_at.get(&f.id).cloned();
            if prev_key.as_ref() != Some(&target_key) {
                self.remove_from_groups(f.id);
                self.insert_into_group(&target_screen, &f.desk, f.id, front, cfg);
            } else if !self.groups.get(&target_key).is_some_and(|g| g.order.contains(&f.id)) {
                self.insert_into_group(&target_screen, &f.desk, f.id, front, cfg);
            }
            self.where_at.insert(f.id, target_key);
        }

        // Update NoRoom reasons based on solved layouts.
        self.freed_map.retain(|_, why| *why != Why::NoRoom);
        for s in screens {
            if cfg.on_screen(&s.key).is_none() {
                continue;
            }
            let matching_desks: Vec<String> = self.groups.keys().filter(|(sk, _)| sk == &s.key).map(|(_, dk)| dk.clone()).collect();
            for dk in matching_desks {
                let Some(layout) = self.layout_of(&s.key, &dk, cfg) else { continue };
                let Some(g) = self.groups.get(&(s.key.clone(), dk.clone())) else { continue };
                let active: Vec<isize> = g.order.iter().copied().filter(|id| seen_ids.contains(id) && !self.minimized.contains(id)).collect();
                if active.is_empty() {
                    continue;
                }
                let least: Vec<(i32, i32)> = active.iter().map(|id| self.scaled_min(*id, s.scale)).collect();
                let solved = solve_fitting(layout, &g.shares, s.room, cfg, s.scale, &least);
                if solved.left_out > 0 {
                    for &id in &active[active.len() - solved.left_out..] {
                        self.freed_map.insert(id, Why::NoRoom);
                    }
                }
            }
        }
    }

    fn scaled_min(&self, id: isize, scale: f32) -> (i32, i32) {
        let (w, h) = self.mins.get(&id).copied().unwrap_or((120, 80));
        let s = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
        ((w as f32 * s).round().max(1.0) as i32, (h as f32 * s).round().max(1.0) as i32)
    }

    /// Active windows, in order, and how they fit on one screen and desktop.
    fn group_fit(&self, screen: &Screen, desk: &str, cfg: &TilingCfg) -> Option<(Vec<isize>, Solved)> {
        if self.paused || !cfg.on || cfg.on_screen(&screen.key).is_none() {
            return None;
        }
        let g = self.groups.get(&(screen.key.clone(), desk.to_string()))?;
        let layout = self.layout_of(&screen.key, desk, cfg)?;
        let active: Vec<isize> = g.order.iter().copied().filter(|id| !self.minimized.contains(id) && self.where_at.get(id).is_some_and(|w| w.0 == screen.key && w.1 == desk)).collect();
        if active.is_empty() {
            return None;
        }
        let least: Vec<(i32, i32)> = active.iter().map(|id| self.scaled_min(*id, screen.scale)).collect();
        Some((active, solve_fitting(layout, &g.shares, screen.room, cfg, screen.scale, &least)))
    }

    fn push_placed(&self, active: &[isize], solved: Solved, out: &mut Vec<(isize, Area)>) {
        for (i, area) in solved.places.into_iter().enumerate() {
            let id = active[i];
            if !self.held_big.contains(&id) && !self.hung.contains(&id) {
                out.push((id, area));
            }
        }
    }

    fn desks_on(&self, screen: &str, only: Option<&str>) -> Vec<String> {
        match only {
            Some(d) => vec![d.to_string()],
            None => self.groups.keys().filter(|(sk, _)| sk == screen).map(|(_, d)| d.clone()).collect(),
        }
    }

    /// Computes desired visible places for all active windows on the given screens.
    /// Maximized, full-screen, minimized, and hung windows keep their slot empty and are omitted from the output.
    pub fn places(&self, screens: &[Screen], cfg: &TilingCfg) -> Vec<(isize, Area)> {
        let mut out = vec![];
        for s in screens {
            for d in self.desks_on(&s.key, None) {
                if let Some((active, solved)) = self.group_fit(s, &d, cfg) {
                    self.push_placed(&active, solved, &mut out);
                }
            }
        }
        out
    }

    /// Computes desired places restricted to windows on a specific desktop.
    pub fn places_on_desk(&self, screens: &[Screen], desk: &str, cfg: &TilingCfg) -> Vec<(isize, Area)> {
        let mut out = vec![];
        for s in screens {
            if let Some((active, solved)) = self.group_fit(s, desk, cfg) {
                self.push_placed(&active, solved, &mut out);
            }
        }
        out
    }

    /// Windows left out because their minimum does not fit. Maximized and hung windows are not listed:
    /// they keep an empty slot. Floating windows are not listed either.
    pub fn crowded_out(&self, screens: &[Screen], desk: Option<&str>, cfg: &TilingCfg) -> Vec<isize> {
        let mut out = vec![];
        for s in screens {
            for d in self.desks_on(&s.key, desk) {
                let Some((active, solved)) = self.group_fit(s, &d, cfg) else { continue };
                let n = solved.places.len();
                out.extend(active.into_iter().skip(n).filter(|id| !self.held_big.contains(id) && !self.hung.contains(id) && !self.floating.contains(id) && !self.refuses.contains(id)));
            }
        }
        out
    }

    /// Performs a keyboard action on the front window's group. Returns `true` if something changed.
    pub fn act(&mut self, d: Do, front: isize, cfg: &TilingCfg) -> bool {
        if d == Do::Pause {
            self.paused = !self.paused;
            return true;
        }
        if self.paused || front == 0 {
            return false;
        }
        if d == Do::Float {
            let now_float = !self.floating.contains(&front);
            self.set_floating(front, now_float);
            return true;
        }
        let Some(key) = self.where_at.get(&front).cloned() else { return false };
        let Some(layout) = self.layout_of(&key.0, &key.1, cfg) else { return false };
        match d {
            Do::Next => {
                let next = layout.next();
                self.desk_layouts.insert(key.clone(), next);
                if let Some(g) = self.groups.get_mut(&key) {
                    g.layout = Some(next);
                    g.shares.clear();
                }
                true
            }
            Do::Even => {
                if let Some(g) = self.groups.get_mut(&key) {
                    g.shares.clear();
                    return true;
                }
                false
            }
            Do::First => {
                if let Some(g) = self.groups.get_mut(&key) {
                    if let Some(pos) = g.order.iter().position(|&w| w == front) {
                        if pos == 0 {
                            return false;
                        }
                        g.order.remove(pos);
                        g.order.insert(0, front);
                        return true;
                    }
                }
                false
            }
            Do::Grow | Do::Shrink => {
                let delta = if d == Do::Grow { 0.05 } else { -0.05 };
                self.adjust_share(front, &key, layout, delta)
            }
            Do::Swap(side) => self.swap_side(front, &key, layout, side, cfg),
            Do::Float | Do::Pause => unreachable!(),
        }
    }

    fn adjust_share(&mut self, front: isize, key: &(String, String), layout: Layout, delta: f32) -> bool {
        let Some(g) = self.groups.get_mut(key) else { return false };
        let active: Vec<isize> = g.order.iter().copied().filter(|id| !self.minimized.contains(id)).collect();
        let Some(win_idx) = active.iter().position(|&w| w == front) else { return false };
        if active.len() < 2 {
            return false;
        }
        let room = Area::new(0, 0, 1920, 1080);
        let tree = cuts(layout, active.len(), room);
        let defaults = default_shares(layout, &tree);
        // Find the cut containing this window (or the root cut if it's in Main's first slot).
        let Some((cut_idx, part_idx)) = tree.iter().enumerate().find_map(|(ci, c)| c.parts.iter().position(|p| *p == Part::Window(win_idx)).map(|pi| (ci, pi))) else {
            return false;
        };
        let n = tree[cut_idx].parts.len();
        if n < 2 {
            return false;
        }
        if g.shares.len() <= cut_idx {
            g.shares.resize(cut_idx + 1, vec![]);
        }
        let mut sh = fit_shares(&g.shares[cut_idx], n, &defaults[cut_idx]);
        let new_val = (sh[part_idx] + delta).clamp(0.15, 0.85);
        let actual = new_val - sh[part_idx];
        if actual.abs() < 0.001 {
            return false;
        }
        sh[part_idx] = new_val;
        let others = n - 1;
        for (i, v) in sh.iter_mut().enumerate() {
            if i != part_idx {
                *v = (*v - actual / others as f32).max(0.05);
            }
        }
        let sum: f32 = sh.iter().sum();
        for v in &mut sh {
            *v /= sum;
        }
        g.shares[cut_idx] = sh;
        true
    }

    fn swap_side(&mut self, front: isize, key: &(String, String), layout: Layout, side: Side, cfg: &TilingCfg) -> bool {
        let Some(g) = self.groups.get(key) else { return false };
        // Prefer freshly solved tiled rects for the group so rapid consecutive swaps always match the layout.
        let mut rect_map: HashMap<isize, Area> = HashMap::new();
        let active: Vec<isize> = g.order.iter().copied().filter(|id| !self.minimized.contains(id)).collect();
        if let Some(&(room, scale)) = self.screen_rooms.get(&key.0) {
            let least: Vec<(i32, i32)> = active.iter().map(|id| self.scaled_min(*id, scale)).collect();
            let solved = solve_fitting(layout, &g.shares, room, cfg, scale, &least);
            for (i, area) in solved.places.into_iter().enumerate() {
                rect_map.insert(active[i], area);
            }
        }
        let rect_of = |id: isize| rect_map.get(&id).or_else(|| self.rects.get(&id)).copied();
        let Some(from) = rect_of(front) else { return false };
        let (fcx, fcy) = (from.x + from.w / 2, from.y + from.h / 2);
        let mut best: Option<(i64, isize)> = None;
        for &cand in &g.order {
            if cand == front || self.minimized.contains(&cand) || self.held_big.contains(&cand) {
                continue;
            }
            let Some(r) = rect_of(cand) else { continue };
            let (cx, cy) = (r.x + r.w / 2, r.y + r.h / 2);
            let dx = cx - fcx;
            let dy = cy - fcy;
            let ok = match side {
                Side::Left => dx < 0 && dx.abs() >= dy.abs() / 2,
                Side::Right => dx > 0 && dx.abs() >= dy.abs() / 2,
                Side::Up => dy < 0 && dy.abs() >= dx.abs() / 2,
                Side::Down => dy > 0 && dy.abs() >= dx.abs() / 2,
            };
            if !ok {
                continue;
            }
            let dist = (dx as i64) * (dx as i64) + (dy as i64) * (dy as i64);
            if best.is_none_or(|(b, _)| dist < b) {
                best = Some((dist, cand));
            }
        }
        let Some((_, target)) = best else { return false };
        if let Some(g) = self.groups.get_mut(key) {
            let a = g.order.iter().position(|&w| w == front);
            let b = g.order.iter().position(|&w| w == target);
            if let (Some(a), Some(b)) = (a, b) {
                g.order.swap(a, b);
                return true;
            }
        }
        false
    }

    /// Handles dropping a dragged window at `(x, y)`.
    /// If `float` (Ctrl held), the window becomes floating.
    /// Dropped on another tiled window in the same or another screen: swaps them.
    /// Dropped on another tiled screen's empty area: moves to that screen.
    pub fn dropped(&mut self, id: isize, x: i32, y: i32, float: bool, screens: &[Screen], cfg: &TilingCfg) {
        if float {
            self.set_floating(id, true);
            return;
        }
        let Some(src_key) = self.where_at.get(&id).cloned() else { return };
        // Check if dropped on another tiled window on the same desktop.
        let target_win = self
            .groups
            .iter()
            .filter(|((_, dk), _)| dk == &src_key.1)
            .flat_map(|((sk, dk), g)| g.order.iter().map(move |&w| (sk, dk, w)))
            .find(|&(_, _, w)| w != id && !self.minimized.contains(&w) && !self.held_big.contains(&w) && self.rects.get(&w).is_some_and(|r| r.holds(x, y)));
        if let Some((sk, dk, other)) = target_win {
            let dst_key = (sk.clone(), dk.clone());
            // Manual drag clears origin memory.
            self.origin.remove(&id);
            if dst_key == src_key {
                if let Some(g) = self.groups.get_mut(&src_key) {
                    if let (Some(a), Some(b)) = (g.order.iter().position(|&w| w == id), g.order.iter().position(|&w| w == other)) {
                        g.order.swap(a, b);
                    }
                }
            } else {
                // Swap across screens.
                let src_pos = self.groups.get(&src_key).and_then(|g| g.order.iter().position(|&w| w == id));
                let dst_pos = self.groups.get(&dst_key).and_then(|g| g.order.iter().position(|&w| w == other));
                if let (Some(sp), Some(dp)) = (src_pos, dst_pos) {
                    if let Some(sg) = self.groups.get_mut(&src_key) {
                        sg.order[sp] = other;
                    }
                    if let Some(dg) = self.groups.get_mut(&dst_key) {
                        dg.order[dp] = id;
                    }
                    self.where_at.insert(id, dst_key);
                    self.where_at.insert(other, src_key);
                }
            }
            return;
        }
        // Dropped on a different screen's empty area: move to the end of that screen.
        if let Some(screen) = screens.iter().find(|s| s.room.holds(x, y)) {
            if screen.key != src_key.0 && cfg.on_screen(&screen.key).is_some() {
                self.origin.remove(&id);
                self.remove_from_groups(id);
                let dst_key = (screen.key.clone(), src_key.1.clone());
                self.groups.entry(dst_key.clone()).or_default().order.push(id);
                self.where_at.insert(id, dst_key);
            }
        }
    }

    /// Updates cut shares when the user drags a window border from `from` to `to`.
    /// Returns `true` if a split share was updated.
    pub fn resized(&mut self, id: isize, from: Area, to: Area, screens: &[Screen], cfg: &TilingCfg) -> bool {
        let Some(key) = self.where_at.get(&id).cloned() else { return false };
        let Some(screen) = screens.iter().find(|s| s.key == key.0) else { return false };
        let Some(layout) = self.layout_of(&key.0, &key.1, cfg) else { return false };
        let Some(g) = self.groups.get_mut(&key) else { return false };
        let active: Vec<isize> = g.order.iter().copied().filter(|w| !self.minimized.contains(w)).collect();
        let Some(win_idx) = active.iter().position(|&w| w == id) else { return false };
        if active.len() < 2 {
            return false;
        }
        let d_left = to.x - from.x;
        let d_right = to.right() - from.right();
        let d_top = to.y - from.y;
        let d_bottom = to.bottom() - from.bottom();
        let dw = to.w - from.w;
        let dh = to.h - from.h;
        if dw.abs() < 2 && dh.abs() < 2 {
            return false;
        }
        let tree = cuts(layout, active.len(), screen.room);
        let defaults = default_shares(layout, &tree);
        let gaps = Gaps::scaled(cfg, screen.scale, active.len());
        let inner = Area::new(screen.room.x + gaps.edge, screen.room.y + gaps.edge, screen.room.w - gaps.edge * 2, screen.room.h - gaps.edge * 2);
        let mut changed = false;

        let rctx = ResizeCtx { tree: &tree, defaults: &defaults, inner: gaps.inner };
        // Horizontal resize (width changed).
        if dw.abs() >= 2 {
            let side_dir = if d_right.abs() >= d_left.abs() { 1 } else { -1 };
            if let Some(hit) = find_enclosing_cut(&rctx, &g.shares, win_idx, true, side_dir, inner) {
                changed |= apply_edge_delta(&mut g.shares, &rctx, hit, side_dir, dw);
            }
        }
        // Vertical resize (height changed).
        if dh.abs() >= 2 {
            let side_dir = if d_bottom.abs() >= d_top.abs() { 1 } else { -1 };
            if let Some(hit) = find_enclosing_cut(&rctx, &g.shares, win_idx, false, side_dir, inner) {
                changed |= apply_edge_delta(&mut g.shares, &rctx, hit, side_dir, dh);
            }
        }
        changed
    }

    /// Compares the area Bar asked for with the real visible area after placement.
    /// Returns `true` if a new minimum size was learned and layout should be recalculated.
    pub fn measured(&mut self, id: isize, asked: Area, got: Area, scale: f32) -> bool {
        let s = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
        let tol = 2;
        let over_w = got.w > asked.w + tol;
        let over_h = got.h > asked.h + tol;
        if !over_w && !over_h {
            return false;
        }
        let cur = self.mins.get(&id).copied().unwrap_or((120, 80));
        let new_w = if over_w { ((got.w as f32 / s).round() as i32).max(cur.0) } else { cur.0 };
        let new_h = if over_h { ((got.h as f32 / s).round() as i32).max(cur.1) } else { cur.1 };
        if (new_w, new_h) != cur {
            self.mins.insert(id, (new_w, new_h));
            true
        } else {
            false
        }
    }

    /// All currently freed windows and the reason each is left free.
    pub fn freed(&self) -> Vec<(isize, Why)> {
        let mut v: Vec<_> = self.freed_map.iter().map(|(&id, &why)| (id, why)).collect();
        v.sort_by_key(|&(id, _)| id);
        v
    }
}

struct ResizeCtx<'a> {
    tree: &'a [Cut],
    defaults: &'a [Vec<f32>],
    inner: i32,
}

#[derive(Clone, Copy)]
struct CutHit {
    ci: usize,
    pi: usize,
    span_px: i32,
}

/// Finds the cut along `across` where `win_idx` can expand/shrink on `dir` (`1` = right/bottom, `-1` = left/top).
fn find_enclosing_cut(ctx: &ResizeCtx<'_>, shares: &[Vec<f32>], win_idx: usize, across: bool, dir: i32, root_area: Area) -> Option<CutHit> {
    fn walk(ctx: &ResizeCtx<'_>, shares: &[Vec<f32>], ci: usize, area: Area, win_idx: usize, across: bool, dir: i32) -> Option<CutHit> {
        let c = &ctx.tree[ci];
        let n = c.parts.len();
        let total_gap = ctx.inner.saturating_mul(n.saturating_sub(1) as i32);
        let span = if c.across { area.w - total_gap } else { area.h - total_gap };
        let sh = fit_shares(shares.get(ci).map(Vec::as_slice).unwrap_or(&[]), n, &ctx.defaults[ci]);
        let mut pos = if c.across { area.x } else { area.y };
        for (pi, p) in c.parts.iter().enumerate() {
            let ps = (span as f32 * sh[pi]).round() as i32;
            let sub = if c.across { Area::new(pos, area.y, ps, area.h) } else { Area::new(area.x, pos, area.w, ps) };
            let contains = match *p {
                Part::Window(w) => w == win_idx,
                Part::Cut(sub_ci) => {
                    if let Some(found) = walk(ctx, shares, sub_ci, sub, win_idx, across, dir) {
                        return Some(found);
                    }
                    cut_contains(ctx.tree, sub_ci, win_idx)
                }
            };
            if contains && c.across == across {
                let has_neighbor = if dir > 0 { pi + 1 < n } else { pi > 0 };
                if has_neighbor {
                    return Some(CutHit { ci, pi, span_px: span.max(1) });
                }
            }
            pos += ps + ctx.inner;
        }
        None
    }
    walk(ctx, shares, 0, root_area, win_idx, across, dir)
}

fn cut_contains(tree: &[Cut], ci: usize, win_idx: usize) -> bool {
    tree[ci].parts.iter().any(|p| match *p {
        Part::Window(w) => w == win_idx,
        Part::Cut(sub) => cut_contains(tree, sub, win_idx),
    })
}

fn apply_edge_delta(shares: &mut Vec<Vec<f32>>, ctx: &ResizeCtx<'_>, hit: CutHit, dir: i32, delta_px: i32) -> bool {
    let neighbor = if dir > 0 { hit.pi + 1 } else { hit.pi - 1 };
    let n = ctx.tree[hit.ci].parts.len();
    if neighbor >= n {
        return false;
    }
    if shares.len() <= hit.ci {
        shares.resize(hit.ci + 1, vec![]);
    }
    let mut sh = fit_shares(&shares[hit.ci], n, &ctx.defaults[hit.ci]);
    let ds = delta_px as f32 / hit.span_px.max(1) as f32;
    let min_share = 0.08f32;
    let max_grow = (sh[neighbor] - min_share).max(0.0);
    let max_shrink = (sh[hit.pi] - min_share).max(0.0);
    let clamped = ds.clamp(-max_shrink, max_grow);
    if clamped.abs() < 0.001 {
        return false;
    }
    sh[hit.pi] += clamped;
    sh[neighbor] -= clamped;
    shares[hit.ci] = sh;
    true
}

/// Saved original state of one window before Bar moved it, persisted in `tiling-before.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedWindow {
    pub hwnd: isize,
    pub pid: u32,
    pub started: u64,
    pub seen: Area,
    pub maximized: bool,
    pub arranged: bool,
    #[serde(default)]
    pub last_put: Option<Area>,
}

/// Persisted list of windows moved by Bar for crash recovery.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BeforeFile {
    pub windows: Vec<SavedWindow>,
}

/// Persisted layout override for a `(screen_key, desktop_guid)` pair.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedLayout {
    pub screen: String,
    pub desk: String,
    pub layout: Layout,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scr(key: &str, w: i32, h: i32, x: i32, y: i32, scale: f32) -> Screen {
        Screen { id: 1, key: key.into(), label: key.into(), room: Area::new(x, y, w, h), scale, primary: true }
    }
    fn win(id: isize, screen: &str, desk: &str) -> Facts {
        Facts {
            id,
            app: format!("app{id}.exe"),
            desk: desk.into(),
            screen: screen.into(),
            at: Area::new(100, 100, 600, 400),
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
        }
    }
    fn cfg_on(layout: Layout) -> TilingCfg {
        TilingCfg { on: true, layout, ..Default::default() }
    }

    #[test]
    fn nothing_is_on_by_itself() {
        let c = TilingCfg::default();
        assert!(!c.on);
        assert_eq!(c.on_screen("any"), None);
    }

    #[test]
    fn a_known_terminal_minimum_is_not_given_a_narrower_cell() {
        let room = Area::new(0, 0, 2560, 1367);
        let cfg = TilingCfg { gap: 8, edge_gap: 8, ..Default::default() };
        let defaults = solve_fitting(Layout::Spiral, &[], room, &cfg, 1.25, &[(150, 100); 6]);
        assert!(defaults.places.iter().any(|a| a.w < 598), "the default spiral still has a narrow tail: {:?}", defaults.places);
        let solved = solve_fitting(Layout::Spiral, &[], room, &cfg, 1.25, &[(598, 108); 6]);
        for a in &solved.places {
            assert!(a.w >= 598 && a.h >= 108, "{a:?}");
        }
        for i in 0..solved.places.len() {
            for j in (i + 1)..solved.places.len() {
                assert!(!solved.places[i].overlaps(solved.places[j]), "{:?}", solved.places);
            }
        }
    }

    #[test]
    fn six_wide_minimums_do_not_overlap() {
        let room = Area::new(0, 0, 2560, 1367);
        let cfg = TilingCfg { gap: 8, edge_gap: 8, ..Default::default() };
        let least = vec![(1000i32, 350i32); 6];
        let solved = solve_fitting(Layout::Spiral, &[], room, &cfg, 1.25, &least);
        assert!(solved.places.len() < 6, "six windows this wide should not all fit: {:?}", solved.places);
        for i in 0..solved.places.len() {
            for j in (i + 1)..solved.places.len() {
                assert!(!solved.places[i].overlaps(solved.places[j]), "{:?}", solved.places);
            }
            assert!(solved.places[i].w >= 1000 && solved.places[i].h >= 350, "{:?}", solved.places[i]);
        }
    }

    #[test]
    fn spiral_drops_incompatible_mixed_minimums_without_overlap() {
        let room = Area::new(0, 0, 2560, 1367);
        let cfg = TilingCfg { gap: 8, edge_gap: 8, ..Default::default() };
        let least = [(781, 1355), (1781, 353), (599, 1000), (1365, 108), (1088, 108), (772, 108)];
        let all = cuts(Layout::Spiral, least.len(), room);
        let gaps = Gaps::scaled(&cfg, 1.25, least.len());
        assert!(solve(&all, &default_shares(Layout::Spiral, &all), room, gaps, &least).is_none(), "all six incompatible minima must not be forced into the spiral");
        let solved = solve_fitting(Layout::Spiral, &[], room, &cfg, 1.25, &least);
        assert!(solved.left_out > 0, "incompatible minima should leave some windows untiled: {solved:?}");
        assert_eq!(solved.places.len(), 1, "only the first minimum fits without changing order: {solved:?}");
        assert_eq!(solved.places.len() + solved.left_out, least.len());
        let gaps = Gaps::scaled(&cfg, 1.25, solved.places.len());
        let inner = Area::new(room.x + gaps.edge, room.y + gaps.edge, room.w - gaps.edge * 2, room.h - gaps.edge * 2);
        for (i, area) in solved.places.iter().enumerate() {
            assert!(area.w >= least[i].0 && area.h >= least[i].1, "window {i}: {area:?} < {:?}", least[i]);
            assert!(area.x >= inner.x && area.y >= inner.y && area.right() <= inner.right() && area.bottom() <= inner.bottom(), "outside room: {area:?}; {solved:?}");
            for other in solved.places.iter().skip(i + 1) {
                assert!(!area.overlaps(*other), "overlap: {area:?} and {other:?}");
            }
        }
    }

    /// Many windows that cannot get narrow, looked at again while their places are still being found.
    /// A cell lower than 160 px must not make one of them pass for a little window of its own.
    #[test]
    fn a_window_in_a_low_cell_is_still_tiled() {
        let screens = [scr("land", 1920, 1080, 0, 0, 1.0), scr("big", 2560, 1392, 0, 0, 1.25), scr("port", 1080, 1920, 0, 0, 1.0), scr("wide", 3440, 1440, -3440, 0, 1.0)];
        for s in &screens {
            for n in [12usize, 64] {
                let cfg = TilingCfg { gap: 8, edge_gap: 8, ..cfg_on(Layout::Spiral) };
                let least = (s.room.w / 4, 40);
                let home = Area::new(s.room.x + 30, s.room.y + 30, s.room.w * 2 / 5, s.room.h / 2);
                let mut at = vec![home; n];
                let mut put: Vec<Option<Area>> = vec![None; n];
                let mut board = Board::new();
                loop {
                    let (was_at, was_put) = (at.clone(), put.clone());
                    // As `platform` tells it.
                    let facts: Vec<Facts> = (0..n).map(|i| Facts { at: at[i], small: at[i].w < 240 || at[i].h < 160, ..win(i as isize + 1, &s.key, "d1") }).collect();
                    board.sync(&facts, |_| false, 0, std::slice::from_ref(s), &cfg);
                    for (id, to) in board.places(std::slice::from_ref(s), &cfg) {
                        let i = id as usize - 1;
                        at[i] = Area::new(to.x, to.y, to.w.max(least.0), to.h.max(least.1));
                        put[i] = Some(to);
                    }
                    for i in 0..n {
                        if let Some(to) = put[i] {
                            board.measured(i as isize + 1, to, at[i], s.scale);
                        }
                    }
                    for id in board.crowded_out(std::slice::from_ref(s), Some("d1"), &cfg) {
                        let i = id as usize - 1;
                        (at[i], put[i]) = (home, None);
                    }
                    if (&at, &put) == (&was_at, &was_put) {
                        break;
                    }
                }
                let placed: Vec<(usize, Area)> = (0..n).filter(|&i| put[i].is_some()).map(|i| (i, at[i])).collect();
                assert!(!placed.is_empty() && placed.len() < n, "{} n={n}: {placed:?}", s.key);
                for (k, a) in placed.iter().enumerate() {
                    for b in &placed[k + 1..] {
                        assert!(!a.1.overlaps(b.1), "{} n={n}: {a:?} on {b:?}, free: {:?}", s.key, board.freed());
                    }
                }
            }
        }
    }
    #[test]
    fn all_layouts_tile_without_overlap_or_overflow() {
        let screens = [scr("land", 1920, 1080, 0, 0, 1.0), scr("port", 1080, 1920, 0, 0, 1.0), scr("wide", 3440, 1440, 0, 0, 1.0), scr("neg", 1920, 1080, -1920, -200, 1.25)];
        for layout in Layout::ALL {
            let cfg = cfg_on(layout);
            for s in &screens {
                for n in 1..=12 {
                    let gaps = Gaps::scaled(&cfg, s.scale, n);
                    let tree = cuts(layout, n, s.room);
                    let defaults = default_shares(layout, &tree);
                    let least = vec![(1, 1); n];
                    let solved = solve(&tree, &defaults, s.room, gaps, &least).unwrap_or_else(|| panic!("{layout:?} {} n={n}", s.key));
                    assert_eq!(solved.places.len(), n);
                    assert_eq!(solved.left_out, 0);
                    let mut area_sum = 0i64;
                    let inner = Area::new(s.room.x + gaps.edge, s.room.y + gaps.edge, s.room.w - gaps.edge * 2, s.room.h - gaps.edge * 2);
                    for (i, a) in solved.places.iter().enumerate() {
                        assert!(a.w > 0 && a.h > 0, "{layout:?} n={n} i={i}: {a:?}");
                        assert!(a.x >= inner.x && a.y >= inner.y && a.right() <= inner.right() && a.bottom() <= inner.bottom(), "{layout:?} {} n={n} i={i}: {a:?} not in {inner:?}", s.key);
                        area_sum += a.w as i64 * a.h as i64;
                        for (j, b) in solved.places.iter().enumerate().skip(i + 1) {
                            assert!(!a.overlaps(*b), "{layout:?} {} n={n} overlap {i}:{a:?} {j}:{b:?}", s.key);
                        }
                    }
                    // When gaps are 0, tiled windows fill the entire room with zero holes.
                    let ztree = cuts(layout, n, s.room);
                    let zs = solve(&ztree, &default_shares(layout, &ztree), s.room, Gaps::default(), &least).unwrap();
                    let zsum: i64 = zs.places.iter().map(|a| a.w as i64 * a.h as i64).sum();
                    assert_eq!(zsum, s.room.w as i64 * s.room.h as i64, "holes in {layout:?} {} n={n}", s.key);
                    assert!(area_sum > 0);
                }
            }
        }
    }

    #[test]
    fn min_size_pushes_out_excess_window_and_brings_it_back() {
        let s = scr("m", 1000, 600, 0, 0, 1.0);
        let cfg = TilingCfg { gap: 0, edge_gap: 0, new_at: NewAt::End, ..cfg_on(Layout::Columns) };
        let mut board = Board::new();
        let ws = [win(1, "m", "d1"), win(2, "m", "d1"), win(3, "m", "d1")];
        board.sync(&ws, |_| false, 1, std::slice::from_ref(&s), &cfg);
        assert_eq!(board.places(std::slice::from_ref(&s), &cfg).len(), 3);
        // Window 1 refuses to shrink below 450px wide; window 2 below 450px wide.
        assert!(board.measured(1, Area::new(0, 0, 333, 600), Area::new(0, 0, 450, 600), 1.0));
        assert!(board.measured(2, Area::new(333, 0, 333, 600), Area::new(333, 0, 450, 600), 1.0));
        board.sync(&ws, |_| false, 1, std::slice::from_ref(&s), &cfg);
        let pl = board.places(std::slice::from_ref(&s), &cfg);
        assert_eq!(pl.len(), 2);
        assert!(board.freed().contains(&(3, Why::NoRoom)));
        assert_eq!(board.crowded_out(std::slice::from_ref(&s), Some("d1"), &cfg), vec![3]);
        // Larger screen brings window 3 back.
        let big = scr("m", 1600, 600, 0, 0, 1.0);
        board.sync(&ws, |_| false, 1, std::slice::from_ref(&big), &cfg);
        assert_eq!(board.places(&[big], &cfg).len(), 3);
        assert!(board.freed().is_empty());
    }

    #[test]
    fn resized_split_survives_open_and_close() {
        let s = scr("m", 1000, 600, 0, 0, 1.0);
        let cfg = TilingCfg { gap: 0, edge_gap: 0, new_at: NewAt::End, ..cfg_on(Layout::Columns) };
        let mut board = Board::new();
        let ws2 = [win(1, "m", "d1"), win(2, "m", "d1")];
        board.sync(&ws2, |_| false, 1, std::slice::from_ref(&s), &cfg);
        let from = board.places(std::slice::from_ref(&s), &cfg)[0].1;
        let to = Area::new(from.x, from.y, from.w + 200, from.h);
        assert!(board.resized(1, from, to, std::slice::from_ref(&s), &cfg));
        let w1_after = board.places(std::slice::from_ref(&s), &cfg)[0].1.w;
        assert!((w1_after - 700).abs() <= 2, "got {w1_after}");
        // Open a 3rd window, then close it: the 70/30 split comes right back.
        let ws3 = [win(1, "m", "d1"), win(2, "m", "d1"), win(3, "m", "d1")];
        board.sync(&ws3, |_| false, 1, std::slice::from_ref(&s), &cfg);
        assert_eq!(board.places(std::slice::from_ref(&s), &cfg).len(), 3);
        board.sync(&ws2, |id| id == 3, 1, std::slice::from_ref(&s), &cfg);
        let w1_back = board.places(&[s], &cfg)[0].1.w;
        assert!((w1_back - 700).abs() <= 2, "split lost: got {w1_back}");
    }

    #[test]
    fn swap_sides_and_edge_is_noop() {
        let s = scr("m", 1200, 800, 0, 0, 1.0);
        let cfg = TilingCfg { gap: 0, edge_gap: 0, new_at: NewAt::End, ..cfg_on(Layout::Columns) };
        let mut board = Board::new();
        let ws = [win(1, "m", "d1"), win(2, "m", "d1")];
        board.sync(&ws, |_| false, 1, std::slice::from_ref(&s), &cfg);
        // Window 1 is on the left: swapping left does nothing.
        assert!(!board.act(Do::Swap(Side::Left), 1, &cfg));
        assert!(board.act(Do::Swap(Side::Right), 1, &cfg));
        let pl = board.places(std::slice::from_ref(&s), &cfg);
        assert_eq!(pl[0].0, 2);
        assert_eq!(pl[1].0, 1);
        // Swapping back works.
        assert!(board.act(Do::Swap(Side::Left), 1, &cfg));
        let pl = board.places(&[s], &cfg);
        assert_eq!(pl[0].0, 1);
    }

    #[test]
    fn minimized_window_keeps_rank() {
        let s = scr("m", 1200, 800, 0, 0, 1.0);
        let cfg = TilingCfg { gap: 0, edge_gap: 0, new_at: NewAt::End, ..cfg_on(Layout::Columns) };
        let mut board = Board::new();
        let mut ws = [win(1, "m", "d1"), win(2, "m", "d1"), win(3, "m", "d1")];
        board.sync(&ws, |_| false, 1, std::slice::from_ref(&s), &cfg);
        ws[1].minimized = true;
        board.sync(&ws, |_| false, 1, std::slice::from_ref(&s), &cfg);
        let pl = board.places(std::slice::from_ref(&s), &cfg);
        assert_eq!(pl.iter().map(|p| p.0).collect::<Vec<_>>(), vec![1, 3]);
        ws[1].minimized = false;
        board.sync(&ws, |_| false, 1, &[s], &cfg);
        assert_eq!(board.places(&[scr("m", 1200, 800, 0, 0, 1.0)], &cfg).iter().map(|p| p.0).collect::<Vec<_>>(), vec![1, 2, 3]);
    }

    #[test]
    fn monitor_disconnect_and_reconnect_returns_window() {
        let s1 = scr("m1", 1000, 600, 0, 0, 1.0);
        let s2 = scr("m2", 1000, 600, 1000, 0, 1.0);
        let cfg = TilingCfg { gap: 0, edge_gap: 0, ..cfg_on(Layout::Columns) };
        let mut board = Board::new();
        let mut ws = [win(1, "m1", "d1"), win(2, "m2", "d1")];
        board.sync(&ws, |_| false, 1, &[s1.clone(), s2.clone()], &cfg);
        // Disconnect s2: Windows moves win 2 to m1.
        ws[1].screen = "m1".into();
        board.sync(&ws, |_| false, 1, std::slice::from_ref(&s1), &cfg);
        assert_eq!(board.places(std::slice::from_ref(&s1), &cfg).len(), 2);
        // Reconnect s2: win 2 goes back to m2.
        board.sync(&ws, |_| false, 1, &[s1.clone(), s2.clone()], &cfg);
        assert_eq!(board.places(&[s1], &cfg).iter().map(|p| p.0).collect::<Vec<_>>(), vec![1]);
        assert_eq!(board.places(&[s2], &cfg).iter().map(|p| p.0).collect::<Vec<_>>(), vec![2]);
    }

    #[test]
    fn two_desktops_are_independent() {
        let s = scr("m", 1000, 600, 0, 0, 1.0);
        let cfg = cfg_on(Layout::Spiral);
        let mut board = Board::new();
        let ws = [win(1, "m", "d1"), win(2, "m", "d2")];
        board.sync(&ws, |_| false, 1, std::slice::from_ref(&s), &cfg);
        assert!(board.act(Do::Next, 1, &cfg));
        assert_eq!(board.layout_of("m", "d1", &cfg), Some(Layout::Columns));
        assert_eq!(board.layout_of("m", "d2", &cfg), Some(Layout::Spiral));
        // Window on d2 not listed when d1 is active keeps its rank when not gone.
        board.sync(&ws[..1], |_| false, 1, std::slice::from_ref(&s), &cfg);
        assert_eq!(board.places_on_desk(&[s], "d2", &cfg).len(), 1);
    }

    #[test]
    fn free_covers_every_reason() {
        let mut cfg = cfg_on(Layout::Spiral);
        cfg.never.push("bad.exe".into());
        assert_eq!(free(&Facts { app: r"C:\Apps\bad.exe".into(), ..win(1, "m", "d") }, &cfg), Some(Why::Never));
        assert_eq!(free(&Facts { elevated: true, ..win(1, "m", "d") }, &cfg), Some(Why::Elevated));
        assert_eq!(free(&Facts { topmost: true, ..win(1, "m", "d") }, &cfg), Some(Why::Topmost));
        assert_eq!(free(&Facts { sizable: false, ..win(1, "m", "d") }, &cfg), Some(Why::Fixed));
        assert_eq!(free(&Facts { dialog: true, ..win(1, "m", "d") }, &cfg), Some(Why::Dialog));
        assert_eq!(free(&Facts { owned: true, ..win(1, "m", "d") }, &cfg), Some(Why::Dialog));
        assert_eq!(free(&Facts { small: true, ..win(1, "m", "d") }, &cfg), Some(Why::Dialog));
        assert_eq!(free(&win(1, "m", "d"), &cfg), None);
    }

    #[test]
    fn usable_rejects_altgr_and_f12() {
        for bad in ["ctrl+alt+e", "ctrl+alt+a", "ctrl+alt+space", "ctrl+f12", "win+f12", "ctrl+e", "alt+f5"] {
            let h = Hotkey::parse(bad).unwrap();
            assert!(!usable(h), "should reject {bad}");
        }
        for d in Do::ALL {
            let h = Hotkey::parse(d.first()).unwrap();
            assert!(usable(h), "default for {} rejected: {}", d.name(), d.first());
        }
        assert!(usable(Hotkey::parse("ctrl+alt+#25").unwrap()));
        assert!(usable(Hotkey::parse("ctrl+shift+k").unwrap()));
    }

    #[test]
    fn config_roundtrip_and_repair() {
        let mut c = TilingCfg {
            on: true,
            layout: Layout::Main,
            gap: 120,
            edge_gap: -5,
            alone_full: false,
            new_at: NewAt::End,
            drag: false,
            never: vec!["foo.exe".into(), "FOO.EXE".into(), " ".into()],
            always: vec!["foo.exe".into(), "bar.exe".into()],
            screens: BTreeMap::from([("s1".into(), ScreenTiling { on: Some(true), layout: Some(Layout::Grid) })]),
            keys: BTreeMap::from([("even".into(), "win+ctrl+alt+e".into()), ("next".into(), "".into()), ("grow".into(), "ctrl+alt+e".into()), ("unknown".into(), "win+ctrl+alt+z".into())]),
        };
        c.repair();
        assert_eq!(c.gap, 48);
        assert_eq!(c.edge_gap, 0);
        assert_eq!(c.never, vec!["foo.exe"]);
        assert_eq!(c.always, vec!["bar.exe"]);
        assert_eq!(c.hotkey(Do::Even), Hotkey::parse("win+ctrl+alt+e"));
        assert_eq!(c.hotkey(Do::Next), None);
        assert_eq!(c.hotkey(Do::Grow), Hotkey::parse(Do::Grow.first()));
        let text = toml::to_string(&c).unwrap();
        let back: TilingCfg = toml::from_str(&text).unwrap();
        assert_eq!(back, c);
    }
}
