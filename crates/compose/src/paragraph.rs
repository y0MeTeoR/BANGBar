//! Multi-line wrapped paragraph layout, caret placement, hit-testing and drawing via DirectWrite.
use crate::painter::{Align, Painter, Shared};
use bar_shapes::color::Color;
use bar_shapes::{rect, Rect};
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows_numerics::Vector2;

/// A single wrapped paragraph with character <-> UTF-16 position mapping.
pub struct Paragraph {
    layout: IDWriteTextLayout,
    text: String,
    utf16_len: usize,
    width: f32,
    height: f32,
    line_h: f32,
    rtl: bool,
}

fn char_to_utf16(text: &str, ch: usize) -> u32 {
    text.chars().take(ch).map(char::len_utf16).sum::<usize>() as u32
}

fn utf16_to_char(text: &str, u16_pos: usize) -> usize {
    let mut n = 0;
    text.chars()
        .take_while(|c| {
            n += c.len_utf16();
            n <= u16_pos
        })
        .count()
}

impl Shared {
    /// Builds a wrapped paragraph layout at `size` within `width`, with explicit reading direction.
    pub fn paragraph(&self, text: &str, size: f32, width: f32, rtl: bool) -> Option<Paragraph> {
        let width = width.max(1.0);
        unsafe {
            let f = self.format(size, 400, Align::Left, true, false, rtl).ok()?;
            let utf16: Vec<u16> = text.encode_utf16().collect();
            let layout = self.dwrite.CreateTextLayout(&utf16, &f, width, 1e6).ok()?;
            let _ = layout.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
            let _ = layout.SetReadingDirection(if rtl { DWRITE_READING_DIRECTION_RIGHT_TO_LEFT } else { DWRITE_READING_DIRECTION_LEFT_TO_RIGHT });
            let _ = layout.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
            let _ = layout.SetTrimming(&DWRITE_TRIMMING::default(), None);
            let _ = layout.SetTypography(&self.tabular, DWRITE_TEXT_RANGE { startPosition: 0, length: u32::MAX });
            let mut m = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut m).ok()?;
            let line_h = (size * 1.45).max(16.0);
            let height = m.height.max(line_h);
            Some(Paragraph { layout, text: text.to_string(), utf16_len: utf16.len(), width, height, line_h, rtl })
        }
    }
}

impl Paragraph {
    pub fn height(&self) -> f32 {
        self.height
    }

    pub fn line_height(&self) -> f32 {
        self.line_h
    }

    pub fn width(&self) -> f32 {
        self.width
    }

    pub fn rtl(&self) -> bool {
        self.rtl
    }

    /// Caret rectangle relative to the top-left of this paragraph, at character index `at`.
    pub fn caret(&self, at: usize) -> Rect {
        let chars = self.text.chars().count();
        if chars == 0 {
            let x = if self.rtl { self.width - 1.6 } else { 0.0 };
            return rect(x, 0.0, 1.6, self.line_h);
        }
        let clamped = at.min(chars);
        let (pos, trailing) = if clamped == 0 { (0u32, false) } else { (char_to_utf16(&self.text, clamped - 1), true) };
        let (mut x, mut y, mut m) = (0.0f32, 0.0f32, DWRITE_HIT_TEST_METRICS::default());
        if unsafe { self.layout.HitTestTextPosition(pos, trailing, &mut x, &mut y, &mut m) }.is_err() {
            let fx = if self.rtl { self.width - 1.6 } else { 0.0 };
            return rect(fx, 0.0, 1.6, self.line_h);
        }
        let h = if m.height > 1.0 { m.height } else { self.line_h };
        rect(x.clamp(0.0, self.width), m.top.max(0.0), 1.6, h)
    }

