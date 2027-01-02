//! Custom system cursor support with automatic restoration to the Windows default.
use bar_core::color::Color;
use bar_core::config::{CursorCfg, CursorStyle};
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Graphics::Gdi::{CreateBitmap, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, DestroyIcon, LoadImageW, SetSystemCursor, SystemParametersInfoW, HCURSOR, HICON, ICONINFO, IMAGE_CURSOR, LR_LOADFROMFILE, OCR_NORMAL, SPIF_SENDCHANGE, SPI_SETCURSORS,
};

/// Apply the configured cursor style, or restore the default Windows cursor when `Default`.
pub fn apply(cfg: &CursorCfg, accent: Color) -> bool {
    match cfg.style {
        CursorStyle::Default => restore(),
        CursorStyle::Custom => {
            let path = cfg.file.trim().trim_matches('"');
            if path.is_empty() || !std::path::Path::new(path).is_file() {
                return restore();
            }
            apply_file(path)
        }
        style => {
            let size = cfg.size.clamp(24, 64);
            let explicit = Color::parse(&cfg.color);
            let col = explicit.unwrap_or(accent);
            let (pixels, hx, hy) = render_cursor_styled(style, size, col, explicit.is_some());
            apply_rgba(size, &pixels, hx, hy)
        }
    }
}

/// Restore all system cursors to the current Windows scheme.
pub fn restore() -> bool {
    unsafe { SystemParametersInfoW(SPI_SETCURSORS, 0, None, SPIF_SENDCHANGE).is_ok() }
}

fn apply_file(path: &str) -> bool {
    let wide = HSTRING::from(path);
    unsafe {
        let Ok(h) = LoadImageW(None, PCWSTR(wide.as_ptr()), IMAGE_CURSOR, 0, 0, LR_LOADFROMFILE) else {
            return false;
        };
        if h.0.is_null() {
            return false;
        }
        // SetSystemCursor takes ownership of the cursor handle.
        let ok = SetSystemCursor(HCURSOR(h.0), OCR_NORMAL).is_ok();
        if !ok {
            let _ = DestroyIcon(HICON(h.0));
        }
        ok
    }
}

/// Build an HCURSOR from top-down premultiplied BGRA pixels and apply it as `OCR_NORMAL`.
fn apply_rgba(size: u32, bgra: &[u8], hx: u32, hy: u32) -> bool {
    if bgra.len() != (size * size * 4) as usize {
        return false;
    }
    unsafe {
        let dc = CreateCompatibleDC(None);
        if dc.is_invalid() {
            return false;
        }
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size as i32,
                biHeight: -(size as i32), // top-down DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let Ok(color_bmp) = CreateDIBSection(Some(dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
            let _ = DeleteDC(dc);
            return false;
        };
        if bits.is_null() {
            let _ = DeleteObject(color_bmp.into());
            let _ = DeleteDC(dc);
            return false;
        }
        std::ptr::copy_nonoverlapping(bgra.as_ptr(), bits as *mut u8, bgra.len());
        let mask_bmp = CreateBitmap(size as i32, size as i32, 1, 1, None);
        let info = ICONINFO { fIcon: false.into(), xHotspot: hx, yHotspot: hy, hbmMask: mask_bmp, hbmColor: color_bmp };
        let icon = CreateIconIndirect(&info);
        let _ = DeleteObject(color_bmp.into());
        let _ = DeleteObject(mask_bmp.into());
        let _ = DeleteDC(dc);
        let Ok(icon) = icon else { return false };
        let ok = SetSystemCursor(HCURSOR(icon.0), OCR_NORMAL).is_ok();
        if !ok {
            let _ = DestroyIcon(icon);
        }
        ok
    }
}

/// Render an anti-aliased top-down BGRA cursor bitmap + hotspot `(hx, hy)`.
pub fn render_cursor(style: CursorStyle, size: u32, accent: Color) -> (Vec<u8>, u32, u32) {
    render_cursor_styled(style, size, accent, false)
}

