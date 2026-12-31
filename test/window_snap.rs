use super::*;

fn pane(handle: isize, left: i32, top: i32, right: i32, bottom: i32) -> Pane {
    Pane { h: hwnd(handle), process: 42, r: RECT { left, top, right, bottom }, border: RECT::default() }
}

#[test]
fn stack_and_drag_a_shared_divider() {
    let work = pane(0, 0, 0, 1600, 1000).r;
    let mut left = pane(1, 50, 50, 750, 500);
    let mut right = pane(2, 780, 120, 1180, 460);
    right.r = nearest(right.r, &[left], work, 6).unwrap().target;
    assert_eq!(right.r, pane(2, 756, 50, 1156, 500).r);
    let mut lower = pane(3, 850, 520, 1150, 820);
    lower.r = nearest(lower.r, &[left, right], work, 6).unwrap().target;
    assert_eq!(lower.r, pane(3, 756, 506, 1156, 806).r);
    left.r = follow(right.r, RECT { bottom: lower.r.bottom, ..right.r }, left.r, 6);
    assert_eq!(left.r.bottom, 806);
    for p in [left, right, lower] {
        remember(p, p.r);
    }
    let unrelated = pane(4, 1162, 50, 1520, 806);
    let peers = group(left, &[right, lower, unrelated], 6);
    assert_eq!(peers.len(), 2);
    let wider = RECT { right: 850, ..left.r };
    for p in peers {
        assert_eq!(follow(left.r, wider, p.r, 6), RECT { left: 856, ..p.r });
    }
    let taller = RECT { bottom: 600, ..right.r };
    assert_eq!(follow(right.r, taller, left.r, 6), left.r);
    assert_eq!(follow(right.r, taller, lower.r, 6).top, 606);
}

#[test]
fn reject_distant_edges_and_corner_contact() {
    let left = pane(1, -1200, 100, -600, 600);
    let work = pane(0, -1600, 0, 0, 900).r;
    for r in [pane(2, -500, 100, -100, 400), pane(3, -584, 590, -200, 800)] {
        assert!(nearest(r.r, &[left], work, 6).is_none());
    }
    let from = pane(2, -590, 180, 60, 500).r;
    let to = nearest(from, &[left], work, 6).unwrap().target;
    assert_eq!(to, pane(2, -594, 100, 0, 600).r);
    assert_eq!(tween(from, to, 0.), from);
    assert_eq!(tween(from, to, 1.), to);
}

#[test]
fn bridge_closes_then_spreads_without_flicker() {
    let mut pixels = vec![0; 34 * 300];
    let mut previous = 0;
    for frame in 0..=24 {
        preview::paint(&mut pixels, 34, 300, false, frame as f32 / 24., 6);
        let neck = pixels.chunks_exact(34).filter(|row| row[17] >> 24 > 32).count();
        if frame == 0 {
            assert_eq!(neck, 0);
        }
        assert!(neck >= previous && neck - previous < 55);
        previous = neck;
    }
    assert!(previous > 270);
}
