//! Draws the panel and remembers what can be clicked. It knows nothing about windows or processes.

use crate::analyse::*;
use crate::apps::Infos;
use crate::gfx::*;
use crate::monitor::*;

pub const WIDTH: f32 = 420.0;
pub const HEIGHT: f32 = 620.0;
/// Room for the shadow on every side.
pub const MARGIN: f32 = 12.0;
const PAD: f32 = 16.0;
const TOP: f32 = 214.0;
const FOOT: f32 = 42.0;
const ROW: f32 = 46.0;

pub struct Theme {
    bg: u32,
    card: u32,
    hover: u32,
    line: u32,
    text: u32,
    muted: u32,
    faint: u32,
    pub green: u32,
    pub amber: u32,
    pub red: u32,
    blue: u32,
    on: u32,
}

pub const DARK: Theme = Theme {
    bg: 0x1B1C20, card: 0x25262B, hover: 0x32343B, line: 0x393B43, text: 0xF3F3F6, muted: 0xA9ACB6, faint: 0x83868F,
    green: 0x46D17A, amber: 0xFFA030, red: 0xFF6464, blue: 0x5AA8FF, on: 0x10131A,
};
pub const LIGHT: Theme = Theme {
    bg: 0xF6F6F8, card: 0xFFFFFF, hover: 0xE6E7EC, line: 0xD9DAE0, text: 0x1B1C20, muted: 0x595C66, faint: 0x6E717B,
    green: 0x12803E, amber: 0xB05A00, red: 0xC62B2B, blue: 0x1A68C4, on: 0xFFFFFF,
};

#[derive(Clone, PartialEq, Debug)]
pub enum Action {
    Tab(usize),
    Sort(usize),
    Close(String),
    Confirm,
    Cancel,
    Pin,
    Hide,
    Autostart,
    Mini,
    Vertical(bool),
    Show(usize),
    Details,
    Dismiss,
    /// A surface that only highlights or blocks clicks behind it.
    Nothing(String),
}

/// How the mini bar looks.
#[derive(Clone, Copy, PartialEq)]
pub struct MiniLook {
    pub on: bool,
    pub vertical: bool,
    /// Processor, memory, disk.
    pub show: [bool; 3],
    /// Small extra text, such as free memory.
    pub details: bool,
}

pub struct Dialog {
    pub key: String,
    pub title: String,
    pub text: String,
    pub button: &'static str,
    /// Exactly the processes that will be ended at once. Empty when the app is only asked to close.
    pub force: Vec<(u32, i64)>,
}

pub struct Ui {
    pub tab: usize,
    pub sort: usize,
    pub scroll: [f32; 4],
    pub mini: MiniLook,
    pub hover: Option<Action>,
    pub dialog: Option<Dialog>,
    pub toast: Option<(String, u64)>,
    pub pinned: bool,
    pub autostart: bool,
    pub light: bool,
    pub height: f32,
    hits: Vec<(Box2, Action)>,
    content: f32,
    order: Vec<String>,
    /// Apps whose icon was missing in the last drawing.
    pub want_icons: Vec<String>,
}

pub struct View<'a> {
    pub mon: &'a Monitor,
    pub known: &'a [Known],
    pub findings: &'a [Finding],
    pub infos: &'a Infos,
    pub now: u64,
}

impl Ui {
    pub fn new() -> Ui {
        Ui {
            tab: 0, sort: MEM, scroll: [0.0; 4], hover: None,
            mini: MiniLook { on: false, vertical: false, show: [true; 3], details: true }, dialog: None, toast: None, pinned: false, autostart: false,
            light: false, height: HEIGHT, hits: Vec::new(), content: 0.0, order: Vec::new(), want_icons: Vec::new(),
        }
    }

