//! A small software canvas: smooth rounded shapes and charts drawn by hand, text drawn by GDI.
//! It needs no graphics driver, which keeps memory use very low.

use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{POINT, RECT, SIZE};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

#[derive(Clone, Copy, PartialEq)]
pub enum Font {
    Normal,
    Bold,
    Icon,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Box2 {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Box2 {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Box2 {
        Box2 { x, y, w, h }
    }
    pub fn has(&self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
    pub fn inset(&self, d: f32) -> Box2 {
        Box2::new(self.x + d, self.y + d, self.w - 2.0 * d, self.h - 2.0 * d)
    }
    pub fn cut(&self, o: &Box2) -> Box2 {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        let r = (self.x + self.w).min(o.x + o.w);
        let b = (self.y + self.h).min(o.y + o.h);
        Box2::new(x, y, (r - x).max(0.0), (b - y).max(0.0))
    }
}

/// All positions are in 96-DPI units and scaled by `s` when drawn.
pub struct Canvas {
    pub w: i32,
    pub h: i32,
    pub s: f32,
    dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    px: *mut u32,
    clip: RECT,
    fonts: Vec<(i32, Font, HFONT)>,
}

fn mix(under: u32, over: u32, a: f32) -> u32 {
    let a = (a.clamp(0.0, 1.0) * 256.0) as u32;
    let i = 256 - a;
    let rb = ((under & 0xFF00FF) * i + (over & 0xFF00FF) * a) >> 8 & 0xFF00FF;
    let g = ((under & 0x00FF00) * i + (over & 0x00FF00) * a) >> 8 & 0x00FF00;
    rb | g
}

/// Distance from a point to the edge of a rounded box. Negative inside.
fn edge(px: f32, py: f32, x: f32, y: f32, w: f32, h: f32, r: f32) -> f32 {
    let qx = (px - (x + w / 2.0)).abs() - w / 2.0 + r;
    let qy = (py - (y + h / 2.0)).abs() - h / 2.0 + r;
    let out = (qx.max(0.0) * qx.max(0.0) + qy.max(0.0) * qy.max(0.0)).sqrt();
    out + qx.max(qy).min(0.0) - r
}

impl Canvas {
    pub fn new(w: i32, h: i32, s: f32) -> Canvas {
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = w;
            info.bmiHeader.biHeight = -h;
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            let mut bits = null_mut();
            let bmp = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            let old = SelectObject(dc, bmp);
            SetBkMode(dc, TRANSPARENT as i32);
            let clip = RECT { left: 0, top: 0, right: w, bottom: h };
            Canvas { w, h, s, dc, bmp, old, px: bits as *mut u32, clip, fonts: Vec::new() }
        }
    }

    pub fn ok(&self) -> bool {
        !self.px.is_null()
    }

    pub fn pixels(&mut self) -> &mut [u32] {
        unsafe {
            GdiFlush();
            std::slice::from_raw_parts_mut(self.px, (self.w * self.h) as usize)
        }
    }

    pub fn clear(&mut self, color: u32) {
        self.pixels().fill(color);
    }

    pub fn set_clip(&mut self, b: Option<Box2>) {
        let s = self.s;
        self.clip = match b {
            None => RECT { left: 0, top: 0, right: self.w, bottom: self.h },
            Some(b) => RECT {
                left: ((b.x * s).round() as i32).clamp(0, self.w),
                top: ((b.y * s).round() as i32).clamp(0, self.h),
                right: (((b.x + b.w) * s).round() as i32).clamp(0, self.w),
                bottom: (((b.y + b.h) * s).round() as i32).clamp(0, self.h),
            },
        };
        unsafe {
            let c = self.clip;
            let rgn = CreateRectRgn(c.left, c.top, c.right, c.bottom);
            SelectClipRgn(self.dc, rgn);
            DeleteObject(rgn);
        }
    }

    /// Fills every pixel in the box with `color`, as strongly as `cover` says.
    fn shade(&mut self, x: f32, y: f32, w: f32, h: f32, color: u32, cover: impl Fn(f32, f32) -> f32) {
        let c = self.clip;
        let x0 = (x.floor() as i32).max(c.left);
        let x1 = ((x + w).ceil() as i32).min(c.right);
        let y0 = (y.floor() as i32).max(c.top);
        let y1 = ((y + h).ceil() as i32).min(c.bottom);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let width = self.w;
        let px = self.pixels();
        for py in y0..y1 {
            let row = &mut px[(py * width + x0) as usize..(py * width + x1) as usize];
            for (i, p) in row.iter_mut().enumerate() {
                let a = cover((x0 + i as i32) as f32 + 0.5, py as f32 + 0.5);
                if a >= 0.996 {
                    *p = color;
                } else if a > 0.004 {
                    *p = mix(*p, color, a);
                }
            }
        }
    }

    pub fn fill(&mut self, b: Box2, radius: f32, color: u32, alpha: f32) {
        let s = self.s;
        // Whole pixels keep straight edges sharp.
        let (x, y) = ((b.x * s).round(), (b.y * s).round());
        let (w, h) = (((b.x + b.w) * s).round() - x, ((b.y + b.h) * s).round() - y);
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let r = (radius * s).min(w / 2.0).min(h / 2.0);
        self.shade(x, y, w, h, color, |px, py| {
            let inside = (px > x + r && px < x + w - r) || (py > y + r && py < y + h - r);
            if inside {
                alpha
            } else {
                (0.5 - edge(px, py, x, y, w, h, r)).clamp(0.0, 1.0) * alpha
            }
        });
    }

    pub fn outline(&mut self, b: Box2, radius: f32, color: u32) {
        let s = self.s;
        let (x, y) = ((b.x * s).round(), (b.y * s).round());
        let (w, h) = (((b.x + b.w) * s).round() - x, ((b.y + b.h) * s).round() - y);
        let r = radius * s;
        let t = s.max(1.0).floor();
        self.shade(x, y, w, h, color, |px, py| {
            let d = edge(px, py, x, y, w, h, r);
            (0.5 - d).clamp(0.0, 1.0) * (d + t + 0.5).clamp(0.0, 1.0)
        });
    }

    /// Draws a line chart with a soft fill. `value` maps 0..1 across the box to a height of 0..1.
    pub fn chart(&mut self, b: Box2, color: u32, strength: f32, value: impl Fn(f32) -> Option<f32>) {
        let s = self.s;
        let (x, y, w, h) = (b.x * s, b.y * s, b.w * s, b.h * s);
        let half = 0.75 * s;
        let c = self.clip;
        let at = |px: f32| value(((px - x) / w).clamp(0.0, 1.0)).map(|v| y + h - half - v.clamp(0.0, 1.0) * (h - 2.0 * half));
        let x0 = (x.round() as i32).max(c.left);
        let x1 = ((x + w).round() as i32).min(c.right);
        let (top, bottom) = ((y.floor() as i32).max(c.top), ((y + h).round() as i32).min(c.bottom));
        let width = self.w;
        let px = self.pixels();
        for cx in x0..x1 {
            let fx = cx as f32 + 0.5;
            let Some(line) = at(fx) else { continue };
            let slope = match (at(fx - 1.0), at(fx + 1.0)) {
                (Some(l), Some(r)) => (r - l) / 2.0,
                _ => 0.0,
            };
            let reach = half * (1.0 + slope * slope).sqrt();
            for cy in top..bottom {
                let fy = cy as f32 + 0.5;
                let on = (reach + 0.5 - (fy - line).abs()).clamp(0.0, 1.0);
                let under = if fy > line { strength * (1.0 - (fy - line) / h).max(0.0) } else { 0.0 };
                let a = on.max(under);
                if a > 0.004 {
                    let p = &mut px[(cy * width + cx) as usize];
                    *p = mix(*p, color, a);
                }
            }
        }
    }

    fn select(&mut self, size: f32, font: Font) {
        let px = (size * self.s).round() as i32;
        let found = self.fonts.iter().find(|f| f.0 == px && f.1 == font).map(|f| f.2);
        let f = found.unwrap_or_else(|| {
            let (face, weight) = match font {
                Font::Normal => ("Segoe UI", 400),
                Font::Bold => ("Segoe UI Semibold", 600),
                Font::Icon => ("Segoe MDL2 Assets", 400),
            };
            let f = unsafe {
                CreateFontW(-px, 0, 0, 0, weight, 0, 0, 0, DEFAULT_CHARSET as u32, 0, 0,
                    CLEARTYPE_QUALITY as u32, 0, wide(face).as_ptr())
            };
            self.fonts.push((px, font, f));
            f
        });
        unsafe { SelectObject(self.dc, f) };
    }

    /// One line of text, centred vertically and shortened with "…" when it does not fit.
    pub fn text(&mut self, t: &str, b: Box2, size: f32, font: Font, color: u32, align: Align) {
        let side = match align {
            Align::Left => DT_LEFT,
            Align::Center => DT_CENTER,
            Align::Right => DT_RIGHT,
        };
        self.draw(t, b, size, font, color, side | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
    }

    pub fn paragraph(&mut self, t: &str, b: Box2, size: f32, color: u32) {
        self.draw(t, b, size, Font::Normal, color, DT_WORDBREAK);
    }

    fn draw(&mut self, t: &str, b: Box2, size: f32, font: Font, color: u32, flags: u32) {
        self.select(size, font);
        let s = self.s;
        let mut r = RECT {
            left: (b.x * s).round() as i32,
            top: (b.y * s).round() as i32,
            right: ((b.x + b.w) * s).round() as i32,
            bottom: ((b.y + b.h) * s).round() as i32,
        };
        let text = wide(t);
        unsafe {
            SetTextColor(self.dc, (color & 0xFF) << 16 | color & 0xFF00 | color >> 16 & 0xFF);
            DrawTextW(self.dc, text.as_ptr(), -1, &mut r, flags | DT_NOPREFIX);
        }
    }

    pub fn paragraph_height(&mut self, t: &str, w: f32, size: f32) -> f32 {
        self.select(size, Font::Normal);
        let mut r = RECT { left: 0, top: 0, right: (w * self.s).round() as i32, bottom: 0 };
        unsafe { DrawTextW(self.dc, wide(t).as_ptr(), -1, &mut r, DT_WORDBREAK | DT_NOPREFIX | DT_CALCRECT) };
        r.bottom as f32 / self.s
    }

    pub fn text_width(&mut self, t: &str, size: f32, font: Font) -> f32 {
        self.select(size, font);
        let text: Vec<u16> = t.encode_utf16().collect();
        let mut z = SIZE { cx: 0, cy: 0 };
        unsafe { GetTextExtentPoint32W(self.dc, text.as_ptr(), text.len() as i32, &mut z) };
        z.cx as f32 / self.s
    }

    pub fn icon(&mut self, icon: HICON, x: f32, y: f32, size: f32) {
        let s = self.s;
        let px = (size * s).round() as i32;
        unsafe { DrawIconEx(self.dc, (x * s).round() as i32, (y * s).round() as i32, icon, px, px, 0, null_mut(), DI_NORMAL) };
    }

    /// Rounds the window corners and adds the shadow around `b`.
    pub fn finish(&mut self, b: Box2, radius: f32, margin: f32) {
        let s = self.s;
        let (x, y, w, h, r) = (b.x * s, b.y * s, b.w * s, b.h * s, radius * s);
        let (reach, drop) = (margin * s, 2.0 * s);
        let (cw, ch) = (self.w, self.h);
        let px = self.pixels();
        for cy in 0..ch {
            let fy = cy as f32 + 0.5;
            let middle = fy > y + r && fy < y + h - r;
            for cx in 0..cw {
                let p = &mut px[(cy * cw + cx) as usize];
                let fx = cx as f32 + 0.5;
                if fx > x + 1.0 && fx < x + w - 1.0 && (middle || fx > x + r && fx < x + w - r && fy > y + 1.0 && fy < y + h - 1.0) {
                    *p |= 0xFF000000;
                    continue;
                }
                let a = (0.5 - edge(fx, fy, x, y, w, h, r)).clamp(0.0, 1.0);
                let d = edge(fx, fy - drop, x, y, w, h, r).max(0.0) / (reach - drop);
                let shadow = 0.38 * (1.0 - d).clamp(0.0, 1.0).powi(2);
                let alpha = a + (1.0 - a) * shadow;
                *p = mix(0, *p, a) | ((alpha * 255.0) as u32) << 24;
            }
        }
    }

    pub fn show(&self, hwnd: windows_sys::Win32::Foundation::HWND) {
        let size = SIZE { cx: self.w, cy: self.h };
        let from = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
        unsafe { UpdateLayeredWindow(hwnd, null_mut(), null(), &size, self.dc, &from, 0, &blend, ULW_ALPHA) };
    }

    /// Turns the canvas into a tray icon. Pixels need alpha already set.
    pub fn make_icon(&mut self) -> HICON {
        unsafe {
            GdiFlush();
            // Freshly made mask bits are undefined, so clear them.
            let zero = vec![0u8; ((self.w + 15) / 16 * 2 * self.h) as usize];
            let mask = CreateBitmap(self.w, self.h, 1, 1, zero.as_ptr() as _);
            SelectObject(self.dc, self.old);
            let info = ICONINFO { fIcon: 1, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: self.bmp };
            let icon = CreateIconIndirect(&info);
            SelectObject(self.dc, self.bmp);
            DeleteObject(mask);
            icon
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, GetStockObject(SYSTEM_FONT));
            SelectObject(self.dc, self.old);
            for f in &self.fonts {
                DeleteObject(f.2);
            }
            DeleteObject(self.bmp);
            DeleteDC(self.dc);
        }
    }
}
