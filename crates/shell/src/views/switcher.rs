//! Alt+Tab: live pictures of every window, numbered, filtered by typing.
use crate::state::*;
use crate::ui::*;
use smooth_core::config::{SwitcherSize, SwitcherStyle};
use smooth_core::i18n::tr;
use smooth_core::rect;

const PAD: f32 = 16.0;
const HEAD: f32 = 32.0;
const LIST_ROW: f32 = 44.0;
const STRIP_TILE: f32 = 96.0;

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
            st.wins.push(smooth_platform::wins::Win { hwnd, title: "Files".into(), aumid: id.into(), exe: String::new(), pid: 1, minimized, monitor: 0 });
            st.owner.insert(hwnd, id.into());
            st.switch.push(hwnd);
        }
        let st = &*st;
        let ctx = Ctx { apps: 0, monitor: 0, w: 1920.0, h: 1080.0 };
        let (w, h) = size(st, ctx);
        let mut out = Out::default();
        let gfx = smooth_compose::Gfx::new().unwrap();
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
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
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
}
