//! Turns the figures into plain sentences: what is slowing the PC down and what to do about it.

use crate::monitor::*;

#[derive(Clone, Copy, PartialEq, PartialOrd, Debug)]
pub enum Level {
    Info,
    Warn,
    Bad,
}

#[derive(Clone, Debug)]
pub struct Finding {
    pub level: Level,
    pub title: String,
    pub detail: String,
    pub tip: String,
    /// Key of an app that can be closed to help.
    pub close: Option<String>,
}

/// An app with the readable name and whether the user may close it.
pub struct Known {
    pub app: App,
    pub name: String,
    pub closable: bool,
}

pub struct Facts<'a> {
    pub sys: &'a Sys,
    pub pct: [f32; 3],
    pub unowned: u64,
    pub drives: &'a [Drive],
    pub hung: &'a [String],
    pub apps: &'a [Known],
}

const GB: u64 = 1 << 30;

/// Readable size. The space cannot be broken, so a number stays with its unit.
pub fn bytes(b: u64) -> String {
    let mb = b as f64 / (1 << 20) as f64;
    if mb >= 10_240.0 {
        format!("{:.0}\u{A0}GB", mb / 1024.0)
    } else if mb >= 1000.0 {
        format!("{:.1}\u{A0}GB", mb / 1024.0)
    } else if mb >= 10.0 || b == 0 {
        format!("{mb:.0}\u{A0}MB")
    } else if mb >= 1.0 {
        format!("{mb:.1}\u{A0}MB")
    } else {
        format!("{:.0}\u{A0}KB", (mb * 1024.0).ceil())
    }
}

pub fn duration(minutes: u64) -> String {
    match minutes {
        0..=59 => format!("{minutes} min"),
        60..=2879 => format!("{} h {} min", minutes / 60, minutes % 60),
        _ => format!("{} days", minutes / 1440),
    }
}

/// Programs that belong to Windows and are normally busy only for a while.
fn passing(key: &str) -> Option<&'static str> {
    Some(match key {
        "msmpeng" => "This is the Windows virus scan. It slows down by itself when the scan is finished.",
        "tiworker" | "trustedinstaller" | "wuauclt" | "mousocoreworker" => {
            "Windows is installing updates. Let it finish, then restart."
        }
        "searchindexer" | "searchprotocolhost" => "Windows is indexing files for search. It stops when it is done.",
        "compattelrunner" => "Windows is running a scheduled check. It stops by itself.",
        "wmiprvse" => "Another program is asking Windows for a lot of system information. Restarting the PC usually ends it.",
        _ => return None,
    })
}

fn advice(k: &Known) -> String {
    if let Some(t) = passing(&k.app.key) {
        t.into()
    } else if k.closable {
        format!("Close {} if you do not need it, or wait for it to finish.", k.name)
    } else {
        "This is part of Windows or a background service. If it stays busy, restart the PC.".into()
    }
}

