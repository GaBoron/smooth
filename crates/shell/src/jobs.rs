//! Work done away from the interface: files, network, pictures. Each job sends its result back.
use smooth_core::agents::Agent;
use smooth_core::color::Color;
use smooth_core::date::{self, Date};
use smooth_core::feeds::{self, Town, Weather};
use smooth_core::i18n::tr;
use smooth_core::ics::{self, Event};
use smooth_core::removal::Remove;
use smooth_core::stash::{is_shot, Picture, StashKind};
use smooth_core::usage::{self, Plan};
use smooth_platform as os;
use smooth_platform::image::Pixels;
use smooth_platform::util::{data_dir, hwnd, thread, to_local};
use smooth_platform::Post;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

/// Everything that arrives from other threads.
pub enum Msg {
    Key(os::keys::Key),
    Track(Option<os::media::Track>),
    SpwLyrics(os::spw::Event),
    Players(Vec<os::media::Player>),
    Levels([f32; os::audio::BANDS]),
    Sound(os::audio::Sound),
    Net(os::net::Net),
    Screens(Vec<os::power::Screen>),
    Schemes((Option<os::power::Mode>, Vec<os::power::Plan>)),
    InUse(os::privacy::InUse),
    Notes(os::notify::Event),
    Tray(os::tray::Event),
    Windows(os::wins::Change),
    Stats(os::stats::Stats, Option<Vec<os::stats::Process>>),
    Copied(Copied),
    /// The pointer moves with something dragged out of the stash.
    Dragged,
    /// It has been let go; `true` when somebody took it.
    Taken(bool),
    Icon(String, Option<Pixels>),
    /// The id and the name of an app that is gone, or what went wrong.
    Uninstalled(String, String, Result<(), String>),
    Apps(Vec<os::apps::App>),
    /// Installed apps changed on this computer.
    AppsChanged,
    /// What is pinned to the Windows taskbar.
    Pins(Vec<smooth_core::tasks::Shortcut>),
    Name(String, String),
    Recent(Vec<(String, String)>),
    Files(String, Vec<os::files::Hit>),
    Weather(Option<Weather>),
    Towns(Vec<Town>),
    Events(Vec<Event>),
    Github(Vec<(Date, u8, u32)>),
    Limits(Vec<Plan>, Found),
    Release(crate::update::Answer),
    /// How much of the new version is here, 0–1.
    Fetched(f32),
    /// It is in place, or what went wrong.
    Updated(Result<(), String>),
    /// The threads of T3 Code, if they could be read.
    Agents(Option<Vec<Agent>>),
    /// A small picture of the desktop, its colour, and blurred ones for glass, by screen.
    Wallpaper(Pixels, Option<Color>, Vec<(isize, Pixels)>),
    Wallpapers(Vec<String>),
    ChosenIcon(String, String),
    /// Colour under the pointer while picking; `true` when it was clicked.
    Picked(Option<(Color, i32, i32, bool)>),
}

/// A way back to the interface's thread, which it wakes up.
#[derive(Clone)]
pub struct Link {
    tx: Sender<Msg>,
    host: isize,
    woken: Arc<AtomicBool>,
}
impl Link {
    pub fn new(host: isize) -> (Link, Receiver<Msg>) {
        let (tx, rx) = channel();
        (Link { tx, host, woken: Default::default() }, rx)
    }
    pub fn send(&self, m: Msg) {
        let _ = self.tx.send(m);
        // One wake-up is enough for any number of messages.
        if !self.woken.swap(true, SeqCst) {
            unsafe {
                let _ = PostMessageW(Some(hwnd(self.host)), crate::win::WAKE, WPARAM(0), LPARAM(0));
            }
        }
    }
    /// Call before reading the messages.
    pub fn awake(&self) {
        self.woken.store(false, SeqCst);
    }
    pub fn post<T: 'static>(&self, wrap: fn(T) -> Msg) -> Post<T> {
        let me = Mutex::new(self.clone());
        Arc::new(move |v| me.lock().unwrap().send(wrap(v)))
    }
}

