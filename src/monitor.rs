//! Reads processor, memory, disk and per-app figures from Windows. Nothing here changes anything.

use crate::gfx::wide;
use std::collections::{HashMap, VecDeque};
use std::mem::{size_of, size_of_val, zeroed};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::Ioctl::*;
use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows_sys::Win32::System::SystemInformation::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::System::IO::DeviceIoControl;

#[link(name = "ntdll")]
extern "system" {
    fn NtQuerySystemInformation(class: i32, buf: *mut u8, len: u32, got: *mut u32) -> i32;
}

pub const CPU: usize = 0;
pub const MEM: usize = 1;
pub const DISK: usize = 2;

/// Above these percentages a whole minute counts as slow: processor, memory, disk.
pub const SLOW: [f32; 3] = [85.0, 92.0, 90.0];

const MINUTE: u64 = 60_000;
const RECENT: u64 = 180_000;

#[derive(Clone, Default)]
pub struct Sys {
    /// Processor, memory and busiest disk, in percent.
    pub pct: [f32; 3],
    pub mem_total: u64,
    pub mem_free: u64,
    pub commit: u64,
    pub commit_limit: u64,
    pub kernel: u64,
    pub processes: u32,
    pub disk_bytes: u64,
    /// Drive letters of the busiest disk and whether it is a spinning hard disk.
    pub disk_name: String,
    pub disk_hdd: bool,
    pub page_reads: f32,
    pub cores: u32,
    pub uptime: u64,
    pub saver: bool,
}

#[derive(Clone, Default)]
pub struct App {
    /// Lower-case file name without ".exe". Processes with the same name are one app.
    pub key: String,
    pub cpu: f32,
    pub mem: u64,
    pub private: u64,
    pub io: u64,
    pub handles: u32,
    /// Process id and start time. Both together identify a process for certain.
    pub procs: Vec<(u32, i64)>,
    /// True when every process runs in the background session of Windows.
    pub service: bool,
}

#[derive(Clone)]
pub struct Drive {
    pub letter: char,
    pub free: u64,
    pub total: u64,
}

#[derive(Clone, Copy)]
pub struct Minute {
    pub at: u64,
    pub pct: [f32; 3],
}

#[derive(Clone)]
pub struct Event {
    pub kind: usize,
    pub start: u64,
    pub minutes: u32,
    pub clock: String,
    pub peak: f32,
    pub app: String,
}

struct Disk {
    index: u32,
    letters: String,
    hdd: bool,
    last: Option<DISK_PERFORMANCE>,
}

#[derive(Default)]
pub struct Monitor {
    pub sys: Sys,
    pub apps: Vec<App>,
    pub drives: Vec<Drive>,
    pub recent: VecDeque<(u64, [f32; 3])>,
    pub minutes: VecDeque<Minute>,
    pub events: Vec<Event>,
    disks: Vec<Disk>,
    cpu_last: Option<(u64, u64)>,
    pages_last: Option<(u32, u64)>,
    procs_last: HashMap<u32, (i64, u64, u64)>,
    procs_at: u64,
    used: HashMap<String, (u64, u64)>,
    sum: [f32; 3],
    count: u32,
    minute_at: u64,
    sampled_at: u64,
}

pub fn now() -> u64 {
    unsafe { GetTickCount64() }
}

