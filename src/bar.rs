//! Layout and painting of the tab bar.

use crate::draw::*;

pub const BAR_H: i32 = 26;
const TAB_MAX: i32 = 160;
const MARGIN: i32 = 4;
const PLUS_W: i32 = 20;
/// Narrower tabs have no close button, so that they can still be clicked to select them.
const CLOSE_MIN: i32 = 64;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Hit {
    Tab(usize),
    Close(usize),
    Plus,
    Empty,
}

/// Width of every tab when `n` tabs share a bar of `w` pixels.
fn tab_w(w: i32, n: usize) -> i32 {
    ((w - 2 * MARGIN - PLUS_W - 4) / n.max(1) as i32).clamp(8, TAB_MAX)
}

fn tab(w: i32, n: usize, i: usize) -> Rect {
    let t = tab_w(w, n);
    Rect::new(MARGIN + t * i as i32, 5, t, BAR_H - 7)
}

fn plus(w: i32, n: usize) -> Rect {
    Rect::new(MARGIN + tab_w(w, n) * n as i32 + 4, 4, PLUS_W, 18)
}

fn close(t: Rect) -> Option<Rect> {
    (t.w >= CLOSE_MIN).then(|| Rect::new(t.x + t.w - 19, t.y + 2, 14, 14))
}

pub fn hit(w: i32, n: usize, x: i32, y: i32) -> Hit {
    if plus(w, n).contains(x, y) {
        return Hit::Plus;
    }
    // The whole height of the bar counts, which is easier to aim at.
    let i = (x - MARGIN).div_euclid(tab_w(w, n));
    if i < 0 || i >= n as i32 {
        return Hit::Empty;
    }
    let i = i as usize;
    match close(tab(w, n, i)) {
        Some(c) if c.contains(x, y) => Hit::Close(i),
        _ => Hit::Tab(i),
    }
}

pub fn draw(c: &mut Canvas, f: &mut Fonts, titles: &[&str], active: usize) {
    let (w, n) = (c.w, titles.len());
    c.fill(Rect::new(0, 0, w, BAR_H), FACE);
    let line = BAR_H - 2;
    c.fill(Rect::new(0, line, w, 1), LIGHT);
    // The active tab is painted last, because it overlaps its neighbours.
    for i in (0..n).filter(|&i| i != active).chain((active < n).then_some(active)) {
        let on = i == active;
        let t = tab(w, n, i);
        let mut r = t;
        if on {
            r = Rect::new(t.x - 2, t.y - 2, t.w + 4, t.h + 3);
        }
        c.fill(r, FACE);
        c.fill(Rect::new(r.x, r.y + 2, 1, r.h - 2), LIGHT);
        c.set(r.x + 1, r.y + 1, LIGHT);
        c.fill(Rect::new(r.x + 2, r.y, r.w - 4, 1), LIGHT);
        c.set(r.x + r.w - 2, r.y + 1, DARK);
        c.fill(Rect::new(r.x + r.w - 2, r.y + 2, 1, r.h - 2), SHADOW);
        c.fill(Rect::new(r.x + r.w - 1, r.y + 2, 1, r.h - 2), DARK);
        for (x, y) in [(r.x, r.y), (r.x + 1, r.y), (r.x, r.y + 1)] {
            c.set(x, y, FACE);
            c.set(2 * r.x + r.w - 1 - x, y, FACE);
        }
        let up = if on { 1 } else { 0 };
        let mut room = t.w - 14;
        if let Some(b) = close(t) {
            room -= 14;
            cross(c, b.x + 3, b.y + 4 - up);
        }
        // The number is the one to press with Alt, and tells tabs apart when they get narrow.
        let s = f.fit(&format!("{} {}", i + 1, titles[i]), on, room);
        f.text(c, t.x + 7, t.y + 3 - up, &s, on, DARK);
    }
    let p = plus(w, n);
    c.raised(p);
    c.fill(Rect::new(p.x + 6, p.y + 8, 7, 1), DARK);
    c.fill(Rect::new(p.x + 9, p.y + 5, 1, 7), DARK);
}

fn cross(c: &mut Canvas, x: i32, y: i32) {
    const X: [&str; 7] = ["##   ##", " ## ## ", "  ###  ", "  ###  ", "  ###  ", " ## ## ", "##   ##"];
    c.art(x, y, &X, &[(b'#', DARK)]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tab_can_be_hit() {
        for w in [120, 320, 640, 1920] {
            for n in 1..9 {
                for i in 0..n {
                    let t = tab(w, n, i);
                    assert_eq!(hit(w, n, t.x + 3, 10), Hit::Tab(i), "{w} {n} {i}");
                    if let Some(c) = close(t) {
                        assert_eq!(hit(w, n, c.x + 7, c.y + 7), Hit::Close(i));
                    }
                }
                let p = plus(w, n);
                assert!(p.x + p.w <= w, "{w} {n}");
                assert_eq!(hit(w, n, p.x + 5, p.y + 5), Hit::Plus);
            }
        }
        assert_eq!(hit(640, 1, 600, 10), Hit::Empty);
        assert_eq!(hit(640, 1, 0, 10), Hit::Empty);
    }
}
