//! Decides where the panel goes, so that it never covers the Claude Session Overlay.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub l: i32,
    pub t: i32,
    pub r: i32,
    pub b: i32,
}

impl Rect {
    pub fn at(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { l: x, t: y, r: x + w, b: y + h }
    }

    /// Shared area in pixels, 0 when the two do not touch.
    pub fn overlap(&self, o: &Rect) -> i64 {
        let w = (self.r.min(o.r) - self.l.max(o.l)).max(0) as i64;
        let h = (self.b.min(o.b) - self.t.max(o.t)).max(0) as i64;
        w * h
    }
}

/// Returns the free spot closest to `wanted`, inside `work` and beside `avoid`.
pub fn place(wanted: (i32, i32), size: (i32, i32), work: Rect, avoid: Option<Rect>) -> (i32, i32) {
    let (w, h) = size;
    let clamp = |x: i32, y: i32| {
        (x.min(work.r - w).max(work.l), y.min(work.b - h).max(work.t))
    };
    let (x, y) = clamp(wanted.0, wanted.1);
    let Some(o) = avoid else { return (x, y) };
    if Rect::at(x, y, w, h).overlap(&o) == 0 {
        return (x, y);
    }
    // Beside, above or below it. When none of them is free, the least covered spot wins.
    [(o.l - w, y), (o.r, y), (x, o.t - h), (x, o.b), (work.l, y), (work.r - w, y)]
        .into_iter()
        .map(|(cx, cy)| clamp(cx, cy))
        .min_by_key(|&(cx, cy)| {
            let moved = (cx - x).abs() as i64 + (cy - y).abs() as i64;
            (Rect::at(cx, cy, w, h).overlap(&o), moved)
        })
        .unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    const WORK: Rect = Rect { l: 0, t: 0, r: 1920, b: 1030 };
    const SIZE: (i32, i32) = (555, 800);
    const CORNER: (i32, i32) = (1920 - 555, 1030 - 800);

    #[test]
    fn stays_in_the_corner_when_nothing_is_there() {
        assert_eq!(place(CORNER, SIZE, WORK, None), CORNER);
        let far = Rect::at(0, 0, 300, 100);
        assert_eq!(place(CORNER, SIZE, WORK, Some(far)), CORNER);
    }

    #[test]
    fn moves_beside_the_overlay() {
        let overlay = Rect::at(1405, 700, 500, 315);
        let (x, y) = place(CORNER, SIZE, WORK, Some(overlay));
        assert_eq!((x, y), (1405 - 555, 230));
    }

    #[test]
    fn sits_above_a_small_pill() {
        let pill = Rect::at(1650, 980, 255, 40);
        let (x, y) = place(CORNER, SIZE, WORK, Some(pill));
        assert_eq!((x, y), (1365, 180));
    }

    #[test]
    fn never_covers_an_overlay_of_normal_size_anywhere() {
        for ox in (0..1420).step_by(20) {
            for oy in (0..700).step_by(20) {
                let o = Rect::at(ox, oy, 500, 330);
                for wanted in [CORNER, (0, 0), (700, 100)] {
                    let (x, y) = place(wanted, SIZE, WORK, Some(o));
                    let p = Rect::at(x, y, SIZE.0, SIZE.1);
                    assert!(p.l >= 0 && p.t >= 0 && p.r <= 1920 && p.b <= 1030);
                    assert_eq!(p.overlap(&o), 0, "overlay at {ox},{oy}");
                }
            }
        }
    }

    #[test]
    fn stays_on_a_screen_that_is_too_small() {
        let work = Rect::at(0, 0, 600, 700);
        let (x, y) = place((100, 100), SIZE, work, Some(Rect::at(100, 400, 500, 300)));
        assert!(x >= 0 && y == 0);
    }
}
