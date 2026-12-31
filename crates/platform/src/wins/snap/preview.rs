//! A click-through, per-pixel alpha strip across the gap. Only the narrow
//! strip is rasterised, even when the two windows span a large display.
use super::*;

#[derive(Default)]
pub(super) struct Preview {
    window: Option<HWND>,
    last: Option<(RECT, bool, i32, i32)>,
}

impl Preview {
    pub fn hide(&mut self) {
        if self.last.take().is_some() {
            if let Some(h) = self.window {
                unsafe {
                    let _ = ShowWindow(h, SW_HIDE);
                }
            }
        }
    }

    pub fn show(&mut self, j: Join, r: RECT, gap: i32, amount: f32, t: f32) {
        let (mut a, mut b) = (flip(j.anchor.r, j.vertical), flip(r, j.vertical));
        if !j.after {
            std::mem::swap(&mut a, &mut b)
        }
        let top = a.top.max(b.top);
        let bottom = a.bottom.min(b.bottom);
        // Keep a highlight visible when the pointer pushes past contact.
        let width = (b.left - a.right).max(1);
        if width > gap * 7 || bottom <= top || t >= 1. {
            return self.hide();
        }
        let strip = flip(RECT { left: a.right - 2, top, right: a.right + width + 2, bottom }, j.vertical);
        let closeness = 1. - (j.distance as f32 / (6 * gap) as f32).clamp(0., 1.);
        let strength = (amount * (0.14 + 0.86 * closeness)).max(t.sqrt());
        let alpha = (255. * (1. - t * t) * amount) as i32;
        let key = (strip, j.vertical, (strength * 255.) as i32, alpha);
        if self.last == Some(key) {
            return;
        }
        let (w, h) = (strip.right - strip.left, strip.bottom - strip.top);
        if w as i64 * h as i64 > 4_000_000 {
            return self.hide();
        }
        unsafe {
            if self.window.is_none() {
                self.window =
                    CreateWindowExW(WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW, w!("STATIC"), None, WS_POPUP, 0, 0, 0, 0, None, None, None, None).ok();
            }
            let Some(window) = self.window else { return };
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() {
                return;
            }
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() },
                ..Default::default()
            };
            let mut raw = std::ptr::null_mut();
            if let Ok(bitmap) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut raw, None, 0) {
                let pixels = std::slice::from_raw_parts_mut(raw.cast::<u32>(), (w * h) as usize);
                paint(pixels, width + 4, bottom - top, j.vertical, strength, gap);
                let old = SelectObject(dc, bitmap.into());
                let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: alpha as u8, AlphaFormat: AC_SRC_ALPHA as u8 };
                let origin = POINT { x: strip.left, y: strip.top };
                if UpdateLayeredWindow(window, None, Some(&origin), Some(&SIZE { cx: w, cy: h }), Some(dc), Some(&POINT::default()), COLORREF(0), Some(&blend), ULW_ALPHA).is_ok() {
                    if self.last.is_none() {
                        let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
                    }
                    self.last = Some(key);
                }
                SelectObject(dc, old);
                let _ = DeleteObject(bitmap.into());
            }
            let _ = DeleteDC(dc);
        }
    }
}

impl Drop for Preview {
    fn drop(&mut self) {
        if let Some(h) = self.window {
            unsafe {
                let _ = DestroyWindow(h);
            }
        }
    }
}

// Circular fillets flow into the two sides. At low attraction the neck
// pinches apart into two lobes, then expands to fill the seam on release.
pub(super) fn paint(out: &mut [u32], w: i32, h: i32, vertical: bool, strength: f32, gap: i32) {
    let half = h as f32 * 0.5;
    let radius = (w - 4) as f32 * 0.5;
    for x in 0..w {
        let edge = x.min(w - 1 - x) as f32 - 1.5;
        let u = (edge / radius).clamp(0., 1.);
        let curve = (u * (2. - u)).sqrt();
        let extent = half * (0.10 + 0.90 * strength) - curve * (radius * 0.72 + half * (0.34 - strength).max(0.));
        for y in 0..h {
            let d = extent - (y as f32 + 0.5 - half).abs();
            let rim = (1.4 - d.abs()).clamp(0., 1.);
            let glow = (1. - (edge + 0.5).abs() / gap as f32).max(0.);
            let fill = (d + 0.5).clamp(0., 1.);
            let a = (fill * 54. + rim * 92. + glow * 65.) as u32;
            let index = if vertical { x * h + y } else { y * w + x };
            out[index as usize] = (a << 24) | (a << 16) | ((a * 96 / 100) << 8) | (a * 84 / 100);
        }
    }
}
