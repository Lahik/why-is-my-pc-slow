//! Only in builds with `--features demo`: draws the real panel with made-up data into a file.
//! Usage: why-is-my-pc-slow --render <busy|calm> <tab 0-2> <dark|light> <none|close|force> <out.bgra>

use crate::analyse::*;
use crate::apps::Infos;
use crate::gfx::Canvas;
use crate::monitor::*;
use crate::ui::*;

const GB: u64 = 1 << 30;

pub fn run() -> bool {
    let a: Vec<String> = std::env::args().collect();
    if a.get(1).map(String::as_str) == Some("--tray-icon") {
        // --tray-icon <size> <out.bgra>
        let size: i32 = a[2].parse().unwrap();
        let mut c = Canvas::new(size, size, 1.0);
        tray_bars(&mut c, &[(size / 3, DARK.green), (size * 9 / 10, DARK.red), (size * 6 / 10, DARK.amber)]);
        let raw: Vec<u8> = c.pixels().iter().flat_map(|p| p.to_le_bytes()).collect();
        std::fs::write(&a[3], raw).unwrap();
        return true;
    }
    if a.get(1).map(String::as_str) == Some("--mini") {
        // --mini <h|v> <details 0|1> <dark|light> <busy|calm> <out.bgra>, prints the size
        let look = MiniLook { on: true, vertical: a[2] == "v", show: [true; 3], details: a[3] == "1" };
        let pct = if a[5] == "busy" { [38.0, 93.0, 12.0] } else { [7.0, 52.0, 1.0] };
        let sys = Sys { pct, mem_free: GB + GB / 8, disk_bytes: 14 << 20, ..Default::default() };
        let scale: f32 = std::env::var("DEMO_SCALE").ok().and_then(|s| s.parse().ok()).unwrap_or(2.0);
        let (w, h) = mini_size(&look);
        let mut c = Canvas::new((w * scale).ceil() as i32, (h * scale).ceil() as i32, scale);
        draw_mini(&mut c, &look, &sys, a[4] == "light", false);
        let mut raw: Vec<u8> = [c.w, c.h].iter().flat_map(|v| v.to_le_bytes()).collect();
        raw.extend(c.pixels().iter().flat_map(|p| p.to_le_bytes()));
        std::fs::write(&a[6], raw).unwrap();
        return true;
    }
    if a.get(1).map(String::as_str) != Some("--render") {
        return false;
    }
    let scale: f32 = std::env::var("DEMO_SCALE").ok().and_then(|s| s.parse().ok()).unwrap_or(2.0);
    let busy = a[2] == "busy";
    let t = 10_000_000_000u64;
    let mut mon = Monitor::default();
    mon.sys = Sys {
        pct: if busy { [38.0, 93.0, 12.0] } else { [7.0, 52.0, 1.0] },
        mem_total: 16 * GB,
        mem_free: if busy { GB + GB / 8 } else { 7 * GB + GB / 2 },
        commit: if busy { 25 * GB } else { 12 * GB },
        commit_limit: 32 * GB,
        kernel: GB,
        processes: 287,
        disk_bytes: 14 << 20,
        disk_name: "C:".into(),
        cores: 8,
        uptime: if busy { 9 * 86_400_000 } else { 5 * 3_600_000 },
        ..Default::default()
    };
    let wave = |x: f32, seed: f32| (x * 0.9 + seed).sin() * 0.5 + (x * 2.3 + seed * 2.0).sin() * 0.3 + (x * 5.1 + seed).sin() * 0.2;
    for i in 0..=180u64 {
        let x = i as f32 / 9.0;
        let near = mon.sys.pct;
        let v = [near[0] + wave(x, 1.0) * near[0] * 0.55 * (1.0 - i as f32 / 200.0), near[1] - (180 - i) as f32 * 0.05 + wave(x, 3.0), near[2] + wave(x, 5.0).max(-0.2) * 14.0];
        mon.recent.push_back((t - (180 - i) * 1000, v.map(|p| p.clamp(0.5, 100.0))));
    }
    for i in 0..60u64 {
        let x = i as f32 / 5.0;
        let hump = (-(i as f32 - 24.0).powi(2) / 18.0).exp();
        let v = if busy {
            [22.0 + wave(x, 2.0) * 9.0 + hump * 70.0, 61.0 + i as f32 * 0.54 + wave(x, 4.0), 7.0 + wave(x, 7.0) * 5.0 + hump * 30.0]
        } else {
            [8.0 + wave(x, 2.0) * 4.0, 50.0 + wave(x, 4.0) * 2.0, 3.0 + wave(x, 7.0) * 2.0]
        };
        mon.minutes.push_back(Minute { at: t - (59 - i) * 60_000 - 20_000, pct: v.map(|p| p.clamp(0.5, 100.0)) });
    }
    if busy {
        let e = |kind, clock: &str, minutes, peak, app: &str| Event { kind, start: 0, minutes, clock: clock.into(), peak, app: app.into() };
        mon.events = vec![
            e(DISK, "09:12", 4, 97.0, "Windows virus protection"),
            e(CPU, "10:31", 6, 94.0, "Video Editor"),
            e(MEM, "10:58", 8, 94.0, "Web Browser"),
        ];
    }
    mon.drives = vec![Drive { letter: 'C', free: 96 * GB, total: 476 * GB }, Drive { letter: 'D', free: 512 * GB, total: 931 * GB }];

    let mut known = Vec::new();
    #[rustfmt::skip]
    let list = [
        ("browser", "Web Browser", 6.2, 4710, 610, 34, true), ("video", "Video Editor", 18.4, 2890, 8200, 5, true),
        ("code", "Code Editor", 3.1, 1840, 340, 19, true), ("chat", "Team Chat", 1.2, 910, 42, 8, true),
        ("music", "Music Player", 0.6, 420, 120, 5, true), ("svchost", "Windows services", 0.9, 690, 88, 82, false),
        ("msmpeng", "Windows virus protection", 2.4, 310, 1900, 1, false), ("mail", "Mail", 0.0, 280, 0, 3, true),
        ("explorer", "Windows desktop and folders", 0.4, 190, 0, 1, false), ("sync", "Cloud Backup", 0.3, 170, 260, 2, true),
        ("dwm", "Windows desktop display", 1.6, 120, 0, 1, false), ("notes", "Notes", 0.0, 95, 0, 1, true),
    ];
    for (key, name, cpu, mb, kb, n, closable) in list {
        let part = if busy { 1.0 } else { 0.35 };
        let app = App {
            key: key.into(), cpu: cpu * part, mem: (mb as f32 * part) as u64 * (1 << 20), private: (mb as f32 * part * 1.5) as u64 * (1 << 20),
            io: kb * 1024, handles: 900, procs: vec![(1, 1); n], service: false,
        };
        mon.apps.push(app.clone());
        known.push(Known { app, name: name.into(), closable });
    }
    let findings = analyse(&Facts { sys: &mon.sys, pct: mon.smooth(), unowned: mon.unowned(), drives: &mon.drives, hung: &[], apps: &known });
    let mut ui = Ui::new();
    ui.tab = a[3].parse().unwrap();
    ui.light = a[4] == "light";
    ui.autostart = true;
    ui.mini.on = true;
    let dialog = |title: &str, text: &str, button, force| Some(Dialog { key: "video".into(), title: title.into(), text: text.into(), button, force: if force { vec![(1, 1)] } else { vec![] } });
    ui.dialog = match a[5].as_str() {
        "close" => dialog("Close Video Editor?", "This closes its window. The app is asked to close normally, so it can still ask you to save your work.", "Close it", false),
        "force" => dialog("Video Editor is still running", "It may be waiting for you to save something, or it keeps running in the background. Look at its window first. Forcing it to close ends it at once, and unsaved work is lost.", "Force close", true),
        _ => None,
    };
    let (w, h) = (((WIDTH + 2.0 * MARGIN) * scale).ceil() as i32, ((HEIGHT + 2.0 * MARGIN) * scale).ceil() as i32);
    let mut c = Canvas::new(w, h, scale);
    ui.draw(&mut c, &View { mon: &mon, known: &known, findings: &findings, infos: &Infos::default(), now: t });
    // An optional last argument scrolls the tab, which needs a first drawing to know its length.
    if let Some(d) = a.get(7) {
        ui.scroll_by(d.parse().unwrap());
        ui.draw(&mut c, &View { mon: &mon, known: &known, findings: &findings, infos: &Infos::default(), now: t });
    }
    let raw: Vec<u8> = c.pixels().iter().flat_map(|p| p.to_le_bytes()).collect();
    std::fs::write(&a[6], raw).unwrap();
    true
}