    pub fn theme(&self) -> &'static Theme {
        if self.light { &LIGHT } else { &DARK }
    }

    /// `x` and `y` in 96-DPI units from the corner of the window.
    pub fn hit(&self, x: f32, y: f32) -> Option<&Action> {
        self.hits.iter().rev().find(|h| h.0.has(x, y)).map(|h| &h.1)
    }

    pub fn is_header(&self, y: f32) -> bool {
        y < MARGIN + 62.0
    }

    pub fn scroll_by(&mut self, d: f32) {
        let max = (self.content - (self.height - TOP - FOOT)).max(0.0);
        self.scroll[self.tab] = (self.scroll[self.tab] + d).clamp(0.0, max);
    }

    fn on(&self, a: &Action) -> bool {
        self.hover.as_ref() == Some(a)
    }

    fn color(&self, level: Option<Level>) -> u32 {
        let t = self.theme();
        match level {
            None => t.green,
            Some(Level::Info) => t.blue,
            Some(Level::Warn) => t.amber,
            Some(Level::Bad) => t.red,
        }
    }

    pub fn draw(&mut self, c: &mut Canvas, v: &View) {
        let t = self.theme();
        self.hits.clear();
        self.want_icons.clear();
        c.set_clip(None);
        c.clear(t.bg);
        let panel = Box2::new(MARGIN, MARGIN, WIDTH, self.height);
        self.header(c, v);
        self.tiles(c, v);
        self.tabs(c);

        let area = Box2::new(MARGIN, MARGIN + TOP, WIDTH, self.height - TOP - FOOT);
        c.set_clip(Some(area));
        let top = area.y - self.scroll[self.tab];
        let end = match self.tab {
            0 => self.reasons(c, v, top, area),
            1 => self.apps(c, v, top, area),
            2 => self.history(c, v, top, area),
            _ => self.options(c, top, area),
        };
        self.content = end - top;
        let max = (self.content - area.h).max(0.0);
        if self.scroll[self.tab] > max {
            // The content got shorter since the last drawing.
            self.scroll[self.tab] = max;
            return self.draw(c, v);
        }
        if max > 0.0 {
            let h = (area.h * area.h / self.content).max(30.0);
            let y = area.y + (area.h - h) * self.scroll[self.tab] / max;
            c.fill(Box2::new(area.x + area.w - 6.0, y, 3.0, h), 1.5, t.faint, 0.6);
        }
        c.set_clip(None);
        self.footer(c);
        self.toast(c, v.now);
        self.confirm(c, panel);
        c.outline(panel, 12.0, t.line);
        c.finish(panel, 12.0, MARGIN);
    }

    fn button(&mut self, c: &mut Canvas, b: Box2, glyph: &str, a: Action, color: u32) {
        if self.on(&a) {
            c.fill(b, 6.0, self.theme().hover, 1.0);
        }
        c.text(glyph, b, 12.0, Font::Icon, color, Align::Center);
        self.hits.push((b, a));
    }

    fn header(&mut self, c: &mut Canvas, v: &View) {
        let t = self.theme();
        let (level, title, sub) = verdict(v.findings);
        let color = self.color(level);
        let (x, y) = (MARGIN + PAD, MARGIN + 14.0);
        c.fill(Box2::new(x, y, 36.0, 36.0), 18.0, color, 0.18);
        let glyph = if level.is_none() { "\u{E73E}" } else { "\u{E7BA}" };
        c.text(glyph, Box2::new(x, y, 36.0, 36.0), 16.0, Font::Icon, color, Align::Center);
        let w = WIDTH - 2.0 * PAD - 48.0 - 66.0;
        // A long headline gets a smaller size instead of being cut off.
        let size = if c.text_width(&title, 16.0, Font::Bold) > w { 13.5 } else { 16.0 };
        c.text(&title, Box2::new(x + 48.0, y - 2.0, w, 22.0), size, Font::Bold, t.text, Align::Left);
        c.text(&sub, Box2::new(x + 48.0, y + 19.0, w, 18.0), 12.0, Font::Normal, t.muted, Align::Left);
        let r = MARGIN + WIDTH - 10.0;
        let (glyph, color) = if self.pinned { ("\u{E77A}", t.blue) } else { ("\u{E718}", t.muted) };
        self.button(c, Box2::new(r - 62.0, y, 30.0, 30.0), glyph, Action::Pin, color);
        self.button(c, Box2::new(r - 30.0, y, 30.0, 30.0), "\u{E8BB}", Action::Hide, t.muted);
    }

    fn tiles(&mut self, c: &mut Canvas, v: &View) {
        let t = self.theme();
        let s = &v.mon.sys;
        let w = (WIDTH - 2.0 * PAD - 16.0) / 3.0;
        let notes = [
            format!("{} threads", s.cores),
            format!("{} free", bytes(s.mem_free)),
            format!("{}/s", bytes(s.disk_bytes)),
        ];
        for i in 0..3 {
            let b = Box2::new(MARGIN + PAD + i as f32 * (w + 8.0), MARGIN + 64.0, w, 96.0);
            c.fill(b, 9.0, t.card, 1.0);
            if self.light {
                c.outline(b, 9.0, t.line);
            }
            let color = self.load_color(i, s.pct[i]);
            let name = ["Processor", "Memory", "Disk"][i];
            c.text(name, Box2::new(b.x + 11.0, b.y + 8.0, w - 22.0, 16.0), 11.5, Font::Normal, t.muted, Align::Left);
            let value = format!("{:.0}%", s.pct[i]);
            c.text(&value, Box2::new(b.x + 11.0, b.y + 23.0, 62.0, 28.0), 21.0, Font::Bold, t.text, Align::Left);
            c.text(&notes[i], Box2::new(b.x + 50.0, b.y + 30.0, w - 60.0, 18.0), 11.0, Font::Normal, t.muted, Align::Right);
            let line = Box2::new(b.x + 11.0, b.y + 58.0, w - 22.0, 28.0);
            let data = &v.mon.recent;
            c.chart(line, color, 0.28, |f| at_time(data, v.now, f).map(|p| p[i] / 100.0));
        }
    }

    fn load_color(&self, i: usize, pct: f32) -> u32 {
        load_color(self.theme(), i, pct)
    }

    fn tabs(&mut self, c: &mut Canvas) {
        let t = self.theme();
        let b = Box2::new(MARGIN + PAD, MARGIN + 172.0, WIDTH - 2.0 * PAD, 32.0);
        c.fill(b, 8.0, if self.light { t.hover } else { t.card }, 1.0);
        let w = (b.w - 6.0) / 3.0;
        for (i, name) in ["Why it's slow", "Apps", "History"].iter().enumerate() {
            let r = Box2::new(b.x + 3.0 + i as f32 * w, b.y + 3.0, w, 26.0);
            let a = Action::Tab(i);
            let active = self.tab == i;
            if active {
                c.fill(r, 6.0, if self.light { t.card } else { t.line }, 1.0);
            }
            let color = if active || self.on(&a) { t.text } else { t.muted };
            c.text(name, r, 12.5, if active { Font::Bold } else { Font::Normal }, color, Align::Center);
            self.hits.push((r, a));
        }
    }

    fn push(&mut self, b: Box2, area: &Box2, a: Action) {
        let b = b.cut(area);
        if b.w > 0.0 && b.h > 0.0 {
            self.hits.push((b, a));
        }
    }

    fn reasons(&mut self, c: &mut Canvas, v: &View, top: f32, area: Box2) -> f32 {
        let t = self.theme();
        let x = area.x + PAD;
        let w = WIDTH - 2.0 * PAD;
        let mut y = top + 2.0;
        if v.findings.is_empty() {
            c.text("\u{E73E}", Box2::new(x, y + 54.0, w, 44.0), 34.0, Font::Icon, t.green, Align::Center);
            c.text("Nothing is slowing your PC down", Box2::new(x, y + 108.0, w, 24.0), 15.0, Font::Bold, t.text, Align::Center);
            c.text("Was it slow earlier? Look under History.", Box2::new(x, y + 132.0, w, 20.0), 12.5, Font::Normal, t.muted, Align::Center);
            return y + 160.0;
        }
        for f in v.findings {
            let color = self.color(Some(f.level));
            let inner = w - 40.0;
            let dh = c.paragraph_height(&f.detail, inner, 12.5);
            let th = c.paragraph_height(&f.tip, inner - 20.0, 12.5);
            let name = f.close.as_ref().and_then(|k| v.known.iter().find(|n| &n.app.key == k));
            let h = 36.0 + dh + 8.0 + th + if name.is_some() { 42.0 } else { 0.0 } + 12.0;
            let b = Box2::new(x, y, w, h);
            c.fill(b, 9.0, t.card, 1.0);
            if self.light {
                c.outline(b, 9.0, t.line);
            }
            c.fill(Box2::new(x + 13.0, y + 16.0, 9.0, 9.0), 4.5, color, 1.0);
            c.text(&f.title, Box2::new(x + 30.0, y + 10.0, inner, 20.0), 13.5, Font::Bold, t.text, Align::Left);
            c.paragraph(&f.detail, Box2::new(x + 30.0, y + 32.0, inner, dh + 2.0), 12.5, t.muted);
            let ty = y + 32.0 + dh + 8.0;
            c.text("\u{EA80}", Box2::new(x + 30.0, ty + 1.0, 16.0, 16.0), 13.0, Font::Icon, t.green, Align::Left);
            c.paragraph(&f.tip, Box2::new(x + 50.0, ty, inner - 20.0, th + 2.0), 12.5, t.text);
            if let Some(k) = name {
                let label = format!("Close {}…", k.name);
                let bw = (c.text_width(&label, 12.0, Font::Bold) + 24.0).min(inner);
                let r = Box2::new(x + 30.0, ty + th + 10.0, bw, 28.0);
                let a = Action::Close(k.app.key.clone());
                c.fill(r, 6.0, if self.on(&a) { t.line } else { t.hover }, 1.0);
                c.text(&label, r.inset(6.0), 12.0, Font::Bold, t.text, Align::Center);
                self.push(r, &area, a);
            }
            y += h + 8.0;
        }
        y + 4.0
    }

    fn sorted<'a>(&mut self, known: &'a [Known]) -> Vec<&'a Known> {
        let sort = self.sort;
        let score = |k: &Known| match sort {
            CPU => k.app.cpu as f64,
            MEM => k.app.mem as f64,
            _ => k.app.io as f64,
        };
        let mut list: Vec<&Known> = known.iter().collect();
        list.sort_by(|a, b| score(b).total_cmp(&score(a)).then(b.app.mem.cmp(&a.app.mem)).then(a.app.key.cmp(&b.app.key)));
        // Rows must not jump away under the mouse, so keep the old order while pointing at the list.
        if matches!(&self.hover, Some(Action::Close(_)) | Some(Action::Nothing(_))) && !self.order.is_empty() {
            let old = &self.order;
            list.sort_by_key(|k| old.iter().position(|o| *o == k.app.key).unwrap_or(usize::MAX));
        }
        self.order = list.iter().map(|k| k.app.key.clone()).collect();
        list
    }

    fn apps(&mut self, c: &mut Canvas, v: &View, top: f32, area: Box2) -> f32 {
        let t = self.theme();
        let x = area.x + PAD;
        let w = WIDTH - 2.0 * PAD;
        // Right edges of the three number columns.
        let cols = [x + w - 170.0, x + w - 104.0, x + w - 32.0];
        c.text("App", Box2::new(x + 8.0, top, 80.0, 24.0), 11.5, Font::Normal, t.faint, Align::Left);
        for (i, name) in ["CPU", "Memory", "Read/write"].iter().enumerate() {
            let active = self.sort == i;
            let label = if active { format!("{name} \u{2193}") } else { name.to_string() };
            let r = Box2::new(cols[i] - 72.0, top, 72.0, 24.0);
            let color = if active { t.blue } else if self.on(&Action::Sort(i)) { t.text } else { t.faint };
            c.text(&label, r, 11.5, if active { Font::Bold } else { Font::Normal }, color, Align::Right);
            self.push(r, &area, Action::Sort(i));
        }
        let mut y = top + 26.0;
        for k in self.sorted(v.known) {
            let a = &k.app;
            if y + ROW < area.y || y > area.y + area.h {
                y += ROW;
                continue;
            }
            let b = Box2::new(x, y, w, ROW - 2.0);
            let row = Action::Nothing(a.key.clone());
            let close = Action::Close(a.key.clone());
            if self.on(&row) || self.on(&close) {
                c.fill(b, 7.0, t.card, 1.0);
            }
            self.push(b, &area, row);
            match v.infos.known(&a.key).and_then(|i| i.icon) {
                Some(i) if !i.is_null() => c.icon(i, x + 8.0, y + 11.0, 22.0),
                state => {
                    if state.is_none() {
                        self.want_icons.push(a.key.clone());
                    }
                    let r = Box2::new(x + 8.0, y + 11.0, 22.0, 22.0);
                    c.fill(r, 5.0, t.line, 1.0);
                    let first = k.name.chars().next().unwrap_or('?').to_string();
                    c.text(&first, r, 12.0, Font::Bold, t.muted, Align::Center);
                }
            }
            let nw = cols[0] - 40.0 - (x + 38.0);
            let n = a.procs.len();
            c.text(&k.name, Box2::new(x + 38.0, y + 5.0, nw, 18.0), 13.0, Font::Normal, t.text, Align::Left);
            let sub = if n == 1 { "1 process".into() } else { format!("{n} processes") };
            c.text(&sub, Box2::new(x + 38.0, y + 22.0, nw, 16.0), 11.0, Font::Normal, t.faint, Align::Left);
            let io = if a.io < 1024 { "–".into() } else { format!("{}/s", bytes(a.io)) };
            let cpu = if a.cpu < 0.1 { "0%".into() } else if a.cpu < 10.0 { format!("{:.1}%", a.cpu) } else { format!("{:.0}%", a.cpu) };
            for (i, value) in [cpu, bytes(a.mem), io].iter().enumerate() {
                let active = self.sort == i;
                let (font, color) = if active { (Font::Bold, t.text) } else { (Font::Normal, t.muted) };
                c.text(value, Box2::new(cols[i] - 72.0, y, 72.0, ROW - 2.0), 12.5, font, color, Align::Right);
            }
            let r = Box2::new(x + w - 28.0, y + 9.0, 26.0, 26.0);
            if k.closable {
                let hot = self.on(&close);
                if hot {
                    c.fill(r, 6.0, t.red, 0.2);
                }
                c.text("\u{E8BB}", r, 10.0, Font::Icon, if hot { t.red } else { t.faint }, Align::Center);
                self.push(r, &area, close);
            } else {
                c.text("\u{E72E}", r, 10.0, Font::Icon, t.faint, Align::Center);
            }
            y += ROW;
        }
        y + 6.0
    }

    fn history(&mut self, c: &mut Canvas, v: &View, top: f32, area: Box2) -> f32 {
        let t = self.theme();
        let x = area.x + PAD;
        let w = WIDTH - 2.0 * PAD;
        let m = v.mon;
        let heading = |c: &mut Canvas, y: f32, s: &str| {
            c.text(s, Box2::new(x, y, w, 22.0), 12.5, Font::Bold, t.text, Align::Left);
        };
        let mut y = top;
        heading(c, y, "Last hour");
        y += 26.0;
        for i in 0..3 {
            let b = Box2::new(x, y, w, 58.0);
            c.fill(b, 9.0, t.card, 1.0);
            if self.light {
                c.outline(b, 9.0, t.line);
            }
            c.text(["Processor", "Memory", "Disk"][i], Box2::new(x + 12.0, y + 9.0, 90.0, 18.0), 12.5, Font::Normal, t.text, Align::Left);
            let n = m.minutes.len();
            let note = if n == 0 {
                "Starts in a minute".into()
            } else {
                let avg = m.minutes.iter().map(|p| p.pct[i]).sum::<f32>() / n as f32;
                let peak = m.minutes.iter().map(|p| p.pct[i]).fold(0.0, f32::max);
                format!("avg {avg:.0}%  top {peak:.0}%")
            };
            c.text(&note, Box2::new(x + 12.0, y + 28.0, 124.0, 18.0), 11.5, Font::Normal, t.muted, Align::Left);
            let line = Box2::new(x + 140.0, y + 10.0, w - 152.0, 38.0);
            c.fill(Box2::new(line.x, line.y + line.h, line.w, 1.0), 0.0, t.line, 1.0);
            c.chart(line, [t.blue, t.green, t.amber][i], 0.22, |f| {
                let when = v.now as f64 - (1.0 - f as f64) * 3_600_000.0;
                between(m.minutes.iter().map(|p| (p.at, p.pct)), when, 200_000.0).map(|p| p[i] / 100.0)
            });
            y += 64.0;
        }
        y += 8.0;
        heading(c, y, "Slow moments since this app started");
        y += 26.0;
        if m.events.is_empty() {
            c.text("None so far. Slow minutes will be listed here with their cause.", Box2::new(x, y, w, 20.0), 12.0, Font::Normal, t.muted, Align::Left);
            y += 26.0;
        }
        for e in m.events.iter().rev().take(12) {
            let b = Box2::new(x, y, w, 42.0);
            c.fill(b, 8.0, t.card, 1.0);
            if self.light {
                c.outline(b, 8.0, t.line);
            }
            c.text(&e.clock, Box2::new(x + 12.0, y, 44.0, 42.0), 12.5, Font::Bold, t.text, Align::Left);
            let what = ["Processor busy", "Memory full", "Disk busy"][e.kind];
            c.text(&format!("{what}, {:.0}%", e.peak), Box2::new(x + 62.0, y + 4.0, 220.0, 18.0), 12.5, Font::Normal, t.text, Align::Left);
            let who = if e.app.is_empty() { "No single cause".into() } else { format!("Most by {}", e.app) };
            c.text(&who, Box2::new(x + 62.0, y + 20.0, w - 160.0, 17.0), 11.5, Font::Normal, t.muted, Align::Left);
            c.text(&duration(e.minutes as u64), Box2::new(x + w - 102.0, y, 90.0, 42.0), 12.0, Font::Normal, t.muted, Align::Right);
            y += 46.0;
        }
        y += 8.0;
        heading(c, y, "This PC");
        y += 26.0;
        let s = &m.sys;
        let mut facts = vec![
            ("Running without a restart".to_string(), duration(s.uptime / 60_000)),
            ("Processes".into(), s.processes.to_string()),
            ("Memory in use".into(), format!("{} of {}", bytes(s.mem_total - s.mem_free), bytes(s.mem_total))),
            ("Memory reserved by apps and Windows".into(), format!("{} of {}", bytes(s.commit), bytes(s.commit_limit))),
            ("Reserved, but owned by no app".into(), bytes(m.unowned())),
        ];
        for d in &m.drives {
            facts.push((format!("Drive {}: free", d.letter), format!("{} of {}", bytes(d.free), bytes(d.total))));
        }
        let b = Box2::new(x, y, w, facts.len() as f32 * 27.0 + 8.0);
        c.fill(b, 9.0, t.card, 1.0);
        if self.light {
            c.outline(b, 9.0, t.line);
        }
        y += 4.0;
        for (name, value) in &facts {
            c.text(name, Box2::new(x + 12.0, y, 230.0, 27.0), 12.5, Font::Normal, t.muted, Align::Left);
            c.text(value, Box2::new(x + w - 162.0, y, 150.0, 27.0), 12.5, Font::Normal, t.text, Align::Right);
            y += 27.0;
        }
        y + 16.0
    }

    fn switch(&mut self, c: &mut Canvas, x: f32, y: f32, on: bool) {
        let t = self.theme();
        let (track, knob) = if on { (t.blue, t.on) } else { (t.line, t.muted) };
        c.fill(Box2::new(x, y, 34.0, 18.0), 9.0, track, 1.0);
        c.fill(Box2::new(if on { x + 19.0 } else { x + 3.0 }, y + 3.0, 12.0, 12.0), 6.0, knob, 1.0);
    }

    fn footer(&mut self, c: &mut Canvas) {
        let t = self.theme();
        let y = MARGIN + self.height - FOOT;
        c.fill(Box2::new(MARGIN, y, WIDTH, 1.0), 0.0, t.line, 1.0);
        let x = MARGIN + PAD;
        self.switch(c, x, y + 12.0, self.mini.on);
        let color = if self.on(&Action::Mini) { t.text } else { t.muted };
        c.text("Mini bar on screen", Box2::new(x + 42.0, y, 130.0, FOOT), 12.0, Font::Normal, color, Align::Left);
        self.hits.push((Box2::new(x, y + 4.0, 174.0, FOOT - 8.0), Action::Mini));
        let b = Box2::new(MARGIN + WIDTH - PAD - 92.0, y + 7.0, 92.0, 28.0);
        let a = Action::Tab(3);
        let active = self.tab == 3;
        if active || self.on(&a) {
            c.fill(b, 6.0, t.hover, 1.0);
        }
        let color = if active || self.on(&a) { t.text } else { t.muted };
        c.text("\u{E713}", Box2::new(b.x + 10.0, b.y, 18.0, b.h), 14.0, Font::Icon, color, Align::Left);
        c.text("Settings", Box2::new(b.x + 32.0, b.y, 60.0, b.h), 12.0, Font::Normal, color, Align::Left);
        self.hits.push((b, a));
    }

    /// The settings screen.
    fn options(&mut self, c: &mut Canvas, top: f32, area: Box2) -> f32 {
        let t = self.theme();
        let x = area.x + PAD;
        let w = WIDTH - 2.0 * PAD;
        let m = self.mini;
        let card = |c: &mut Canvas, y: f32, h: f32| {
            c.fill(Box2::new(x, y, w, h), 9.0, t.card, 1.0);
            if t.bg == LIGHT.bg {
                c.outline(Box2::new(x, y, w, h), 9.0, t.line);
            }
        };
        let label = |c: &mut Canvas, y: f32, title: &str, sub: &str| {
            let h = if sub.is_empty() { 44.0 } else { 20.0 };
            let top = if sub.is_empty() { y } else { y + 5.0 };
            c.text(title, Box2::new(x + 14.0, top, 220.0, h), 13.0, Font::Normal, t.text, Align::Left);
            c.text(sub, Box2::new(x + 14.0, y + 23.0, 290.0, 17.0), 11.5, Font::Normal, t.muted, Align::Left);
        };
        let mut y = top;
        c.text("Mini bar", Box2::new(x, y, w, 22.0), 12.5, Font::Bold, t.text, Align::Left);
        y += 26.0;
        card(c, y, 184.0);
        label(c, y, "Show the mini bar", "Drag it anywhere. Click it to open this panel.");
        self.switch(c, x + w - 48.0, y + 13.0, m.on);
        self.push(Box2::new(x, y, w, 46.0), &area, Action::Mini);
        y += 46.0;
        label(c, y, "Direction", "");
        for (i, name) in ["Horizontal", "Vertical"].iter().enumerate() {
            let a = Action::Vertical(i == 1);
            self.chip(c, Box2::new(x + w - 194.0 + i as f32 * 92.0, y + 8.0, 88.0, 28.0), name, m.vertical == (i == 1), a, &area);
        }
        y += 44.0;
        label(c, y, "Values", "");
        for (i, name) in ["Processor", "Memory", "Disk"].iter().enumerate() {
            self.chip(c, Box2::new(x + w - 252.0 + i as f32 * 82.0, y + 8.0, 78.0, 28.0), name, m.show[i], Action::Show(i), &area);
        }
        y += 46.0;
        label(c, y, "Small details", "Free memory and disk speed next to the percentages.");
        self.switch(c, x + w - 48.0, y + 13.0, m.details);
        self.push(Box2::new(x, y, w, 46.0), &area, Action::Details);
        y += 60.0;
        c.text("General", Box2::new(x, y, w, 22.0), 12.5, Font::Bold, t.text, Align::Left);
        y += 26.0;
        card(c, y, 48.0);
        label(c, y, "Start with Windows", "Opens quietly next to the clock when you sign in.");
        self.switch(c, x + w - 48.0, y + 14.0, self.autostart);
        self.push(Box2::new(x, y, w, 48.0), &area, Action::Autostart);
        y += 56.0;
        c.text(concat!("Version ", env!("CARGO_PKG_VERSION")), Box2::new(x, y, w, 20.0), 11.5, Font::Normal, t.faint, Align::Left);
        y + 26.0
    }

    fn chip(&mut self, c: &mut Canvas, b: Box2, name: &str, active: bool, a: Action, area: &Box2) {
        let t = self.theme();
        let hot = self.on(&a);
        c.fill(b, 6.0, if active { t.blue } else if hot { t.line } else { t.hover }, 1.0);
        let (font, color) = if active { (Font::Bold, t.on) } else { (Font::Normal, t.text) };
        c.text(name, b, 12.0, font, color, Align::Center);
        self.push(b, area, a);
    }

    fn toast(&mut self, c: &mut Canvas, now: u64) {
        if self.toast.as_ref().is_some_and(|t| t.1 < now) {
            self.toast = None;
        }
        let Some((text, _)) = self.toast.clone() else { return };
        let t = self.theme();
        let w = WIDTH - 2.0 * PAD;
        let h = c.paragraph_height(&text, w - 62.0, 12.5) + 22.0;
        let b = Box2::new(MARGIN + PAD, MARGIN + self.height - FOOT - h - 10.0, w, h);
        c.fill(b, 9.0, t.hover, 1.0);
        c.outline(b, 9.0, t.faint);
        c.paragraph(&text, Box2::new(b.x + 14.0, b.y + 10.0, w - 62.0, h), 12.5, t.text);
        self.hits.push((b, Action::Nothing(String::new())));
        self.button(c, Box2::new(b.x + w - 36.0, b.y + (h - 28.0) / 2.0, 28.0, 28.0), "\u{E8BB}", Action::Dismiss, t.muted);
    }

    fn confirm(&mut self, c: &mut Canvas, panel: Box2) {
        let Some(d) = self.dialog.take() else { return };
        let t = self.theme();
        c.fill(panel, 0.0, if self.light { 0x30323A } else { 0x08090B }, 0.6);
        // Only the dialog can be clicked now.
        self.hits.clear();
        let w = WIDTH - 56.0;
        let th = c.paragraph_height(&d.text, w - 40.0, 13.0);
        let title_h = c.paragraph_height(&d.title, w - 40.0, 16.0);
        let h = 18.0 + title_h + 10.0 + th + 20.0 + 34.0 + 18.0;
        let b = Box2::new(panel.x + 28.0, panel.y + (panel.h - h) / 2.0, w, h);
        c.fill(b, 11.0, t.bg, 1.0);
        c.outline(b, 11.0, t.line);
        c.paragraph(&d.title, Box2::new(b.x + 20.0, b.y + 18.0, w - 40.0, title_h + 2.0), 16.0, t.text);
        c.paragraph(&d.text, Box2::new(b.x + 20.0, b.y + 28.0 + title_h, w - 40.0, th + 2.0), 13.0, t.muted);
        let bw = (w - 48.0) / 2.0;
        let by = b.y + h - 52.0;
        let no = Box2::new(b.x + 20.0, by, bw, 34.0);
        let yes = Box2::new(b.x + 28.0 + bw, by, bw, 34.0);
        c.fill(no, 7.0, if self.on(&Action::Cancel) { t.line } else { t.hover }, 1.0);
        c.text("Keep it open", no, 13.0, Font::Bold, t.text, Align::Center);
        let color = if !d.force.is_empty() { t.red } else { t.blue };
        c.fill(yes, 7.0, color, if self.on(&Action::Confirm) { 0.85 } else { 1.0 });
        c.text(d.button, yes, 13.0, Font::Bold, t.on, Align::Center);
        self.hits.push((no, Action::Cancel));
        self.hits.push((yes, Action::Confirm));
        self.dialog = Some(d);
    }
}

