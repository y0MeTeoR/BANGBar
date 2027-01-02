//! Alt+Tab: live pictures of every window, numbered, filtered by typing.
use crate::state::*;
use crate::ui::*;
use bar_core::config::{SwitcherSize, SwitcherStyle};
use bar_core::i18n::tr;
use bar_core::{rect, Rect};

const PAD: f32 = 16.0;
const HEAD: f32 = 32.0;
const LIST_ROW: f32 = 44.0;
const STRIP_TILE: f32 = 96.0;
/// A folded window of the accordion with the gap next to it.
const FOLD: f32 = 62.0;
const GAP: f32 = 6.0;
/// An icon below the map, for a window that is nowhere on the screen.
const CHIP: f32 = 48.0;
const FOOT: f32 = 30.0;

/// How wide the unfolded window of the accordion is, and how many windows are there at once.
fn accordion(n: usize, ctx: Ctx, size: SwitcherSize) -> (f32, usize) {
    let room = ctx.w * 0.86 - 2.0 * PAD;
    let main = match size {
        SwitcherSize::Small => 420.0,
        SwitcherSize::Normal => 560.0,
        SwitcherSize::Large => 720.0_f32,
    };
    let main = main.min((ctx.h * 0.74 - 2.0 * PAD - HEAD - 40.0) * 1.6).min(room).max(200.0);
    (main, n.min(1 + ((room - main) / FOLD).max(0.0) as usize))
}
/// The first of those at once. They change by the page: would they move along with the choice, another window would come
/// under the pointer each time.
fn first_shown(selected: usize, n: usize, shown: usize) -> usize {
    (selected / shown.max(1) * shown).min(n.saturating_sub(shown))
}

/// The screens on the map, one next to the other as on the desk: where they begin and what one of their pixels is there.
struct Map {
    from: (f32, f32),
    size: (f32, f32),
    k: f32,
}
impl Map {
    fn used(st: &State, m: &Rect) -> bool {
        st.switch.iter().filter_map(|h| st.places.get(h)).any(|p| m.contains(p.cx(), p.cy()))
    }
    fn new(st: &State, ctx: Ctx) -> Map {
        // A screen without any window on it says nothing.
        let screens: Vec<Rect> = Some(st.map.iter().filter(|m| Self::used(st, m)).copied().collect::<Vec<_>>()).filter(|m| !m.is_empty()).unwrap_or(vec![rect(0.0, 0.0, ctx.w, ctx.h)]);
        let least = |f: fn(&Rect) -> f32| screens.iter().map(f).fold(f32::MAX, f32::min);
        let most = |f: fn(&Rect) -> f32| screens.iter().map(f).fold(f32::MIN, f32::max);
        let from = (least(|r| r.x), least(|r| r.y));
        let all = ((most(|r| r.right()) - from.0).max(1.0), (most(|r| r.bottom()) - from.1).max(1.0));
        let wide: f32 = match st.cfg.switcher.size {
            SwitcherSize::Small => 620.0,
            SwitcherSize::Normal => 860.0,
            SwitcherSize::Large => 1120.0,
        };
        // Two screens side by side get more room, and one that stands upright no more height than there is.
        let wide = (wide * if all.0 > all.1 * 2.4 { 1.4 } else { 1.0 }).min(ctx.w * 0.86 - 2.0 * PAD);
        let k = (wide / all.0).min((ctx.h * 0.74 - 2.0 * PAD - FOOT - CHIP * 2.0 - 40.0).max(120.0) / all.1);
        Map { from, size: (all.0 * k, all.1 * k), k }
    }
    fn place(&self, r: Rect, a: Rect) -> Rect {
        let at = rect(a.x + (r.x - self.from.0) * self.k, a.y + (r.y - self.from.1) * self.k, r.w * self.k, r.h * self.k);
        // A maximized window hangs over the edges of its screen a little.
        let (x, y) = (at.x.clamp(a.x, a.right() - 8.0), at.y.clamp(a.y, a.bottom() - 8.0));
        rect(x, y, (at.right().min(a.right()) - x).max(8.0), (at.bottom().min(a.bottom()) - y).max(8.0))
    }
    /// How wide the glass is, how many icons are in a row below the map, and how many rows of them there are.
    fn chips(&self, st: &State) -> (f32, usize, usize) {
        let wide = self.size.0.max(360.0);
        let cols = (wide / CHIP).floor().max(1.0) as usize;
        (wide, cols, stack(st).1.len().div_ceil(cols).min(2))
    }
}
/// Which windows lie on the map, from the lowest to the highest, and which are icons below it: those that are nowhere, and
/// those right behind another one of the same size. A small one is above a large one, or nobody could point at it.
fn stack(st: &State) -> (Vec<usize>, Vec<usize>) {
    let at = |i: usize| st.places.get(&st.switch[i]).copied();
    let same = |a: Rect, b: Rect| [a.x - b.x, a.y - b.y, a.w - b.w, a.h - b.h].iter().all(|d| d.abs() < 40.0);
    let hidden = |i: usize| at(i).is_none_or(|r| (0..i).filter_map(at).any(|o| same(o, r)));
    let (below, mut there): (Vec<usize>, Vec<usize>) = (0..st.switch.len()).partition(|i| hidden(*i));
    there.sort_by(|a, b| {
        let area = |i: usize| at(i).map_or(0.0, |r| r.w * r.h);
        area(*b).total_cmp(&area(*a)).then(b.cmp(a))
    });
    (there, below)
}

fn tile_cap(size: SwitcherSize) -> f32 {
    match size {
        SwitcherSize::Small => 240.0,
        SwitcherSize::Normal => 330.0,
        SwitcherSize::Large => 430.0,
    }
}

/// Columns and tile size for `n` windows on this screen.
#[cfg(test)]
fn grid(n: usize, ctx: Ctx) -> (usize, f32, f32) {
    grid_sized(n, ctx, SwitcherSize::Normal)
}

