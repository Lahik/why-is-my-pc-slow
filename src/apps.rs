//! Names, icons and windows of apps, and closing them when the user has confirmed it.

use crate::gfx::wide;
use crate::monitor::App;
use std::collections::{HashMap, HashSet};
use std::mem::zeroed;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub struct Info {
    pub name: String,
    pub path: String,
    /// None until asked for, null when the program has no icon.
    pub icon: Option<HICON>,
}

#[derive(Default)]
pub struct Infos(HashMap<String, Info>);

impl Infos {
    pub fn known(&self, key: &str) -> Option<&Info> {
        self.0.get(key)
    }

    pub fn get(&mut self, app: &App) -> &Info {
        self.0.entry(app.key.clone()).or_insert_with(|| {
            let path = app.procs.iter().find_map(|p| path_of(p.0)).unwrap_or_default();
            let name = match app.key.as_str() {
                "svchost" => "Windows services".into(),
                "system" => "Windows system".into(),
                "registry" => "Windows registry".into(),
                "memory compression" => "Windows memory compression".into(),
                "msmpeng" => "Windows virus protection".into(),
                "dwm" => "Windows desktop display".into(),
                "explorer" => "Windows desktop and folders".into(),
                "msedgewebview2" => "WebView2 (used by other apps)".into(),
                _ => description(&path).unwrap_or_else(|| capital(&app.key)),
            };
            Info { name, path, icon: None }
        })
    }

    pub fn load_icon(&mut self, key: &str, size: i32) {
        if let Some(i) = self.0.get_mut(key).filter(|i| i.icon.is_none()) {
            let mut icon: HICON = null_mut();
            if !i.path.is_empty() {
                let mut path = [0u16; 260];
                let long = wide(&i.path);
                if long.len() <= 260 {
                    path[..long.len()].copy_from_slice(&long);
                    let mut id = 0;
                    let n = unsafe { PrivateExtractIconsW(path.as_ptr(), 0, size, size, &mut icon, &mut id, 1, 0) };
                    if n == 0 || n == u32::MAX {
                        icon = null_mut();
                    }
                }
            }
            i.icon = Some(icon);
        }
    }

    /// Gives the icons back to Windows while the panel is closed.
    pub fn drop_icons(&mut self) {
        for i in self.0.values_mut() {
            if let Some(icon) = i.icon.take().filter(|i| !i.is_null()) {
                unsafe { DestroyIcon(icon) };
            }
        }
    }
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

fn path_of(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(h);
        (ok != 0).then(|| String::from_utf16_lossy(&buf[..len as usize]))
    }
}

/// The name a program gives itself, such as "Google Chrome" for chrome.exe.
fn description(path: &str) -> Option<String> {
    if path.is_empty() {
        return None;
    }
    unsafe {
        let file = wide(path);
        let mut zero = 0;
        let size = GetFileVersionInfoSizeW(file.as_ptr(), &mut zero);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        if GetFileVersionInfoW(file.as_ptr(), 0, size, data.as_mut_ptr() as _) == 0 {
            return None;
        }
        let read = |q: &str| {
            let (mut p, mut n) = (null_mut(), 0u32);
            let ok = VerQueryValueW(data.as_ptr() as _, wide(q).as_ptr(), &mut p, &mut n);
            (ok != 0 && n > 0 && !p.is_null()).then_some((p as *const u16, n as usize))
        };
        let (lang, _) = read("\\VarFileInfo\\Translation")?;
        let (lang, page) = (lang.read_unaligned(), lang.add(1).read_unaligned());
        let (text, n) = read(&format!("\\StringFileInfo\\{lang:04x}{page:04x}\\FileDescription"))?;
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(text, n));
        let text = text.split('\0').next().unwrap_or("").trim().to_string();
        (!text.is_empty() && text.chars().count() <= 60).then_some(text)
    }
}

/// Closing one of these would log the user out, crash Windows or do nothing useful.
const NEVER: &[&str] = &[
    "system", "registry", "memory compression", "secure system", "smss", "csrss", "wininit", "winlogon", "services",
    "lsass", "lsaiso", "svchost", "fontdrvhost", "dwm", "explorer", "sihost", "ctfmon", "taskhostw", "conhost", "openconsole",
    "runtimebroker", "dllhost", "shellexperiencehost", "startmenuexperiencehost", "searchapp", "searchui", "searchhost",
    "applicationframehost", "textinputhost", "lockapp", "logonui", "userinit", "audiodg", "spoolsv", "msmpeng",
    "nissrv", "securityhealthservice", "securityhealthsystray", "smartscreen", "shellhost", "wudfhost",
];

pub fn closable(app: &App, info: &Info, windows: &Windows) -> bool {
    if app.service || info.path.is_empty() || NEVER.contains(&app.key.as_str()) {
        return false;
    }
    if app.procs.iter().any(|p| p.0 == std::process::id()) {
        return false;
    }
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into()).to_lowercase() + "\\";
    // Tools such as Notepad live in the Windows folder too. They have a window, helpers do not.
    !info.path.to_lowercase().starts_with(&root) || app.procs.iter().any(|p| windows.owners.contains(&p.0))
}