/// Loads pictures. Windows takes some 35 ms for one icon of a store app, hence several threads.
pub struct Loader(Sender<(String, Option<isize>)>);
impl Loader {
    pub fn new(link: &Link) -> Loader {
        let (tx, rx) = channel::<(String, Option<isize>)>();
        let rx = Arc::new(Mutex::new(rx));
        for _ in 0..4 {
            let (rx, link) = (rx.clone(), link.clone());
            thread("pictures", move || loop {
                let Ok((key, window)) = rx.lock().unwrap().recv() else { return };
                let p = crate::icons::load(&key, window);
                link.send(Msg::Icon(key, p));
            });
        }
        Loader(tx)
    }
    pub fn load(&self, key: String, window: Option<isize>) {
        let _ = self.0.send((key, window));
    }
}

pub struct Copied {
    pub kind: StashKind,
    pub picture: Option<Picture>,
    /// A small version of a screenshot, to show at once.
    pub small: Option<Pixels>,
}

/// Reads what was copied, when told that something was. Programs may take their time to hand it over,
/// and a big picture takes a while to save.
pub fn clips(link: &Link) -> Sender<()> {
    let (tx, rx) = channel::<()>();
    let link = link.clone();
    thread("clipboard", move || {
        let mut sequence = 0;
        while rx.recv().is_ok() {
            // Of several in a row only the last is still there.
            while rx.try_recv().is_ok() {}
            // What we copied ourselves is already where it belongs.
            if os::clipboard::owner() == link.host {
                continue;
            }
            // Asked first: the program may be gone once its picture has been read.
            let from = os::clipboard::owner_program().unwrap_or_default();
            let plain = |kind| Some(Copied { kind, picture: None, small: None });
            let c = os::clipboard::read_changed(0, &mut sequence).and_then(|c| match c {
                os::clipboard::Clip::Text(t) => plain(StashKind::Text(t)),
                os::clipboard::Clip::Files(f) => plain(StashKind::Files(f)),
                os::clipboard::Clip::Image(p) => keep_picture(&p, None, &from),
                os::clipboard::Clip::Png(b) => keep_picture(&os::image::decode(&b, 0).ok()?, Some(&b), &from),
            });
            if let Some(c) = c {
                link.send(Msg::Copied(c));
            }
        }
    });
    tx
}
/// The longer side of a picture that is looked at closely.
pub const BIG: u32 = 720;
/// Save a picture that was copied. It gets a name that says something wherever it is dragged to, in a
/// folder of its own.
fn keep_picture(p: &Pixels, png: Option<&[u8]>, from: &str) -> Option<Copied> {
    let shot = is_shot(from, os::keys::since_snip());
    let dir = data_dir().join("stash");
    // The same picture gets the same name, so copying it twice keeps it once.
    let sum = p.bgra.as_chunks::<8>().0.iter().fold(p.w as u64 * 31 + p.h as u64, |h, c| (h.rotate_left(5) ^ u64::from_le_bytes(*c)).wrapping_mul(0x517c_c1b7_2722_0a95));
    let own = dir.join(format!("{sum:016x}"));
    // Versions before 0.4 had no folders.
    let old = own.with_extension("png");
    let there = || std::fs::read_dir(&own).ok()?.flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|e| e == "png"));
    let path = match Some(old).filter(|o| o.exists()).or_else(there) {
        Some(p) => p,
        None => {
            std::fs::create_dir_all(&own).ok()?;
            let what = if shot { tr("Screenshot") } else { tr("Picture") };
            let path = own.join(format!("{what} {}.png", date::stamp(os::util::local_now())));
            match png {
                Some(b) => smooth_core::store::write_atomic(&path, b).ok()?,
                None => os::image::save_png(&path, p).ok()?,
            }
            path
        }
    };
    let k = (BIG as f32 / p.w.max(p.h) as f32).min(1.0);
    Some(Copied {
        picture: Some(Picture { w: p.w, h: p.h, bytes: path.metadata().map_or(0, |m| m.len()), shot }),
        small: shot.then(|| p.shrink((p.w as f32 * k) as u32, (p.h as f32 * k) as u32)),
        kind: StashKind::Image(path.to_string_lossy().into_owned()),
    })
}

#[derive(Clone, Copy)]
pub struct StatsAsk {
    pub disks: bool,
    pub disk_activity: bool,
    pub gpu: bool,
    pub top: bool,
}

