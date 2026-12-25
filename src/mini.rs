//! The mini bar: a small window that stays on screen and shows the percentages.

use crate::gfx::{wide, Canvas};
use crate::monitor::Sys;
use crate::place::{place, Rect};
use crate::settings;
use crate::ui::{draw_mini, mini_size, MiniLook};
use crate::{screen, with};
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// The corner of the bar that stays in place when its size changes.
#[derive(Clone, Copy)]
struct Home {
    x: i32,
    y: i32,
    right: bool,
    bottom: bool,
}

struct Grab {
    cursor: (i32, i32),
    window: (i32, i32),
    moved: bool,
}

pub struct Mini {
    hwnd: HWND,
    canvas: Option<Canvas>,
    home: Option<Home>,
    pos: (i32, i32),
    visible: bool,
    hover: bool,
    grab: Option<Grab>,
    drawn: String,
}

pub fn load_look() -> MiniLook {
    let show = ["MiniProcessor", "MiniMemory", "MiniDisk"].map(|n| settings::choice(n, true));
    MiniLook {
        on: settings::flag("Mini"),
        vertical: settings::flag("MiniVertical"),
        show: if show == [false; 3] { [true; 3] } else { show },
        details: settings::choice("MiniDetails", true),
    }
}

pub fn save_look(m: &MiniLook) {
    settings::set_flag("Mini", m.on);
    settings::set_flag("MiniVertical", m.vertical);
    settings::set_flag("MiniDetails", m.details);
    for (name, on) in ["MiniProcessor", "MiniMemory", "MiniDisk"].iter().zip(m.show) {
        settings::set_flag(name, on);
    }
}

/// True while a video, game or presentation fills the screen the bar is on.
fn full_screen(monitor: HMONITOR, full: Rect) -> bool {
    unsafe {
        let h = GetForegroundWindow();
        if h.is_null() || MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) != monitor {
            return false;
        }
        let mut name = [0u16; 32];
        let n = GetClassNameW(h, name.as_mut_ptr(), 32) as usize;
        let class = String::from_utf16_lossy(&name[..n]);
        let mut r: RECT = zeroed();
        GetWindowRect(h, &mut r);
        !matches!(class.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd")
            && r.left <= full.l && r.top <= full.t && r.right >= full.r && r.bottom >= full.b
    }
}

impl Mini {
    pub fn new(instance: HINSTANCE) -> Mini {
        let home = (|| {
            Some(Home {
                x: settings::get("MiniX")?,
                y: settings::get("MiniY")?,
                right: settings::flag("MiniRight"),
                bottom: settings::flag("MiniBottom"),
            })
        })();
        let hwnd = unsafe {
            let name = wide(&format!("{}Mini", settings::ID));
            let mut class: WNDCLASSW = zeroed();
            class.lpfnWndProc = Some(wndproc);
            class.hInstance = instance;
            class.lpszClassName = name.as_ptr();
            RegisterClassW(&class);
            // No taskbar button, and it never takes the keyboard.
            CreateWindowExW(WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, name.as_ptr(),
                wide("Why Is My PC Slow mini bar").as_ptr(), WS_POPUP, 0, 0, 1, 1, null_mut(), null_mut(), instance, null())
        };
        Mini { hwnd, canvas: None, home, pos: (0, 0), visible: false, hover: false, grab: None, drawn: String::new() }
    }

    fn size(&self) -> (i32, i32) {
        self.canvas.as_ref().map_or((0, 0), |c| (c.w, c.h))
    }

    /// Where the bar is, so that the panel can stay beside it.
    pub fn rect(&self) -> Option<Rect> {
        let (w, h) = self.size();
        self.visible.then(|| Rect::at(self.pos.0, self.pos.1, w, h))
    }

