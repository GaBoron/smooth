//! Work in visible frame pixels. Transposing the desktop lets both axes share the same rules.
use super::*;

pub(super) fn flip(r: RECT, vertical: bool) -> RECT {
    if vertical {
        RECT { left: r.top, top: r.left, right: r.bottom, bottom: r.right }
    } else {
        r
    }
}

fn overlap(a: RECT, b: RECT) -> i32 {
    a.bottom.min(b.bottom) - a.top.max(b.top)
}

pub(super) fn adjacent(a: RECT, b: RECT, gap: i32) -> bool {
    [true, false].into_iter().any(|v| {
        let (a, b) = (flip(a, v), flip(b, v));
        overlap(a, b) > 0 && ((a.left - b.right - gap).abs() <= 2 || (b.left - a.right - gap).abs() <= 2)
    })
}

#[derive(Clone, Copy)]
pub(super) struct Join {
    pub anchor: Pane,
    pub vertical: bool,
    pub after: bool,
    pub distance: i32,
    pub target: RECT,
}

pub(super) fn nearest(r: RECT, panes: &[Pane], work: RECT, gap: i32) -> Option<Join> {
    let mut best = None;
    let mut score = i32::MAX;
    for &anchor in panes {
        for vertical in [false, true] {
            let (a, b, w) = (flip(anchor.r, vertical), flip(r, vertical), flip(work, vertical));
            let shared = overlap(a, b);
            if shared < 8 * gap || shared * 3 < (a.bottom - a.top).min(b.bottom - b.top) {
                continue;
            }
            for after in [false, true] {
                let distance = if after { b.left - a.right } else { a.left - b.right };
                if !(-gap..=6 * gap).contains(&distance) {
                    continue;
                }
                let rank = (distance - gap).abs() * 4 + (a.top + a.bottom - b.top - b.bottom).abs() / 8;
                if rank >= score {
                    continue;
                }
                let width = b.right - b.left;
                let (left, right) = if after {
                    let x = a.right + gap;
                    (x, (x + width).min(w.right))
                } else {
                    let x = a.left - gap;
                    ((x - width).max(w.left), x)
                };
                if right - left < 24 * gap || a.top < w.top || a.bottom > w.bottom {
                    continue;
                }
                let target = flip(RECT { left, right, ..a }, vertical);
                best = Some(Join { anchor, vertical, after, distance, target });
                score = rank;
            }
        }
    }
    best
}

// Only propagate edges on the same divider. A T junction may have several
// windows on either side; moving a perpendicular divider leaves it alone.
pub(super) fn follow(old: RECT, new: RECT, other: RECT, gap: i32) -> RECT {
    let mut result = other;
    for v in [false, true] {
        let (a, b, mut q) = (flip(old, v), flip(new, v), flip(result, v));
        for (edge, delta, leading) in [(a.left, b.left - a.left, true), (a.right, b.right - a.right, false)] {
            if delta == 0 {
                continue;
            }
            if (q.left - edge - if leading { 0 } else { gap }).abs() <= 2 {
                q.left += delta
            }
            if (q.right - edge + if leading { gap } else { 0 }).abs() <= 2 {
                q.right += delta
            }
        }
        result = flip(q, v);
    }
    result
}

pub(super) fn tween(a: RECT, b: RECT, t: f32) -> RECT {
    let p = 1.0 - (1.0 - t).powi(4);
    let at = |x: i32, y: i32| x + ((y - x) as f32 * p).round() as i32;
    RECT { left: at(a.left, b.left), top: at(a.top, b.top), right: at(a.right, b.right), bottom: at(a.bottom, b.bottom) }
}
