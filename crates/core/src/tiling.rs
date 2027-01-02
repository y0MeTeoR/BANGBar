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

/// The smallest cell of any use, at 96 DPI. A lower or narrower one is a band.
pub const USABLE: (i32, i32) = (240, 160);

/// Solves `n` windows for a layout, dropping the last window(s) as `NoRoom` until the remaining ones fit.
/// With several windows each cell is at least `USABLE`. One alone has all there is, however little.
fn solve_fitting(l: Layout, shares: &[Vec<f32>], room: Area, cfg: &TilingCfg, scale: f32, least: &[(i32, i32)]) -> Solved {
    let usable = at_scale(USABLE, scale);
    let cells: Vec<(i32, i32)> = least.iter().map(|m| (m.0.max(usable.0), m.1.max(usable.1))).collect();
    let mut n = least.len();
    while n > 0 {
        let tree = cuts(l, n, room);
        let gaps = Gaps::scaled(cfg, scale, n);
        let defaults = default_shares(l, &tree);
        let fitted: Vec<Vec<f32>> = tree.iter().enumerate().map(|(i, c)| fit_shares(shares.get(i).map(Vec::as_slice).unwrap_or(&[]), c.parts.len(), &defaults[i])).collect();
        if let Some(mut s) = solve(&tree, &fitted, room, gaps, if n == 1 { &least[..1] } else { &cells[..n] }) {
            s.left_out = least.len() - n;
            return s;
        }
        n -= 1;
    }
    Solved { places: vec![], left_out: least.len() }
}

fn at_scale((w, h): (i32, i32), scale: f32) -> (i32, i32) {
    let s = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
    ((w as f32 * s).round().max(1.0) as i32, (h as f32 * s).round().max(1.0) as i32)
}

/// Who has put a window where it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PutBy {
    /// The user, its program or Windows.
    #[default]
    Others,
    /// Bar, to a cell or back to its place. It can be larger than asked and reach onto another screen.
    Us,
    /// Bar has asked it to go somewhere and it has not left yet.
    Leaving,
}

/// What a window has made of the place it was asked to go to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// It has not got there yet. Where it is now says nothing about it.
    OnWay,
    There,
    /// It went there and cannot be that small.
    Grew,
    /// Somebody has put it elsewhere, or its program does not want the place.
    Elsewhere,
}

/// A place a window was asked to go to. Windows carries that out later, and answers nothing. What is seen of the window is
/// therefore only ever held against the place it was asked for, never against one that was worked out since.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    pub to: Area,
    /// Where it can still be on its way there: where it was, and the places it was asked to go to before and was not seen at.
    passing: Vec<Area>,
    pub landed: bool,
}
impl Ask {
    /// `from`: where it is now. `last`: what it was asked before.
    pub fn new(to: Area, from: Area, last: Option<Ask>) -> Ask {
        let mut passing = vec![from];
        if let Some(last) = last.filter(|l| !l.landed) {
            passing.extend(last.passing);
            passing.push(last.to);
        }
        passing.dedup();
        Ask { to, passing, landed: near(from, to, 1) }
    }
    /// It is still where it was before it was asked.
    pub fn leaving(&self, got: Area) -> bool {
        let distance = |a: Area, b: Area| i64::from((a.x - b.x).abs()) + i64::from((a.y - b.y).abs()) + i64::from((a.w - b.w).abs()) + i64::from((a.h - b.h).abs());
        !self.landed && !near(got, self.to, 8) && (self.passing.iter().any(|p| near(got, *p, 8)) || self.passing.iter().any(|p| distance(got, self.to) + 2 < distance(*p, self.to)))
    }
    /// `waited`: it has had the time to get there.
    pub fn answer(&self, got: Area, waited: bool) -> Answer {
        // The invisible frame of a window can add 16 to its size.
        const FRAME: i32 = 16;
        let to = self.to;
        if near(got, to, 8) {
            return Answer::There;
        }
        let over = |by: i32| got.w > to.w + by || got.h > to.h + by;
        let corner = |by: i32| (got.x - to.x).abs() <= by && (got.y - to.y).abs() <= by;
        let leaving = self.leaving(got);
        if corner(8) && over(FRAME) && waited || corner(2) && over(8) && waited {
            return Answer::Grew;
        }
        if leaving || !waited && !self.landed {
            return Answer::OnWay;
        }
        // Too small a place can also make it slide off the corner.
        if !self.landed && over(FRAME) && got.overlaps(to) {
            Answer::Grew
        } else {
            Answer::Elsewhere
        }
    }
}
fn near(a: Area, b: Area, by: i32) -> bool {
    (a.x - b.x).abs() <= by && (a.y - b.y).abs() <= by && (a.w - b.w).abs() <= by && (a.h - b.h).abs() <= by
}