fn load_color(t: &Theme, i: usize, pct: f32) -> u32 {
    let warn = [60.0, 80.0, 60.0][i];
    if pct >= SLOW[i] { t.red } else if pct >= warn { t.amber } else { t.blue }
}

/// Shadow around the mini bar.
pub const MINI_MARGIN: f32 = 8.0;

/// Size of one value in the mini bar. It never depends on the numbers, so the bar does not wobble.
fn mini_cell(m: &MiniLook) -> (f32, f32) {
    match (m.vertical, m.details) {
        (false, false) => (62.0, 30.0),
        (false, true) => (78.0, 42.0),
        (true, false) => (66.0, 27.0),
        (true, true) => (128.0, 27.0),
    }
}

/// Size of the mini bar with its shadow, in 96-DPI units.
pub fn mini_size(m: &MiniLook) -> (f32, f32) {
    let n = m.show.iter().filter(|s| **s).count() as f32;
    let (w, h) = mini_cell(m);
    let (w, h) = if m.vertical { (w + 8.0, h * n + 8.0) } else { (w * n + 8.0, h) };
    (w + 2.0 * MINI_MARGIN, h + 2.0 * MINI_MARGIN)
}

pub fn draw_mini(c: &mut Canvas, m: &MiniLook, s: &Sys, light: bool, hover: bool) {
    let t = if light { &LIGHT } else { &DARK };
    let (w, h) = mini_size(m);
    let b = Box2::new(MINI_MARGIN, MINI_MARGIN, w - 2.0 * MINI_MARGIN, h - 2.0 * MINI_MARGIN);
    c.set_clip(None);
    c.clear(if hover { t.hover } else { t.bg });
    let (cw, ch) = mini_cell(m);
    let (mut x, mut y) = (b.x + 4.0, if m.vertical { b.y + 4.0 } else { b.y });
    let small = ["CPU".to_string(), format!("{} free", bytes(s.mem_free)), format!("{}/s", bytes(s.disk_bytes))];
    for i in (0..3).filter(|i| m.show[*i]) {
        let pct = s.pct[i].round();
        let color = load_color(t, i, pct);
        // Busy values are coloured as a whole, so they stand out at a glance.
        let text = if color == t.blue { t.text } else { color };
        let glyph = ["\u{E950}", "\u{E964}", "\u{EDA2}"][i];
        let row = if m.details && !m.vertical { 27.0 } else { ch };
        c.text(glyph, Box2::new(x + 6.0, y, 18.0, row), 15.0, Font::Icon, color, Align::Left);
        c.text(&format!("{pct:.0}%"), Box2::new(x + 26.0, y - 1.0, 38.0, row), 13.0, Font::Bold, text, Align::Left);
        if m.details && m.vertical {
            c.text(&small[i], Box2::new(x + 60.0, y, cw - 64.0, row), 10.5, Font::Normal, t.muted, Align::Right);
        } else if m.details {
            c.text(&small[i], Box2::new(x + 6.0, y + 23.0, cw - 8.0, 14.0), 10.5, Font::Normal, t.muted, Align::Left);
        }
        if m.vertical {
            y += ch;
        } else {
            x += cw;
        }
    }
    let r = if m.vertical { 9.0 } else { 10.0 };
    c.outline(b, r, t.line);
    c.finish(b, r, MINI_MARGIN);
}

/// Three small bars for the tray: processor, memory and disk, each with a height and a colour.
pub fn tray_bars(c: &mut Canvas, look: &[(i32, u32); 3]) {
    let size = c.w;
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
}

fn at_time(data: &std::collections::VecDeque<(u64, [f32; 3])>, now: u64, f: f32) -> Option<[f32; 3]> {
    between(data.iter().copied(), now as f64 - (1.0 - f as f64) * 180_000.0, 15_000.0)
}

/// The value at a moment between two readings, or None in a gap.
fn between(data: impl Iterator<Item = (u64, [f32; 3])>, when: f64, gap: f64) -> Option<[f32; 3]> {
    let mut before: Option<(u64, [f32; 3])> = None;
    for p in data {
        if p.0 as f64 >= when {
            let b = before?;
            let span = (p.0 - b.0) as f64;
            if span > gap {
                return None;
            }
            let k = ((when - b.0 as f64) / span.max(1.0)) as f32;
            return Some(std::array::from_fn(|i| b.1[i] + (p.1[i] - b.1[i]) * k));
        }
        before = Some(p);
    }
    // The newest reading holds until the next one arrives.
    before.filter(|b| when - b.0 as f64 <= gap / 2.0).map(|b| b.1)
}