pub fn analyse(f: &Facts) -> Vec<Finding> {
    let s = f.sys;
    let mut out = Vec::new();
    let top = |score: &dyn Fn(&App) -> f64| {
        f.apps.iter().max_by(|a, b| score(&a.app).total_cmp(&score(&b.app))).filter(|k| score(&k.app) > 0.0)
    };
    let closable = |k: Option<&Known>| k.filter(|k| k.closable).map(|k| k.app.key.clone());

    for name in f.hung {
        let app = f.apps.iter().find(|k| &k.app.key == name);
        let shown = app.map_or(name.as_str(), |k| &k.name);
        out.push(Finding {
            level: Level::Bad,
            title: format!("{shown} is not responding"),
            detail: "Its window has stopped reacting to clicks.".into(),
            tip: "Give it a minute. If it stays frozen, close it.".into(),
            close: closable(app),
        });
    }

    let mem = f.pct[MEM];
    let swapping = s.page_reads > 500.0;
    if s.mem_total > 0 && mem >= 80.0 {
        let big = f.apps.iter().filter(|k| k.closable).max_by_key(|k| k.app.mem);
        let level = if mem >= SLOW[MEM] || mem >= 88.0 && swapping { Level::Bad } else { Level::Warn };
        let mut detail = format!("Only {} of {} is free.", bytes(s.mem_free), bytes(s.mem_total));
        if let Some(b) = big {
            detail += &format!(" {} uses the most, {}.", b.name, bytes(b.app.mem));
        }
        if swapping && level == Level::Bad {
            detail += " Windows keeps reading memory back from the disk, which causes short freezes.";
        }
        let mut tip = String::from("Close apps, windows or browser tabs you are not using.");
        if s.mem_total <= 9 * GB {
            tip += " If this happens every day, more memory is the best upgrade.";
        }
        out.push(Finding {
            level,
            title: if level == Level::Bad { "Memory is almost full" } else { "Memory is getting full" }.into(),
            detail,
            tip,
            close: closable(big),
        });
    }

    let cpu = f.pct[CPU];
    if let Some(k) = top(&|a| a.cpu as f64) {
        if cpu >= 60.0 {
            let bad = cpu >= SLOW[CPU];
            out.push(Finding {
                level: if bad { Level::Bad } else { Level::Warn },
                title: if bad { "The processor is at its limit" } else { "The processor is busy" }.into(),
                detail: format!("It is {cpu:.0}% busy. {} uses the most, {:.0}%.", k.name, k.app.cpu),
                tip: advice(k),
                close: closable(Some(k)),
            });
        } else if k.app.cpu >= 20.0 {
            out.push(Finding {
                level: Level::Info,
                title: format!("{} is working hard", k.name),
                detail: format!("It uses {:.0}% of the processor. This can also make the fan louder.", k.app.cpu),
                tip: advice(k),
                close: closable(Some(k)),
            });
        }
    }

    let disk = f.pct[DISK];
    if disk >= 60.0 {
        let bad = disk >= SLOW[DISK];
        let mut detail = format!("Disk {} is {disk:.0}% busy.", s.disk_name).replace("  ", " ");
        let who = top(&|a| a.io as f64);
        if let Some(k) = who.filter(|k| k.app.io > 1 << 20) {
            detail += &format!(" {} is reading and writing the most.", k.name);
        }
        if s.disk_hdd {
            detail += " It is a hard disk, which is much slower than an SSD.";
        }
        out.push(Finding {
            level: if bad { Level::Bad } else { Level::Warn },
            title: if bad { "The disk cannot keep up" } else { "The disk is busy" }.into(),
            detail,
            tip: who.map_or("Wait for copies, downloads or updates to finish.".into(), advice),
            close: closable(who),
        });
    }

    let hog = f.apps.iter().filter(|k| k.app.handles > 30_000 && k.app.key != "system").max_by_key(|k| k.app.handles);
    let reserved = s.commit as f32 * 100.0 / s.commit_limit.max(1) as f32;
    let hidden = f.unowned > 8 * GB && f.unowned * 4 > s.commit;
    if reserved >= 90.0 {
        out.push(Finding {
            level: Level::Bad,
            title: "Windows is running out of memory to hand out".into(),
            detail: format!("Apps have reserved {} of {}. At the limit, apps can crash.", bytes(s.commit), bytes(s.commit_limit)),
            tip: "Save your work, close large apps and restart the PC.".into(),
            close: None,
        });
    }
    if hidden {
        let mut detail = format!("{} of reserved memory belongs to no app in the list.", bytes(f.unowned));
        if let Some(k) = hog {
            detail += &format!(" {} holds {} open items, far more than normal, so it may be the cause.", k.name, k.app.handles);
        }
        out.push(Finding {
            level: if reserved >= 75.0 { Level::Warn } else { Level::Info },
            title: "Something is holding memory out of sight".into(),
            detail,
            tip: "Restart the PC to free it. If it comes back, update or remove the program behind it.".into(),
            close: None,
        });
    } else if let Some(k) = hog {
        out.push(Finding {
            level: Level::Info,
            title: format!("{} may have a leak", k.name),
            detail: format!("It holds {} open items. Most programs hold a few thousand.", k.app.handles),
            tip: "Restart it or look for an update.".into(),
            close: closable(Some(k)),
        });
    }

    let system = std::env::var("SystemDrive").ok().and_then(|d| d.chars().next()).unwrap_or('C');
    for d in f.drives.iter().filter(|d| d.letter == system && d.total > 0) {
        let tight = d.free < 5 * GB;
        if tight || d.free < 15 * GB && d.free * 10 < d.total {
            out.push(Finding {
                level: if tight { Level::Bad } else { Level::Warn },
                title: format!("Drive {}: is almost full", d.letter),
                detail: format!("{} of {} is free. Windows needs room for updates and temporary files.", bytes(d.free), bytes(d.total)),
                tip: "Open Windows Settings > System > Storage to see what takes the space.".into(),
                close: None,
            });
        }
    }

    if s.saver {
        out.push(Finding {
            level: Level::Warn,
            title: "Battery saver is on".into(),
            detail: "Windows limits speed and background work to save power.".into(),
            tip: "Plug in the charger or turn battery saver off.".into(),
            close: None,
        });
    }

    let days = s.uptime / 86_400_000;
    if days >= 7 {
        out.push(Finding {
            level: Level::Info,
            title: format!("No restart for {days} days"),
            detail: "Small leaks and leftover processes add up over time.".into(),
            tip: "Choose Restart, not Shut down. Shutting down can keep part of Windows as it was.".into(),
            close: None,
        });
    }

    out.sort_by(|a, b| b.level.partial_cmp(&a.level).unwrap());
    out
}