fn ft(f: FILETIME) -> u64 {
    (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64
}

pub fn clock() -> String {
    unsafe {
        let mut t: SYSTEMTIME = zeroed();
        GetLocalTime(&mut t);
        format!("{:02}:{:02}", t.wHour, t.wMinute)
    }
}

/// A handle that can only ask a drive about itself. It cannot read or write data.
fn open_device(path: &str) -> Option<HANDLE> {
    let h = unsafe {
        CreateFileW(wide(path).as_ptr(), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, null(), OPEN_EXISTING, 0, null_mut())
    };
    (h != INVALID_HANDLE_VALUE).then_some(h)
}

fn ask<T>(h: HANDLE, code: u32, input: &[u8]) -> Option<T> {
    unsafe {
        let mut out: T = zeroed();
        let mut got = 0;
        let ok = DeviceIoControl(h, code, input.as_ptr() as _, input.len() as u32,
            &mut out as *mut T as _, size_of::<T>() as u32, &mut got, null_mut());
        (ok != 0).then_some(out)
    }
}

impl Monitor {
    pub fn new() -> Monitor {
        let mut m = Monitor { minute_at: now(), ..Default::default() };
        m.find_disks();
        m.sample();
        m
    }

    pub fn find_disks(&mut self) {
        let mut disks: Vec<Disk> = Vec::new();
        for index in 0..32 {
            let Some(h) = open_device(&format!("\\\\.\\PhysicalDrive{index}")) else { continue };
            // Property 7 is "does it have a seek penalty", which only spinning disks do.
            let query = [7u32.to_le_bytes(), 0u32.to_le_bytes(), 0u32.to_le_bytes()].concat();
            let seek: Option<DEVICE_SEEK_PENALTY_DESCRIPTOR> = ask(h, IOCTL_STORAGE_QUERY_PROPERTY, &query);
            unsafe { CloseHandle(h) };
            let last = self.disks.iter().find(|d| d.index == index).and_then(|d| d.last);
            disks.push(Disk { index, letters: String::new(), hdd: seek.is_some_and(|s| s.IncursSeekPenalty != 0), last });
        }
        let mask = unsafe { GetLogicalDrives() };
        self.drives.clear();
        for i in (0..26).filter(|i| mask >> i & 1 == 1) {
            let letter = (b'A' + i as u8) as char;
            let root = wide(&format!("{letter}:\\"));
            if unsafe { GetDriveTypeW(root.as_ptr()) } != 3 {
                continue; // not a fixed drive
            }
            let (mut free, mut total) = (0, 0);
            if unsafe { GetDiskFreeSpaceExW(root.as_ptr(), &mut free, &mut total, null_mut()) } != 0 {
                self.drives.push(Drive { letter, free, total });
            }
            if let Some(h) = open_device(&format!("\\\\.\\{letter}:")) {
                if let Some(n) = ask::<STORAGE_DEVICE_NUMBER>(h, IOCTL_STORAGE_GET_DEVICE_NUMBER, &[]) {
                    if let Some(d) = disks.iter_mut().find(|d| d.index == n.DeviceNumber) {
                        if !d.letters.is_empty() {
                            d.letters.push(' ');
                        }
                        d.letters.push(letter);
                        d.letters.push(':');
                    }
                }
                unsafe { CloseHandle(h) };
            }
        }
        self.disks = disks;
    }

    /// Cheap: whole-PC figures only.
    pub fn sample(&mut self) {
        let t = now();
        // After sleep the counters cover a gap that says nothing about how the PC feels.
        let slept = self.sampled_at != 0 && t - self.sampled_at > 30_000;
        self.sampled_at = t;
        if slept {
            self.cpu_last = None;
            self.pages_last = None;
            self.procs_last.clear();
            self.disks.iter_mut().for_each(|d| d.last = None);
            self.recent.clear();
            self.used.clear();
            (self.sum, self.count, self.minute_at) = ([0.0; 3], 0, t);
        }
        let first = self.cpu_last.is_none();
        let s = &mut self.sys;
        s.uptime = t;
        unsafe {
            let (mut idle, mut kernel, mut user) = (zeroed(), zeroed(), zeroed());
            if GetSystemTimes(&mut idle, &mut kernel, &mut user) != 0 {
                let (idle, total) = (ft(idle), ft(kernel) + ft(user)); // kernel time includes idle time
                if let Some((i0, t0)) = self.cpu_last {
                    let dt = total.saturating_sub(t0);
                    if dt > 0 {
                        s.pct[CPU] = (100.0 - idle.saturating_sub(i0) as f32 * 100.0 / dt as f32).clamp(0.0, 100.0);
                    }
                }
                self.cpu_last = Some((idle, total));
            }
            s.cores = GetActiveProcessorCount(ALL_PROCESSOR_GROUPS);

            let mut m: MEMORYSTATUSEX = zeroed();
            m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
            if GlobalMemoryStatusEx(&mut m) != 0 {
                s.mem_total = m.ullTotalPhys;
                s.mem_free = m.ullAvailPhys;
                s.pct[MEM] = 100.0 - s.mem_free as f32 * 100.0 / s.mem_total.max(1) as f32;
            }

            // Fields of SYSTEM_PERFORMANCE_INFORMATION, counted in 4-byte steps. GetPerformanceInfo
            // has the same figures but walks through every process to get them.
            let mut buf = [0u32; 128];
            let mut got = 0;
            if NtQuerySystemInformation(2, buf.as_mut_ptr() as _, size_of_val(&buf) as u32, &mut got) >= 0 {
                let pages = |i: usize| buf[i] as u64 * 4096;
                s.commit = pages(12);
                s.commit_limit = pages(13);
                s.kernel = pages(28) + pages(29);
                let reads = buf[20];
                if let Some((r0, t0)) = self.pages_last {
                    s.page_reads = reads.wrapping_sub(r0) as f32 * 1000.0 / (t - t0).max(1) as f32;
                }
                self.pages_last = Some((reads, t));
            }

            let mut power: SYSTEM_POWER_STATUS = zeroed();
            s.saver = GetSystemPowerStatus(&mut power) != 0 && power.SystemStatusFlag == 1;
        }

        let mut busiest = -1.0;
        s.disk_bytes = 0;
        for d in &mut self.disks {
            let Some(h) = open_device(&format!("\\\\.\\PhysicalDrive{}", d.index)) else { continue };
            let new: Option<DISK_PERFORMANCE> = ask(h, IOCTL_DISK_PERFORMANCE, &[]);
            unsafe { CloseHandle(h) };
            if let (Some(a), Some(b)) = (d.last, new) {
                let span = (b.QueryTime - a.QueryTime) as f32;
                if span > 0.0 {
                    let busy = (100.0 - (b.IdleTime - a.IdleTime) as f32 * 100.0 / span).clamp(0.0, 100.0);
                    let bytes = (b.BytesRead - a.BytesRead + b.BytesWritten - a.BytesWritten).max(0) as f32;
                    s.disk_bytes += (bytes / (span / 1e7)) as u64;
                    if busy > busiest {
                        busiest = busy;
                        s.disk_name.clone_from(&d.letters);
                        s.disk_hdd = d.hdd;
                    }
                }
            }
            d.last = new;
        }
        s.pct[DISK] = busiest.max(0.0);

        if first {
            return;
        }
        self.recent.push_back((t, s.pct));
        while self.recent.front().is_some_and(|r| t - r.0 > RECENT) {
            self.recent.pop_front();
        }
        for i in 0..3 {
            self.sum[i] += s.pct[i];
        }
        self.count += 1;
    }

    pub fn minute_due(&self) -> bool {
        now() - self.minute_at >= MINUTE && self.count > 0
    }

    /// Stores the finished minute. `name` turns an app key into a readable name.
    pub fn close_minute(&mut self, mut name: impl FnMut(&App) -> String) {
        self.sample_apps();
        let t = now();
        let pct = self.sum.map(|v| v / self.count.max(1) as f32);
        self.minutes.push_back(Minute { at: t, pct });
        while self.minutes.len() > 60 {
            self.minutes.pop_front();
        }
        for kind in 0..3 {
            if pct[kind] < SLOW[kind] {
                continue;
            }
            let used = &self.used;
            let score = |a: &App| match kind {
                CPU => used.get(&a.key).map_or(0, |u| u.0),
                MEM => a.mem,
                _ => used.get(&a.key).map_or(0, |u| u.1),
            };
            let app = self.apps.iter().max_by_key(|a| score(a)).filter(|a| score(a) > 0).map(&mut name).unwrap_or_default();
            note(&mut self.events, kind, t, pct[kind], app);
        }
        self.used.clear();
        (self.sum, self.count, self.minute_at) = ([0.0; 3], 0, t);
    }

    /// Reads every process in one call and adds them up per app.
    pub fn sample_apps(&mut self) {
        let t = now();
        let mut buf: Vec<u64> = Vec::new();
        let mut size = 1 << 20;
        loop {
            buf.resize(size / 8, 0);
            let mut got = 0;
            let status = unsafe { NtQuerySystemInformation(5, buf.as_mut_ptr() as _, size as u32, &mut got) };
            if status >= 0 {
                break;
            }
            if status as u32 != 0xC0000004 || size > 64 << 20 {
                return;
            }
            size = (got as usize + (256 << 10)).max(size) & !7;
        }

        let span = (t - self.procs_at).max(1);
        let have_last = !self.procs_last.is_empty();
        let mut next = HashMap::with_capacity(self.procs_last.len() + 16);
        let mut apps: HashMap<String, App> = HashMap::new();
        let base = buf.as_ptr() as *const u8;
        let mut at = 0usize;
        loop {
            // Offsets of SYSTEM_PROCESS_INFORMATION on 64-bit Windows.
            let p = unsafe { base.add(at) };
            let u32_at = |o: usize| unsafe { (p.add(o) as *const u32).read_unaligned() };
            let u64_at = |o: usize| unsafe { (p.add(o) as *const u64).read_unaligned() };
            let pid = u64_at(80) as u32;
            if pid != 0 {
                let len = (u32_at(56) & 0xFFFF) as usize / 2;
                let name = u64_at(64) as *const u16;
                let file = if name.is_null() || len == 0 {
                    "System".into()
                } else {
                    String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(name, len) })
                };
                let key = file.to_lowercase();
                let key = key.strip_suffix(".exe").unwrap_or(&key).to_string();
                let created = u64_at(32) as i64;
                let cpu = u64_at(40) + u64_at(48);
                let io = u64_at(232).wrapping_add(u64_at(240));
                let (dcpu, dio) = match self.procs_last.get(&pid) {
                    Some(l) if l.0 == created => (cpu.saturating_sub(l.1), io.saturating_sub(l.2)),
                    _ if have_last => (cpu, io), // started since the last look
                    _ => (0, 0),
                };
                next.insert(pid, (created, cpu, io));
                if dcpu > 0 || dio > 0 {
                    let u = self.used.entry(key.clone()).or_default();
                    u.0 += dcpu;
                    u.1 += dio;
                }
                let a = apps.entry(key.clone()).or_insert_with(|| App { key, service: true, ..Default::default() });
                a.cpu += dcpu as f32 / (span as f32 * 1e4 * self.sys.cores.max(1) as f32) * 100.0;
                a.io += (dio as f32 * 1000.0 / span as f32) as u64;
                a.mem += u64_at(8);
                a.private += u64_at(200);
                a.handles += u32_at(96);
                a.procs.push((pid, created));
                a.service &= u32_at(100) == 0;
            }
            match u32_at(0) {
                0 => break,
                n => at += n as usize,
            }
        }
        self.sys.processes = next.len() as u32;
        self.procs_last = next;
        self.procs_at = t;
        self.apps = apps.into_values().collect();
    }

    /// Average of the last few seconds, so that one short spike does not change the advice.
    pub fn smooth(&self) -> [f32; 3] {
        let last = self.recent.back().map_or(0, |r| r.0);
        let near: Vec<_> = self.recent.iter().filter(|r| last - r.0 <= 8_000).collect();
        std::array::from_fn(|i| near.iter().map(|r| r.1[i]).sum::<f32>() / near.len().max(1) as f32)
    }

    /// Reserved memory that belongs to no process and not to the Windows core.
    pub fn unowned(&self) -> u64 {
        let owned: u64 = self.apps.iter().map(|a| a.private).sum();
        self.sys.commit.saturating_sub(owned + self.sys.kernel)
    }
}

