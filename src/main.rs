#![windows_subsystem = "windows"]
//! Why Is My PC Slow: a tray app that explains what is slowing the PC down.

mod analyse;
mod apps;
#[cfg(feature = "demo")]
mod demo;
mod gfx;
mod monitor;
mod place;
mod settings;
mod ui;

use analyse::{analyse, Facts, Finding, Known};
use apps::{Infos, Windows};
use gfx::{wide, Canvas};
use monitor::{now, App, Monitor, SLOW};
use place::{place, Rect};
use std::cell::RefCell;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use ui::{Action, Dialog, Ui, View, MARGIN, WIDTH};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CLASS: &str = "WhyIsMyPcSlowPanel";
const TITLE: &str = "Why Is My PC Slow";
const PAGE: &str = "https://github.com/Lahik/why-is-my-pc-slow";
const WM_TRAY: u32 = WM_APP + 1;
const WM_OPEN: u32 = WM_APP + 2;
const WM_MORE: u32 = WM_APP + 3;
const NIN_KEYSELECT: u32 = NIN_SELECT + 1;
const TIMER: usize = 1;

struct Pending {
    name: String,
    procs: Vec<(u32, i64)>,
    since: u64,
    key: String,
}

struct Panel {
    hwnd: HWND,
    mon: Monitor,
    infos: Infos,
    ui: Ui,
    canvas: Option<Canvas>,
    known: Vec<Known>,
    findings: Vec<Finding>,
    windows: Windows,
    open: bool,
    hidden_at: u64,
    ticks: u32,
    pos: (i32, i32),
    dragging: bool,
    pressed: Option<Action>,
    pending: Option<Pending>,
    tray_look: [(i32, u32); 3],
    tray_icon: HICON,
}

thread_local!(static PANEL: RefCell<Option<Panel>> = const { RefCell::new(None) });

/// Runs `f` on the panel. Windows sometimes calls back while it is already in use; those calls are skipped.
fn with<R>(f: impl FnOnce(&mut Panel) -> R) -> Option<R> {
    PANEL.with(|p| p.try_borrow_mut().ok().and_then(|mut p| p.as_mut().map(f)))
}

fn tray_data(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut d: NOTIFYICONDATAW = unsafe { zeroed() };
    d.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    d.hWnd = hwnd;
    d.uID = 1;
    d
}

/// The other overlay of the same author. The panel must never cover it.
fn claude_overlay() -> Option<Rect> {
    unsafe {
        let title = wide("Claude Session Overlay");
        let mut h = null_mut();
        loop {
            h = FindWindowExW(null_mut(), h, null(), title.as_ptr());
            if h.is_null() {
                return None;
            }
            let on_top = GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0;
            let mut r: RECT = zeroed();
            if on_top && IsWindowVisible(h) != 0 && GetWindowRect(h, &mut r) != 0 && r.right > r.left {
                return Some(Rect { l: r.left, t: r.top, r: r.right, b: r.bottom });
            }
        }
    }
}

struct Screen {
    work: Rect,
    full: Rect,
    scale: f32,
}

fn screen(m: HMONITOR) -> Screen {
    unsafe {
        let mut i: MONITORINFO = zeroed();
        i.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(m, &mut i);
        let (mut x, mut y) = (96, 96);
        GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut x, &mut y);
        let to = |r: RECT| Rect { l: r.left, t: r.top, r: r.right, b: r.bottom };
        Screen { work: to(i.rcWork), full: to(i.rcMonitor), scale: x as f32 / 96.0 }
    }
}

impl Panel {
    fn timer(&self) {
        unsafe {
            if self.open {
                SetTimer(self.hwnd, TIMER, 1000, None);
            } else {
                // Windows may group this with other wake-ups, which saves battery.
                SetCoalescableTimer(self.hwnd, TIMER, 5000, None, 1000);
            }
        }
    }