/// The headline at the top of the panel.
pub fn verdict(f: &[Finding]) -> (Option<Level>, String, String) {
    let causes = f.iter().filter(|x| x.level > Level::Info).count();
    match f.first() {
        Some(x) if x.level > Level::Info => {
            let more = match causes {
                1 => "Most likely reason if your PC feels slow".into(),
                2 => "and 1 more thing to look at".into(),
                n => format!("and {} more things to look at", n - 1),
            };
            (Some(x.level), x.title.clone(), more)
        }
        _ => (None, "Your PC looks fine".into(), "Nothing is slowing it down right now".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn calm() -> Sys {
        Sys { mem_total: 16 * GB, mem_free: 9 * GB, commit: 10 * GB, commit_limit: 32 * GB, cores: 8, ..Default::default() }
    }
    fn app(key: &str, cpu: f32, mem: u64, closable: bool) -> Known {
        Known { app: App { key: key.into(), cpu, mem, ..Default::default() }, name: key.to_uppercase(), closable }
    }
    fn run(sys: &Sys, pct: [f32; 3], apps: &[Known], unowned: u64, hung: &[String]) -> Vec<Finding> {
        analyse(&Facts { sys, pct, unowned, drives: &[], hung, apps })
    }

    #[test]
    fn quiet_pc_has_no_findings() {
        let f = run(&calm(), [5.0, 44.0, 1.0], &[app("a", 2.0, GB, true)], 0, &[]);
        assert!(f.is_empty());
        assert_eq!(verdict(&f).0, None);
    }

    #[test]
    fn full_memory_names_the_biggest_app_that_can_be_closed() {
        let apps = [app("dwm", 0.0, 9 * GB, false), app("chrome", 0.0, 4 * GB, true)];
        let f = run(&calm(), [5.0, 95.0, 1.0], &apps, 0, &[]);
        assert_eq!((f[0].level, f[0].close.as_deref()), (Level::Bad, Some("chrome")));
        assert!(f[0].detail.contains("CHROME uses the most, 4.0\u{A0}GB"));
    }

    #[test]
    fn virus_scan_is_explained_and_not_offered_for_closing() {
        let f = run(&calm(), [92.0, 44.0, 1.0], &[app("msmpeng", 70.0, GB, false)], 0, &[]);
        assert!(f[0].tip.contains("virus scan") && f[0].close.is_none());
    }

    #[test]
    fn disk_hidden_memory_saver_uptime_and_hung() {
        let mut s = calm();
        (s.commit, s.disk_name, s.disk_hdd, s.saver, s.uptime) = (30 * GB, "D:".into(), true, true, 10 * 86_400_000);
        let mut leak = app("leaky", 0.0, 1, false);
        leak.app.handles = 64_000;
        let f = run(&s, [5.0, 44.0, 97.0], &[leak], 20 * GB, &["leaky".into()]);
        let has = |t: &str| f.iter().any(|x| x.title.contains(t) || x.detail.contains(t));
        for t in ["not responding", "cannot keep up", "hard disk", "hand out", "out of sight", "64000 open", "Battery saver", "10 days"] {
            assert!(has(t), "missing: {t}");
        }
        assert!(f.windows(2).all(|w| w[0].level >= w[1].level));
    }

    #[test]
    fn small_system_drive() {
        let d = [Drive { letter: 'C', free: 3 * GB, total: 200 * GB }];
        std::env::set_var("SystemDrive", "C:");
        let f = analyse(&Facts { sys: &calm(), pct: [0.0; 3], unowned: 0, drives: &d, hung: &[], apps: &[] });
        assert!(f[0].title.contains("almost full") && f[0].level == Level::Bad);
    }

    #[test]
    fn readable_numbers() {
        assert_eq!(bytes(1500 << 20), "1.5\u{A0}GB");
        assert_eq!(bytes(24 * GB), "24\u{A0}GB");
        assert_eq!(bytes(300 << 10), "300\u{A0}KB");
        assert_eq!(duration(192), "3 h 12 min");
        assert_eq!(duration(14_670), "10 days");
    }
}
