//! Puts windows of other programs where they are wanted, as they are seen: without the invisible edges Windows adds.
use crate::util::{hwnd, monitor_names, monitors};
use bar_core::opening::{Area, Screen};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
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

#[cfg(test)]
mod tests {
    use super::*;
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
}