/// Adds a slow minute to the log, or extends the entry it continues.
fn note(events: &mut Vec<Event>, kind: usize, t: u64, pct: f32, app: String) {
    if let Some(e) = events.iter_mut().rev().find(|e| e.kind == kind) {
        let end = e.start + e.minutes as u64 * MINUTE;
        if t < end + 3 * MINUTE {
            e.minutes = ((t - e.start) as f32 / MINUTE as f32).round() as u32;
            if pct >= e.peak {
                (e.peak, e.app) = (pct, app);
            }
            return;
        }
    }
    events.push(Event { kind, start: t.saturating_sub(MINUTE), minutes: 1, clock: clock(), peak: pct, app });
    if events.len() > 30 {
        events.remove(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_slow_minutes_and_separates_later_ones() {
        let mut e = Vec::new();
        for i in 1..=5 {
            note(&mut e, CPU, i * MINUTE, 86.0 + i as f32, format!("app{i}"));
        }
        assert_eq!((e.len(), e[0].minutes, e[0].app.as_str()), (1, 5, "app5"));
        note(&mut e, MEM, 6 * MINUTE, 95.0, "m".into());
        note(&mut e, CPU, 20 * MINUTE, 99.0, "late".into());
        assert_eq!((e.len(), e[2].minutes), (3, 1));
    }

    #[test]
    fn a_slow_minute_is_logged_with_the_app_behind_it() {
        let mut m = Monitor::new();
        m.sample_apps();
        std::thread::sleep(std::time::Duration::from_millis(50));
        (m.sum, m.count) = ([95.0 * 12.0, 97.0 * 12.0, 40.0 * 12.0], 12);
        m.close_minute(|a| a.key.clone());
        let kinds: Vec<_> = m.events.iter().map(|e| (e.kind, e.peak.round() as i32, e.minutes)).collect();
        assert_eq!(kinds, [(CPU, 95, 1), (MEM, 97, 1)]);
        let biggest = m.apps.iter().max_by_key(|a| a.mem).unwrap();
        assert_eq!(m.events[1].app, biggest.key);
        assert!(m.apps.iter().any(|a| a.key == m.events[0].app));
        assert_eq!((m.minutes.len(), m.count, m.used.len()), (1, 0, 0));
    }

    #[test]
    fn matches_the_official_memory_figures() {
        use windows_sys::Win32::System::ProcessStatus::{GetPerformanceInfo, PERFORMANCE_INFORMATION};
        let m = Monitor::new();
        let mut p: PERFORMANCE_INFORMATION = unsafe { zeroed() };
        unsafe { GetPerformanceInfo(&mut p, size_of::<PERFORMANCE_INFORMATION>() as u32) };
        let near = |a: u64, pages: usize| a.abs_diff(pages as u64 * 4096) < 512 << 20;
        assert!(near(m.sys.commit, p.CommitTotal) && near(m.sys.commit_limit, p.CommitLimit));
        assert!(near(m.sys.kernel, p.KernelTotal) && near(m.sys.mem_free, p.PhysicalAvailable));
        assert!(near(m.sys.mem_total, p.PhysicalTotal));
    }

    #[test]
    fn reads_this_pc() {
        let mut m = Monitor::new();
        m.sample_apps();
        std::thread::sleep(std::time::Duration::from_millis(300));
        m.sample();
        m.sample_apps();
        assert!(m.sys.mem_total > 1 << 30 && m.sys.mem_free < m.sys.mem_total);
        assert!(m.sys.commit <= m.sys.commit_limit && m.sys.processes > 10);
        assert!(m.sys.pct.iter().all(|p| (0.0..=100.0).contains(p)));
        let me = m.apps.iter().find(|a| a.procs.iter().any(|p| p.0 == std::process::id())).unwrap();
        assert!(me.mem > 0 && !me.service);
        assert!(m.apps.iter().map(|a| a.cpu).sum::<f32>() <= 110.0);
        assert!(!m.drives.is_empty());
    }
}