    /// Character index closest to `(x, y)` relative to the top-left of this paragraph.
    pub fn at(&self, x: f32, y: f32) -> usize {
        if self.text.is_empty() {
            return 0;
        }
        let (mut trail, mut inside, mut m) = (windows::core::BOOL(0), windows::core::BOOL(0), DWRITE_HIT_TEST_METRICS::default());
        if unsafe { self.layout.HitTestPoint(x, y.max(0.0), &mut trail, &mut inside, &mut m) }.is_err() {
            return 0;
        }
        let u16s = m.textPosition as usize + if trail.as_bool() { m.length as usize } else { 0 };
        utf16_to_char(&self.text, u16s.min(self.utf16_len))
    }

    /// Selection highlight rectangles (relative to the paragraph top-left) for character range `from..to`.
    pub fn pieces(&self, from: usize, to: usize) -> Vec<Rect> {
        let (a, b) = (from.min(to), from.max(to));
        let start = char_to_utf16(&self.text, a);
        let end = char_to_utf16(&self.text, b);
        if start >= end {
            return vec![];
        }
        let len = end - start;
        let mut actual = 0u32;
        let mut buf = vec![DWRITE_HIT_TEST_METRICS::default(); 8.max(len as usize)];
        unsafe {
            let _ = self.layout.HitTestTextRange(start, len, 0.0, 0.0, Some(&mut buf), &mut actual);
            if actual as usize > buf.len() {
                buf.resize(actual as usize, DWRITE_HIT_TEST_METRICS::default());
                let _ = self.layout.HitTestTextRange(start, len, 0.0, 0.0, Some(&mut buf), &mut actual);
            }
        }
        let mut out = Vec::with_capacity(actual as usize);
        for m in buf.iter().take(actual as usize) {
            if m.width > 0.0 && m.height > 0.0 {
                out.push(rect(m.left, m.top, m.width, m.height));
            }
        }
        out
    }
}

impl Painter<'_> {
    /// Draws a pre-laid-out paragraph at `at` with color `col`.
    pub fn paragraph(&mut self, p: &Paragraph, at: Rect, col: Color) {
        if p.text.is_empty() || !self.sees(at) {
            return;
        }
        let Some(brush) = self.brush(col) else { return };
        let dst = self.at(at);
        unsafe {
            self.dc.DrawTextLayout(Vector2 { X: dst.x, Y: dst.y }, &p.layout, &brush, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::Gfx;

    #[test]
    fn wrapped_paragraph_caret_hit_and_selection() {
        let sh = Gfx::fonts().unwrap();
        let text = "The quick brown fox jumps over the lazy dog and keeps wrapping cleanly across lines.";
        let p = sh.paragraph(text, 14.0, 140.0, false).unwrap();
        assert!(p.height() > p.line_height() * 2.0, "expected wrapped lines, got {}", p.height());
        let c0 = p.caret(0);
        let c_end = p.caret(text.chars().count());
        assert!(c_end.y > c0.y, "end caret should sit on a lower visual line");
        let pieces = p.pieces(4, 50);
        assert!(pieces.len() >= 2, "multi-line selection should span multiple rects");
        assert_eq!(p.at(c0.x, c0.y + 4.0), 0);
        let hit_end = p.at(c_end.x + 20.0, c_end.y + 4.0);
        assert_eq!(hit_end, text.chars().count());
    }

    #[test]
    fn arabic_and_mixed_bidi_paragraph() {
        let sh = Gfx::fonts().unwrap();
        let text = "مرحبا بالعالم في Bar 0.20 مع التفاف تلقائي للنص العربي الطويل";
        let p = sh.paragraph(text, 14.0, 180.0, true).unwrap();
        assert!(p.height() >= p.line_height());
        let c0 = p.caret(0);
        // In RTL, logical start sits near the right edge of the paragraph box.
        assert!(c0.x > p.width() * 0.5, "RTL start caret should sit on the right, got x={} w={}", c0.x, p.width());
        let mid_pieces = p.pieces(0, 10);
        assert!(!mid_pieces.is_empty());
        let at_start = p.at(c0.x, c0.y + 4.0);
        assert!(at_start <= 2, "clicking near RTL start caret hit {at_start}");
    }
}