    fn tick(&mut self) {
        self.ticks = self.ticks.wrapping_add(1);
        self.mon.sample();
        if self.mon.minute_due() {
            let infos = &mut self.infos;
            self.mon.close_minute(|a: &App| infos.get(a).name.clone());
            if !self.open {
                self.mon.apps = Vec::new();
            }
        }
        self.tray(false);
        if self.open {
            if self.ticks % 60 == 0 {
                self.mon.find_disks();
            }
            if self.ticks % 2 == 0 {
                self.mon.sample_apps();
                self.windows = Windows::read();
                self.refresh();
            }
            self.check_pending();
            self.keep_clear();
            self.redraw();
        }
    }

    /// Rebuilds the list and the advice. Reading names from many files can be slow on a
    /// struggling PC, so each call works for a moment only and asks to be called again.
    fn refresh(&mut self) {
        let start = now();
        self.mon.apps.sort_by_key(|a| std::cmp::Reverse(a.mem));
        let mut more = false;
        self.known.clear();
        for app in &self.mon.apps {
            let ready = self.infos.known(&app.key).is_some();
            if !ready && now() - start > 40 {
                more = true;
                let name = app.key.clone();
                self.known.push(Known { app: app.clone(), name, closable: false });
                continue;
            }
            let info = self.infos.get(app);
            self.known.push(Known { app: app.clone(), name: info.name.clone(), closable: apps::closable(app, info, &self.windows) });
        }
        self.findings = analyse(&Facts {
            sys: &self.mon.sys,
            pct: self.mon.smooth(),
            unowned: self.mon.unowned(),
            drives: &self.mon.drives,
            hung: &self.windows.hung_apps(&self.mon.apps),
            apps: &self.known,
        });
        if more {
            unsafe { PostMessageW(self.hwnd, WM_MORE, 1, 0) };
        }
    }

    fn redraw(&mut self) {
        let Some(c) = &mut self.canvas else { return };
        let view = View { mon: &self.mon, known: &self.known, findings: &self.findings, infos: &self.infos, now: now() };
        self.ui.draw(c, &view);
        c.show(self.hwnd);
        if !self.ui.want_icons.is_empty() {
            unsafe { PostMessageW(self.hwnd, WM_MORE, 0, 0) };
        }
    }

    fn load_icons(&mut self) {
        let start = now();
        let size = self.canvas.as_ref().map_or(22, |c| (22.0 * c.s).round() as i32);
        for key in std::mem::take(&mut self.ui.want_icons) {
            if now() - start > 30 {
                break;
            }
            self.infos.load_icon(&key, size);
        }
    }

    fn resize(&mut self, scale: f32, work: Rect) {
        let fits = (work.b - work.t) as f32 / scale - 2.0 * MARGIN;
        self.ui.height = ui::HEIGHT.min(fits);
        let w = ((WIDTH + 2.0 * MARGIN) * scale).ceil() as i32;
        let h = ((self.ui.height + 2.0 * MARGIN) * scale).ceil() as i32;
        let c = Canvas::new(w, h, scale);
        self.canvas = c.ok().then_some(c);
    }

    fn size(&self) -> (i32, i32) {
        self.canvas.as_ref().map_or((0, 0), |c| (c.w, c.h))
    }

    fn move_to(&mut self, pos: (i32, i32)) {
        self.pos = pos;
        unsafe { SetWindowPos(self.hwnd, HWND_TOPMOST, pos.0, pos.1, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE) };
    }

