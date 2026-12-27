//! Notifications that other apps show.
use crate::sqlite::Db;
use crate::Post;
use smooth_core::toast::{face, lines, link, Face};
use std::collections::{HashSet, VecDeque};
use std::ffi::CStr;
use std::fs::File;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};
use windows::core::*;
use windows::UI::Notifications::Management::*;
use windows::UI::Notifications::*;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Storage::FileSystem::{
    FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE,
};
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForMultipleObjects};

/// Fallback interval for checking file metadata when directory change notifications lag.
const IDLE_POLL_MS: u32 = 100;
/// Short follow-up interval while waiting for a toast banner or SQLite WAL commit to settle.
const BURST_POLL_MS: u32 = 40;
/// Number of fast follow-up checks after a banner event before returning to idle polling.
const BURST_STEPS: u32 = 8;
/// Periodic full listener refresh in case file metadata failed to signal a change.
const FALLBACK_INTERVAL: Duration = Duration::from_secs(60);

#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub id: u32,
    pub app: String,
    pub aumid: String,
    pub title: String,
    pub body: String,
    pub silent: bool,
    /// Seconds since 1970, UTC.
    pub at: i64,
    pub face: Option<Face>,
    /// Where a click leads, when the notification says so itself.
    pub link: Option<String>,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// Windows does not let us read them.
    Denied,
    /// The listener failed temporarily. Leave delivery to Windows until the next good read.
    Unavailable,
    /// Everything there is, and which of it is new.
    All(Vec<Note>, Vec<u32>),
}
#[derive(Clone, Copy, Debug)]
pub enum Cmd {
    Look,
    Remove(u32),
    Clear,
}

struct Shared {
    queue: Mutex<VecDeque<Cmd>>,
    closed: AtomicBool,
    event: isize,
}
impl Shared {
    fn new() -> Arc<Self> {
        let event = unsafe { CreateEventW(None, false, false, None) }.map(|h| h.0 as isize).unwrap_or(0);
        Arc::new(Self { queue: Mutex::new(VecDeque::new()), closed: AtomicBool::new(false), event })
    }
    fn wake(&self) {
        if self.event != 0 {
            unsafe {
                let _ = SetEvent(HANDLE(self.event as _));
            }
        }
    }
    fn drain(&self) -> Vec<Cmd> {
        self.queue.lock().map(|mut q| q.drain(..).collect()).unwrap_or_default()
    }
}
impl Drop for Shared {
    fn drop(&mut self) {
        if self.event != 0 {
            unsafe {
                let _ = CloseHandle(HANDLE(self.event as _));
            }
        }
    }
}

/// Handle to wake or command the background notification reader immediately.
pub struct Sender(Arc<Shared>);
impl Sender {
    pub fn send(&self, cmd: Cmd) -> std::result::Result<(), Cmd> {
        if self.0.closed.load(Ordering::Acquire) {
            return Err(cmd);
        }
        if let Ok(mut q) = self.0.queue.lock() {
            q.push_back(cmd);
        }
        self.0.wake();
        Ok(())
    }
}
impl Drop for Sender {
    fn drop(&mut self) {
        self.0.closed.store(true, Ordering::Release);
        self.0.wake();
    }
}

struct DirWatch(HANDLE);
impl DirWatch {
    fn open() -> Option<Self> {
        let dir = database()?.parent()?.to_path_buf();
        let filter = FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_SIZE | FILE_NOTIFY_CHANGE_FILE_NAME;
        let h = unsafe { FindFirstChangeNotificationW(&HSTRING::from(dir.as_os_str()), false, filter) }.ok()?;
        (!h.is_invalid()).then_some(Self(h))
    }
    fn rearm(&self) -> bool {
        unsafe { FindNextChangeNotification(self.0).is_ok() }
    }
}
impl Drop for DirWatch {
    fn drop(&mut self) {
        unsafe {
            let _ = FindCloseChangeNotification(self.0);
        }
    }
}

/// Use the user's notification sound and the system sounds mixer. Bursts share one chime.
pub fn chime() {
    use windows::Win32::Media::Audio::*;
    unsafe {
        let _ = PlaySoundW(w!("Notification.Default"), None, SND_ALIAS | SND_SYSTEM | SND_ASYNC | SND_NODEFAULT | SND_NOSTOP);
    }
}

