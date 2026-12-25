//! The few things the app remembers, kept in the registry of the current user.

use crate::gfx::wide;
use std::ptr::null_mut;
use windows_sys::Win32::System::Registry::*;

/// Keeps test builds apart from the real app: own window, own settings, own startup entry.
pub const ID: &str = if cfg!(feature = "demo") { "WhyIsMyPcSlowTest" } else { "WhyIsMyPcSlow" };
const OWN: &str = if cfg!(feature = "demo") { "Software\\WhyIsMyPcSlowTest" } else { "Software\\WhyIsMyPcSlow" };
const RUN: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const NAME: &str = ID;

fn number(key: &str, name: &str) -> Option<u32> {
    let (mut v, mut size) = (0u32, 4u32);
    let r = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, wide(key).as_ptr(), wide(name).as_ptr(), RRF_RT_REG_DWORD, null_mut(),
            &mut v as *mut u32 as _, &mut size)
    };
    (r == 0).then_some(v)
}

pub fn flag(name: &str) -> bool {
    number(OWN, name) == Some(1)
}

/// A yes/no setting that starts as `default`.
pub fn choice(name: &str, default: bool) -> bool {
    number(OWN, name).map_or(default, |v| v == 1)
}

pub fn get(name: &str) -> Option<i32> {
    number(OWN, name).map(|v| v as i32)
}

pub fn set(name: &str, v: i32) {
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, wide(OWN).as_ptr(), wide(name).as_ptr(), REG_DWORD, &v as *const i32 as _, 4) };
}

pub fn set_flag(name: &str, on: bool) {
    set(name, on as i32);
}

pub fn light_theme() -> bool {
    number("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize", "AppsUseLightTheme") == Some(1)
}

fn command() -> String {
    let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default();
    format!("\"{exe}\" --tray")
}

fn stored() -> Option<String> {
    let mut buf = [0u16; 1024];
    let mut size = 2048u32;
    let r = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, wide(RUN).as_ptr(), wide(NAME).as_ptr(), RRF_RT_REG_SZ, null_mut(),
            buf.as_mut_ptr() as _, &mut size)
    };
    (r == 0).then(|| String::from_utf16_lossy(&buf[..(size as usize / 2).saturating_sub(1)]))
}

pub fn autostart() -> bool {
    stored().is_some()
}

pub fn set_autostart(on: bool) {
    unsafe {
        if on {
            let v = wide(&command());
            RegSetKeyValueW(HKEY_CURRENT_USER, wide(RUN).as_ptr(), wide(NAME).as_ptr(), REG_SZ, v.as_ptr() as _, v.len() as u32 * 2);
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, wide(RUN).as_ptr(), wide(NAME).as_ptr());
        }
    }
}

/// Follows the file when the user moved it to another folder.
pub fn repair_autostart() {
    if stored().is_some_and(|s| s != command()) {
        set_autostart(true);
    }
}