    /// Steps aside when the Claude overlay has moved or grown into the panel.
    fn keep_clear(&mut self) {
        if self.dragging {
            return;
        }
        let Some(o) = claude_overlay() else { return };
        let (w, h) = self.size();
        if Rect::at(self.pos.0, self.pos.1, w, h).overlap(&o) > 0 {
            let s = screen(unsafe { MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST) });
            let to = place(self.pos, (w, h), s.work, Some(o));
            if to != self.pos {
                self.move_to(to);
            }
        }
    }

    fn show(&mut self) {
        if self.open {
            unsafe { SetForegroundWindow(self.hwnd) };
            return;
        }
        // Open next to the tray icon, whichever screen and edge the taskbar is on.
        let s = unsafe {
            let mut id: NOTIFYICONIDENTIFIER = zeroed();
            id.cbSize = size_of::<NOTIFYICONIDENTIFIER>() as u32;
            id.hWnd = self.hwnd;
            id.uID = 1;
            let mut r: RECT = zeroed();
            Shell_NotifyIconGetRect(&id, &mut r);
            screen(MonitorFromRect(&r, MONITOR_DEFAULTTOPRIMARY))
        };
        self.ui.light = settings::light_theme();
        self.ui.autostart = settings::autostart();
        self.ui.scroll = [0.0; 3];
        self.resize(s.scale, s.work);
        let size = self.size();
        let x = if s.work.l > s.full.l { s.work.l } else { s.work.r - size.0 };
        let y = if s.work.t > s.full.t { s.work.t } else { s.work.b - size.1 };
        self.move_to(place((x, y), size, s.work, claude_overlay()));

        self.open = true;
        self.ticks = 0;
        self.mon.find_disks();
        self.mon.sample();
        self.mon.sample_apps();
        self.windows = Windows::read();
        self.refresh();
        self.redraw();
        unsafe {
            ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            SetForegroundWindow(self.hwnd);
        }
        self.timer();
    }

    fn hide(&mut self) {
        if !self.open {
            return;
        }
        self.open = false;
        self.hidden_at = now();
        unsafe { ShowWindow(self.hwnd, SW_HIDE) };
        // Hold on to as little memory as possible while nobody is looking.
        self.canvas = None;
        self.infos.drop_icons();
        self.known = Vec::new();
        self.findings = Vec::new();
        self.mon.apps = Vec::new();
        self.windows = Windows::default();
        self.ui.dialog = None;
        self.ui.hover = None;
        self.ui.toast = None;
        self.pressed = None;
        self.pending = None;
        self.timer();
    }

    /// Three small bars: processor, memory and disk.
    fn tray(&mut self, add: bool) {
        let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16);
        let t = &ui::DARK;
        let pct = self.mon.smooth();
        let look = std::array::from_fn(|i| {
            let color = if pct[i] >= SLOW[i] { t.red } else if pct[i] >= [60.0, 80.0, 60.0][i] { t.amber } else { t.green };
            (((pct[i] / 100.0 * size as f32).round() as i32).clamp(1, size), color)
        });
        let changed = look != self.tray_look || self.tray_icon.is_null();
        let mut d = tray_data(self.hwnd);
        d.uFlags = NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP;
        d.uCallbackMessage = WM_TRAY;
        let old = self.tray_icon;
        if changed {
            self.tray_look = look;
            let mut c = Canvas::new(size, size, 1.0);
            if c.ok() {
                let gap = (size / 10).max(1);
                let bar = (size - 2 * gap) / 3;
                for (i, p) in c.pixels().iter_mut().enumerate() {
                    let (x, y) = (i as i32 % size, i as i32 / size);
                    let n = x / (bar + gap);
                    *p = if n > 2 || x % (bar + gap) >= bar {
                        0
                    } else if size - y <= look[n as usize].0 {
                        0xFF000000 | look[n as usize].1
                    } else {
                        0x70909090
                    };
                }
                self.tray_icon = c.make_icon();
            }
        }
        if add || changed {
            d.uFlags |= NIF_ICON;
            d.hIcon = self.tray_icon;
        }
        let s = &self.mon.sys.pct;
        let tip = wide(&format!("Processor {:.0}%\nMemory {:.0}%\nDisk {:.0}%", s[0], s[1], s[2]));
        d.szTip[..tip.len()].copy_from_slice(&tip);
        unsafe {
            if add {
                Shell_NotifyIconW(NIM_ADD, &d);
                d.Anonymous.uVersion = NOTIFYICON_VERSION_4;
                Shell_NotifyIconW(NIM_SETVERSION, &d);
            } else {
                Shell_NotifyIconW(NIM_MODIFY, &d);
            }
            if changed && !old.is_null() && old != self.tray_icon {
                DestroyIcon(old);
            }
        }
    }

    fn say(&mut self, text: String) {
        self.ui.toast = Some((text, now() + 8_000));
    }

    fn act(&mut self, a: Action) {
        match a {
            Action::Tab(i) => self.ui.tab = i,
            Action::Sort(i) => {
                self.ui.sort = i;
                self.ui.scroll[1] = 0.0;
            }
            Action::Pin => {
                self.ui.pinned = !self.ui.pinned;
                settings::set_flag("Pinned", self.ui.pinned);
            }
            Action::Hide => self.hide(),
            Action::Autostart => {
                settings::set_autostart(!self.ui.autostart);
                self.ui.autostart = settings::autostart();
            }
            Action::Dismiss => self.ui.toast = None,
            Action::Cancel => self.ui.dialog = None,
            Action::Close(key) => self.ask(&key),
            Action::Confirm => self.confirmed(),
            Action::Nothing(_) => {}
        }
    }

    fn ask(&mut self, key: &str) {
        let Some(k) = self.known.iter().find(|k| k.app.key == key && k.closable) else { return };
        let count = Windows::read().count(&k.app);
        let n = k.app.procs.len();
        let plural = |n: usize, one: &str, many: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {many}") };
        let force = count == 0;
        let (title, text, button) = if force {
            (
                format!("End {}?", k.name),
                format!(
                    "It runs in the background without a window, so it cannot be asked to close. {} will be ended at once. Anything unsaved in it is lost, and other apps may depend on it.",
                    if n == 1 { "Its process".into() } else { format!("All {n} of its processes") }
                ),
                "End it",
            )
        } else {
            (
                format!("Close {}?", k.name),
                format!(
                    "This closes {} ({}). The app is asked to close normally, so it can still ask you to save your work.",
                    if count == 1 { "its window".into() } else { format!("all {count} of its windows") },
                    plural(n, "process", "processes")
                ),
                "Close it",
            )
        };
        self.ui.dialog = Some(Dialog { key: key.into(), title, text, button, force });
    }

    fn confirmed(&mut self) {
        let Some(d) = self.ui.dialog.take() else { return };
        self.mon.sample_apps();
        self.refresh();
        let Some(k) = self.known.iter().find(|k| k.app.key == d.key && k.closable) else {
            return self.say("It is already closed.".into());
        };
        let (name, app) = (k.name.clone(), k.app.clone());
        let procs = apps::own_session(&app.procs);
        if d.force {
            if apps::force_close(&procs) {
                self.say(format!("{name} is closed."));
            } else {
                self.say(format!("Windows did not allow closing all of {name}. It may be running as administrator. Task Manager can close it."));
            }
        } else if apps::ask_to_close(&app) == 0 {
            self.say(format!("Windows did not allow closing {name}. It may be running as administrator. Task Manager can close it."));
        } else {
            self.say(format!("Asked {name} to close…"));
            self.pending = Some(Pending { name, procs, since: now(), key: d.key });
        }
    }

    fn check_pending(&mut self) {
        let Some(p) = &self.pending else { return };
        if !apps::running(&p.procs) {
            let text = format!("{} is closed.", p.name);
            self.pending = None;
            self.say(text);
        } else if now() - p.since > 6_000 && self.ui.dialog.is_none() {
            let p = self.pending.take().unwrap();
            self.ui.toast = None;
            self.ui.dialog = Some(Dialog {
                key: p.key,
                title: format!("{} is still running", p.name),
                text: "It may be waiting for you to save something, or it keeps running in the background. Look at its window first. Forcing it to close ends it at once, and unsaved work is lost.".into(),
                button: "Force close",
                force: true,
            });
        }
    }

    fn point(&self, l: LPARAM) -> (f32, f32) {
        let s = self.canvas.as_ref().map_or(1.0, |c| c.s);
        ((l & 0xFFFF) as i16 as f32 / s, (l >> 16 & 0xFFFF) as i16 as f32 / s)
    }

    fn hover(&mut self, a: Option<Action>) {
        if self.ui.hover != a {
            self.ui.hover = a;
            self.redraw();
        }
    }
}