/// The list that Windows itself keeps.
fn database() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(r"Microsoft\Windows\Notifications\wpndatabase.db"))
}
type Stamp = (u64, SystemTime);
/// Changes whenever a notification comes or goes, and costs next to nothing to ask for. The time in the
/// folder lags behind, only an open file tells the real one.
fn stamp() -> Option<(Stamp, Option<Stamp>)> {
    let of = |p: PathBuf| {
        let m = File::open(p).ok()?.metadata().ok()?;
        Some((m.len(), m.modified().ok()?))
    };
    let db = database()?;
    // New entries go to a second file first, which is not always there.
    Some((of(db.clone())?, of(db.with_extension("db-wal"))))
}

/// Windows can withhold a toast from the listener while its banner is on screen.
/// Merge recent deliveries only after listener access has been checked. The same ID
/// then remains in the snapshot when the listener catches up.
fn include_pending(db: &Db, ids: &mut Vec<u32>, started: i64) -> Option<()> {
    let since = started.max((crate::util::now() + 11_644_473_600 - 60) * 10_000_000);
    let rows = db.rows(c"SELECT Id FROM Notification WHERE Type='toast' AND ArrivalTime >= ?1 ORDER BY ArrivalTime DESC LIMIT 64", since)?;
    for row in rows {
        if let Some(id) = row.first().and_then(|v| v.parse::<u32>().ok()) {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    Some(())
}

/// Read them from the list that Windows itself keeps. The official way to the words of a notification brings
/// some builds of Windows 11 down, along with whoever asked, as soon as there are three of them. It also leaves
/// out the pictures. `None` when the list cannot be read or looks different than expected. `known` are those
/// from the last time.
fn read(db: &Db, ids: &[u32], known: &[Note]) -> Option<Vec<Note>> {
    const ONE: &CStr = c"SELECT n.Payload, h.PrimaryId, n.ArrivalTime FROM Notification n JOIN NotificationHandler h ON h.RecordId = n.HandlerId WHERE n.Id = ?1 ORDER BY n.ArrivalTime DESC LIMIT 1";
    let mut out = vec![];
    for id in ids {
        let Some([xml, sender, at]) = db.rows(ONE, *id as i64)?.pop().and_then(|r| <[String; 3]>::try_from(r).ok()) else { continue };
        let mut lines = lines(&xml);
        let title = if lines.is_empty() { String::new() } else { lines.remove(0) };
        out.push(Note {
            id: *id,
            app: known.iter().find(|n| n.aumid == sender).map_or_else(|| crate::apps::sender_name(&sender), |n| n.app.clone()),
            aumid: sender,
            title,
            body: lines.join("\n"),
            at: at.parse::<i64>().unwrap_or(0) / 10_000_000 - 11_644_473_600,
            silent: smooth_core::toast::silent(&xml),
            face: face(&xml),
            link: link(&xml),
        });
    }
    Some(out)
}
/// The official way, in case the other one stops working.
fn ask(n: &UserNotification) -> Result<Note> {
    // Windows does not say who sent it when the program was not installed as a package.
    let info = n.AppInfo().ok();
    let mut lines = vec![];
    for b in n.Notification()?.Visual()?.Bindings()? {
        for t in b.GetTextElements()? {
            let t = t.Text()?.to_string();
            if !t.trim().is_empty() {
                lines.push(t.trim().to_string());
            }
        }
    }
    let title = if lines.is_empty() { String::new() } else { lines.remove(0) };
    Ok(Note {
        id: n.Id()?,
        app: info.as_ref().and_then(|i| i.DisplayInfo().ok()?.DisplayName().ok()).map(|s| s.to_string()).unwrap_or_default(),
        aumid: info.and_then(|i| i.AppUserModelId().ok()).map(|s| s.to_string()).unwrap_or_default(),
        title,
        body: lines.join("\n"),
        at: n.CreationTime()?.UniversalTime / 10_000_000 - 11_644_473_600,
        silent: false,
        face: None,
        link: None,
    })
}

/// Removing or clearing a notification through the listener does not always take: Windows keeps handing
/// the same ones back, so they would reappear. We remember the ids the user got rid of and leave them out
/// until Windows drops them for good. `present` are the ids it lists now; `cleared` means the user just
/// cleared everything.
fn still_gone(gone: &mut HashSet<u32>, present: &[u32], cleared: bool) {
    if cleared {
        gone.extend(present.iter().copied());
    }
    // Once Windows forgets one, so do we, so a later notification may reuse its id.
    gone.retain(|id| present.contains(id));
}

pub fn start(post: Post<Event>) -> Sender {
    let shared = Shared::new();
    let worker = Arc::clone(&shared);
    crate::util::thread("notifications", move || {
        let Ok(l) = UserNotificationListener::Current() else { return post(Event::Denied) };
        let allowed = |s: Result<UserNotificationListenerAccessStatus>| s.is_ok_and(|s| s == UserNotificationListenerAccessStatus::Allowed);
        let started = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_nanos() as i64 / 100 + 116_444_736_000_000_000;
        let mut ready = false;
        let mut denied = !allowed(l.GetAccessStatus()) && !allowed(l.RequestAccessAsync().and_then(|a| a.join()));
        if denied {
            post(Event::Denied);
        }
        let mut dir_watch = DirWatch::open();
        let mut last: Vec<Note> = vec![];
        // What there was at the last look, words or not.
        let (mut looked, mut late): (Vec<u32>, u32) = (vec![], 0);
        let mut seen: Option<HashSet<u32>> = None;
        // The ones the user removed or cleared, kept out until Windows stops listing them.
        let mut gone: HashSet<u32> = HashSet::new();
        // Still to be done, if the look right after it fails.
        let (mut cleared, mut forced) = (false, false);
        let mut last_stamp = None;
        let mut last_full = Instant::now() - FALLBACK_INTERVAL;
        let mut burst: u32 = 0;
        let mut check_now = true;
        loop {
            if !check_now {
                let timeout = if burst > 0 { BURST_POLL_MS } else { IDLE_POLL_MS };
                let waited = if worker.event != 0 {
                    let mut handles = [HANDLE(worker.event as _), HANDLE::default()];
                    let count = if let Some(w) = &dir_watch {
                        handles[1] = w.0;
                        2
                    } else {
                        1
                    };
                    unsafe { WaitForMultipleObjects(&handles[..count], false, timeout) }
                } else {
                    std::thread::sleep(Duration::from_millis(timeout as u64));
                    WAIT_TIMEOUT
                };
                if waited == WAIT_OBJECT_0 {
                    let cmds = worker.drain();
                    if cmds.is_empty() && worker.closed.load(Ordering::Acquire) {
                        break;
                    }
                    for cmd in cmds {
                        match cmd {
                            Cmd::Remove(id) => {
                                let _ = l.RemoveNotification(id);
                                gone.insert(id);
                                forced = true;
                                check_now = true;
                            }
                            Cmd::Clear => {
                                let _ = l.ClearNotifications();
                                (cleared, forced) = (true, true);
                                check_now = true;
                            }
                            Cmd::Look => {
                                burst = burst.max(BURST_STEPS);
                                check_now = true;
                            }
                        }
                    }
                    if worker.closed.load(Ordering::Acquire) {
                        break;
                    }
                } else if dir_watch.is_some() && waited.0 == WAIT_OBJECT_0.0 + 1 {
                    if !dir_watch.as_ref().is_some_and(DirWatch::rearm) {
                        dir_watch = None;
                    }
                    let s = stamp();
                    if s.is_none() || s != last_stamp {
                        burst = burst.max(2);
                        check_now = true;
                    } else {
                        burst = burst.max(1);
                    }
                } else {
                    if worker.closed.load(Ordering::Acquire) {
                        break;
                    }
                    if burst > 0 {
                        burst -= 1;
                        check_now = true;
                    } else {
                        let s = stamp();
                        if s.is_none() || s != last_stamp {
                            check_now = true;
                        } else if last_full.elapsed() >= FALLBACK_INTERVAL {
                            if dir_watch.is_none() {
                                dir_watch = DirWatch::open();
                            }
                            check_now = true;
                        }
                    }
                }
                if !check_now {
                    continue;
                }
            }
            check_now = false;
            // Snapshot file metadata before reading so any write arriving mid-read triggers the next turn.
            last_stamp = stamp();
            if !allowed(l.GetAccessStatus()) {
                if !denied {
                    post(Event::Denied);
                }
                denied = true;
                ready = false;
                last_full = Instant::now();
                continue;
            }
            let Ok(list) = l.GetNotificationsAsync(NotificationKinds::Toast).and_then(|a| a.join()) else {
                if ready {
                    ready = false;
                    post(Event::Unavailable);
                }
                last_full = Instant::now();
                burst = burst.max(1);
                continue;
            };
            last_full = Instant::now();
            denied = false;
            let db = database().and_then(|p| Db::open(&p));
            let mut ids: Vec<u32> = (&list).into_iter().filter_map(|n| n.Id().ok()).collect();
            if let Some(db) = &db {
                let _ = include_pending(db, &mut ids, started);
            }
            still_gone(&mut gone, &ids, cleared);
            cleared = false;
            if ready && !forced && seen.is_some() && ids.len() == looked.len() && ids.iter().all(|i| looked.contains(i)) {
                continue;
            }
            let mut now = match db.as_ref().and_then(|db| read(db, &ids, &last)) {
                Some(v) => v,
                None if late < 5 => {
                    late += 1;
                    burst = burst.max(1);
                    continue;
                }
                None => list.into_iter().filter_map(|n| ask(&n).ok()).collect(),
            };
            // One that is not written down yet is there the next time. If it never is, that is that.
            late = if now.len() < ids.len() && late < 5 { late + 1 } else { 0 };
            looked = if late == 0 {
                ids
            } else {
                burst = burst.max(1);
                vec![]
            };
            forced = false;
            now.retain(|n| !n.title.is_empty() || !n.body.is_empty());
            // Leave out the ones the user got rid of, so a closed panel stays cleared.
            now.retain(|n| !gone.contains(&n.id));
            now.sort_by_key(|n| std::cmp::Reverse(n.at));
            let ids: HashSet<u32> = now.iter().map(|n| n.id).collect();
            // What was there before we started is not news.
            let new = seen.as_ref().map_or(vec![], |s| ids.difference(s).copied().collect());
            if !new.is_empty() {
                burst = 0;
            }
            seen = Some(ids);
            // Signal a usable baseline even when the notification centre is empty.
            if !ready || now != last {
                ready = true;
                last = now.clone();
                post(Event::All(now, new));
            }
        }
    });
    Sender(shared)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleared_notifications_stay_gone_until_windows_drops_them() {
        let mut gone = HashSet::new();
        // The user clears while 1, 2 and 3 are listed: all are remembered.
        still_gone(&mut gone, &[1, 2, 3], true);
        assert_eq!(gone, HashSet::from([1, 2, 3]));
        // Windows keeps handing the same ones back: still left out, so the reopened panel is empty.
        still_gone(&mut gone, &[3, 2, 1], false);
        assert_eq!(gone, HashSet::from([1, 2, 3]));
        // Windows finally drops 2: forgotten, the other two stay out.
        still_gone(&mut gone, &[1, 3], false);
        assert_eq!(gone, HashSet::from([1, 3]));
        // A genuinely new notification is not held back.
        still_gone(&mut gone, &[1, 3, 4], false);
        assert!(!gone.contains(&4));
        // Once they all leave, nothing is remembered and an id may be reused.
        still_gone(&mut gone, &[], false);
        assert!(gone.is_empty());
    }

    #[test]
    fn one_removed_notification_does_not_come_back() {
        // The user dismissed 7 while 7 and 8 were listed.
        let mut gone = HashSet::from([7]);
        still_gone(&mut gone, &[7, 8], false);
        assert!(gone.contains(&7), "held back while Windows still lists it");
        still_gone(&mut gone, &[8], false);
        assert!(gone.is_empty(), "forgotten once Windows drops it");
    }

    #[test]
    fn sender_wakes_and_closes_cleanly() {
        let shared = Shared::new();
        let tx = Sender(Arc::clone(&shared));
        assert!(tx.send(Cmd::Look).is_ok());
        assert!(tx.send(Cmd::Remove(9)).is_ok());
        let cmds = shared.drain();
        assert_eq!(cmds.len(), 2);
        assert!(!shared.closed.load(Ordering::Acquire));
        drop(tx);
        assert!(shared.closed.load(Ordering::Acquire));
    }
}
