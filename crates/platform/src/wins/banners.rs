//! Suppress just the shell toast window while the pill is reading notifications.
//! The notification centre, delivery settings and queued messages remain owned by Windows.
use super::{class, cloaked, pid, title};
use crate::util::{id, process_path};
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use windows::Win32::Foundation::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub static PILL_BANNERS: AtomicBool = AtomicBool::new(false);

thread_local! {
    static ACTIVE: Cell<Option<(HWND, HWINEVENTHOOK)>> = const { Cell::new(None) };
}

pub(super) fn toast_host(caption: &str, path: &str) -> bool {
    matches!(caption, "新通知" | "新通知事項" | "新しい通知" | "New notification" | "New Notification" | "Neue Benachrichtigung" | "Nouvelle notification" | "Nueva notificación")
        && path.to_ascii_lowercase().ends_with(r"\systemapps\shellexperiencehost_cw5n1h2txyewy\shellexperiencehost.exe")
}

fn is_toast(h: HWND) -> bool {
    class(h) == "Windows.UI.Core.CoreWindow" && process_path(pid(h)).is_some_and(|path| toast_host(&title(id(h)), &path))
}

fn stop() {
    if let Some((_, hook)) = ACTIVE.take() {
        unsafe {
            let _ = UnhookWinEvent(hook);
        }
    }
}

fn park(h: HWND) -> bool {
    unsafe {
        let mut r = RECT::default();
        if GetWindowRect(h, &mut r).is_err() || r.bottom <= r.top || r.right <= r.left || cloaked(h) {
            return false;
        }
        let left = GetSystemMetrics(SM_XVIRTUALSCREEN);
        if r.right > left {
            let flags = SWP_ASYNCWINDOWPOS | SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER;
            let _ = SetWindowPos(h, None, left - (r.right - r.left) - 32, r.top, 0, 0, flags);
            return true;
        }
        false
    }
}

unsafe extern "system" fn moved(_: HWINEVENTHOOK, _: u32, h: HWND, obj: i32, child: i32, _: u32, _: u32) {
    if obj == OBJID_WINDOW.0 && child == 0 && ACTIVE.get().is_some_and(|(active, _)| active == h) {
        if PILL_BANNERS.load(Relaxed) && is_toast(h) {
            if park(h) {
                super::tell(super::Change::Banner);
            }
        } else {
            stop();
        }
    }
}

pub(super) fn event(ev: u32, h: HWND) -> bool {
    if ev == EVENT_OBJECT_CLOAKED {
        if ACTIVE.get().is_some_and(|(active, _)| active == h) {
            stop();
        }
        return false;
    }
    if !PILL_BANNERS.load(Relaxed) || !is_toast(h) {
        return false;
    }
    // Windows first uncloaks an empty window, then sizes it for each queued toast.
    // Listen to that thread only until Windows cloaks the host again.
    stop();
    unsafe {
        let thread = GetWindowThreadProcessId(h, None);
        if thread != 0 {
            let e = EVENT_OBJECT_LOCATIONCHANGE;
            let hook = SetWinEventHook(e, e, None, Some(moved), 0, thread, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS);
            if !hook.is_invalid() {
                ACTIVE.set(Some((h, hook)));
            }
        }
    }
    park(h);
    true
}