/// Render a cursor bitmap; when `explicit` is true, styles like `Mac` also use `col` instead of their fixed default.
pub fn render_cursor_styled(style: CursorStyle, size: u32, col: Color, explicit: bool) -> (Vec<u8>, u32, u32) {
    let mut buf = vec![0u8; (size * size * 4) as usize];
    let s = size as f32;
    let put = |buf: &mut [u8], x: u32, y: u32, r: f32, g: f32, b: f32, a: f32| {
        let a = a.clamp(0.0, 1.0);
        if a <= 0.001 {
            return;
        }
        let idx = ((y * size + x) * 4) as usize;
        // Premultiplied BGRA
        buf[idx] = (b.clamp(0.0, 1.0) * a * 255.0).round() as u8;
        buf[idx + 1] = (g.clamp(0.0, 1.0) * a * 255.0).round() as u8;
        buf[idx + 2] = (r.clamp(0.0, 1.0) * a * 255.0).round() as u8;
        buf[idx + 3] = (a * 255.0).round() as u8;
    };
    let (edge_hi_r, edge_hi_g, edge_hi_b) = if col.luminance() > 0.72 { (0.08, 0.08, 0.10) } else { (1.0, 1.0, 1.0) };

    match style {
        CursorStyle::Dot => {
            let cx = s * 0.5;
            let cy = s * 0.5;
            let rad = s * 0.28;
            let border = (s * 0.07).max(1.5);
            for y in 0..size {
                for x in 0..size {
                    let d = ((x as f32 + 0.5 - cx).hypot(y as f32 + 0.5 - cy)) - rad;
                    if d < border + 1.0 {
                        let outer = (1.0 - (d - border).clamp(0.0, 1.0)).clamp(0.0, 1.0);
                        let inner = (1.0 - d.clamp(0.0, 1.0)).clamp(0.0, 1.0);
                        let r = col.r * inner + edge_hi_r * (1.0 - inner);
                        let g = col.g * inner + edge_hi_g * (1.0 - inner);
                        let b = col.b * inner + edge_hi_b * (1.0 - inner);
                        put(&mut buf, x, y, r, g, b, outer * 0.92);
                    }
                }
            }
            (buf, size / 2, size / 2)
        }
        _ => {
            // Sharp pointer polygon normalized to [0..1]
            let poly: &[(f32, f32)] = match style {
                CursorStyle::Mac => &[(0.12, 0.06), (0.12, 0.78), (0.30, 0.62), (0.44, 0.88), (0.55, 0.83), (0.41, 0.57), (0.66, 0.57)],
                CursorStyle::Glass => &[(0.10, 0.06), (0.10, 0.80), (0.34, 0.62), (0.70, 0.62)],
                _ => &[
                    // Minimal / sleek Refract-like arrow
                    (0.10, 0.06),
                    (0.10, 0.82),
                    (0.33, 0.60),
                    (0.66, 0.56),
                ],
            };
            let pts: Vec<(f32, f32)> = poly.iter().map(|&(px, py)| (px * s, py * s)).collect();
            let (fill_r, fill_g, fill_b, fill_a, edge_r, edge_g, edge_b) = match style {
                CursorStyle::Mac if explicit => (col.r, col.g, col.b, 1.0, edge_hi_r, edge_hi_g, edge_hi_b),
                CursorStyle::Mac => (0.06, 0.06, 0.08, 1.0, 1.0, 1.0, 1.0),
                CursorStyle::Glass => (col.r, col.g, col.b, 0.78, edge_hi_r, edge_hi_g, edge_hi_b),
                _ if col.luminance() > 0.85 => (0.12, 0.12, 0.16, 0.96, col.r, col.g, col.b),
                _ => (0.98, 0.98, 1.0, 0.96, col.r, col.g, col.b),
            };
            let border = (s * 0.055).max(1.4);
            for y in 0..size {
                for x in 0..size {
                    let p = (x as f32 + 0.5, y as f32 + 0.5);
                    let sd = signed_dist_poly(p, &pts);
                    if sd < border + 1.0 {
                        let outer = (1.0 - (sd - border).clamp(0.0, 1.0)).clamp(0.0, 1.0);
                        let inner = (1.0 - sd.clamp(0.0, 1.0)).clamp(0.0, 1.0);
                        let r = fill_r * inner + edge_r * (1.0 - inner);
                        let g = fill_g * inner + edge_g * (1.0 - inner);
                        let b = fill_b * inner + edge_b * (1.0 - inner);
                        let a = outer * (fill_a * inner + 0.98 * (1.0 - inner));
                        put(&mut buf, x, y, r, g, b, a);
                    }
                }
            }
            let hx = (pts[0].0.round() as u32).min(size - 1);
            let hy = (pts[0].1.round() as u32).min(size - 1);
            (buf, hx, hy)
        }
    }
}