fn grid_sized(n: usize, ctx: Ctx, sz: SwitcherSize) -> (usize, f32, f32) {
    let n = n.max(1);
    let cap = tile_cap(sz);
    let room = (ctx.w * 0.86 - 2.0 * PAD, ctx.h * 0.74 - 2.0 * PAD);
    let tile = |cols: usize| (room.0 / cols as f32).min(cap).min((room.1 / n.div_ceil(cols) as f32 - HEAD) * 1.6);
    // Allow a small reduction in tile width to avoid an unnecessarily tall grid.
    // E.g. nine windows on a 1920x1080 screen fit 5+4 almost as large as 3+3+3.
    let most = (1..=n.min(9)).map(tile).fold(0.0, f32::max);
    let shape = |cols: usize| {
        let rows = n.div_ceil(cols);
        let w = tile(cols);
        let wide = cols as f32 * w / (rows as f32 * (w / 1.6 + HEAD));
        let empty = (cols * rows - n) as f32 / cols as f32;
        (wide / 2.6).ln().abs() + 0.75 * empty
    };
    let cols = (1..=n.min(9)).filter(|c| tile(*c) >= most * 0.95).min_by(|a, b| shape(*a).total_cmp(&shape(*b))).unwrap_or(1);
    let w = tile(cols);
    (cols, w, w / 1.6 + HEAD)
}

/// The carousel's cards, previous then next then the chosen one, already inset as drawn.
/// The chosen card is the large one; the others are smaller and centred on the row, so their tops sit lower.
fn carousel_cards(a: Rect, n: usize, sel: usize) -> Vec<(usize, Rect)> {
    let n = n.max(1);
    let sel = sel.min(n - 1);
    let main_w = (a.w * 0.52).clamp(280.0, 560.0);
    let main_h = (a.h - 32.0).max(160.0);
    let side_w = ((a.w - main_w - 20.0) * 0.5).max(120.0);
    let side_h = main_h * 0.74;
    let mut order = Vec::new();
    if n > 1 {
        let prev = (sel + n - 1) % n;
        order.push((prev, rect(a.x, a.cy() - side_h * 0.5 - 10.0, side_w, side_h)));
        if n > 2 {
            let next = (sel + 1) % n;
            order.push((next, rect(a.right() - side_w, a.cy() - side_h * 0.5 - 10.0, side_w, side_h)));
        }
    }
    order.push((sel, rect(a.cx() - main_w * 0.5, a.y, main_w, main_h)));
    order.into_iter().map(|(i, r)| (i, r.inset(3.0, 3.0))).collect()
}

/// Column and row of the `i`th of `n` windows. A last row that is not full stands in the middle.
fn cell(i: usize, n: usize, cols: usize) -> (f32, f32) {
    let row = i / cols;
    let free = cols - (n - row * cols).min(cols);
    ((i % cols) as f32 + free as f32 / 2.0, row as f32)
}

pub fn size(st: &State, ctx: Ctx) -> (f32, f32) {
    let n = st.switch.len();
    let filter = if st.draft(Field::Filter).is_empty() { 0.0 } else { 40.0 };
    if n == 0 {
        return (380.0, 130.0 + filter);
    }
    match st.cfg.switcher.style {
        SwitcherStyle::List => {
            let w: f32 = match st.cfg.switcher.size {
                SwitcherSize::Small => 440.0,
                SwitcherSize::Normal => 540.0,
                SwitcherSize::Large => 660.0,
            };
            let max_h = (ctx.h * 0.74).max(200.0);
            (w.min(ctx.w * 0.86), (n as f32 * LIST_ROW + 2.0 * PAD + filter).min(max_h))
        }
        SwitcherStyle::Strip => {
            let tile = match st.cfg.switcher.size {
                SwitcherSize::Small => 82.0,
                SwitcherSize::Normal => STRIP_TILE,
                SwitcherSize::Large => 116.0,
            };
            let cols = ((ctx.w * 0.86 - 2.0 * PAD) / tile).floor().max(1.0) as usize;
            let cols = cols.min(n);
            let rows = n.div_ceil(cols);
            ((cols as f32 * tile + 2.0 * PAD).max(260.0), (rows as f32 * tile + 2.0 * PAD + filter).min(ctx.h * 0.74))
        }
        SwitcherStyle::Carousel => {
            let main_w = match st.cfg.switcher.size {
                SwitcherSize::Small => 360.0,
                SwitcherSize::Normal => 460.0,
                SwitcherSize::Large => 580.0,
            };
            let side_w = main_w * 0.52;
            let total_w = (main_w + if n > 1 { side_w * 2.0 + 24.0 } else { 0.0 } + 2.0 * PAD).min(ctx.w * 0.90);
            let total_h = (main_w / 1.55 + HEAD + 38.0 + 2.0 * PAD + filter).min(ctx.h * 0.78);
            (total_w.max(380.0), total_h)
        }
        SwitcherStyle::Spotlight => {
            let total_w: f32 = match st.cfg.switcher.size {
                SwitcherSize::Small => 700.0,
                SwitcherSize::Normal => 860.0,
                SwitcherSize::Large => 1040.0,
            };
            let total_h = ((n.clamp(5, 10) as f32 * LIST_ROW) + 2.0 * PAD + filter).clamp(320.0, ctx.h * 0.76);
            (total_w.min(ctx.w * 0.88), total_h)
        }
        SwitcherStyle::Cards => {
            let card_w = match st.cfg.switcher.size {
                SwitcherSize::Small => 290.0,
                SwitcherSize::Normal => 360.0,
                SwitcherSize::Large => 440.0,
            };
            let cols = ((ctx.w * 0.88 - 2.0 * PAD) / card_w).floor().clamp(1.0, 4.0) as usize;
            let cols = cols.min(n);
            let card_h = card_w / 1.55 + HEAD + 18.0;
            let rows = n.div_ceil(cols);
            ((cols as f32 * card_w + 2.0 * PAD).max(340.0), (rows as f32 * card_h + 2.0 * PAD + filter).min(ctx.h * 0.80))
        }
        SwitcherStyle::Accordion => {
            let (main, shown) = accordion(n, ctx, st.cfg.switcher.size);
            (main + (shown - 1) as f32 * FOLD + 2.0 * PAD, main / 1.6 + HEAD + 2.0 * PAD + filter)
        }
        SwitcherStyle::Map => {
            let map = Map::new(st, ctx);
            let (wide, _, rows) = map.chips(st);
            (wide + 2.0 * PAD, map.size.1 + FOOT + rows as f32 * CHIP + 2.0 * PAD + filter)
        }
        SwitcherStyle::Grid => {
            let (cols, w, h) = grid_sized(n, ctx, st.cfg.switcher.size);
            ((cols as f32 * w + 2.0 * PAD).max(260.0), n.div_ceil(cols) as f32 * h + 2.0 * PAD + filter)
        }
    }
}