fn menu(hwnd: HWND) {
    unsafe {
        let m = CreatePopupMenu();
        let auto = settings::autostart();
        AppendMenuW(m, MF_STRING, 1, wide("Open").as_ptr());
        AppendMenuW(m, MF_STRING | if auto { MF_CHECKED } else { 0 }, 2, wide("Start with Windows").as_ptr());
        AppendMenuW(m, MF_STRING, 3, wide("Help and project page").as_ptr());
        AppendMenuW(m, MF_SEPARATOR, 0, null());
        AppendMenuW(m, MF_STRING, 4, wide("Exit").as_ptr());
        SetMenuDefaultItem(m, 1, 0);
        let mut p = POINT { x: 0, y: 0 };
        GetCursorPos(&mut p);
        SetForegroundWindow(hwnd); // lets the menu close when clicking elsewhere
        let pick = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, p.x, p.y, 0, hwnd, null());
        DestroyMenu(m);
        match pick {
            1 => drop(with(|p| p.show())),
            2 => {
                settings::set_autostart(!auto);
                with(|p| {
                    p.ui.autostart = settings::autostart();
                    p.redraw();
                });
            }
            3 => drop(ShellExecuteW(null_mut(), wide("open").as_ptr(), wide(PAGE).as_ptr(), null(), null(), SW_SHOWNORMAL)),
            4 => drop(DestroyWindow(hwnd)),
            _ => {}
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER => drop(with(|p| p.tick())),
        WM_OPEN => drop(with(|p| p.show())),
        WM_MORE => drop(with(|p| {
            if p.open {
                p.load_icons();
                if w == 1 {
                    p.refresh();
                }
                p.redraw();
            }
        })),
        WM_TRAY => match l as u32 & 0xFFFF {
            WM_CONTEXTMENU => menu(hwnd),
            NIN_SELECT | NIN_KEYSELECT => drop(with(|p| {
                // Clicking the icon takes the focus first, which already hid the panel.
                if p.open {
                    p.hide();
                } else if now() - p.hidden_at > 400 {
                    p.show();
                }
            })),
            _ => {}
        },
        WM_ACTIVATE if w & 0xFFFF == WA_INACTIVE as usize => drop(with(|p| {
            if !p.ui.pinned && p.pending.is_none() && !p.dragging {
                p.hide();
            }
        })),
        WM_MOUSEMOVE => drop(with(|p| {
            let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
            TrackMouseEvent(&mut t);
            let (x, y) = p.point(l);
            let a = p.ui.hit(x, y).cloned();
            p.hover(a);
        })),
        WM_MOUSELEAVE => drop(with(|p| p.hover(None))),
        WM_SETCURSOR if l & 0xFFFF == HTCLIENT as isize => {
            let hand = with(|p| !matches!(p.ui.hover, None | Some(Action::Nothing(_)))).unwrap_or(false);
            SetCursor(LoadCursorW(null_mut(), if hand { IDC_HAND } else { IDC_ARROW }));
            return 1;
        }
        WM_LBUTTONDOWN => {
            let drag = with(|p| {
                let (x, y) = p.point(l);
                p.pressed = p.ui.hit(x, y).cloned();
                p.dragging = p.pressed.is_none() && p.ui.dialog.is_none() && p.ui.is_header(y);
                p.dragging
            });
            if drag == Some(true) {
                ReleaseCapture();
                SendMessageW(hwnd, WM_NCLBUTTONDOWN, HTCAPTION as usize, 0); // returns when the drag ends
                with(|p| {
                    let mut r: RECT = zeroed();
                    GetWindowRect(hwnd, &mut r);
                    p.pos = (r.left, r.top);
                    p.dragging = false;
                    p.keep_clear();
                });
            }
        }
        WM_LBUTTONUP => drop(with(|p| {
            let (x, y) = p.point(l);
            let a = p.ui.hit(x, y).cloned();
            if let Some(a) = p.pressed.take().filter(|b| a.as_ref() == Some(b)) {
                p.act(a);
                if p.open {
                    p.redraw();
                    let a = p.ui.hit(x, y).cloned();
                    p.hover(a);
                }
            }
        })),
        WM_MOUSEWHEEL => drop(with(|p| {
            if p.ui.dialog.is_none() {
                p.ui.scroll_by(-((w >> 16) as i16 as f32) / 120.0 * 69.0);
                p.redraw();
            }
        })),
        WM_KEYDOWN => drop(with(|p| {
            if p.ui.dialog.is_some() {
                if w as u16 == VK_ESCAPE {
                    p.act(Action::Cancel);
                }
            } else {
                match w as u16 {
                    VK_ESCAPE => p.hide(),
                    VK_LEFT => p.ui.tab = (p.ui.tab + 2) % 3,
                    VK_RIGHT | VK_TAB => p.ui.tab = (p.ui.tab + 1) % 3,
                    VK_UP => p.ui.scroll_by(-46.0),
                    VK_DOWN => p.ui.scroll_by(46.0),
                    VK_PRIOR => p.ui.scroll_by(-300.0),
                    VK_NEXT => p.ui.scroll_by(300.0),
                    _ => return,
                }
            }
            p.redraw();
        })),
        WM_DPICHANGED | WM_DISPLAYCHANGE => drop(with(|p| {
            if p.open {
                let s = screen(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST));
                p.resize(s.scale, s.work);
                p.redraw();
                if !p.dragging {
                    let to = place(p.pos, p.size(), s.work, claude_overlay());
                    p.move_to(to);
                }
            }
        })),
        WM_DESTROY => {
            Shell_NotifyIconW(NIM_DELETE, &tray_data(hwnd));
            PostQuitMessage(0);
        }
        _ => {
            if msg == RESTARTED.with(|r| *r) {
                with(|p| p.tray(true)); // Explorer restarted and forgot the icon
            }
            return DefWindowProcW(hwnd, msg, w, l);
        }
    }
    0
}