#[derive(Default)]
pub struct Windows {
    all: Vec<(HWND, u32)>,
    owners: HashSet<u32>,
    hung: HashSet<u32>,
}

unsafe extern "system" fn core_window(h: HWND, out: LPARAM) -> BOOL {
    let mut name = [0u16; 32];
    let n = GetClassNameW(h, name.as_mut_ptr(), 32) as usize;
    if String::from_utf16_lossy(&name[..n]) == "Windows.UI.Core.CoreWindow" {
        GetWindowThreadProcessId(h, out as *mut u32);
        return 0;
    }
    1
}

unsafe extern "system" fn each(h: HWND, out: LPARAM) -> BOOL {
    let w = &mut *(out as *mut Windows);
    if IsWindowVisible(h) == 0 || !GetWindow(h, GW_OWNER).is_null() || GetWindowTextLengthW(h) == 0 {
        return 1;
    }
    let mut pid = 0;
    GetWindowThreadProcessId(h, &mut pid);
    let mut name = [0u16; 32];
    let n = GetClassNameW(h, name.as_mut_ptr(), 32) as usize;
    let class = String::from_utf16_lossy(&name[..n]);
    if class == "Ghost" {
        return 1; // the stand-in Windows shows for a frozen app, whose real window is listed too
    }
    if class == "ApplicationFrameWindow" {
        // Store apps are shown inside a frame that belongs to Windows. Find the app itself.
        EnumChildWindows(h, Some(core_window), &mut pid as *mut u32 as LPARAM);
    }
    w.all.push((h, pid));
    w.owners.insert(pid);
    if IsHungAppWindow(h) != 0 {
        w.hung.insert(pid);
    }
    1
}

impl Windows {
    pub fn read() -> Windows {
        let mut w = Windows::default();
        unsafe { EnumWindows(Some(each), &mut w as *mut Windows as LPARAM) };
        w
    }

    pub fn hung_apps(&self, apps: &[App]) -> Vec<String> {
        if self.hung.is_empty() {
            return Vec::new();
        }
        apps.iter().filter(|a| a.procs.iter().any(|p| self.hung.contains(&p.0))).map(|a| a.key.clone()).collect()
    }

    pub fn count(&self, app: &App) -> usize {
        self.all.iter().filter(|w| app.procs.iter().any(|p| p.0 == w.1)).count()
    }
}

/// Opens a process only if it is still the one that was listed. Windows reuses process ids.
fn open_same(pid: u32, created: i64, access: u32) -> Option<HANDLE> {
    unsafe {
        let h = OpenProcess(access | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let (mut c, mut e, mut k, mut u): (FILETIME, FILETIME, FILETIME, FILETIME) = zeroed();
        let mut code = 0;
        let same = GetProcessTimes(h, &mut c, &mut e, &mut k, &mut u) != 0
            && ((c.dwHighDateTime as i64) << 32 | c.dwLowDateTime as i64) == created
            && GetExitCodeProcess(h, &mut code) != 0
            && code == STILL_ACTIVE as u32;
        if !same {
            CloseHandle(h);
            return None;
        }
        Some(h)
    }
}

/// Leaves out processes of Windows services and of other signed-in people.
pub fn own_session(procs: &[(u32, i64)]) -> Vec<(u32, i64)> {
    let session = |pid: u32| {
        let mut s = u32::MAX;
        unsafe { ProcessIdToSessionId(pid, &mut s) };
        s
    };
    let own = session(std::process::id());
    procs.iter().copied().filter(|p| session(p.0) == own).collect()
}

/// How many of these processes are still running.
pub fn running(procs: &[(u32, i64)]) -> usize {
    let mut n = 0;
    for h in procs.iter().filter_map(|p| open_same(p.0, p.1, 0)) {
        unsafe { CloseHandle(h) };
        n += 1;
    }
    n
}

/// Asks every window of the app to close, the same as clicking its X. Returns the processes that
/// were asked. Others may share the name without belonging to the same program.
pub fn ask_to_close(app: &App) -> Vec<(u32, i64)> {
    let w = Windows::read();
    let mut asked = Vec::new();
    for &(h, pid) in &w.all {
        let Some(p) = app.procs.iter().find(|p| p.0 == pid) else { continue };
        if let Some(open) = open_same(p.0, p.1, 0) {
            unsafe {
                CloseHandle(open);
                if PostMessageW(h, WM_CLOSE, 0, 0) != 0 && !asked.contains(p) {
                    asked.push(*p);
                }
            }
        }
    }
    asked
}

/// Ends the processes at once. Returns false when Windows refused for at least one of them.
pub fn force_close(procs: &[(u32, i64)]) -> bool {
    let mut all = true;
    for &(pid, created) in procs {
        match open_same(pid, created, PROCESS_TERMINATE) {
            Some(h) => unsafe {
                all &= TerminateProcess(h, 1) != 0;
                CloseHandle(h);
            },
            None => all &= running(&[(pid, created)]) == 0,
        }
    }
    all
}