/// Collect process rankings only while the resource panel is open.
pub fn stats(link: &Link) -> Sender<StatsAsk> {
    let (tx, rx) = channel::<StatsAsk>();
    let link = link.clone();
    thread("stats", move || {
        let mut s = os::stats::Sampler::default();
        while let Ok(mut ask) = rx.recv() {
            while let Ok(next) = rx.try_recv() {
                ask = next;
            }
            let now = s.sample(ask.disks, ask.disk_activity, ask.gpu);
            let list = if ask.top {
                Some(s.programs())
            } else {
                s.clear_top();
                None
            };
            link.send(Msg::Stats(now, list));
        }
    });
    tx
}

static APPS: AtomicU64 = AtomicU64::new(0);
pub fn apps(link: &Link) {
    let link = link.clone();
    let turn = APPS.fetch_add(1, SeqCst) + 1;
    thread("apps", move || {
        // Quick to read, so the bar does not wait for the list of apps to have its pins.
        link.send(Msg::Pins(os::apps::taskbar_pins()));
        let mut v = os::apps::installed();
        for g in os::apps::steam() {
            // Keep the Start shortcut and let the manifest supply the game folder.
            if let Some(a) = v.iter_mut().find(|a| smooth_core::tasks::same_steam_game(&a.id, &a.name, &g.id, &g.name)) {
                if a.id == g.id && a.place.is_empty() {
                    a.place = g.place;
                }
            } else {
                v.push(g);
            }
        }
        v.sort_by_key(|a| a.name.chars().flat_map(|c| smooth_core::search::fold(c).to_lowercase()).collect::<String>());
        // A newer scan has started in the meantime.
        if APPS.load(SeqCst) == turn {
            link.send(Msg::Apps(v));
        }
    });
}
/// Remove an app, and tell when it is gone. An uninstaller asks questions and starts others to do the
/// work, so what counts is the list of Windows. After ten minutes nobody waits any more.
pub fn uninstall(link: &Link, a: os::apps::App) {
    let link = link.clone();
    thread("uninstall", move || {
        let there = || match &a.remove {
            Remove::Entry(e) => os::apps::listed(e),
            Remove::Steam(_) => os::apps::steam().iter().any(|g| g.id == a.id),
            _ => false,
        };
        let done = match os::apps::uninstall(&a.remove) {
            Ok(false) => return,
            Ok(true) => {
                let mut turns = 0;
                while there() {
                    turns += 1;
                    if turns > 300 {
                        return;
                    }
                    std::thread::sleep(Duration::from_secs(2));
                }
                Ok(())
            }
            Err(e) => Err(e),
        };
        link.send(Msg::Uninstalled(a.id, a.name, done));
    });
}
pub fn describe(link: &Link, exe: String) {
    let link = link.clone();
    thread("name", move || {
        let name = os::wins::describe(&exe);
        link.send(Msg::Name(exe, name));
    });
}
pub fn recent(link: &Link) {
    let link = link.clone();
    thread("recent", move || link.send(Msg::Recent(os::apps::recent(6))));
}
pub fn wallpapers(link: &Link) {
    let link = link.clone();
    thread("wallpapers", move || link.send(Msg::Wallpapers(os::wallpaper::choices(60))));
}

static QUERY: AtomicU64 = AtomicU64::new(0);
pub fn files(link: &Link, query: String) {
    let link = link.clone();
    let turn = QUERY.fetch_add(1, SeqCst) + 1;
    thread("files", move || {
        const MAX: usize = 8;
        // Something else may be typed in the meantime.
        let current = || QUERY.load(SeqCst) == turn;
        let mut hits = os::files::search(&query, MAX).unwrap_or_default();
        if current() {
            link.send(Msg::Files(query.clone(), hits.clone()));
        }
        if hits.len() < MAX && current() {
            let more = os::files::elsewhere(&query, MAX - hits.len());
            if !more.is_empty() && current() {
                hits.extend(more);
                link.send(Msg::Files(query, hits));
            }
        }
    });
}