fn signed_dist_poly(p: (f32, f32), pts: &[(f32, f32)]) -> f32 {
    let n = pts.len();
    let mut min_d = f32::MAX;
    let mut inside = false;
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        let d = dist_seg(p, a, b);
        if d < min_d {
            min_d = d;
        }
        if ((a.1 > p.1) != (b.1 > p.1)) && (p.0 < (b.0 - a.0) * (p.1 - a.1) / (b.1 - a.1) + a.0) {
            inside = !inside;
        }
    }
    if inside {
        -min_d
    } else {
        min_d
    }
}

fn dist_seg(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let ab = (b.0 - a.0, b.1 - a.1);
    let ap = (p.0 - a.0, p.1 - a.1);
    let denom = ab.0 * ab.0 + ab.1 * ab.1;
    let t = if denom > 0.0 { ((ap.0 * ab.0 + ap.1 * ab.1) / denom).clamp(0.0, 1.0) } else { 0.0 };
    (p.0 - (a.0 + ab.0 * t)).hypot(p.1 - (a.1 + ab.1 * t))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_all_builtin_cursor_styles() {
        let accent = Color::parse("#4d99ff").unwrap();
        for style in [CursorStyle::Minimal, CursorStyle::Glass, CursorStyle::Mac, CursorStyle::Dot] {
            let (buf, hx, hy) = render_cursor(style, 32, accent);
            assert_eq!(buf.len(), 32 * 32 * 4);
            assert!(hx < 32 && hy < 32);
            assert!(buf.iter().skip(3).step_by(4).any(|&a| a > 200), "{style:?} should draw opaque pixels");
        }
    }

    #[test]
    fn explicit_color_changes_every_builtin_cursor_style() {
        let pink = Color::parse("#f472b6").unwrap();
        let green = Color::parse("#4ade80").unwrap();
        for style in [CursorStyle::Minimal, CursorStyle::Glass, CursorStyle::Mac, CursorStyle::Dot] {
            let (a, _, _) = render_cursor_styled(style, 32, pink, true);
            let (b, _, _) = render_cursor_styled(style, 32, green, true);
            assert_ne!(a, b, "{style:?} should change pixels when explicit color changes");
        }
        // Mac keeps its classic dark fill when color is automatic (not explicit).
        let (mac_auto, _, _) = render_cursor_styled(CursorStyle::Mac, 32, pink, false);
        let (mac_custom, _, _) = render_cursor_styled(CursorStyle::Mac, 32, pink, true);
        assert_ne!(mac_auto, mac_custom);
        // White explicit color on Minimal switches to dark fill so the white border stays readable.
        let white = Color::parse("#ffffff").unwrap();
        let (min_white, _, _) = render_cursor_styled(CursorStyle::Minimal, 32, white, true);
        let (min_pink, _, _) = render_cursor_styled(CursorStyle::Minimal, 32, pink, true);
        assert_ne!(min_white, min_pink);
    }
}
