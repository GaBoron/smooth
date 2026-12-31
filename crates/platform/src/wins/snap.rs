//! Magnetic window edges. WinEvents and the animation timer run on the window watcher thread.
mod layout;
mod preview;
#[cfg(test)]
#[path = "../../../../test/window_snap.rs"]
mod tests;
use super::*;
use layout::{adjacent, flip, follow, nearest, tween, Join};
use preview::Preview;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};

static ENABLED: AtomicBool = AtomicBool::new(false);
static MOTION: AtomicBool = AtomicBool::new(false);
pub fn configure(enabled: bool, motion: bool) {
    ENABLED.store(enabled, Relaxed);
    MOTION.store(motion, Relaxed);
}

thread_local! {
    static ACTIVE: Cell<Option<Drag>> = const { Cell::new(None) };
    static JOINED: RefCell<HashMap<isize, (u32, RECT)>> = RefCell::default();
}

#[derive(Clone, Copy)]
struct Pane {
    h: HWND,
    process: u32,
    r: RECT,
    border: RECT,
}

impl Pane {
    fn read(h: HWND) -> Option<Self> {
        unsafe {
            if IsIconic(h).as_bool()
                || IsZoomed(h).as_bool()
                || !WINDOW_STYLE(GetWindowLongW(h, GWL_STYLE) as u32).contains(WS_THICKFRAME)
                || !matches!(on_taskbar(h, || false), Some(None))
                || cloaked(h)
            {
                return None;
            }
            let process = pid(h);
            if process == 0 || process == GetCurrentProcessId() {
                return None;
            }
            let mut outer = RECT::default();
            GetWindowRect(h, &mut outer).ok()?;
            let mut r = RECT::default();
            DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as _, size_of::<RECT>() as u32).ok()?;
            if r.right <= r.left || r.bottom <= r.top {
                return None;
            }
            let border = RECT { left: outer.left - r.left, top: outer.top - r.top, right: outer.right - r.right, bottom: outer.bottom - r.bottom };
            Some(Self { h, process, r, border })
        }
    }

    fn place(self, r: RECT) {
        if pid(self.h) != self.process {
            return;
        }
        let b = self.border;
        let (x, y) = (r.left + b.left, r.top + b.top);
        unsafe {
            let _ = SetWindowPos(self.h, None, x, y, r.right + b.right - x, r.bottom + b.bottom - y, SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS);
        }
        remember(self, r);
    }
}

fn remember(p: Pane, r: RECT) {
    JOINED.with_borrow_mut(|m| {
        m.insert(id(p.h), (p.process, r));
    });
}

// Rebuild connectivity from actual positions so moving a window away,
// closing it or having an app reject a requested size breaks stale links.
fn group(root: Pane, others: &[Pane], gap: i32) -> Vec<Pane> {
    JOINED.with_borrow(|m| {
        let known = |p: &Pane| m.get(&id(p.h)) == Some(&(p.process, p.r));
        if !known(&root) {
            return vec![];
        }
        let mut found = vec![root];
        let mut i = 0;
        while i < found.len() {
            for &p in others {
                if known(&p) && !found.iter().any(|q| q.h == p.h) && adjacent(found[i].r, p.r, gap) {
                    found.push(p);
                }
            }
            i += 1;
        }
        found.remove(0);
        found
    })
}

struct Drag {
    timer: usize,
    original: Pane,
    others: Vec<Pane>,
    peers: Vec<Pane>,
    work: RECT,
    gap: i32,
    previous: RECT,
    resizing: bool,
    preview: Preview,
    candidate: Option<Join>,
    since: Instant,
    last_pressed: Instant,
    attraction: f32,
    settling: Option<Vec<(Pane, RECT)>>,
}

impl Drop for Drag {
    fn drop(&mut self) {
        unsafe {
            let _ = KillTimer(None, self.timer);
        }
    }
}

fn pressed() -> bool {
    unsafe { GetAsyncKeyState(if GetSystemMetrics(SM_SWAPBUTTON) == 0 { VK_LBUTTON.0 } else { VK_RBUTTON.0 } as i32) < 0 }
}

pub(super) fn start(h: HWND) {
    drop(ACTIVE.take());
    if !ENABLED.load(Relaxed) || !pressed() {
        return;
    }
    let Some(original) = Pane::read(h) else { return };
    let monitor = unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONULL) };
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    if !unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
        return;
    }
    let gap = (unsafe { GetDpiForWindow(h) } as i32 / 16).max(6);
    let others: Vec<_> = all().into_iter().filter(|&w| w != h && unsafe { MonitorFromWindow(w, MONITOR_DEFAULTTONULL) } == monitor).filter_map(Pane::read).collect();
    JOINED.with_borrow_mut(|m| m.retain(|&key, _| key == id(h) || unsafe { IsWindow(Some(hwnd(key))) }.as_bool()));
    let peers = group(original, &others, gap);
    let timer = unsafe { SetTimer(None, 0, 12, Some(tick)) };
    if timer == 0 {
        return;
    }
    ACTIVE.set(Some(Drag {
        timer,
        original,
        others,
        peers,
        work: info.rcWork,
        gap,
        previous: original.r,
        resizing: false,
        preview: Preview::default(),
        candidate: None,
        since: Instant::now(),
        last_pressed: Instant::now(),
        attraction: 0.,
        settling: None,
    }));
}