pub fn draw(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area().inset(PAD, PAD);
    if !st.draft(Field::Filter).is_empty() {
        let mut f = a.cut_top(34.0);
        a.cut_top(6.0);
        ui.p.icon(g::SEARCH, f.cut_left(28.0), 14.0, c.dim);
        ui.edit(f, Field::Filter, "", 14.0);
    }
    if st.switch.is_empty() {
        return ui.empty(a, g::WINDOW, tr("No windows"), if st.draft(Field::Filter).is_empty() { "" } else { tr("Nothing matches") });
    }
    let show_num = st.cfg.switcher.show_numbers;
    let mut close = None;
    match st.cfg.switcher.style {
        SwitcherStyle::List => {
            for (i, hwnd) in st.switch.iter().enumerate() {
                let Some(win) = st.wins.iter().find(|x| x.hwnd == *hwnd) else { continue };
                let id = st.owner.get(hwnd).cloned().unwrap_or_default();
                let r = a.cut_top(LIST_ROW).inset(0.0, 2.0);
                if r.y > ui.p.area().bottom() {
                    break;
                }
                let on = i == st.selected;
                if on {
                    ui.out.ring = Some((r, 12.0));
                }
                let s = ui.spot(r, &win.title, 12.0, Act::Window(*hwnd));
                s.role = Role::Radio(on);
                s.glow = st.cfg.switcher.by_click.then_some(12.0);
                let mut q = r.inset(10.0, 0.0);
                ui.picture(&IconRef::App(id.clone()), q.cut_left(24.0).center(22.0, 22.0));
                q.cut_left(10.0);
                if st.pointed == Some(*hwnd) {
                    close = Some((q.cut_right(26.0).center(24.0, 24.0), format!("{} {}", tr("Close"), win.title), *hwnd));
                } else if show_num && i < 9 {
                    ui.center(&(i + 1).to_string(), q.cut_right(20.0), 11.5, 600, c.faint);
                }
                let app = st.app_name(&id);
                if !app.is_empty() && !win.title.eq_ignore_ascii_case(&app) {
                    let aw = ui.p.measure(&app, 11.5, 400).min(130.0) + 10.0;
                    ui.right(&app, q.cut_right(aw), 11.5, 400, c.faint);
                }
                ui.text(&win.title, q, 13.0, if on { 600 } else { 400 }, if on { c.text } else { c.dim });
            }
        }
        SwitcherStyle::Strip => {
            let tile = match st.cfg.switcher.size {
                SwitcherSize::Small => 82.0,
                SwitcherSize::Normal => STRIP_TILE,
                SwitcherSize::Large => 116.0,
            };
            let cols = ((a.w / tile).floor().max(1.0) as usize).min(st.switch.len());
            let left = a.cx() - cols as f32 * tile / 2.0;
            for (i, hwnd) in st.switch.iter().enumerate() {
                let Some(win) = st.wins.iter().find(|x| x.hwnd == *hwnd) else { continue };
                let id = st.owner.get(hwnd).cloned().unwrap_or_default();
                let (x, y) = cell(i, st.switch.len(), cols);
                let r = rect(left + x * tile, a.y + y * tile, tile, tile).inset(4.0, 4.0);
                let on = i == st.selected;
                if on {
                    ui.out.ring = Some((r, 16.0));
                }
                let s = ui.spot(r, &win.title, 16.0, Act::Window(*hwnd));
                s.role = Role::Radio(on);
                s.glow = st.cfg.switcher.by_click.then_some(16.0);
                ui.picture(&IconRef::App(id), rect(r.x, r.y + 8.0, r.w, r.h - 32.0).center(42.0, 42.0));
                ui.center(&win.title, rect(r.x + 6.0, r.bottom() - 24.0, r.w - 12.0, 18.0), 11.0, if on { 600 } else { 400 }, if on { c.text } else { c.dim });
                if st.pointed == Some(*hwnd) {
                    close = Some((rect(r.right() - 24.0, r.y + 4.0, 20.0, 20.0), format!("{} {}", tr("Close"), win.title), *hwnd));
                } else if show_num && i < 9 {
                    ui.center(&(i + 1).to_string(), rect(r.right() - 20.0, r.y + 4.0, 16.0, 16.0), 10.5, 600, c.faint);
                }
            }
        }
        SwitcherStyle::Carousel => {
            let n = st.switch.len();
            let sel = st.selected.min(n - 1);
            for (idx, r) in carousel_cards(a, n, sel) {
                let on = idx == sel;
                let hwnd = st.switch[idx];
                let Some(win) = st.wins.iter().find(|x| x.hwnd == hwnd) else { continue };
                let id = st.owner.get(&hwnd).cloned().unwrap_or_default();
                if on {
                    ui.out.ring = Some((r, 18.0));
                }
                let s = ui.spot(r, &win.title, 18.0, Act::Window(hwnd));
                s.role = Role::Radio(on);
                // Side cards shift under the pointer when selected, so hover highlights instead of rotating.
                s.glow = (st.cfg.switcher.by_click || !on).then_some(18.0);
                let mut t = rect(r.x + 12.0, r.y + 6.0, r.w - 18.0, 24.0);
                ui.picture(&IconRef::App(id.clone()), t.cut_left(20.0).center(18.0, 18.0));
                t.cut_left(8.0);
                if st.pointed == Some(hwnd) {
                    close = Some((t.cut_right(24.0).center(24.0, 24.0), format!("{} {}", tr("Close"), win.title), hwnd));
                } else if show_num && idx < 9 {
                    ui.center(&(idx + 1).to_string(), t.cut_right(18.0), 11.5, 600, c.faint);
                }
                ui.text(&win.title, t, if on { 13.5 } else { 11.5 }, if on { 600 } else { 400 }, if on { c.text } else { c.dim });
                let shot = rect(r.x + 8.0, r.y + 34.0, r.w - 16.0, r.h - 42.0);
                ui.plate(shot, 12.0, c.card);
                if win.minimized || !st.cfg.switcher.show_previews {
                    ui.picture(&IconRef::App(id), shot.center(if on { 56.0 } else { 38.0 }, if on { 56.0 } else { 38.0 }));
                }
                if st.cfg.switcher.show_previews {
                    ui.out.thumbs.push((hwnd, shot));
                }
            }
            let sel_hwnd = st.switch[sel];
            let app = st.owner.get(&sel_hwnd).map(|id| st.app_name(id)).unwrap_or_default();
            let foot = if app.is_empty() { format!("{} / {}", sel + 1, n) } else { format!("{} / {}  ·  {app}", sel + 1, n) };
            ui.center(&foot, rect(a.x, a.bottom() - 22.0, a.w, 20.0), 12.0, 600, c.dim);
        }
        SwitcherStyle::Spotlight => {
            let list_w = (a.w * 0.38).clamp(220.0, 340.0);
            let mut left_col = a.cut_left(list_w);
            a.cut_left(14.0);
            let preview_col = a;
            for (i, hwnd) in st.switch.iter().enumerate() {
                let Some(win) = st.wins.iter().find(|x| x.hwnd == *hwnd) else { continue };
                let id = st.owner.get(hwnd).cloned().unwrap_or_default();
                let r = left_col.cut_top(LIST_ROW).inset(0.0, 2.0);
                if r.bottom() > ui.p.area().bottom() - PAD {
                    break;
                }
                let on = i == st.selected;
                if on {
                    ui.out.ring = Some((r, 12.0));
                }
                let s = ui.spot(r, &win.title, 12.0, Act::Window(*hwnd));
                s.role = Role::Radio(on);
                s.glow = st.cfg.switcher.by_click.then_some(12.0);
                let mut q = r.inset(10.0, 0.0);
                ui.picture(&IconRef::App(id.clone()), q.cut_left(22.0).center(20.0, 20.0));
                q.cut_left(9.0);
                if st.pointed == Some(*hwnd) {
                    close = Some((q.cut_right(24.0).center(22.0, 22.0), format!("{} {}", tr("Close"), win.title), *hwnd));
                } else if show_num && i < 9 {
                    ui.center(&(i + 1).to_string(), q.cut_right(18.0), 11.0, 600, c.faint);
                }
                ui.text(&win.title, q, 12.5, if on { 600 } else { 400 }, if on { c.text } else { c.dim });
            }
            let sel = st.selected.min(st.switch.len() - 1);
            let hwnd = st.switch[sel];
            if let Some(win) = st.wins.iter().find(|x| x.hwnd == hwnd) {
                let id = st.owner.get(&hwnd).cloned().unwrap_or_default();
                let mut head = rect(preview_col.x + 6.0, preview_col.y + 4.0, preview_col.w - 12.0, 28.0);
                ui.picture(&IconRef::App(id.clone()), head.cut_left(22.0).center(20.0, 20.0));
                head.cut_left(8.0);
                let app = st.app_name(&id);
                if !app.is_empty() {
                    let aw = ui.p.measure(&app, 12.0, 400).min(140.0) + 8.0;
                    ui.right(&app, head.cut_right(aw), 12.0, 400, c.faint);
                }
                ui.text(&win.title, head, 14.0, 600, c.text);
                let shot = rect(preview_col.x, preview_col.y + 38.0, preview_col.w, preview_col.h - 40.0);
                ui.plate(shot, 14.0, c.card);
                if win.minimized || !st.cfg.switcher.show_previews {
                    ui.picture(&IconRef::App(id), shot.center(64.0, 64.0));
                }
                if st.cfg.switcher.show_previews {
                    ui.out.thumbs.push((hwnd, shot));
                }
            }
        }
        SwitcherStyle::Cards => {
            let card_w = match st.cfg.switcher.size {
                SwitcherSize::Small => 290.0,
                SwitcherSize::Normal => 360.0,
                SwitcherSize::Large => 440.0,
            };
            let cols = ((a.w / card_w).floor().clamp(1.0, 4.0) as usize).min(st.switch.len());
            let w = (a.w / cols as f32).min(card_w);
            let h = (w / 1.55 + HEAD + 18.0).min(a.h);
            let left = a.cx() - cols as f32 * w / 2.0;
            for (i, hwnd) in st.switch.iter().enumerate() {
                let Some(win) = st.wins.iter().find(|x| x.hwnd == *hwnd) else { continue };
                let id = st.owner.get(hwnd).cloned().unwrap_or_default();
                let (x, y) = cell(i, st.switch.len(), cols);
                let r = rect(left + x * w, a.y + y * h, w, h).inset(5.0, 5.0);
                if r.bottom() > ui.p.area().bottom() {
                    break;
                }
                let on = i == st.selected;
                if on {
                    ui.out.ring = Some((r, 18.0));
                }
                let s = ui.spot(r, &win.title, 18.0, Act::Window(*hwnd));
                s.role = Role::Radio(on);
                s.glow = st.cfg.switcher.by_click.then_some(18.0);
                let mut t = rect(r.x + 12.0, r.y + 8.0, r.w - 20.0, 34.0);
                ui.picture(&IconRef::App(id.clone()), t.cut_left(26.0).center(24.0, 24.0));
                t.cut_left(10.0);
                if st.pointed == Some(*hwnd) {
                    close = Some((t.cut_right(26.0).center(24.0, 24.0), format!("{} {}", tr("Close"), win.title), *hwnd));
                } else if show_num && i < 9 {
                    ui.center(&(i + 1).to_string(), t.cut_right(20.0), 12.0, 600, c.faint);
                }
                let app = st.app_name(&id);
                ui.text(&win.title, rect(t.x, t.y, t.w, 18.0), 12.5, if on { 600 } else { 500 }, if on { c.text } else { c.dim });
                ui.text(&app, rect(t.x, t.y + 17.0, t.w, 15.0), 11.0, 400, c.faint);
                let shot = rect(r.x + 8.0, r.y + 46.0, r.w - 16.0, r.h - 54.0);
                ui.plate(shot, 12.0, c.card);
                if win.minimized || !st.cfg.switcher.show_previews {
                    ui.picture(&IconRef::App(id), shot.center(52.0, 52.0));
                }
                if st.cfg.switcher.show_previews {
                    ui.out.thumbs.push((*hwnd, shot));
                }
            }
        }
        SwitcherStyle::Accordion => {
            let n = st.switch.len();
            let sel = st.selected.min(n - 1);
            let (_, shown) = accordion(n, ui.ctx, st.cfg.switcher.size);
            let main = a.w - (shown - 1) as f32 * FOLD;
            let from = first_shown(sel, n, shown);
            for i in from..(from + shown).min(n) {
                let on = i == sel;
                let cell = a.cut_left(if on { main } else { FOLD });
                let r = if on { cell } else { rect(cell.x, cell.y, cell.w - GAP, cell.h) };
                // The gap is always on the side away from the unfolded one.
                let r = if !on && i > sel { r.offset(GAP, 0.0) } else { r };
                let hwnd = st.switch[i];
                let Some(win) = st.wins.iter().find(|x| x.hwnd == hwnd) else { continue };
                let id = st.owner.get(&hwnd).cloned().unwrap_or_default();
                if on {
                    ui.out.ring = Some((r, 18.0));
                } else {
                    ui.plate(r, 18.0, c.card);
                }
                let s = ui.spot(r, &win.title, 18.0, Act::Window(hwnd));
                s.role = Role::Radio(on);
                s.glow = (st.cfg.switcher.by_click || !on).then_some(18.0);
                let number = (show_num && i < 9).then(|| (i + 1).to_string());
                if !on {
                    ui.picture(&IconRef::App(id), r.center(32.0, 32.0));
                    if let Some(n) = number {
                        ui.center(&n, rect(r.x, r.bottom() - 30.0, r.w, 18.0), 11.5, 600, c.faint);
                    }
                    continue;
                }
                let mut t = rect(r.x + 12.0, r.y + 6.0, r.w - 20.0, 24.0);
                ui.picture(&IconRef::App(id.clone()), t.cut_left(20.0).center(18.0, 18.0));
                t.cut_left(8.0);
                if st.pointed == Some(hwnd) {
                    close = Some((t.cut_right(24.0).center(24.0, 24.0), format!("{} {}", tr("Close"), win.title), hwnd));
                } else if let Some(n) = number {
                    ui.center(&n, t.cut_right(18.0), 11.5, 600, c.faint);
                }
                ui.text(&win.title, t, 13.0, 600, c.text);
                let shot = rect(r.x + 8.0, r.y + 34.0, r.w - 16.0, r.h - 42.0);
                ui.plate(shot, 12.0, c.card);
                if win.minimized || !st.cfg.switcher.show_previews {
                    ui.picture(&IconRef::App(id), shot.center(56.0, 56.0));
                }
                if st.cfg.switcher.show_previews {
                    ui.out.thumbs.push((hwnd, shot));
                }
            }
        }
        SwitcherStyle::Map => {
            let map = Map::new(st, ui.ctx);
            let (_, cols, rows) = map.chips(st);
            let sel = st.selected.min(st.switch.len() - 1);
            let area = a.cut_top(map.size.1);
            let board = area.center(map.size.0, map.size.1);
            for m in &st.map {
                if Map::used(st, m) {
                    ui.plate(map.place(*m, board), 10.0, c.well);
                }
            }
            let (mut there, nowhere) = stack(st);
            let spot = |i: usize| st.places.get(&st.switch[i]).map(|at| map.place(*at, board).inset(1.0, 1.0));
            let chosen = spot(sel);
            // One that is behind another comes forward while it is the chosen one, right above those of its size.
            let brought = chosen.filter(|_| !there.contains(&sel));
            if let Some(r) = brought {
                let up = there.iter().position(|i| spot(*i).is_some_and(|o| o.w * o.h < r.w * r.h * 0.9)).unwrap_or(there.len());
                there.insert(up, sel);
            }
            for i in there {
                let hwnd = st.switch[i];
                let (Some(win), Some(at)) = (st.wins.iter().find(|x| x.hwnd == hwnd), st.places.get(&hwnd)) else { continue };
                let (r, on) = (map.place(*at, board).inset(1.0, 1.0), i == sel);
                ui.plate(r, 7.0, c.line);
                ui.plate(r.inset(1.0, 1.0), 6.0, c.card);
                ui.picture(
                    &IconRef::App(st.owner.get(&hwnd).cloned().unwrap_or_default()),
                    if on {
                        r.center(r.w.min(r.h).min(40.0), r.w.min(r.h).min(40.0))
                    } else {
                        // In the corner that a smaller one above it rarely covers.
                        let side = (r.w.min(r.h) - 4.0).clamp(4.0, 24.0);
                        rect(r.right() - side - 2.0 - side / 4.0, r.bottom() - side - 2.0 - side / 4.0, side, side)
                    },
                );
                if on {
                    ui.out.ring = Some((r.inset(-3.0, -3.0), 10.0));
                }
                // Pointing at it there still means the one that was in front.
                if !on || brought.is_none() {
                    let s = ui.spot(r, &win.title, 7.0, Act::Window(hwnd));
                    s.role = Role::Radio(on);
                    s.glow = st.cfg.switcher.by_click.then_some(7.0);
                }
                // Live pictures are above everything of ours, so none may lie across the ring.
                let clear = on
                    || chosen.is_none_or(|o| {
                        let out = o.inset(-4.0, -4.0);
                        let apart = r.right() <= out.x || r.x >= out.right() || r.bottom() <= out.y || r.y >= out.bottom();
                        apart || r.x >= o.x && r.y >= o.y && r.right() <= o.right() && r.bottom() <= o.bottom()
                    });
                if st.cfg.switcher.show_previews && clear {
                    ui.out.thumbs.push((hwnd, r));
                }
            }
            // Where they do not all fit, those around the chosen one are there.
            let fit = cols * rows;
            let from = nowhere.iter().position(|i| *i == sel).map_or(0, |at| at / fit.max(1) * fit);
            for (k, i) in nowhere.iter().skip(from).take(fit).enumerate() {
                let hwnd = st.switch[*i];
                let Some(win) = st.wins.iter().find(|x| x.hwnd == hwnd) else { continue };
                let (x, y) = cell(k, nowhere.len().saturating_sub(from).min(fit), cols.min(nowhere.len()));
                let wide = cols.min(nowhere.len()) as f32 * CHIP;
                let r = rect(a.cx() - wide / 2.0 + x * CHIP, a.y + y * CHIP, CHIP, CHIP).inset(4.0, 4.0);
                let on = *i == sel;
                if on && chosen.is_some() {
                    ui.plate(r, 12.0, c.raised);
                } else if on {
                    ui.out.ring = Some((r, 12.0));
                }
                let s = ui.spot(r, &win.title, 12.0, Act::Window(hwnd));
                s.role = Role::Radio(on);
                s.glow = st.cfg.switcher.by_click.then_some(12.0);
                ui.picture(&IconRef::App(st.owner.get(&hwnd).cloned().unwrap_or_default()), r.center(26.0, 26.0));
            }
            let mut foot = rect(a.x, a.bottom() - FOOT + 8.0, a.w, FOOT - 8.0);
            if let Some(win) = st.wins.iter().find(|x| x.hwnd == st.switch[sel]) {
                let end = foot.cut_right(26.0);
                if st.pointed == Some(win.hwnd) {
                    close = Some((end.center(24.0, 24.0), format!("{} {}", tr("Close"), win.title), win.hwnd));
                } else if show_num && sel < 9 {
                    ui.center(&(sel + 1).to_string(), end, 11.5, 600, c.faint);
                }
                foot.cut_left(26.0);
                let w = ui.p.measure(&win.title, 13.0, 600).min(foot.w - 28.0);
                let mut line = foot.center(w + 28.0, foot.h);
                ui.picture(&IconRef::App(st.owner.get(&win.hwnd).cloned().unwrap_or_default()), line.cut_left(20.0).center(18.0, 18.0));
                line.cut_left(8.0);
                ui.text(&win.title, line, 13.0, 600, c.text);
            }
        }
        SwitcherStyle::Grid => {
            let (cols, w, h) = grid_sized(st.switch.len(), ui.ctx, st.cfg.switcher.size);
            let left = a.cx() - cols as f32 * w / 2.0;
            for (i, hwnd) in st.switch.iter().enumerate() {
                let Some(win) = st.wins.iter().find(|x| x.hwnd == *hwnd) else { continue };
                let id = st.owner.get(hwnd).cloned().unwrap_or_default();
                let (x, y) = cell(i, st.switch.len(), cols);
                let r = rect(left + x * w, a.y + y * h, w, h).inset(4.0, 4.0);
                let on = i == st.selected;
                if on {
                    ui.out.ring = Some((r, 16.0));
                }
                let s = ui.spot(r, &win.title, 16.0, Act::Window(*hwnd));
                s.role = Role::Radio(on);
                // Where pointing does not choose, it still has to show what a click would hit.
                s.glow = st.cfg.switcher.by_click.then_some(16.0);
                let mut t = rect(r.x + 10.0, r.y + 5.0, r.w - 14.0, 22.0);
                ui.picture(&IconRef::App(id.clone()), t.cut_left(18.0).center(17.0, 17.0));
                t.cut_left(7.0);
                if st.pointed == Some(*hwnd) {
                    close = Some((t.cut_right(24.0).center(24.0, 24.0), format!("{} {}", tr("Close"), win.title), *hwnd));
                } else if show_num && i < 9 {
                    ui.center(&(i + 1).to_string(), t.cut_right(18.0), 11.0, 600, c.faint);
                }
                ui.text(&win.title, t, 12.0, if on { 600 } else { 400 }, if on { c.text } else { c.dim });
                let shot = rect(r.x + 7.0, r.y + 30.0, r.w - 14.0, r.h - 37.0);
                ui.plate(shot, 11.0, c.card);
                if win.minimized || !st.cfg.switcher.show_previews {
                    // The window manager keeps the last picture of it, which covers this. One that was never open has none.
                    ui.picture(&IconRef::App(id), shot.center(48.0, 48.0));
                }
                if st.cfg.switcher.show_previews {
                    ui.out.thumbs.push((*hwnd, shot));
                }
            }
        }
    }
    // Behind all the others, which keep their numbers while the pointer goes from one to the next.
    if let Some((r, label, hwnd)) = close {
        ui.icon_button(r, g::CLOSE, &label, Act::CloseWindow(hwnd));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Draw the windows given as (window, app, minimized), and say which have a live picture.
    fn drawn(st: &mut State, windows: &[(isize, &str, bool)]) -> Vec<isize> {
        out(st, windows).thumbs.iter().map(|t| t.0).collect()
    }
    fn out(st: &mut State, windows: &[(isize, &str, bool)]) -> Out {
        use windows::Win32::System::WinRT::*;
        // The compositor wants one on its thread.
        let queue = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
        let _queue = unsafe { CreateDispatcherQueueController(queue) }.unwrap();
        for &(hwnd, id, minimized) in windows {
            st.wins.push(bar_platform::wins::Win { hwnd, title: "Files".into(), aumid: id.into(), exe: String::new(), pid: 1, minimized, monitor: 0 });
            st.owner.insert(hwnd, id.into());
            st.switch.push(hwnd);
        }
        let st = &*st;
        let ctx = Ctx { apps: 0, monitor: 0, w: 1920.0, h: 1080.0 };
        let (w, h) = size(st, ctx);
        let mut out = Out::default();
        let gfx = bar_compose::Gfx::new().unwrap();
        gfx.offscreen(w.ceil() as u32, h.ceil() as u32, 1.0, |p| {
            p.inner(rect(0.0, 0.0, w, h), |p| {
                let mut ui = Ui::new(p, st, ctx);
                draw(&mut ui);
                out = ui.done();
            })
        })
        .unwrap();
        out
    }
    fn state() -> State {
        let look = bar_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        State::new(Default::default(), look)
    }
    #[test]
    fn minimized_windows_have_a_picture_too() {
        assert_eq!(drawn(&mut state(), &[(1, "", false), (2, "", true)]), [1, 2]);
    }
    #[test]
    fn the_window_under_the_pointer_can_be_closed() {
        let mut st = state();
        st.pointed = Some(1);
        let is = out(&mut st, &[(1, "", false), (2, "", false)]).spots.into_iter().map(|s| s.act).collect::<Vec<_>>();
        assert!(matches!(is[..], [Act::Window(1), Act::Window(2), Act::CloseWindow(1)]), "the windows keep their places");
    }
    #[test]
    fn a_chosen_icon_is_shown_here_too() {
        let mut st = state();
        st.cfg.bar.icons.insert("a".into(), r"C:\a.png".into());
        drawn(&mut st, &[(1, "a", false), (2, "b", false)]);
        let mut asked: Vec<String> = st.wanted.borrow_mut().drain().collect();
        asked.sort();
        assert_eq!(asked, [r"C:\a.png", "a", "b"], "its own one as well, until the chosen one is there");
    }

    #[test]
    fn any_number_of_windows_fits_the_screen() {
        for (w, h) in [(1920.0, 1080.0), (1366.0, 768.0), (1080.0, 1920.0), (2560.0, 1440.0)] {
            let ctx = Ctx { apps: 0, monitor: 0, w, h };
            for n in 1..60 {
                let (cols, tw, th) = grid(n, ctx);
                assert!(cols as f32 * tw + 2.0 * PAD <= w && n.div_ceil(cols) as f32 * th + 2.0 * PAD <= h * 0.8, "{n} on {w}x{h}");
                assert!(tw > 40.0, "{n} on {w}x{h}: {tw}");
            }
        }
    }

    #[test]
    fn the_new_layouts_keep_everything_inside_on_every_screen() {
        for style in [SwitcherStyle::Accordion, SwitcherStyle::Map] {
            for (w, h) in [(1920.0, 1080.0), (1366.0, 768.0), (1080.0, 1920.0), (1280.0, 600.0)] {
                let ctx = Ctx { apps: 0, monitor: 0, w, h };
                for n in [1, 2, 7, 40] {
                    let mut st = state();
                    st.cfg.switcher.style = style;
                    st.map = vec![rect(0.0, 0.0, 2560.0, 1440.0), rect(2560.0, 200.0, 1080.0, 1920.0)];
                    st.switch = (0..n).collect();
                    st.places = (0..n).step_by(2).map(|i| (i, rect(i as f32 * 90.0 - 8.0, -8.0, 900.0, 700.0))).collect();
                    let (sw, sh) = size(&st, ctx);
                    assert!(sw <= w * 0.9 && sh <= h * 0.8 && sw > 100.0 && sh > 100.0, "{style:?}: {n} on {w}x{h}: {sw}x{sh}");
                }
            }
        }
    }
    #[test]
    fn the_accordion_keeps_the_window_under_the_pointer() {
        // Unfolding one never moves it away from where it was folded.
        let (main, n) = (500.0, 8);
        for was in 0..n {
            for to in 0..n {
                let folded = to as f32 * FOLD + if to > was { main - FOLD } else { 0.0 };
                let open = to as f32 * FOLD;
                assert!(open <= folded && folded + FOLD <= open + main || to == was);
            }
        }
        assert_eq!((first_shown(3, 20, 8), first_shown(8, 20, 8), first_shown(19, 20, 8), first_shown(2, 3, 8)), (0, 8, 12, 0));
    }
    #[test]
    fn on_the_map_every_window_can_be_had_and_the_ring_is_seen() {
        let mut st = state();
        st.cfg.switcher.style = SwitcherStyle::Map;
        st.map = vec![rect(0.0, 0.0, 1920.0, 1080.0)];
        let full = rect(0.0, 0.0, 1920.0, 1080.0);
        st.places = [(1, full), (2, rect(100.0, 100.0, 800.0, 600.0)), (4, full)].into();
        // The chosen one, and the live pictures from the lowest to the highest.
        for (chosen, live) in [(0, vec![1, 2]), (1, vec![2]), (2, vec![1, 2]), (3, vec![4, 2])] {
            (st.wins, st.switch, st.selected) = (vec![], vec![], chosen);
            let out = out(&mut st, &[(1, "", false), (2, "", false), (3, "", true), (4, "", false)]);
            let mut pictures: Vec<_> = out.thumbs.iter().map(|t| t.0).collect();
            // The one that it came in front of.
            pictures.retain(|h| chosen != 3 || *h != 1);
            assert_eq!(pictures, live, "{chosen}");
            let is: Vec<_> = out.spots.iter().filter_map(|s| if let Act::Window(h) = s.act { Some(h) } else { None }).collect();
            assert_eq!(is, [1, 2, 3, 4], "nothing moves away from under the pointer");
            assert!(out.ring.is_some());
        }
    }

    #[test]
    fn a_short_last_row_stands_in_the_middle() {
        let cells = |n, cols| (0..n).map(|i| cell(i, n, cols)).collect::<Vec<_>>();
        assert_eq!(cells(5, 3), [(0.0, 0.0), (1.0, 0.0), (2.0, 0.0), (0.5, 1.0), (1.5, 1.0)]);
        assert_eq!(cells(4, 2), [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)]);
        assert_eq!(cells(1, 1), [(0.0, 0.0)]);
    }

    #[test]
    fn nine_windows_use_two_centered_rows_on_landscape_screens() {
        for (w, h) in [(1920.0, 1080.0), (1366.0, 768.0), (2560.0, 1440.0), (3840.0, 2160.0)] {
            let ctx = Ctx { apps: 0, monitor: 0, w, h };
            assert_eq!(grid(8, ctx).0, 4);
            let (cols, tw, th) = grid(9, ctx);
            assert_eq!(cols, 5);
            assert_eq!(cell(5, 9, cols), (0.5, 1.0));
            assert_eq!(cell(8, 9, cols), (3.5, 1.0));
            assert!(cols as f32 * tw + 2.0 * PAD <= w * 0.86 + 0.01);
            assert!(2.0 * th + 2.0 * PAD <= h * 0.74 + 0.01);
            assert_eq!(grid(10, ctx).0, 5);
        }
    }

    #[test]
    fn wide_rather_than_tall() {
        let ctx = Ctx { apps: 10, monitor: 1, w: 1920.0, h: 1080.0 };
        let cols = |n| grid(n, ctx).0;
        assert_eq!((cols(1), cols(2), cols(3), cols(4)), (1, 2, 3, 2));
        assert_eq!((cols(5), cols(6), cols(7), cols(8), cols(9)), (3, 3, 4, 4, 5));
    }
    #[test]
    fn an_unlisted_window_does_not_keep_an_empty_screen_on_the_map() {
        let ctx = Ctx { apps: 0, monitor: 0, w: 1920.0, h: 1080.0 };
        let mut st = state();
        st.cfg.switcher.style = SwitcherStyle::Map;
        st.map = vec![rect(0.0, 0.0, 1920.0, 1080.0), rect(1920.0, 0.0, 1920.0, 1080.0)];
        st.switch = vec![1];
        st.places = [(1, rect(100.0, 100.0, 800.0, 600.0))].into();
        let clean = Map::new(&st, ctx).size;
        st.places.insert(2, rect(2020.0, 100.0, 800.0, 600.0));
        assert_eq!(Map::new(&st, ctx).size, clean);
    }

    #[test]
    fn carousel_arrows_stay_on_its_one_row() {
        let switch: Vec<isize> = (1..=8).collect();
        for (w, h) in [(1920.0, 1080.0), (1366.0, 768.0), (1280.0, 720.0), (2560.0, 1440.0)] {
            let mut st = state();
            st.cfg.switcher.style = SwitcherStyle::Carousel;
            st.switch = switch.clone();
            let (sw, sh) = size(&st, Ctx { apps: 0, monitor: 0, w, h });
            let area = rect(0.0, 0.0, sw, sh).inset(PAD, PAD);
            for sel in [0usize, 3, 7] {
                let cards = carousel_cards(area, switch.len(), sel);
                let main = cards.iter().find(|(i, _)| *i == sel).unwrap().1;
                let side = cards.iter().find(|(i, _)| *i != sel).unwrap().1;
                assert!(side.y > main.y + 1.0, "the side cards start lower, which a comparison of tops takes for Down");
                let spots: Vec<_> = cards.iter().map(|(i, r)| (*r, Act::Window(switch[*i]))).collect();
                for dy in [-1.0, 1.0] {
                    assert_eq!(crate::input::vertical_choice(&switch, sel, spots.iter().map(|(r, a)| (*r, a)), dy), None, "{w}x{h} sel {sel} {dy}");
                }
            }
        }
    }

    #[test]
    fn carousel_cards_are_what_gets_drawn() {
        let mut st = state();
        st.cfg.switcher.style = SwitcherStyle::Carousel;
        st.selected = 3;
        st.switch = (1..=8).collect();
        let (w, h) = size(&st, Ctx { apps: 0, monitor: 0, w: 1920.0, h: 1080.0 });
        let expect = carousel_cards(rect(0.0, 0.0, w, h).inset(PAD, PAD), 8, 3);
        st.switch.clear();
        let drawn = out(&mut st, &[(1, "", false), (2, "", false), (3, "", false), (4, "", false), (5, "", false), (6, "", false), (7, "", false), (8, "", false)]);
        let got: Vec<_> = drawn.spots.iter().filter_map(|s| if let Act::Window(hwnd) = s.act { Some((hwnd as usize - 1, s.r)) } else { None }).collect();
        assert_eq!(got.len(), expect.len());
        for ((i, r), (j, q)) in got.iter().zip(&expect) {
            assert_eq!(i, j);
            assert!((r.x - q.x).abs() < 0.1 && (r.y - q.y).abs() < 0.1 && (r.w - q.w).abs() < 0.1 && (r.h - q.h).abs() < 0.1, "{r:?} {q:?}");
        }
    }
}