pub fn weather(link: &Link, t: &Town) {
    let url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={:.3}&longitude={:.3}&current=temperature_2m,apparent_temperature,relative_humidity_2m,wind_speed_10m,weather_code,is_day&hourly=temperature_2m,weather_code,precipitation_probability&daily=weather_code,temperature_2m_max,temperature_2m_min&timezone=auto&forecast_days=7",
        t.lat, t.lon
    );
    let link = link.clone();
    thread("weather", move || link.send(Msg::Weather(os::web::get(&url).ok().and_then(|j| feeds::weather(&j)))));
}
pub fn towns(link: &Link, name: &str) {
    // It knows `zh`, but not `zh-tw`.
    let lang = smooth_core::i18n::language_code().split('-').next().unwrap_or("en");
    let url = format!("https://geocoding-api.open-meteo.com/v1/search?count=6&language={lang}&name={}", smooth_core::search::encode(name));
    let link = link.clone();
    thread("towns", move || link.send(Msg::Towns(os::web::get(&url).map(|j| feeds::towns(&j)).unwrap_or_default())));
}
/// Calendars from last year to next year; a calendar that cannot be fetched keeps its last copy.
pub fn calendars(link: &Link, urls: Vec<String>) {
    let link = link.clone();
    thread("calendars", move || {
        let today = Date::of(os::util::local_now());
        let dir = data_dir().join("calendars");
        let _ = std::fs::create_dir_all(&dir);
        let mut all = vec![];
        for u in &urls {
            let copy = dir.join(format!("{:016x}.ics", hash(u)));
            let text = match os::web::get(u) {
                Ok(t) if t.contains("BEGIN:VCALENDAR") => {
                    let _ = smooth_core::store::write_atomic(&copy, t.as_bytes());
                    t
                }
                _ => std::fs::read_to_string(&copy).unwrap_or_default(),
            };
            all.extend(ics::events(&text, today.add(-60), today.add(370), &to_local));
        }
        all.sort_by_key(|e| e.start);
        link.send(Msg::Events(all));
    });
}
fn hash(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}
pub fn github(link: &Link, user: &str) {
    if user.is_empty() || !user.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return;
    }
    let url = format!("https://github.com/users/{user}/contributions");
    let link = link.clone();
    thread("github", move || {
        if let Ok(t) = os::web::get(&url) {
            link.send(Msg::Github(feeds::contributions(&t)));
        }
    });
}

/// Where the status line command leaves what Claude Code told it.
pub fn claude_file() -> PathBuf {
    data_dir().join("claude.json")
}
fn age(p: &std::path::Path) -> Option<i64> {
    Some(p.metadata().ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() as i64)
}
/// What the search for limits came upon.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    /// A change to local sign-in state can mean a different account.
    pub codex_since: Option<i64>,
    /// Accounts T3 Code knows; `None` when it is not on this PC.
    pub t3: Option<usize>,
    /// The Claude app writes its limits down here.
    pub claude: bool,
    /// Accounts in each source of one's own.
    pub own: Vec<usize>,
}