    /// Brings size, place and numbers up to date. Does nothing when nothing changed.
    pub fn update(&mut self, look: &MiniLook, sys: &Sys, light: bool, avoid: Option<Rect>) {
        if !look.on {
            if self.visible {
                unsafe { ShowWindow(self.hwnd, SW_HIDE) };
            }
            (self.visible, self.canvas, self.grab, self.hover) = (false, None, None, false);
            self.drawn.clear();
            return;
        }
        if self.grab.is_some() {
            return;
        }
        // Look slightly inside the corner, because the edge itself belongs to the next screen.
        let monitor = match self.home {
            Some(h) => {
                let p = POINT { x: if h.right { h.x - 9 } else { h.x + 9 }, y: if h.bottom { h.y - 9 } else { h.y + 9 } };
                unsafe { MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST) }
            }
            None => unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) },
        };
        let s = screen(monitor);
        if full_screen(monitor, s.full) {
            if self.visible {
                unsafe { ShowWindow(self.hwnd, SW_HIDE) };
                self.visible = false;
            }
            return;
        }
        let (w, h) = mini_size(look);
        let size = ((w * s.scale).ceil() as i32, (h * s.scale).ceil() as i32);
        if self.size() != size || self.canvas.as_ref().is_some_and(|c| c.s != s.scale) {
            let c = Canvas::new(size.0, size.1, s.scale);
            self.canvas = c.ok().then_some(c);
            self.drawn.clear();
        }
        let home = self.home.unwrap_or(Home { x: s.work.r, y: s.work.b, right: true, bottom: true });
        let wanted = (if home.right { home.x - size.0 } else { home.x }, if home.bottom { home.y - size.1 } else { home.y });
        let pos = place(wanted, size, s.work, avoid.as_slice());
        if pos != self.pos || !self.visible {
            self.pos = pos;
            unsafe { SetWindowPos(self.hwnd, HWND_TOPMOST, pos.0, pos.1, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE) };
        }
        self.draw(look, sys, light);
        if !self.visible {
            self.visible = true;
            unsafe { ShowWindow(self.hwnd, SW_SHOWNOACTIVATE) };
        }
    }

    pub fn draw(&mut self, look: &MiniLook, sys: &Sys, light: bool) {
        let Some(c) = &mut self.canvas else { return };
        let state = format!(
            "{:?}{:?}{}{}{light}{}",
            sys.pct.map(|p| p.round() as i32), look.show, look.vertical, look.details, self.hover
        ) + &if look.details { format!("{}{}", sys.mem_free >> 26, sys.disk_bytes >> 10) } else { String::new() };
        if state != self.drawn {
            draw_mini(c, look, sys, light, self.hover);
            c.show(self.hwnd);
            self.drawn = state;
        }
    }

    fn drop_here(&mut self) {
        let (w, h) = self.size();
        let s = screen(unsafe { MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST) });
        // Remember the nearest corner, so the bar grows away from the edge of the screen.
        let right = self.pos.0 + w / 2 > (s.work.l + s.work.r) / 2;
        let bottom = self.pos.1 + h / 2 > (s.work.t + s.work.b) / 2;
        let (x, y) = place(self.pos, (w, h), s.work, &[]);
        let home = Home { x: if right { x + w } else { x }, y: if bottom { y + h } else { y }, right, bottom };
        self.home = Some(home);
        settings::set("MiniX", home.x);
        settings::set("MiniY", home.y);
        settings::set_flag("MiniRight", right);
        settings::set_flag("MiniBottom", bottom);
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // Screen position of the mouse, worked out from the message.
    let cursor = || {
        let mut p = POINT { x: (l & 0xFFFF) as i16 as i32, y: (l >> 16 & 0xFFFF) as i16 as i32 };
        ClientToScreen(hwnd, &mut p);
        (p.x, p.y)
    };
    match msg {
        WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
        WM_LBUTTONDOWN => {
            let at = cursor();
            SetCapture(hwnd);
            with(|p| p.mini.grab = Some(Grab { cursor: at, window: p.mini.pos, moved: false }));
        }
        WM_MOUSEMOVE => {
            let at = cursor();
            let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
            TrackMouseEvent(&mut t);
            with(|p| {
                if let Some(g) = &mut p.mini.grab {
                    let (dx, dy) = (at.0 - g.cursor.0, at.1 - g.cursor.1);
                    g.moved |= dx.abs() + dy.abs() > 5;
                    if g.moved {
                        p.mini.pos = (g.window.0 + dx, g.window.1 + dy);
                        SetWindowPos(hwnd, HWND_TOPMOST, p.mini.pos.0, p.mini.pos.1, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
                    }
                }
                p.mini.hover = true;
                p.draw_mini();
            });
        }
        WM_MOUSELEAVE => drop(with(|p| {
            p.mini.hover = false;
            p.draw_mini();
        })),
        WM_LBUTTONUP => {
            let grab = with(|p| p.mini.grab.take()).flatten();
            ReleaseCapture();
            with(|p| match grab {
                Some(g) if g.moved => {
                    p.mini.drop_here();
                    p.update_mini();
                }
                Some(_) if p.open => p.hide(),
                Some(_) => p.show(),
                None => {}
            });
        }
        WM_CAPTURECHANGED => drop(with(|p| p.mini.grab = None)),
        WM_RBUTTONUP => {
            if let Some(main) = with(|p| p.hwnd) {
                crate::menu(main);
            }
        }
        WM_SETCURSOR => {
            SetCursor(LoadCursorW(null_mut(), IDC_HAND));
            return 1;
        }
        _ => return DefWindowProcW(hwnd, msg, w, l),
    }
    0
}