unsafe extern "system" fn tick(_: HWND, _: u32, timer: usize, _: u32) {
    let Some(mut d) = ACTIVE.take() else { return };
    if d.timer != timer || (ENABLED.load(Relaxed) && d.step(false)) {
        ACTIVE.set(Some(d));
    }
}

pub(super) fn finish(h: HWND) {
    let Some(mut d) = ACTIVE.take() else { return };
    if d.original.h != h || d.settling.is_some() || (ENABLED.load(Relaxed) && d.step(true)) {
        ACTIVE.set(Some(d));
    }
}

impl Drag {
    fn step(&mut self, end: bool) -> bool {
        let motion = MOTION.load(Relaxed);
        if self.settling.is_some() {
            return self.animate(motion);
        }
        let Some(p) = Pane::read(self.original.h) else { return false };
        let (r, old) = (p.r, self.original.r);
        if p.process != self.original.process || monitor_of(id(p.h)) != monitor_of_point(self.work) {
            return false;
        }
        if pressed() {
            self.last_pressed = Instant::now();
        } else if !end && self.last_pressed.elapsed() > Duration::from_millis(250) {
            return false;
        }
        if r.right - r.left != old.right - old.left || r.bottom - r.top != old.bottom - old.top {
            self.resizing = true
        }
        if self.resizing {
            self.preview.hide();
            if self.previous != r && !self.peers.is_empty() {
                for &peer in &self.peers {
                    let next = follow(old, r, peer.r, self.gap);
                    if next != follow(old, self.previous, peer.r, self.gap) && next.right - next.left >= 24 * self.gap && next.bottom - next.top >= 12 * self.gap {
                        peer.place(next);
                    }
                }
                remember(p, r);
            }
            self.previous = r;
            return !end;
        }
        self.previous = r;
        let next = nearest(r, &self.others, self.work, self.gap).filter(|j| exposed(*j, r, self.gap));
        let same = matches!((next, self.candidate), (Some(a), Some(b)) if a.anchor.h == b.anchor.h && a.vertical == b.vertical && a.after == b.after);
        if !same {
            self.since = Instant::now()
        }
        self.candidate = next;
        let Some(j) = next else {
            self.preview.hide();
            return !end;
        };
        if !end {
            self.attraction = if motion { (self.since.elapsed().as_secs_f32() / 0.15).min(1.) } else { 1. };
            self.preview.show(j, r, self.gap, self.attraction, 0.);
            return true;
        }
        if r == old || !same || Pane::read(j.anchor.h).is_none_or(|a| a.r != j.anchor.r || a.process != j.anchor.process) {
            return false;
        }
        let mut moves = vec![(p, j.target)];
        let mut extent = flip(j.anchor.r, j.vertical);
        let target = flip(j.target, j.vertical);
        if j.after {
            extent.right = target.right
        } else {
            extent.left = target.left
        }
        // Extend a neighbouring column to match the newly stacked pair.
        for peer in group(j.anchor, &self.others, self.gap) {
            let to = follow(j.anchor.r, flip(extent, j.vertical), peer.r, self.gap);
            if to != peer.r {
                if to.right - to.left < 24 * self.gap || to.bottom - to.top < 12 * self.gap || Pane::read(peer.h).is_none_or(|q| q.r != peer.r || q.process != peer.process) {
                    return false;
                }
                moves.push((peer, to));
            }
        }
        remember(j.anchor, j.anchor.r);
        self.settling = Some(moves);
        self.since = Instant::now();
        self.animate(motion)
    }

    fn animate(&mut self, motion: bool) -> bool {
        let t = if motion { (self.since.elapsed().as_secs_f32() / 0.24).min(1.) } else { 1. };
        for &(pane, to) in self.settling.iter().flatten() {
            let r = tween(pane.r, to, t);
            pane.place(r);
            if pane.h == self.original.h {
                if let Some(j) = self.candidate {
                    self.preview.show(j, r, self.gap, (self.attraction + t * 2.).min(1.), t)
                }
            }
        }
        t < 1.
    }
}

fn monitor_of_point(r: RECT) -> isize {
    id_of(unsafe { MonitorFromPoint(POINT { x: r.left, y: r.top }, MONITOR_DEFAULTTONULL) })
}

// A covered window must not attract the drag through the app above it.
fn exposed(j: Join, r: RECT, gap: i32) -> bool {
    let (a, b) = (flip(j.anchor.r, j.vertical), flip(r, j.vertical));
    let x = if j.after { a.right - 2 * gap } else { a.left + 2 * gap };
    let y = (a.top.max(b.top) + a.bottom.min(b.bottom)) / 2;
    let p = if j.vertical { POINT { x: y, y: x } } else { POINT { x, y } };
    unsafe { GetAncestor(WindowFromPoint(p), GA_ROOT) == j.anchor.h }
}