/// Where T3 Code keeps the state of its providers, one file for each.
fn t3_files() -> Option<Vec<PathBuf>> {
    let dir = std::fs::read_dir(os::agents::root()?.join("caches")).ok()?;
    let mut v: Vec<_> = dir.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "json")).collect();
    v.sort();
    Some(v)
}
pub fn agents(link: &Link) {
    let link = link.clone();
    thread("agents", move || {
        let rows = os::agents::root().and_then(|r| os::agents::read(&r));
        link.send(Msg::Agents(rows.map(|r| smooth_core::agents::agents(&r))));
    });
}
/// Reads the limits the tools left on this computer, and whatever else the settings name.
pub fn limits(link: &Link, cfg: &smooth_core::config::Ai) {
    let (link, cfg) = (link.clone(), cfg.clone());
    thread("limits", move || {
        let f = claude_file();
        let app = claude_app_file();
        let claude = app.is_some();
        let mut all = vec![];
        if cfg.claude {
            all.extend(std::fs::read_to_string(&f).ok().and_then(|t| usage::claude(&t, age(&f)?)));
            all.extend(app.and_then(claude_app));
        }
        let home = cfg.codex.then(codex_home).flatten();
        let codex_since = home.as_ref().and_then(|p| age(&p.join("auth.json")));
        if let Some(home) = &home {
            all.extend(codex_live(home, codex_since));
            all.extend(codex(home.join("sessions"), codex_since));
        }
        if cfg.antigravity {
            all.extend(antigravity());
        }
        let files = t3_files();
        let mut t3: Vec<Plan> = files.iter().flatten().filter_map(|f| usage::t3(&std::fs::read_to_string(f).ok()?)).collect();
        // It reads all accounts together, so one that stayed behind was removed there.
        let newest = t3.iter().map(|p| p.seen).max().unwrap_or(0);
        t3.retain(|p| p.seen > newest - 86400);
        let mut found = Found { codex_since, t3: files.map(|_| t3.len()), claude, own: vec![] };
        if cfg.t3 {
            all.extend(t3);
        }
        for s in &cfg.sources {
            let own = match s.starts_with("https://") {
                true => usage::own(&fetched(s), s, os::util::now()),
                false => std::fs::read_to_string(s).map(|t| usage::own(&t, s, age(s.as_ref()).unwrap_or(0))).unwrap_or_default(),
            };
            found.own.push(own.len());
            all.extend(own);
        }
        all = usage::merge(all);
        // Claude and Codex first, accounts of one service together.
        let maker: Vec<String> = all.iter().map(|p| p.maker.clone()).collect();
        all.sort_by_key(|p| match p.id.as_str() {
            "claude" => 0,
            "codex" => 1,
            "antigravity" => 2,
            _ => 3 + maker.iter().position(|m| *m == p.maker).unwrap_or(0),
        });
        // A slow custom source may have kept this worker alive across an account switch.
        if home.as_ref().and_then(|p| age(&p.join("auth.json"))) == codex_since {
            link.send(Msg::Limits(all, found));
        }
    });
}
/// A page, asked for at most every five minutes.
fn fetched(url: &str) -> String {
    static KEPT: Mutex<Vec<(String, Instant, String)>> = Mutex::new(vec![]);
    let mut kept = KEPT.lock().unwrap();
    if let Some(k) = kept.iter().find(|k| k.0 == url && k.1.elapsed().as_secs() < 290) {
        return k.2.clone();
    }
    let text = os::web::get(url).unwrap_or_default();
    kept.retain(|k| k.0 != url);
    kept.push((url.into(), Instant::now(), text.clone()));
    text
}
type Dated = (std::time::SystemTime, PathBuf);
/// In the folder of the Claude app: there is one for each edition of it.
fn claude_app_file() -> Option<Dated> {
    const NAME: &str = "plan-usage-history.json";
    let dir = |v: &str| std::env::var_os(v).map(PathBuf::from);
    let editions = std::fs::read_dir(dir("LOCALAPPDATA")?.join("Claude-Data")).into_iter().flatten().flatten().map(|e| e.path());
    let files = editions.chain(dir("APPDATA").map(|d| d.join("Claude"))).map(|d| d.join(NAME));
    files.filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f))).max_by_key(|f| f.0)
}
fn claude_app(f: Dated) -> Option<Plan> {
    // It is written a few times an hour and looked at more often.
    static KEPT: Mutex<Option<(Dated, String)>> = Mutex::new(None);
    let mut kept = KEPT.lock().unwrap();
    if kept.as_ref().is_none_or(|k| k.0 != f) {
        let text = std::fs::read_to_string(&f.1).ok()?;
        *kept = Some((f, text));
    }
    usage::claude_app(&kept.as_ref()?.1, os::util::now())
}
const ANTIGRAVITY_OK_TTL: Duration = Duration::from_secs(290);
const ANTIGRAVITY_STALE_RETRY: Duration = Duration::from_secs(60);
const ANTIGRAVITY_MISS_RETRY: Duration = Duration::from_secs(5);

struct AntigravityCache {
    at: Instant,
    ttl: Duration,
    plan: Option<Plan>,
}

impl AntigravityCache {
    fn cached(&self, now: Instant) -> Option<Option<Plan>> {
        (now.saturating_duration_since(self.at) < self.ttl).then(|| self.plan.clone())
    }
    fn record(prev: Option<Plan>, now: Instant, fresh: Option<Plan>, missing: bool) -> (Self, Option<Plan>) {
        let (plan, ttl) = match (fresh, prev) {
            (Some(plan), _) => (Some(plan), ANTIGRAVITY_OK_TTL),
            (None, Some(old)) => (Some(old), ANTIGRAVITY_STALE_RETRY),
            (None, None) => (None, if missing { ANTIGRAVITY_OK_TTL } else { ANTIGRAVITY_MISS_RETRY }),
        };
        (Self { at: now, ttl, plan: plan.clone() }, plan)
    }
}

fn antigravity_exe() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join(r"agy\bin\agy.exe")).filter(|p| p.is_file())
}