/// Everything known about a window, gathered by `platform`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Facts {
    pub id: isize,
    pub app: String,
    pub desk: String,
    /// The one Windows names: where most of the window is right now.
    pub screen: String,
    pub at: Area,
    pub put_by: PutBy,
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
    Unsettled,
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
    /// Windows that never settled on a cell before the bounded wait expired.
    unsettled: HashSet<isize>,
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
    /// The screen whose layout owns a window, even while Windows is applying a different DPI's frame.
    pub fn owner_screen(&self, id: isize) -> Option<&str> {
        self.where_at.get(&id).map(|(screen, _)| screen.as_str())
    }
    pub fn set_floating(&mut self, id: isize, float: bool) {
        if float {
            self.unsettled.remove(&id);
            self.floating.insert(id);
            self.remove_from_groups(id);
            self.freed_map.insert(id, Why::Chosen);
        } else {
            self.floating.remove(&id);
            self.refuses.remove(&id);
            self.unsettled.remove(&id);
            if matches!(self.freed_map.get(&id), Some(Why::Chosen | Why::Refuses)) {
                self.freed_map.remove(&id);
            }
        }
    }
    pub fn mark_refuses(&mut self, id: isize) {
        self.unsettled.remove(&id);
        self.refuses.insert(id);
        self.remove_from_groups(id);
        self.freed_map.insert(id, Why::Refuses);
    }
    /// Leaves a slow, non-responsive window free without calling it a refusal or retrying it forever.
    pub fn mark_unsettled(&mut self, id: isize) {
        self.refuses.remove(&id);
        self.unsettled.insert(id);
        self.remove_from_groups(id);
        self.freed_map.insert(id, Why::Unsettled);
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

    /// The screen a window belongs to. A placement that is still Bar's must remain assigned to its target screen even when
    /// Windows applies another screen's DPI or minimum size before the target is observed.
    fn screen_of(&self, f: &Facts, screens: &[Screen]) -> String {
        if f.arranged {
            return f.screen.clone();
        }
        let own = self.where_at.get(&f.id).and_then(|(key, _)| screens.iter().find(|s| s.key == *key));
        let Some(own) = own.filter(|_| f.put_by != PutBy::Others) else { return f.screen.clone() };
        own.key.clone()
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
            self.unsettled.remove(&id);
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
            let f = &Facts { screen: self.screen_of(f, screens), ..f.clone() };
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
            if self.unsettled.contains(&f.id) {
                self.remove_from_groups(f.id);
                self.freed_map.insert(f.id, Why::Unsettled);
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
        at_scale(self.mins.get(&id).copied().unwrap_or_default(), scale)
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

    /// Replaces the cached rectangles a drop hit-tests. They have to be where the windows are now, in the same coordinates as the pointer.
    pub fn note_live(&mut self, seen_of: impl Fn(isize) -> Option<Area>) {
        let ids: Vec<isize> = self.rects.keys().copied().collect();
        for id in ids {
            if let Some(at) = seen_of(id) {
                self.rects.insert(id, at);
            }
        }
    }

    /// Handles dropping a dragged window at `(x, y)`.
    /// If `float` (Ctrl held), the window becomes floating.
    /// Dropped on another tiled window in the same or another screen: swaps them.
    /// Dropped on another tiled screen's empty area: moves to that screen.
    pub fn dropped(&mut self, id: isize, x: i32, y: i32, float: bool, screens: &[Screen], cfg: &TilingCfg) {
        if float {
            // A manual drop ends any monitor-reconnect move Bar remembered for this window.
            self.origin.remove(&id);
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
        let cur = self.mins.get(&id).copied().unwrap_or_default();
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
            put_by: PutBy::Others,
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
    /// A window as Windows treats it: it moves some time after it was asked to, has a minimum that goes by the scale of the
    /// screen most of it is on, and can therefore end up larger than its cell and reach onto the next screen.
    #[derive(Clone, Debug, PartialEq)]
    struct Sim {
        at: Area,
        home: Area,
        min: (i32, i32),
        ask: Option<Ask>,
        returning: bool,
        /// What Windows still has to carry out, and when.
        queue: Vec<(Area, u32)>,
    }
    fn most_on(a: Area, screens: &[Screen]) -> &Screen {
        let on = |s: &&Screen| {
            let (r, w) = (s.room, |a0: i32, a1: i32, b0: i32, b1: i32| (a1.min(b1) - a0.max(b0)).max(0) as i64);
            w(a.x, a.right(), r.x, r.right()) * w(a.y, a.bottom(), r.y, r.bottom())
        };
        screens.iter().max_by_key(on).unwrap()
    }
    impl Sim {
        fn ask(&mut self, to: Area, turn: u32, late: u32) {
            self.ask = Some(Ask::new(to, self.at, self.ask.take()));
            let after = self.queue.last().map_or(0, |q| q.1);
            self.queue.push((to, (turn + late).max(after)));
        }
        fn step(&mut self, turn: u32, screens: &[Screen]) {
            while self.queue.first().is_some_and(|q| q.1 <= turn) {
                let (to, _) = self.queue.remove(0);
                self.at = to;
                for _ in 0..2 {
                    let min = at_scale(self.min, most_on(self.at, screens).scale);
                    self.at = Area::new(to.x, to.y, to.w.max(min.0), to.h.max(min.1));
                }
            }
            if let Some(a) = &mut self.ask {
                a.landed |= a.answer(self.at, false) == Answer::There;
            }
            if self.returning && self.at == self.home && self.queue.is_empty() {
                (self.returning, self.ask) = (false, None);
            }
        }
        fn put_by(&self) -> PutBy {
            match &self.ask {
                None => PutBy::Others,
                Some(a) if a.leaving(self.at) => PutBy::Leaving,
                Some(_) => PutBy::Us,
            }
        }
    }
    /// `n` windows on `all[own]`, looked at again and again while they move. Their places once nothing changes any more.
    fn settle(all: &[Screen], own: usize, n: usize, min: (i32, i32), cfg: &TilingCfg) -> Vec<Sim> {
        let what = format!("{:?} n={n} min={min:?} {} of {all:?}", cfg.layout, all[own].key);
        let s = &all[own];
        let (w, h) = at_scale((720, 450), s.scale);
        let mut wins: Vec<Sim> = (0..n as i32)
            .map(|i| Area::new(s.room.x + 48 + 36 * (i % 6), s.room.y + 56 + 28 * (i % 6), w, h))
            .map(|home| Sim { at: home, home, min, ask: None, returning: false, queue: vec![] })
            .collect();
        let mut board = Board::new();
        let (mut calm, mut turn) = (0, 0u32);
        while calm < 4 {
            turn += 1;
            assert!(turn < 2000, "never at rest: {what}");
            let was = wins.clone();
            for (i, w) in wins.iter_mut().enumerate() {
                w.step(turn, all);
                let Some(a) = w.ask.as_ref().filter(|_| !w.returning) else { continue };
                if a.answer(w.at, w.queue.is_empty()) == Answer::Grew {
                    board.measured(i as isize + 1, a.to, w.at, most_on(w.at, all).scale);
                }
            }
            let fact = |(i, w): (usize, &Sim)| Facts { at: w.at, put_by: w.put_by(), small: w.at.w < 240 || w.at.h < 160, ..win(i as isize + 1, &most_on(w.at, all).key, "d1") };
            let facts: Vec<Facts> = wins.iter().enumerate().map(fact).collect();
            board.sync(&facts, |_| false, 0, all, cfg);
            for (id, to) in board.places(all, cfg) {
                assert_eq!(board.where_at[&id].0, s.key, "window {id} has changed its screen: {what}");
                let w = &mut wins[id as usize - 1];
                // Its place is taken down here the first time. It is never one it is only passing by.
                assert!(w.ask.is_some() || w.at == w.home, "window {id} has lost its place: {what}");
                if w.returning || w.ask.as_ref().is_none_or(|a| a.to != to) {
                    w.returning = false;
                    w.ask(to, turn, (id as u32 * 7 + turn) % 4);
                }
            }
            for id in board.crowded_out(all, Some("d1"), cfg) {
                let w = &mut wins[id as usize - 1];
                if w.ask.is_some() && !w.returning {
                    w.returning = true;
                    w.ask(w.home, turn, (id as u32 * 5 + turn) % 4);
                }
            }
            calm = if wins == was { calm + 1 } else { 0 };
        }
        // No window was taken for larger than it is.
        for (id, m) in &board.mins {
            assert!(m.0 <= min.0 * 3 / 2 && m.1 <= 240, "window {id} passes for one that needs {m:?}: {what}");
        }
        wins
    }
    /// Two screens with different scales, next to each other on each side.
    #[test]
    fn windows_stay_on_their_screen_in_cells_of_use() {
        let sides: [fn(Area) -> Area; 3] = [|m| Area::new(m.w, 360, 0, 0), |_| Area::new(0, 360, 0, 0), |m| Area::new(0, m.h + 73, 0, 0)];
        for (main, other) in [((2560, 1367, 1.25), (1920, 1022, 1.0)), ((1920, 1032, 1.0), (2880, 1700, 1.5))] {
            for (k, side) in sides.iter().enumerate() {
                let corner = side(Area::new(0, 0, main.0, main.1));
                let x = if k == 1 { -other.0 } else { corner.x };
                let all = [scr("main", main.0, main.1, 0, 0, main.2), scr("other", other.0, other.1, x, corner.y, other.2)];
                for layout in Layout::ALL {
                    let cfg = TilingCfg { gap: 8, edge_gap: 8, ..cfg_on(layout) };
                    for (own, n, min) in (0..2).flat_map(|own| [2usize, 3, 6, 8, 11, 12, 64].into_iter().flat_map(move |n| [(466, 60), (700, 60)].map(|min| (own, n, min)))) {
                        let what = format!("{layout:?} n={n} {} of {all:?}", all[own].key);
                        let least = at_scale((240, 160), all[own].scale);
                        let mut wins = settle(&all, own, n, min, &cfg);
                        let cells: Vec<Area> = wins.iter().filter(|w| w.ask.is_some()).map(|w| w.at).collect();
                        assert!(!cells.is_empty() && (n < 64 || cells.len() < n), "{what}: {cells:?}");
                        for (i, a) in cells.iter().enumerate() {
                            let r = all[own].room;
                            assert!(a.w >= least.0 && a.h >= least.1, "a band {a:?}: {what}");
                            assert!(a.x >= r.x && a.y >= r.y && a.right() <= r.right() && a.bottom() <= r.bottom(), "{a:?} leaves the screen: {what}");
                            assert!(cells[i + 1..].iter().all(|b| !a.overlaps(*b)), "on top of each other: {what}: {cells:?}");
                        }
                        // The others are back already, and these are once it stops.
                        for w in &mut wins {
                            if w.ask.is_some() {
                                w.ask(w.home, 0, 0);
                                w.step(0, &all);
                            }
                            assert_eq!(w.at, w.home, "{what}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_window_answers_to_the_place_it_was_asked_for() {
        let (home, cell, next) = (Area::new(86, 66, 1008, 675), Area::new(700, 317, 300, 1040), Area::new(348, 689, 624, 668));
        let first = Ask::new(cell, home, None);
        assert_eq!(first.answer(home, true), Answer::OnWay);
        let slow = Area::new(300, 170, 760, 500);
        assert!(first.leaving(slow), "movement towards a cell is not a refusal");
        assert_eq!(first.answer(slow, true), Answer::OnWay);
        assert_eq!(first.answer(Area::new(700, 317, 624, 1040), false), Answer::OnWay);
        assert_eq!(first.answer(Area::new(700, 317, 624, 1040), true), Answer::Grew);
        // Asked again before it was seen there. Neither its old place nor the cell in between is its minimum.
        let second = Ask::new(next, home, Some(first.clone()));
        assert_eq!(second.answer(home, true), Answer::OnWay);
        assert_eq!(second.answer(cell, true), Answer::OnWay);
        assert_eq!(second.answer(next, false), Answer::There);
        // The same corner: it only counts once it has had the time to leave.
        let lower = Ask::new(Area::new(10, 10, 328, 1347), Area::new(10, 10, 680, 1347), None);
        assert_eq!(lower.answer(Area::new(10, 10, 680, 1347), false), Answer::OnWay);
        assert_eq!(lower.answer(Area::new(10, 10, 624, 1347), false), Answer::OnWay);
        assert_eq!(lower.answer(Area::new(10, 10, 624, 1347), true), Answer::Grew);
        assert_eq!(lower.answer(Area::new(10, 10, 680, 1347), true), Answer::Grew);
        // Only a little too large, and the invisible frame, which is no minimum.
        assert_eq!(Ask::new(Area::new(1940, 947, 610, 200), home, None).answer(Area::new(1940, 947, 624, 200), true), Answer::Grew);
        assert_ne!(Ask::new(Area::new(10, 10, 1265, 1347), home, None).answer(Area::new(2, 10, 1281, 1355), true), Answer::Grew);
        // Somebody has moved it since.
        let there = Ask { landed: true, ..first };
        assert_eq!(there.answer(Area::new(1500, 20, 900, 200), true), Answer::Elsewhere);
        assert_eq!(there.answer(home, true), Answer::Elsewhere);
    }

    #[test]
    fn only_somebody_else_takes_a_window_to_another_screen() {
        let all = [scr("left", 2560, 1367, 0, 0, 1.25), scr("right", 1920, 1022, 2560, 360, 1.0)];
        let cfg = cfg_on(Layout::Spiral);
        let spill = Area::new(2399, 1257, 466, 101);
        let on = |put_by, at| {
            let mut board = Board::new();
            board.sync(&[win(1, "left", "d1")], |_| false, 1, &all, &cfg);
            board.sync(&[Facts { at, put_by, ..win(1, "right", "d1") }], |_| false, 1, &all, &cfg);
            board.where_at[&1].0.clone()
        };
        assert_eq!(on(PutBy::Us, spill), "left");
        assert_eq!(on(PutBy::Others, spill), "right");
        // Win+Shift+arrow: nothing of it is on its own screen any more.
        assert_eq!(on(PutBy::Others, Area::new(2700, 500, 900, 560)), "right");
        // It has been sent back to the left one, and is still on the right one.
        assert_eq!(on(PutBy::Leaving, Area::new(2700, 500, 900, 560)), "left");
    }

    #[test]
    fn a_bar_placement_that_spills_across_dpi_screens_keeps_its_owner() {
        const SEED: u64 = 0xD15C_A11E;
        let screens = [scr("main", 2560, 1367, 0, 0, 1.25), scr("right", 1920, 1022, 2560, 360, 1.0)];
        let cfg = TilingCfg { gap: 8, edge_gap: 8, ..cfg_on(Layout::Spiral) };
        let homes: Vec<_> = (1..=12).map(|id| win(id, "main", "d1")).collect();
        let mut board = Board::new();
        board.sync(&homes, |_| false, 1, &screens, &cfg);

        // Windows finishes queued placements in a repeatable, scrambled order. One minimum/DPI response
        // lands across the whole neighboring monitor before the target cell has been observed.
        let mut seed = SEED;
        let mut events: Vec<_> = board
            .places(&screens, &cfg)
            .into_iter()
            .map(|(id, to)| {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                (seed % 120, id, to)
            })
            .collect();
        events.sort_by_key(|(due, _, _)| *due);
        let spill = screens[1].room;
        let mut facts = homes;
        for (_, id, to) in events {
            let f = &mut facts[(id - 1) as usize];
            *f = if id == 3 { Facts { screen: "right".into(), at: spill, put_by: PutBy::Us, ..f.clone() } } else { Facts { screen: "main".into(), at: to, put_by: PutBy::Us, ..f.clone() } };
            board.sync(&facts, |_| false, 1, &screens, &cfg);
            assert_eq!(board.where_at[&id].0, "main", "seed={SEED:#x}, id={id}, target={to:?}");
            assert_eq!(board.where_at.get(&id).map(|(key, _)| key.as_str()), Some("main"), "seed={SEED:#x}, id={id}");
            assert_eq!(board.mins.get(&id), None, "a spill is not a stable minimum; seed={SEED:#x}");
        }

        // On return, including during a cross-DPI transition, the first saved screen remains the owner.
        let returning = Facts { screen: "right".into(), at: spill, put_by: PutBy::Leaving, ..facts[11].clone() };
        facts[11] = returning;
        board.sync(&facts, |_| false, 1, &screens, &cfg);
        assert_eq!(board.where_at[&12].0, "main", "seed={SEED:#x}");

        facts[2] = Facts { screen: "right".into(), at: spill, put_by: PutBy::Others, ..facts[2].clone() };
        board.sync(&facts, |_| false, 1, &screens, &cfg);
        assert_eq!(board.where_at[&3].0, "right", "a real user move must still change screens; seed={SEED:#x}");
    }

    #[test]
    fn randomized_dpi_arrivals_never_reassign_bar_windows_to_a_neighbor() {
        const SEED: u64 = 0xD15C_A11E;
        const COUNTS: &[usize] = &[2, 3, 6, 8, 11, 12, 64];
        let pairs = [
            (scr("owner125", 2560, 1440, 0, 0, 1.25), scr("right100", 1920, 1080, 2560, 36, 1.0)),
            (scr("owner125", 2560, 1440, 0, 0, 1.25), scr("left150", 1920, 1080, -1920, 28, 1.5)),
            (scr("owner125", 2560, 1440, 0, 0, 1.25), scr("below100", 2560, 1440, 14, 1080, 1.0)),
            (scr("owner100", 1920, 1080, 0, 0, 1.0), scr("right150", 1920, 1080, 1920, 36, 1.5)),
            (scr("owner100", 1920, 1080, 0, 0, 1.0), scr("left125", 2560, 1440, -2560, 28, 1.25)),
            (scr("owner100", 1920, 1080, 0, 0, 1.0), scr("below150", 1920, 1080, 14, 1080, 1.5)),
        ];
        for layout in Layout::ALL {
            for count in COUNTS {
                for (owner, neighbor) in &pairs {
                    let screens = [owner.clone(), neighbor.clone()];
                    let cfg = TilingCfg { layout, gap: 8, edge_gap: 8, ..cfg_on(layout) };
                    let homes: Vec<_> = (1..=*count).map(|id| win(id as isize, &owner.key, "desk")).collect();
                    let mut board = Board::new();
                    board.sync(&homes, |_| false, 1, &screens, &cfg);
                    let mut seed = SEED ^ (*count as u64) ^ owner.scale.to_bits() as u64;
                    let mut events: Vec<_> = board
                        .places(&screens, &cfg)
                        .into_iter()
                        .map(|(id, to)| {
                            seed ^= seed << 13;
                            seed ^= seed >> 7;
                            seed ^= seed << 17;
                            (seed % 120, id, to)
                        })
                        .collect();
                    let spilled = events.first().map(|(_, id, _)| *id);
                    events.sort_by_key(|(due, _, _)| *due);
                    let mut facts = homes;
                    for (_, id, to) in events {
                        let f = &mut facts[(id - 1) as usize];
                        *f = if Some(id) == spilled {
                            Facts { screen: neighbor.key.clone(), at: neighbor.room, put_by: PutBy::Us, ..f.clone() }
                        } else {
                            Facts { screen: owner.key.clone(), at: to, put_by: PutBy::Us, ..f.clone() }
                        };
                        board.sync(&facts, |_| false, 1, &screens, &cfg);
                        for fact in &facts {
                            assert_eq!(
                                board.where_at.get(&fact.id).map(|(key, _)| key.as_str()),
                                Some(owner.key.as_str()),
                                "seed={SEED:#x}, layout={layout:?}, n={count}, owner={}, neighbor={}, id={id}, target={to:?}",
                                owner.key,
                                neighbor.key
                            );
                        }
                        if Some(id) == spilled {
                            assert_eq!(board.mins.get(&id), None, "a DPI spill is not a minimum; seed={SEED:#x}, id={id}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_cell_too_low_to_use_leaves_the_last_window_out_until_there_is_room() {
        let cfg = TilingCfg { gap: 0, edge_gap: 0, new_at: NewAt::End, ..cfg_on(Layout::Columns) };
        let ws = [win(1, "m", "d1"), win(2, "m", "d1"), win(3, "m", "d1")];
        let mut board = Board::new();
        let s = [scr("m", 800, 600, 0, 0, 1.25)];
        board.sync(&ws, |_| false, 1, &s, &cfg);
        assert_eq!(board.places(&s, &cfg).len(), 2);
        assert_eq!(board.freed(), [(3, Why::NoRoom)]);
        board.sync(&ws[1..], |id| id == 1, 1, &s, &cfg);
        assert_eq!(board.places(&s, &cfg).iter().map(|p| p.0).collect::<Vec<_>>(), [2, 3]);
        assert!(board.freed().is_empty());
        // Not even one cell of use: the first has the screen to itself.
        for layout in Layout::ALL {
            for (w, h) in [(450, 250), (200, 120)] {
                let (tiny, cfg, mut board) = ([scr("m", w, h, 0, 0, 1.25)], TilingCfg { layout, ..cfg.clone() }, Board::new());
                board.sync(&ws, |_| false, 1, &tiny, &cfg);
                assert_eq!(board.places(&tiny, &cfg), [(1, Area::new(0, 0, w, h))], "{layout:?}");
            }
        }
    }

    #[test]
    fn all_layouts_leave_out_cells_below_the_usable_floor_up_to_64_windows() {
        const COUNTS: &[usize] = &[2, 3, 6, 8, 11, 12, 64];
        let screens = [
            scr("main", 2560, 1440, 0, 0, 1.25),
            scr("right", 1920, 1080, 2560, 36, 1.0),
            scr("left", 1920, 1080, -1920, 28, 1.5),
            scr("below", 2560, 1440, 14, 1080, 1.0),
            scr("crowded", 1600, 900, 0, 0, 1.25),
        ];
        for layout in Layout::ALL {
            for count in COUNTS {
                for screen in &screens {
                    let cfg = TilingCfg { layout, gap: 8, edge_gap: 8, ..cfg_on(layout) };
                    let facts: Vec<_> = (1..=*count).map(|id| win(id as isize, &screen.key, "desk")).collect();
                    let mut board = Board::new();
                    board.sync(&facts, |_| false, 1, std::slice::from_ref(screen), &cfg);
                    let places = board.places(std::slice::from_ref(screen), &cfg);
                    let floor = at_scale(USABLE, screen.scale);
                    assert!(!places.is_empty(), "{layout:?} n={count} screen={}", screen.key);
                    for (i, (id, rect)) in places.iter().enumerate() {
                        assert!(rect.w >= floor.0 && rect.h >= floor.1, "{layout:?} n={count} screen={} window={id} rect={rect:?} floor={floor:?}", screen.key);
                        assert!(
                            rect.x >= screen.room.x && rect.y >= screen.room.y && rect.right() <= screen.room.right() && rect.bottom() <= screen.room.bottom(),
                            "{layout:?} n={count} screen={} window={id} rect={rect:?}",
                            screen.key
                        );
                        for (other, b) in &places[i + 1..] {
                            assert!(!rect.overlaps(*b), "{layout:?} n={count} screen={} overlap {id}:{rect:?} {other}:{b:?}", screen.key);
                        }
                    }
                    if *count == 64 && screen.key == "crowded" {
                        assert!(places.len() < *count, "{layout:?} n={count} screen={} must leave out windows when cells are too small", screen.key);
                    }
                }
            }
        }
    }

    #[test]
    fn a_window_that_never_settles_is_free_until_it_is_reenabled() {
        let s = scr("m", 1200, 800, 0, 0, 1.0);
        let cfg = cfg_on(Layout::Columns);
        let ws = [win(1, "m", "d1"), win(2, "m", "d1")];
        let mut board = Board::new();
        board.sync(&ws, |_| false, 1, std::slice::from_ref(&s), &cfg);
        board.mark_unsettled(2);
        board.sync(&ws, |_| false, 1, std::slice::from_ref(&s), &cfg);
        assert_eq!(board.freed(), [(2, Why::Unsettled)]);
        assert_eq!(board.places(std::slice::from_ref(&s), &cfg).iter().map(|(id, _)| *id).collect::<Vec<_>>(), [1]);
        board.set_floating(2, false);
        board.sync(&ws, |_| false, 1, std::slice::from_ref(&s), &cfg);
        assert_eq!(board.places(std::slice::from_ref(&s), &cfg).iter().map(|(id, _)| *id).collect::<Vec<_>>(), [1, 2]);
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
    fn ctrl_drop_stays_floating_and_clears_a_disconnected_screen_origin() {
        let left = scr("left", 1000, 600, 0, 0, 1.0);
        let right = scr("right", 1000, 600, 1000, 0, 1.0);
        let cfg = TilingCfg { gap: 0, edge_gap: 0, ..cfg_on(Layout::Columns) };
        let mut board = Board::new();
        board.sync(&[win(1, "right", "d1")], |_| false, 1, &[left.clone(), right], &cfg);
        // The right display is unplugged and Windows reports its window on the left.
        board.sync(&[win(1, "left", "d1")], |_| false, 1, std::slice::from_ref(&left), &cfg);
        assert_eq!(board.origin.get(&1).map(String::as_str), Some("right"));

        board.dropped(1, 200, 200, true, std::slice::from_ref(&left), &cfg);
        let floating = Facts { at: Area::new(200, 200, 600, 400), ..win(1, "left", "d1") };
        board.sync(std::slice::from_ref(&floating), |_| false, 1, std::slice::from_ref(&left), &cfg);
        assert!(board.is_floating(1));
        assert!(!board.places(std::slice::from_ref(&left), &cfg).iter().any(|(id, _)| *id == 1));
        assert!(!board.origin.contains_key(&1), "a manual drop must cancel monitor-return memory");

        // Repeated snapshots must not reinsert the window or change its user-selected location.
        board.sync(&[floating], |_| false, 1, std::slice::from_ref(&left), &cfg);
        assert!(board.is_floating(1));
        assert!(!board.places(std::slice::from_ref(&left), &cfg).iter().any(|(id, _)| *id == 1));
    }

    #[test]
    fn a_drag_onto_another_window_left_of_zero_swaps_them() {
        let s = scr("left", 1920, 1080, -1920, 0, 1.0);
        let cfg = TilingCfg { gap: 0, edge_gap: 0, ..cfg_on(Layout::Columns) };
        let mut board = Board::new();
        let mut ws = [win(1, "left", "d1"), win(2, "left", "d1")];
        board.sync(&ws, |_| false, 1, std::slice::from_ref(&s), &cfg);
        let places = board.places(std::slice::from_ref(&s), &cfg);
        for w in &mut ws {
            w.at = places.iter().find(|p| p.0 == w.id).unwrap().1;
            w.put_by = PutBy::Us;
        }
        board.sync(&ws, |_| false, 1, std::slice::from_ref(&s), &cfg);
        let onto = ws[1].at;
        let (x, y) = (onto.x + onto.w / 2, onto.y + onto.h / 2);
        assert!(x < 0, "the drop is on the screen that starts left of zero: {onto:?}");
        board.dropped(ws[0].id, x, y, false, std::slice::from_ref(&s), &cfg);
        assert_eq!(board.places(std::slice::from_ref(&s), &cfg).iter().map(|p| p.0).collect::<Vec<_>>(), vec![2, 1]);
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