thread_local!(static RESTARTED: u32 = unsafe { RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()) });

fn main() {
    #[cfg(feature = "demo")]
    if demo::run() {
        return;
    }
    let quiet = std::env::args().any(|a| a == "--tray");
    unsafe {
        CreateMutexW(null(), 0, wide("Local\\WhyIsMyPcSlow").as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let h = FindWindowW(wide(CLASS).as_ptr(), null());
            if !h.is_null() && !quiet {
                let mut pid = 0;
                GetWindowThreadProcessId(h, &mut pid);
                AllowSetForegroundWindow(pid);
                PostMessageW(h, WM_OPEN, 0, 0);
            }
            return;
        }
        let instance = GetModuleHandleW(null());
        let mut class: WNDCLASSW = zeroed();
        class.lpfnWndProc = Some(wndproc);
        class.hInstance = instance;
        let name = wide(CLASS);
        class.lpszClassName = name.as_ptr();
        class.hIcon = LoadIconW(instance, 1 as _);
        RegisterClassW(&class);
        let hwnd = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW, name.as_ptr(), wide(TITLE).as_ptr(),
            WS_POPUP, 0, 0, 1, 1, null_mut(), null_mut(), instance, null());
        if hwnd.is_null() {
            return;
        }
        let mut panel = Panel {
            hwnd, mon: Monitor::new(), infos: Infos::default(), ui: Ui::new(), canvas: None, known: Vec::new(),
            findings: Vec::new(), windows: Windows::default(), open: false, hidden_at: 0, ticks: 0, pos: (0, 0),
            dragging: false, pressed: None, pending: None, tray_look: [(0, 0); 3], tray_icon: null_mut(),
        };
        panel.mon.sample_apps();
        panel.ui.pinned = settings::flag("Pinned");
        panel.tray(true);
        settings::repair_autostart();
        let first = !settings::flag("Seen");
        panel.timer();
        PANEL.with(|p| *p.borrow_mut() = Some(panel));
        if first {
            settings::set_flag("Seen", true);
            with(|p| p.ui.toast = Some((
                "Welcome! This app lives next to the clock. If you cannot see its three small bars, click the ^ arrow and drag them onto the taskbar.".into(),
                now() + 60_000,
            )));
        }
        if !quiet {
            PostMessageW(hwnd, WM_OPEN, 0, 0);
        }
        let mut m: MSG = zeroed();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            DispatchMessageW(&m);
        }
    }
}