pub fn antigravity_available() -> bool {
    antigravity_exe().is_some()
}

fn antigravity() -> Option<Plan> {
    use std::os::windows::process::CommandExt;
    use std::process::Stdio;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    static KEPT: Mutex<Option<AntigravityCache>> = Mutex::new(None);
    static BUSY: AtomicBool = AtomicBool::new(false);
    {
        let kept = KEPT.lock().unwrap();
        if let Some(entry) = kept.as_ref() {
            if let Some(plan) = entry.cached(Instant::now()) {
                return plan;
            }
        }
        if BUSY.swap(true, SeqCst) {
            return kept.as_ref().and_then(|e| e.plan.clone());
        }
    }
    struct BusyGuard;
    impl Drop for BusyGuard {
        fn drop(&mut self) {
            BUSY.store(false, SeqCst);
        }
    }
    let _busy = BusyGuard;
    let exe = antigravity_exe().unwrap_or_else(|| PathBuf::from("agy"));
    let (fresh, missing) = match std::process::Command::new(exe).args(["usage", "--json"]).stdin(Stdio::null()).creation_flags(CREATE_NO_WINDOW).output() {
        Ok(o) if o.status.success() => (usage::antigravity(&String::from_utf8_lossy(&o.stdout), os::util::now()), false),
        Ok(_) => (None, false),
        Err(e) => (None, e.kind() == std::io::ErrorKind::NotFound),
    };
    let mut kept = KEPT.lock().unwrap();
    let prev = kept.as_ref().and_then(|e| e.plan.clone());
    let (entry, result) = AntigravityCache::record(prev, Instant::now(), fresh, missing);
    *kept = Some(entry);
    result
}

const CODEX_LIVE_URL: &str = "https://chatgpt.com/backend-api/wham/usage";
const CODEX_LIVE_OK_TTL: Duration = Duration::from_secs(175);
const CODEX_LIVE_RESET_COOLDOWN: Duration = Duration::from_secs(15);
const CODEX_LIVE_STALE_RETRY: Duration = Duration::from_secs(60);
const CODEX_LIVE_MISS_RETRY: Duration = Duration::from_secs(15);
const CODEX_LIVE_RATE_LIMIT_RETRY: Duration = Duration::from_secs(600);
const CODEX_LIVE_AUTH_RETRY: Duration = Duration::from_secs(1800);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CodexLiveError {
    Transient,
    RateLimited,
    Unauthorized,
}

struct CodexUsageCache {
    auth_since: Option<i64>,
    at: Instant,
    ttl: Duration,
    plan: Option<Plan>,
}

impl CodexUsageCache {
    fn cached(&self, auth_since: Option<i64>, now: Instant, now_unix: i64) -> Option<Option<Plan>> {
        if self.auth_since != auth_since {
            return None;
        }
        let elapsed = now.saturating_duration_since(self.at);
        if elapsed >= self.ttl {
            return None;
        }
        if elapsed >= CODEX_LIVE_RESET_COOLDOWN {
            if let Some(plan) = &self.plan {
                if plan.windows.iter().any(|w| w.resets_at > 0 && plan.seen < w.resets_at && now_unix >= w.resets_at) {
                    return None;
                }
            }
        }
        Some(self.plan.clone())
    }
    fn record(auth_since: Option<i64>, prev: Option<Plan>, now: Instant, outcome: Result<Plan, CodexLiveError>) -> (Self, Option<Plan>) {
        let (plan, ttl) = match outcome {
            Ok(plan) => (Some(plan), CODEX_LIVE_OK_TTL),
            Err(CodexLiveError::Unauthorized) => (None, CODEX_LIVE_AUTH_RETRY),
            Err(CodexLiveError::RateLimited) => (prev, CODEX_LIVE_RATE_LIMIT_RETRY),
            Err(CodexLiveError::Transient) => {
                let retry = if prev.is_some() { CODEX_LIVE_STALE_RETRY } else { CODEX_LIVE_MISS_RETRY };
                (prev, retry)
            }
        };
        (Self { auth_since, at: now, ttl, plan: plan.clone() }, plan)
    }
}

fn codex_auth(home: &std::path::Path) -> Option<(String, Option<String>)> {
    let text = std::fs::read_to_string(home.join("auth.json")).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    let tokens = v.get("tokens")?;
    let access = tokens.get("access_token")?.as_str()?.trim();
    if access.is_empty() {
        return None;
    }
    let account = tokens.get("account_id").and_then(serde_json::Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(String::from);
    Some((access.to_string(), account))
}

fn codex_live(home: &std::path::Path, since: Option<i64>) -> Option<Plan> {
    static KEPT: Mutex<Option<CodexUsageCache>> = Mutex::new(None);
    static BUSY: AtomicBool = AtomicBool::new(false);
    let now_unix = os::util::now();
    {
        let kept = KEPT.lock().unwrap();
        if let Some(entry) = kept.as_ref() {
            if let Some(plan) = entry.cached(since, Instant::now(), now_unix) {
                return plan;
            }
        }
        if BUSY.swap(true, SeqCst) {
            return kept.as_ref().filter(|e| e.auth_since == since).and_then(|e| e.plan.clone());
        }
    }
    struct BusyGuard;
    impl Drop for BusyGuard {
        fn drop(&mut self) {
            BUSY.store(false, SeqCst);
        }
    }
    let _busy = BusyGuard;
    let Some((access, account)) = codex_auth(home) else {
        return None;
    };
    let bearer = format!("Bearer {access}");
    let mut headers = vec![("Authorization", bearer.as_str()), ("Accept", "application/json")];
    if let Some(id) = account.as_deref() {
        headers.push(("ChatGPT-Account-Id", id));
    }
    let outcome = match os::web::get_with_headers(CODEX_LIVE_URL, &headers) {
        Ok(body) => usage::codex_usage(&body, os::util::now()).ok_or(CodexLiveError::Transient),
        Err(e) => match os::web::http_status(&e) {
            Some(401 | 403) => Err(CodexLiveError::Unauthorized),
            Some(429) => Err(CodexLiveError::RateLimited),
            _ => Err(CodexLiveError::Transient),
        },
    };
    let mut kept = KEPT.lock().unwrap();
    let prev = kept.as_ref().filter(|e| e.auth_since == since).and_then(|e| e.plan.clone());
    let (entry, result) = CodexUsageCache::record(since, prev, Instant::now(), outcome);
    *kept = Some(entry);
    result
}

fn codex_home() -> Option<PathBuf> {
    std::env::var_os("CODEX_HOME").filter(|p| !p.is_empty()).map(PathBuf::from).or_else(|| Some(PathBuf::from(std::env::var_os("USERPROFILE")?).join(".codex")))
}
fn codex(root: PathBuf, since: Option<i64>) -> Option<Plan> {
    use std::io::{Read, Seek, SeekFrom};
    // Year, month, day: the newest folders are the last ones by name.
    let newest = |p: &PathBuf| {
        let mut v: Vec<PathBuf> = std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.path()).collect();
        v.sort();
        v.reverse();
        v
    };
    let days = newest(&root).into_iter().take(2).flat_map(|y| newest(&y).into_iter().take(2)).flat_map(|m| newest(&m).into_iter().take(14));
    let mut files: Vec<_> = days.take(14).flat_map(|d| newest(&d)).filter_map(|f| Some((age(&f)?, f))).collect();
    files.sort_by_key(|f| std::cmp::Reverse(f.0));
    files.truncate(24);
    usage::newest_codex(&files, since, |f| {
        // The limits are repeated all the time, so the end of the file is enough.
        let mut f = std::fs::File::open(f).ok()?;
        let len = f.seek(SeekFrom::End(0)).ok()?;
        f.seek(SeekFrom::Start(len.saturating_sub(512 << 10))).ok()?;
        let mut b = vec![];
        f.read_to_end(&mut b).ok()?;
        Some(b)
    })
}

/// `screens`: the ones that need a blurred picture, as id, x, y, width, height.
pub fn wallpaper(link: &Link, main: (i32, i32), screens: Vec<(isize, i32, i32, i32, i32)>) {
    let link = link.clone();
    thread("wallpaper", move || {
        let small = os::wallpaper::pixels(&os::wallpaper::current(main.0, main.1), 320, 180);
        let accent = smooth_core::color::accent(&small.rgba());
        let blurred = screens
            .into_iter()
            .map(|(id, x, y, w, h)| {
                let mut p = os::wallpaper::pixels(&os::wallpaper::current(x + w / 2, y + h / 2), (w / 8).max(1) as u32, (h / 8).max(1) as u32);
                p.blur(9);
                (id, p)
            })
            .collect();
        link.send(Msg::Wallpaper(small, accent, blurred));
    });
}

/// Let the user choose a picture for an app.
pub fn choose_icon(link: &Link, id: String) {
    let link = link.clone();
    thread("icon", move || {
        if let Some(p) = crate::pick::file() {
            link.send(Msg::ChosenIcon(id, p));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_plan() -> Plan {
        Plan { id: "antigravity".into(), name: "Antigravity".into(), maker: "Antigravity".into(), windows: vec![], seen: 1, spare: 0 }
    }

    #[test]
    fn antigravity_cache_retries_transient_boot_failures_quickly() {
        let t0 = Instant::now();
        let (entry, res) = AntigravityCache::record(None, t0, None, false);
        assert_eq!(res, None);
        assert_eq!(entry.cached(t0 + Duration::from_secs(4)), Some(None));
        assert_eq!(entry.cached(t0 + Duration::from_secs(5)), None);
    }

    #[test]
    fn antigravity_cache_backs_off_when_cli_missing() {
        let t0 = Instant::now();
        let (entry, res) = AntigravityCache::record(None, t0, None, true);
        assert_eq!(res, None);
        assert_eq!(entry.cached(t0 + Duration::from_secs(200)), Some(None));
        assert_eq!(entry.cached(t0 + Duration::from_secs(290)), None);
    }

    #[test]
    fn antigravity_cache_keeps_stale_plan_with_shorter_retry() {
        let t0 = Instant::now();
        let plan = sample_plan();
        let (ok, res) = AntigravityCache::record(None, t0, Some(plan.clone()), false);
        assert_eq!(res.as_ref(), Some(&plan));
        assert_eq!(ok.cached(t0 + Duration::from_secs(200)), Some(Some(plan.clone())));

        let (stale, res) = AntigravityCache::record(Some(plan.clone()), t0, None, false);
        assert_eq!(res.as_ref(), Some(&plan));
        assert_eq!(stale.cached(t0 + Duration::from_secs(59)), Some(Some(plan)));
        assert_eq!(stale.cached(t0 + Duration::from_secs(60)), None);
    }

    #[test]
    fn codex_usage_cache_refreshes_on_reset_and_auth_change() {
        let t0 = Instant::now();
        let plan = Plan {
            id: "codex".into(),
            name: "Codex".into(),
            maker: "Codex".into(),
            windows: vec![smooth_core::usage::Window { label: String::new(), used: 80.0, resets_at: 1000, length: 18000 }],
            seen: 900,
            spare: 0,
        };
        let (ok, res) = CodexUsageCache::record(Some(10), None, t0, Ok(plan.clone()));
        assert_eq!(res.as_ref(), Some(&plan));
        assert_eq!(ok.cached(Some(10), t0 + Duration::from_secs(100), 999), Some(Some(plan.clone())));
        // Crossing resets_at after cooldown invalidates early so the freshly reset quota is fetched right away.
        assert_eq!(ok.cached(Some(10), t0 + Duration::from_secs(10), 1000), Some(Some(plan.clone())));
        assert_eq!(ok.cached(Some(10), t0 + Duration::from_secs(15), 1000), None);
        // Changing auth.json invalidates immediately.
        assert_eq!(ok.cached(Some(11), t0 + Duration::from_secs(1), 950), None);
        // Rate limit backs off while keeping stale plan; auth error drops stale plan and backs off longer.
        let (rl, res) = CodexUsageCache::record(Some(10), Some(plan.clone()), t0, Err(CodexLiveError::RateLimited));
        assert_eq!(res.as_ref(), Some(&plan));
        assert_eq!(rl.cached(Some(10), t0 + Duration::from_secs(599), 950), Some(Some(plan)));
        assert_eq!(rl.cached(Some(10), t0 + Duration::from_secs(600), 950), None);
        let (unauth, res) = CodexUsageCache::record(Some(10), None, t0, Err(CodexLiveError::Unauthorized));
        assert_eq!(res, None);
        assert_eq!(unauth.cached(Some(10), t0 + Duration::from_secs(1799), 950), Some(None));
        assert_eq!(unauth.cached(Some(10), t0 + Duration::from_secs(1800), 950), None);
    }
}
