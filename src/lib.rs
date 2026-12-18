//! BunnyCast for Hachimi-Edge: a race overlay drawn inside the game.
//!
//! It reads the race files horseACT saves, follows the game's race clock, and
//! draws standings and a race tracker on top of the game, with its settings in
//! Hachimi's own menu.
//!
//! With default settings it installs NO hooks. It only:
//!   * draws its menu and overlay through Hachimi's plugin API (menu section and
//!     present callback),
//!   * reads a few fields on the game's main thread, the same race objects
//!     Hachimi's race playback slider reads
//!     (RaceManager -> _horseManager -> _reader -> _curTime), and calls one
//!     read-only getter (RaceManagerReplayBase.IsPlayingCutIn),
//!   * for "Hide game UI", presses Hachimi's own hide-UI key for you.
//! It never writes game memory and sends nothing anywhere: no network use.
//! The one exception is the opt-in "Skip ult animations" setting (off by
//! default), which hooks the cut-in queue; see cutin_skip.rs.

#![allow(non_snake_case, clippy::missing_safety_doc)]

mod cutin_skip;
pub mod logo;
pub mod overlay;
pub mod race;
pub mod store;
pub mod theme;
#[cfg(windows)]
mod render_d3d;

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::panic::catch_unwind;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

// ---------------------------------------------------------------------------
// Hachimi plugin API (v3: functions looked up by name)
// ---------------------------------------------------------------------------

type GetApiFn = extern "C" fn(name: *const c_char) -> *mut c_void;
type UiCb = extern "C" fn(ui: *mut c_void, userdata: *mut c_void);
type VoidCb = unsafe extern "C" fn(userdata: *mut c_void);
type PresentCb = unsafe extern "C" fn(swapchain: *mut c_void, userdata: *mut c_void);

#[repr(i32)]
pub enum InitResult {
    Error = 0,
    Ok = 1,
}

#[allow(dead_code)]
struct Api {
    log: Option<unsafe extern "C" fn(i32, *const c_char, *const c_char)>,
    get_assembly_image: Option<unsafe extern "C" fn(*const c_char) -> *const c_void>,
    get_class: Option<unsafe extern "C" fn(*const c_void, *const c_char, *const c_char) -> *mut c_void>,
    get_field_from_name: Option<unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void>,
    get_field_value: Option<unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void)>,
    get_static_field_value: Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>,
    resolve_symbol: Option<unsafe extern "C" fn(*const c_char) -> *mut c_void>,
    get_main_thread: Option<unsafe extern "C" fn() -> *mut c_void>,
    schedule_on_thread: Option<unsafe extern "C" fn(*mut c_void, unsafe extern "C" fn())>,
    register_menu_section: Option<unsafe extern "C" fn(Option<UiCb>, *mut c_void) -> bool>,
    register_on_game_initialized: Option<unsafe extern "C" fn(Option<VoidCb>, *mut c_void) -> bool>,
    show_notification: Option<unsafe extern "C" fn(*const c_char) -> bool>,
    ui_heading: Option<unsafe extern "C" fn(*mut c_void, *const c_char) -> bool>,
    ui_label: Option<unsafe extern "C" fn(*mut c_void, *const c_char) -> bool>,
    ui_small: Option<unsafe extern "C" fn(*mut c_void, *const c_char) -> bool>,
    ui_separator: Option<unsafe extern "C" fn(*mut c_void) -> bool>,
    ui_button: Option<unsafe extern "C" fn(*mut c_void, *const c_char) -> bool>,
    ui_small_button: Option<unsafe extern "C" fn(*mut c_void, *const c_char) -> bool>,
    ui_checkbox: Option<unsafe extern "C" fn(*mut c_void, *const c_char, *mut bool) -> bool>,
    ui_horizontal: Option<unsafe extern "C" fn(*mut c_void, Option<UiCb>, *mut c_void) -> bool>,
    get_base_dir: Option<unsafe extern "C" fn() -> *const c_char>,
    register_present_callback: Option<unsafe extern "C" fn(Option<PresentCb>, *mut c_void) -> bool>,
    ui_text_edit: Option<unsafe extern "C" fn(*mut c_void, *mut c_char, usize) -> bool>,
    new_window_id: Option<unsafe extern "C" fn() -> i32>,
    show_window: Option<unsafe extern "C" fn(i32, *const c_char, Option<UiCb>, Option<UiCb>, *mut c_void) -> bool>,
    close_window: Option<unsafe extern "C" fn(i32)>,
    ui_scroll_area: Option<unsafe extern "C" fn(*mut c_void, *const c_char, bool, bool, f32, f32, Option<UiCb>, *mut c_void) -> bool>,
    ui_combo_menu: Option<unsafe extern "C" fn(*mut c_void, *const c_char, *mut i32, *const *const c_char, usize, *mut c_char, usize) -> bool>,
    ui_collapsing_header: Option<unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char, bool, Option<UiCb>, *mut c_void) -> bool>,
    ui_colored_label: Option<unsafe extern "C" fn(*mut c_void, u8, u8, u8, u8, *const c_char) -> bool>,
    ui_add_space: Option<unsafe extern "C" fn(*mut c_void, f32) -> bool>,
    // only used by the optional ult skip (off by default)
    hachimi_instance: Option<unsafe extern "C" fn() -> *const c_void>,
    get_interceptor: Option<unsafe extern "C" fn(*const c_void) -> *const c_void>,
    interceptor_hook: Option<unsafe extern "C" fn(*const c_void, *mut c_void, *mut c_void) -> *mut c_void>,
    interceptor_unhook: Option<unsafe extern "C" fn(*const c_void, *mut c_void) -> *mut c_void>,
}
unsafe impl Send for Api {}
unsafe impl Sync for Api {}

static API: OnceLock<Api> = OnceLock::new();

fn api() -> &'static Api {
    API.get().expect("api")
}

fn resolve<T: Copy>(get: GetApiFn, name: &str) -> Option<T> {
    let c = CString::new(name).ok()?;
    let p = get(c.as_ptr());
    if p.is_null() {
        None
    } else {
        Some(unsafe { std::mem::transmute_copy(&p) })
    }
}

fn cstr(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap_or_default()
}

pub(crate) fn log(msg: &str) {
    if let Some(f) = API.get().and_then(|a| a.log) {
        let t = cstr("bunnycast");
        let m = cstr(msg);
        unsafe { f(3, t.as_ptr(), m.as_ptr()) };
    }
}

pub(crate) fn notify_pub(msg: &str) {
    notify(msg)
}

fn interceptor() -> Option<*const c_void> {
    let a = api();
    let i = unsafe { (a.get_interceptor?)((a.hachimi_instance?)()) };
    (!i.is_null()).then_some(i)
}
/// Hooks `orig` with `hook`, returning the trampoline (null on failure).
pub(crate) fn interceptor_hook_fn() -> Option<impl Fn(*mut c_void, *mut c_void) -> *mut c_void> {
    let (i, f) = (interceptor()?, api().interceptor_hook?);
    Some(move |orig, hook| unsafe { f(i, orig, hook) })
}
pub(crate) fn interceptor_unhook_fn() -> Option<impl Fn(*mut c_void) -> *mut c_void> {
    let (i, f) = (interceptor()?, api().interceptor_unhook?);
    Some(move |hook| unsafe { f(i, hook) })
}
/// The code address of a method (MethodInfo starts with it).
pub(crate) unsafe fn method_code(class: *mut c_void, name: &str, args: i32) -> Option<*mut c_void> {
    let get: unsafe extern "C" fn(*mut c_void, *const c_char, i32) -> *mut c_void = sym("il2cpp_class_get_method_from_name")?;
    let n = cstr(name);
    let m = get(class, n.as_ptr(), args);
    if m.is_null() {
        return None;
    }
    let code = *(m as *const *mut c_void);
    (!code.is_null()).then_some(code)
}

fn notify(msg: &str) {
    if let Some(f) = API.get().and_then(|a| a.show_notification) {
        let m = cstr(msg);
        unsafe { f(m.as_ptr()) };
    }
}

#[no_mangle]
pub extern "C" fn hachimi_init_v3(get_api: GetApiFn, version: i32) -> InitResult {
    if version < 3 {
        return InitResult::Error;
    }
    let ok = catch_unwind(|| {
        let a = Api {
            log: resolve(get_api, "log"),
            get_assembly_image: resolve(get_api, "il2cpp_get_assembly_image"),
            get_class: resolve(get_api, "il2cpp_get_class"),
            get_field_from_name: resolve(get_api, "il2cpp_get_field_from_name"),
            get_field_value: resolve(get_api, "il2cpp_get_field_value"),
            get_static_field_value: resolve(get_api, "il2cpp_get_static_field_value"),
            resolve_symbol: resolve(get_api, "il2cpp_resolve_symbol"),
            get_main_thread: resolve(get_api, "il2cpp_get_main_thread"),
            schedule_on_thread: resolve(get_api, "il2cpp_schedule_on_thread"),
            register_menu_section: resolve(get_api, "gui_register_menu_section"),
            register_on_game_initialized: resolve(get_api, "hachimi_register_on_game_initialized"),
            show_notification: resolve(get_api, "gui_show_notification"),
            ui_heading: resolve(get_api, "gui_ui_heading"),
            ui_label: resolve(get_api, "gui_ui_label"),
            ui_small: resolve(get_api, "gui_ui_small"),
            ui_separator: resolve(get_api, "gui_ui_separator"),
            ui_button: resolve(get_api, "gui_ui_button"),
            ui_small_button: resolve(get_api, "gui_ui_small_button"),
            ui_checkbox: resolve(get_api, "gui_ui_checkbox"),
            ui_horizontal: resolve(get_api, "gui_ui_horizontal"),
            get_base_dir: resolve(get_api, "hachimi_get_base_dir"),
            register_present_callback: resolve(get_api, "hachimi_register_present_callback"),
            ui_text_edit: resolve(get_api, "gui_ui_text_edit_singleline"),
            new_window_id: resolve(get_api, "gui_new_window_id"),
            show_window: resolve(get_api, "gui_show_window"),
            close_window: resolve(get_api, "gui_close_window"),
            ui_scroll_area: resolve(get_api, "gui_ui_scroll_area"),
            ui_combo_menu: resolve(get_api, "gui_ui_combo_menu"),
            ui_collapsing_header: resolve(get_api, "gui_ui_collapsing_header"),
            ui_colored_label: resolve(get_api, "gui_ui_colored_label"),
            ui_add_space: resolve(get_api, "gui_ui_add_space"),
            hachimi_instance: resolve(get_api, "hachimi_instance"),
            get_interceptor: resolve(get_api, "hachimi_get_interceptor"),
            interceptor_hook: resolve(get_api, "interceptor_hook"),
            interceptor_unhook: resolve(get_api, "interceptor_unhook"),
        };
        let _ = API.set(a);
        let a = api();

        let Some(reg) = a.register_menu_section else {
            log("This Hachimi build has no plugin menu sections; BunnyCast needs a newer Hachimi-Edge");
            return false;
        };
        unsafe { reg(Some(menu_section), null_mut()) };

        // in-game overlay: drawn from Hachimi's own per-frame callback (not a hook)
        #[cfg(windows)]
        match a.register_present_callback {
            Some(f) if unsafe { f(Some(render_d3d::on_present), null_mut()) } => {}
            _ => log("This Hachimi build has no present callback; in-game overlay off"),
        }

        match a.register_on_game_initialized {
            Some(f) => unsafe {
                f(Some(on_game_initialized), null_mut());
                // just in case the callback never comes
                std::thread::spawn(|| {
                    std::thread::sleep(Duration::from_secs(30));
                    if !GAME_READY.swap(true, Ordering::AcqRel) {
                        log("game ready (timer)");
                    }
                });
            },
            // older builds: assume the game is up after a while
            None => {
                std::thread::spawn(|| {
                    std::thread::sleep(Duration::from_secs(30));
                    GAME_READY.store(true, Ordering::Release);
                });
            }
        }

        let dir = a.get_base_dir.map(|f| unsafe { f() }).filter(|p| !p.is_null()).map(|p| std::path::PathBuf::from(unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()));
        let _ = HACHIMI_DIR.set(dir.clone());
        check_race_flag();
        store::load_settings(dir.as_deref());
        let _ = std::thread::Builder::new().name("bunnycast-files".into()).spawn(move || store::watch(dir));
        let _ = START.get_or_init(Instant::now);

        std::thread::Builder::new()
            .name("bunnycast".into())
            .spawn(worker)
            .is_ok()
    });
    match ok {
        Ok(true) => {
            log(&format!(
                "BunnyCast {} plugin loaded ({})",
                env!("CARGO_PKG_VERSION"),
                if store::settings().skip_cutins { "ult skip is ON: hooks the cut-in queue once the game is up" } else { "no hooks" }
            ));
            InitResult::Ok
        }
        _ => InitResult::Error,
    }
}

unsafe extern "C" fn on_game_initialized(_: *mut c_void) {
    if !GAME_READY.swap(true, Ordering::AcqRel) {
        log("game ready");
    }
}

// ---------------------------------------------------------------------------
// Shared state
// ---------------------------------------------------------------------------

static GAME_READY: AtomicBool = AtomicBool::new(false);
/// A main-thread sample is queued and has not run yet.
static SAMPLE_PENDING: AtomicBool = AtomicBool::new(false);
static IN_RACE: AtomicBool = AtomicBool::new(false);
static RUNNING: AtomicBool = AtomicBool::new(false);
/// Hachimi's "Hide ingame UI hotkey" setting is on (checked every few seconds).
static HIDE_UI_READY: AtomicBool = AtomicBool::new(false);
/// Hachimi's hide-UI key (virtual-key code), refreshed with HIDE_UI_READY.
static HIDE_UI_KEY: AtomicU32 = AtomicU32::new(0x2D);
static CLOCK_BITS: AtomicU32 = AtomicU32::new(0);
static PREV_CLOCK_BITS: AtomicU32 = AtomicU32::new(0);
/// When the last sample ran (ms since START).
static SAMPLED_MS: AtomicU64 = AtomicU64::new(0);
/// Race objects could not be found in this game version.
static SYNC_UNAVAILABLE: AtomicBool = AtomicBool::new(false);
/// How many clock samples have run on the main thread (0 = none yet).
static SAMPLES_RUN: AtomicU64 = AtomicU64::new(0);
/// Why the clock reads what it reads (shown in the menu, for troubleshooting).
static CLOCK_STATE: AtomicU32 = AtomicU32::new(0);
static START: OnceLock<Instant> = OnceLock::new();
/// When the current race appeared on screen.
static RACE_SEEN_AT: Mutex<Option<std::time::SystemTime>> = Mutex::new(None);
static HACHIMI_DIR: OnceLock<Option<std::path::PathBuf>> = OnceLock::new();
/// The race scene is up (a live RaceManager), from the last sample.
static RACE_SCENE: AtomicBool = AtomicBool::new(false);

// ---------------------------------------------------------------------------
// Safe mode: if the game closed while a race was on screen last time (a crash,
// most likely), this session leaves the game alone: no ult skip hook, no game
// UI hiding, no calls into game code. Only the overlay (our own drawing) and
// the read-only race clock stay on. Reset by restarting the game, or from the menu.
// ---------------------------------------------------------------------------

static SAFE_MODE: AtomicBool = AtomicBool::new(false);
static SAFE_NOTICE: AtomicBool = AtomicBool::new(false);

pub(crate) fn safe_mode() -> bool {
    SAFE_MODE.load(Ordering::Acquire)
}

fn race_flag_path() -> Option<std::path::PathBuf> {
    HACHIMI_DIR.get()?.as_ref().map(|d| d.join("bunnycast-in-race.flag"))
}

/// Called once at load: was the game closed mid-race last time?
fn check_race_flag() {
    let Some(p) = race_flag_path() else { return };
    if let Ok(what) = std::fs::read_to_string(&p) {
        let _ = std::fs::remove_file(&p);
        SAFE_MODE.store(true, Ordering::Release);
        SAFE_NOTICE.store(true, Ordering::Release);
        log(&format!("the game closed during a race last time ({}); safe mode on for this session", what.trim()));
    }
}

/// Marks (or clears) "a race is on screen" on disk, so a crash during a race
/// is noticed on the next start.
fn set_race_flag(on: bool) {
    let Some(p) = race_flag_path() else { return };
    if on {
        let file = store::CURRENT.lock().map(|c| c.as_ref().map(|l| l.file.clone()).unwrap_or_default()).unwrap_or_default();
        let _ = std::fs::write(&p, format!("race file: {}", if file.is_empty() { "none" } else { &file }));
    } else {
        let _ = std::fs::remove_file(&p);
    }
}

fn ms_now() -> u64 {
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

fn clock_state_text() -> &'static str {
    match CLOCK_STATE.load(Ordering::Acquire) {
        0 if !GAME_READY.load(Ordering::Acquire) => "waiting for the game to start",
        0 if SAMPLES_RUN.load(Ordering::Acquire) == 0 => "waiting for the game's main thread",
        0 => "waiting for the game",
        97 => "waiting for the race code to load",
        1 => "no race on screen",
        2 => "race scene closing",
        3 => "race loading",
        4 => "not a replayed race",
        5 => "race loading",
        6 => "ok",
        _ => "unavailable on this game version",
    }
}


/// Everything the renderer needs for one frame, or None when nothing should show.
pub struct Plan {
    pub race: std::sync::Arc<race::Race>,
    pub key: String,
    pub t: f32,
    pub running: bool,
    pub age: f32,
    pub settings: store::Settings,
}

/// Is the loaded race file the race that's on screen?
fn file_matches(l: &store::Loaded, t: f32) -> bool {
    if t > l.race.duration + 5.0 {
        return false; // the game's race runs longer than the file: not this race
    }
    match *RACE_SEEN_AT.lock().unwrap() {
        // horseACT writes the file in the lobby, shortly before the race
        Some(seen) => l.modified + Duration::from_secs(30 * 60) >= seen,
        None => true,
    }
}

/// For tests: would the overlay draw right now?
pub fn overlay_ready() -> bool {
    draw_plan().is_some()
}

pub fn draw_plan() -> Option<Plan> {
    let settings = store::settings();
    if !IN_RACE.load(Ordering::Acquire) {
        return preview_plan(settings);
    }
    if !settings.enabled {
        return None;
    }
    let l = store::CURRENT.lock().unwrap().clone()?;
    let t = f32::from_bits(CLOCK_BITS.load(Ordering::Acquire));
    if !file_matches(&l, t) {
        return None;
    }
    let age = ms_now().saturating_sub(SAMPLED_MS.load(Ordering::Acquire)) as f32 / 1000.0;
    Some(Plan {
        key: format!("{}|{:?}", l.file, l.modified),
        race: l.race,
        t,
        running: RUNNING.load(Ordering::Acquire) && age < 0.5,
        age,
        settings,
    })
}

/// The theme editor's preview: while its window is open (and outside races),
/// a made-up race plays on a loop so you can see the theme on screen.
fn preview_plan(mut settings: store::Settings) -> Option<Plan> {
    let open = ms_now().saturating_sub(THEME_SEEN_MS.load(Ordering::Acquire)) < 500 && THEME_SEEN_MS.load(Ordering::Acquire) > 0;
    if !open || !PREVIEW_ON.load(Ordering::Acquire) {
        *PREVIEW_SINCE.lock().unwrap() = None;
        return None;
    }
    static DEMO: OnceLock<std::sync::Arc<race::Race>> = OnceLock::new();
    let race = DEMO.get_or_init(|| std::sync::Arc::new(race::demo())).clone();
    let since = *PREVIEW_SINCE.lock().unwrap().get_or_insert_with(Instant::now);
    // from just after the break to a few seconds past the finish, then again
    let from = 6.0f32;
    let lap = race.duration - from + 4.0;
    let el = since.elapsed().as_secs_f32();
    let n = (el / lap).floor();
    let t = (from + el - n * lap).min(race.duration);
    // show team colours: put the demo players in your teams (or Team 1-4)
    if settings.teams.is_empty() {
        settings.teams = (1..=4).map(|i| format!("Team {i}")).collect();
    }
    settings.labels = race
        .runners
        .iter()
        .take(8)
        .enumerate()
        .map(|(i, r)| (store::player_key(&r.trainer, &r.name), settings.teams[i % settings.teams.len()].clone()))
        .collect();
    if !settings.standings && !settings.tracker {
        settings.standings = true;
        settings.tracker = true;
    }
    Some(Plan { race, key: format!("preview-{n}"), t, running: true, age: 0.0, settings })
}
static PREVIEW_SINCE: Mutex<Option<Instant>> = Mutex::new(None);

// ---------------------------------------------------------------------------
// Reading the race clock (main thread, read-only)
// ---------------------------------------------------------------------------

struct Il2cpp {
    object_get_class: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    class_is_assignable_from: unsafe extern "C" fn(*mut c_void, *mut c_void) -> bool,
    class_get_fields: unsafe extern "C" fn(*mut c_void, *mut *mut c_void) -> *mut c_void,
    class_get_parent: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    class_from_type: unsafe extern "C" fn(*const c_void) -> *mut c_void,
    field_get_flags: unsafe extern "C" fn(*mut c_void) -> c_int,
    field_get_type: unsafe extern "C" fn(*mut c_void) -> *const c_void,
}

struct Race {
    il: Il2cpp,
    race_manager: *mut c_void,
    replay_manager: *mut c_void,
    f_instance: *mut c_void,     // static RaceManager field (singleton)
    f_horse_manager: *mut c_void, // RaceManager._horseManager
    f_reader: *mut c_void,        // RaceHorseManagerReplay._reader
    f_cur_time: *mut c_void,      // RaceSimulateReader._curTime
    f_cached_ptr: *mut c_void,    // UnityEngine.Object.m_CachedPtr (0 = destroyed)
    reader: *mut c_void,          // RaceSimulateReader class
    /// RaceManagerReplayBase and its IsPlayingCutIn getter (a plain read, the
    /// same one Hachimi uses to pause its race slider during cut-ins)
    cutin: Option<(*mut c_void, *mut c_void, unsafe extern "C" fn(*mut c_void, *mut c_void) -> bool)>,
}
unsafe impl Send for Race {}
unsafe impl Sync for Race {}

/// The race clock's classes and fields, found once the game has loaded them.
static RACE: OnceLock<Race> = OnceLock::new();
static RACE_TRIES: AtomicU32 = AtomicU32::new(0);

unsafe fn sym<T: Copy>(name: &str) -> Option<T> {
    let f = api().resolve_symbol?;
    let c = cstr(name);
    let p = f(c.as_ptr());
    if p.is_null() {
        None
    } else {
        Some(std::mem::transmute_copy(&p))
    }
}

pub(crate) unsafe fn find_class(image: &str, ns: &str, name: &str) -> *mut c_void {
    let a = api();
    let (Some(gi), Some(gc)) = (a.get_assembly_image, a.get_class) else { return null_mut() };
    let img = gi(cstr(image).as_ptr());
    if img.is_null() {
        return null_mut();
    }
    gc(img, cstr(ns).as_ptr(), cstr(name).as_ptr())
}

unsafe fn find_field(class: *mut c_void, name: &str) -> *mut c_void {
    match (class.is_null(), api().get_field_from_name) {
        (false, Some(f)) => f(class, cstr(name).as_ptr()),
        _ => null_mut(),
    }
}

const FIELD_ATTRIBUTE_STATIC: c_int = 0x10;

/// The static field that holds the RaceManager singleton: a static field of
/// type RaceManager on RaceManager or one of its base classes. Reading it never creates anything,
/// unlike calling get_Instance.
unsafe fn find_instance_field(il: &Il2cpp, race_manager: *mut c_void) -> *mut c_void {
    let mut class = race_manager;
    for _ in 0..6 {
        if class.is_null() {
            break;
        }
        let mut iter: *mut c_void = null_mut();
        loop {
            let field = (il.class_get_fields)(class, &mut iter);
            if field.is_null() {
                break;
            }
            if (il.field_get_flags)(field) & FIELD_ATTRIBUTE_STATIC == 0 {
                continue;
            }
            let ty = (il.field_get_type)(field);
            if ty.is_null() {
                continue;
            }
            if (il.class_from_type)(ty) == race_manager {
                return field;
            }
        }
        class = (il.class_get_parent)(class);
    }
    null_mut()
}

unsafe fn init_race() -> Option<Race> {
    let il = Il2cpp {
        object_get_class: sym("il2cpp_object_get_class")?,
        class_is_assignable_from: sym("il2cpp_class_is_assignable_from")?,
        class_get_fields: sym("il2cpp_class_get_fields")?,
        class_get_parent: sym("il2cpp_class_get_parent")?,
        class_from_type: sym("il2cpp_class_from_type")?,
        field_get_flags: sym("il2cpp_field_get_flags")?,
        field_get_type: sym("il2cpp_field_get_type")?,
    };
    let race_manager = find_class("umamusume.dll", "Gallop", "RaceManager");
    let replay_manager = find_class("umamusume.dll", "Gallop", "RaceHorseManagerReplay");
    let reader = find_class("umamusume.dll", "Gallop", "RaceSimulateReader");
    let unity_object = find_class("UnityEngine.CoreModule.dll", "UnityEngine", "Object");
    if race_manager.is_null() || replay_manager.is_null() || reader.is_null() {
        log("RaceManager classes not found");
        return None;
    }
    let cutin = find_getter("umamusume.dll", "Gallop", "RaceManagerReplayBase", "get_IsPlayingCutIn");
    if cutin.is_none() {
        log("cut-in check not available (the UI refresh after ults is off)");
    }
    let r = Race {
        cutin,
        f_instance: find_instance_field(&il, race_manager),
        f_horse_manager: find_field(race_manager, "_horseManager"),
        f_reader: find_field(replay_manager, "_reader"),
        f_cur_time: find_field(reader, "_curTime"),
        f_cached_ptr: find_field(unity_object, "m_CachedPtr"),
        il,
        race_manager,
        replay_manager,
        reader,
    };
    if r.f_instance.is_null() || r.f_horse_manager.is_null() || r.f_reader.is_null() || r.f_cur_time.is_null() {
        log(&format!(
            "race clock fields not found (instance={} horseManager={} reader={} curTime={})",
            !r.f_instance.is_null(),
            !r.f_horse_manager.is_null(),
            !r.f_reader.is_null(),
            !r.f_cur_time.is_null()
        ));
        return None;
    }
    log("race clock found");
    Some(r)
}

/// A no-argument bool getter: (class, MethodInfo, code pointer).
unsafe fn find_getter(dll: &str, ns: &str, class: &str, name: &str) -> Option<(*mut c_void, *mut c_void, unsafe extern "C" fn(*mut c_void, *mut c_void) -> bool)> {
    let k = find_class(dll, ns, class);
    if k.is_null() {
        return None;
    }
    let get: unsafe extern "C" fn(*mut c_void, *const c_char, i32) -> *mut c_void = sym("il2cpp_class_get_method_from_name")?;
    let n = cstr(name);
    let m = get(k, n.as_ptr(), 0);
    if m.is_null() {
        return None;
    }
    // MethodInfo starts with the method's code pointer
    let code = *(m as *const *mut c_void);
    if code.is_null() {
        return None;
    }
    Some((k, m, std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void, *mut c_void) -> bool>(code)))
}

unsafe fn read_obj(obj: *mut c_void, field: *mut c_void) -> *mut c_void {
    let mut out: *mut c_void = null_mut();
    if let Some(f) = api().get_field_value {
        f(obj, field, &mut out as *mut _ as *mut c_void);
    }
    out
}

unsafe fn is_alive(r: &Race, obj: *mut c_void) -> bool {
    if r.f_cached_ptr.is_null() {
        return true;
    }
    !read_obj(obj, r.f_cached_ptr).is_null()
}

/// Runs on the game's main thread (scheduled by the worker). Read-only.
unsafe fn sample_inner() {
    SAMPLES_RUN.fetch_add(1, Ordering::AcqRel);
    cutin_skip::sync();
    // the game may not have loaded its race classes yet: try again for a while
    let r = match RACE.get() {
        Some(r) => r,
        None => match init_race() {
            Some(r) => RACE.get_or_init(|| r),
            None => {
                if RACE_TRIES.fetch_add(1, Ordering::AcqRel) > 600 {
                    SYNC_UNAVAILABLE.store(true, Ordering::Release);
                    CLOCK_STATE.store(99, Ordering::Release);
                } else {
                    CLOCK_STATE.store(97, Ordering::Release);
                }
                IN_RACE.store(false, Ordering::Release);
                return;
            }
        },
    };
    let mut state = 1;
    let mut t = 0f32;
    let mut rm: *mut c_void = null_mut();
    let was_cutin = CUTIN.swap(false, Ordering::AcqRel);
    if let Some(f) = api().get_static_field_value {
        f(r.f_instance, &mut rm as *mut _ as *mut c_void);
    }
    // the instance can be a subclass of RaceManager (e.g. the replay manager)
    if !rm.is_null() && (r.il.class_is_assignable_from)(r.race_manager, (r.il.object_get_class)(rm)) {
        state = 2;
        if is_alive(r, rm) {
            state = 3;
            let hm = read_obj(rm, r.f_horse_manager);
            if !hm.is_null() {
                state = 4;
                if (r.il.class_is_assignable_from)(r.replay_manager, (r.il.object_get_class)(hm)) {
                    state = 5;
                    let reader = read_obj(hm, r.f_reader);
                    // only read _curTime from the reader we know (a new race mode could use another one)
                    if !reader.is_null() && (r.il.class_is_assignable_from)(r.reader, (r.il.object_get_class)(reader)) {
                        if let Some(f) = api().get_field_value {
                            f(reader, r.f_cur_time, &mut t as *mut f32 as *mut c_void);
                        }
                        if t.is_finite() && t >= 0.0 {
                            state = 6;
                        }
                    }
                }
            }
            // This is the only call into game code (everything else is a field
            // read). A game exception can't be caught from here and would take
            // the game down, so only call it when it's needed (we hid the game
            // UI and must refresh it after an ult) and the race is fully up.
            let need_cutin = state == 6 && !safe_mode() && UI_HIDDEN.load(Ordering::Acquire) && AUTO_HIDDEN.load(Ordering::Acquire);
            if let (true, Some((k, m, f))) = (need_cutin, r.cutin) {
                if (r.il.class_is_assignable_from)(k, (r.il.object_get_class)(rm)) {
                    let on = f(rm, m);
                    CUTIN.store(on, Ordering::Release);
                    if on != was_cutin {
                        log(if on { "cut-in started" } else { "cut-in over" });
                    }
                }
            }
        }
    }
    RACE_SCENE.store(state >= 3, Ordering::Release);
    let prev_state = CLOCK_STATE.swap(state, Ordering::AcqRel);
    if prev_state != state {
        log(&format!("race clock: {}", clock_state_text()));
    }
    let in_race = state == 6;
    let prev = f32::from_bits(PREV_CLOCK_BITS.swap(t.to_bits(), Ordering::AcqRel));
    RUNNING.store(in_race && t > prev + 0.0005, Ordering::Release);
    CLOCK_BITS.store(if in_race { t.to_bits() } else { 0 }, Ordering::Release);
    SAMPLED_MS.store(ms_now(), Ordering::Release);
    IN_RACE.store(in_race, Ordering::Release);
}

/// A skill cut-in (ult animation) is playing right now.
static CUTIN: AtomicBool = AtomicBool::new(false);

unsafe extern "C" fn sample_on_main_thread() {
    let _ = catch_unwind(|| unsafe { sample_inner() });
    SAMPLE_PENDING.store(false, Ordering::Release);
}

type DomainGet = unsafe extern "C" fn() -> *mut c_void;
type ThreadAttach = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
type ThreadDetach = unsafe extern "C" fn(*mut c_void);
static RT_FNS: OnceLock<(DomainGet, ThreadAttach, ThreadDetach)> = OnceLock::new();

/// Registers this thread with the game's runtime for as long as the guard lives
/// (il2cpp_thread_attach, then il2cpp_thread_detach on drop).
/// Hachimi's schedule call builds a managed object; doing that from a thread
/// the runtime doesn't know about can crash the game when the garbage
/// collector runs (e.g. during a scene change). Staying attached for good is
/// no better: when the game quits, the runtime waits for every attached
/// thread to finish, and ours never does, so the game hangs ("Not
/// responding" on Alt+F4). So the worker attaches only around each call.
struct Attached(*mut c_void, ThreadDetach);
impl Drop for Attached {
    fn drop(&mut self) {
        unsafe { (self.1)(self.0) };
    }
}
fn attach_worker_thread() -> Option<Attached> {
    let fns = match RT_FNS.get() {
        Some(f) => *f,
        None => unsafe {
            let (Some(dg), Some(at), Some(de)) = (sym::<DomainGet>("il2cpp_domain_get"), sym::<ThreadAttach>("il2cpp_thread_attach"), sym::<ThreadDetach>("il2cpp_thread_detach")) else {
                return None;
            };
            *RT_FNS.get_or_init(|| (dg, at, de))
        },
    };
    unsafe {
        let d = (fns.0)();
        if d.is_null() {
            return None;
        }
        let th = (fns.1)(d);
        (!th.is_null()).then(|| Attached(th, fns.2))
    }
}

fn request_sample() {
    if SAMPLE_PENDING.load(Ordering::Acquire) {
        return; // main thread busy (loading screen etc.): don't pile up
    }
    let a = api();
    let (Some(main), Some(sched)) = (a.get_main_thread, a.schedule_on_thread) else { return };
    let Some(_attached) = attach_worker_thread() else {
        return; // the runtime isn't up yet: try again next time
    };
    unsafe {
        let th = main();
        if th.is_null() {
            return;
        }
        SAMPLE_PENDING.store(true, Ordering::Release);
        sched(th, sample_on_main_thread);
    }
}

// ---------------------------------------------------------------------------
// Background worker: samples the race clock and runs the game-UI auto hide
// ---------------------------------------------------------------------------

fn worker() {
    let mut pending_since: Option<Instant> = None;
    let mut was_in_race = false;
    let mut was_scene = false;
    let mut last_cfg = Instant::now() - Duration::from_secs(10);
    let mut key_watch = KeyWatch::default();
    loop {
        std::thread::sleep(Duration::from_millis(50));
        let _ = catch_unwind(std::panic::AssertUnwindSafe(|| {
            if GAME_READY.load(Ordering::Acquire) && !SYNC_UNAVAILABLE.load(Ordering::Acquire) {
                if SAMPLE_PENDING.load(Ordering::Acquire) {
                    // recover if a scheduled sample was dropped
                    let since = *pending_since.get_or_insert_with(Instant::now);
                    if since.elapsed() > Duration::from_secs(3) {
                        SAMPLE_PENDING.store(false, Ordering::Release);
                    }
                } else {
                    pending_since = None;
                }
                request_sample();
            }
            if last_cfg.elapsed() > Duration::from_secs(2) {
                last_cfg = Instant::now();
                let (ready, key) = hide_ui_hotkey();
                HIDE_UI_READY.store(ready, Ordering::Release);
                HIDE_UI_KEY.store(key, Ordering::Release);
            }
            watch_hide_key(&mut key_watch);
            if GAME_READY.load(Ordering::Acquire) && SAFE_NOTICE.swap(false, Ordering::AcqRel) {
                notify("BunnyCast: the game closed during a race last time. Safe mode is on (no UI hiding or ult skip) until you restart.");
            }
            let scene = RACE_SCENE.load(Ordering::Acquire);
            if scene != was_scene {
                set_race_flag(scene);
                was_scene = scene;
            }
            let in_race = IN_RACE.load(Ordering::Acquire);
            if in_race && !was_in_race {
                *RACE_SEEN_AT.lock().unwrap() = Some(std::time::SystemTime::now());
                log("race on screen");
            }
            was_in_race = in_race;
            let running = RUNNING.load(Ordering::Acquire);
            let t = f32::from_bits(CLOCK_BITS.load(Ordering::Acquire));
            auto_hide_ui(in_race, running, t);
        }));
    }
}

// ---------------------------------------------------------------------------
// Menu section (drawn by Hachimi's menu)
// ---------------------------------------------------------------------------

unsafe fn label(ui: *mut c_void, text: &str) {
    if let Some(f) = api().ui_label {
        f(ui, cstr(text).as_ptr());
    }
}
unsafe fn small(ui: *mut c_void, text: &str) {
    if let Some(f) = api().ui_small.or(api().ui_label) {
        f(ui, cstr(text).as_ptr());
    }
}
unsafe fn button(ui: *mut c_void, text: &str) -> bool {
    api().ui_button.map(|f| f(ui, cstr(text).as_ptr())).unwrap_or(false)
}
unsafe fn small_button(ui: *mut c_void, text: &str) -> bool {
    api().ui_small_button.or(api().ui_button).map(|f| f(ui, cstr(text).as_ptr())).unwrap_or(false)
}
unsafe fn checkbox(ui: *mut c_void, text: &str, v: &mut bool) -> bool {
    api().ui_checkbox.map(|f| f(ui, cstr(text).as_ptr(), v)).unwrap_or(false)
}
unsafe fn row(ui: *mut c_void, cb: UiCb) {
    match api().ui_horizontal {
        Some(f) => {
            f(ui, Some(cb), null_mut());
        }
        None => cb(ui, null_mut()),
    }
}

extern "C" fn menu_section(ui: *mut c_void, _: *mut c_void) {
    let _ = catch_unwind(|| unsafe { draw_menu(ui) });
}

/// Keep menu lines short: Hachimi stretches wrapped lines across the menu.
fn short(s: &str, max: usize) -> String {
    let n = s.chars().count();
    if n <= max {
        s.to_string()
    } else {
        let tail: String = s.chars().skip(n - (max - 1)).collect();
        format!("…{tail}")
    }
}

unsafe fn draw_menu(ui: *mut c_void) {
    let a = api();
    if let Some(f) = a.ui_heading {
        f(ui, cstr(concat!("BunnyCast ", env!("CARGO_PKG_VERSION"))).as_ptr());
    }
    let loaded = store::CURRENT.lock().unwrap().clone();
    let in_race = IN_RACE.load(Ordering::Acquire);
    let t = f32::from_bits(CLOCK_BITS.load(Ordering::Acquire));
    match &loaded {
        Some(l) => {
            label(ui, &short(&l.race.name, 30));
            small(ui, &short(&l.file, 28));
            if in_race && !file_matches(l, t) {
                small(ui, "No new file for this race");
            }
        }
        None => {
            let err = store::LAST_ERROR.lock().unwrap().clone();
            label(ui, "No race file yet");
            small(ui, &short(if err.is_empty() { "horseACT saves one in the lobby" } else { &err }, 32));
        }
    }
    if in_race {
        small(ui, &format!("Race clock {:.1}s{}", t, if RUNNING.load(Ordering::Acquire) { " · running" } else { "" }));
    } else {
        small(ui, &format!("Race clock: {}", clock_state_text()));
        if !GAME_READY.load(Ordering::Acquire) && button(ui, "Start race clock now") {
            GAME_READY.store(true, Ordering::Release);
            log("game ready (menu)");
        }
    }

    if safe_mode() {
        warn(ui, "Safe mode: the game closed");
        warn(ui, "during a race last time.");
        small(ui, "No UI hiding or ult skip now.");
        if small_button(ui, "Leave safe mode") {
            SAFE_MODE.store(false, Ordering::Release);
            log("safe mode off (menu)");
        }
    }
    let mut on = store::settings().enabled;
    if checkbox(ui, "Show overlay in game", &mut on) {
        store::update_settings(|x| x.enabled = on);
    }
    // grouped and stacked, so the section stays as narrow as Hachimi's own
    section(ui, "bc-show", "Show", true, sec_show);
    section(ui, "bc-layout", "Layout", false, sec_layout);
    section(ui, "bc-theme", "Theme", false, sec_theme);
    section(ui, "bc-teams", "Teams", false, sec_teams);
    section(ui, "bc-gameui", "Game UI", false, sec_gameui);
    if let Some(f) = a.ui_separator {
        f(ui);
    }
}

unsafe fn section(ui: *mut c_void, id: &str, title: &str, open: bool, cb: UiCb) {
    match api().ui_collapsing_header {
        Some(f) => {
            f(ui, cstr(id).as_ptr(), cstr(title).as_ptr(), open, Some(cb), null_mut());
        }
        None => {
            label(ui, title);
            cb(ui, null_mut());
        }
    }
}

/// A checkbox bound to a setting.
unsafe fn toggle(ui: *mut c_void, text: &str, get: fn(&store::Settings) -> bool, set: fn(&mut store::Settings, bool)) {
    let mut v = get(&store::settings());
    if checkbox(ui, text, &mut v) {
        store::update_settings(|x| set(x, v));
    }
}

extern "C" fn sec_show(ui: *mut c_void, _: *mut c_void) {
    let _ = catch_unwind(|| unsafe {
        toggle(ui, "Standings", |s| s.standings, |s, v| s.standings = v);
        toggle(ui, "Tracker", |s| s.tracker, |s, v| s.tracker = v);
        toggle(ui, "Gaps", |s| s.gaps, |s, v| s.gaps = v);
        toggle(ui, "Running style", |s| s.style, |s, v| s.style = v);
        toggle(ui, "Highlights (!)", |s| s.highlights, |s, v| s.highlights = v);
        toggle(ui, "Players first", |s| s.players_first, |s, v| s.players_first = v);
        toggle(ui, "Logo", |s| s.logo, |s, v| s.logo = v);
    });
}

extern "C" fn sec_layout(ui: *mut c_void, _: *mut c_void) {
    let _ = catch_unwind(|| unsafe {
        toggle(ui, "Right side", |s| s.right, |s, v| s.right = v);
        row(ui, row_size);
        row(ui, row_height);
        if store::settings().logo {
            row(ui, row_logo);
            let st = logo::status(&store::settings().logo_file);
            small(ui, &short(&st, 34));
            if st.starts_with("Add ") {
                small(ui, "the hachimi folder (PNG).");
            }
            if small_button(ui, "Reload logo") {
                logo::reload();
            }
        }
    });
}

extern "C" fn sec_teams(ui: *mut c_void, _: *mut c_void) {
    let _ = catch_unwind(|| unsafe {
        let st = store::settings();
        let in_team = st.labels.iter().filter(|(_, v)| !v.trim().is_empty()).count();
        small(ui, &format!("{} players, {in_team} in {} teams", st.labels.len(), st.teams.len()));
        if button(ui, "Teams...") {
            open_players_window();
        }
    });
}

extern "C" fn sec_gameui(ui: *mut c_void, _: *mut c_void) {
    let _ = catch_unwind(|| unsafe {
        toggle(ui, "Hide game UI during races", |s| s.auto_hide_ui, |s, v| s.auto_hide_ui = v);
        if small_button(ui, "Hide/show now") && toggle_game_ui() {
            manual_ui_toggle();
        }
        if !HIDE_UI_READY.load(Ordering::Acquire) {
            small(ui, "Turn on Hachimi's");
            small(ui, "\"Hide ingame UI hotkey\" first");
        } else if store::settings().auto_hide_ui {
            small(ui, &format!("Press {} to get the game UI", key_name(HIDE_UI_KEY.load(Ordering::Acquire))));
            small(ui, "back (e.g. to Skip). It stays");
            small(ui, "shown for the rest of that race.");
        }
        toggle(ui, "Skip ult animations", |s| s.skip_cutins, |s, v| s.skip_cutins = v);
        let s = store::settings();
        if s.skip_cutins {
            warn(ui, "Hooks the game: it changes what");
            warn(ui, "the game does. Off = no hooks.");
            if safe_mode() {
                small(ui, "Paused: safe mode.");
            } else if cutin_skip::failed() {
                warn(ui, "Couldn't hook (see Hachimi's log).");
            } else if cutin_skip::installed() {
                small(ui, &format!("Skipped this session: {}", cutin_skip::skipped()));
            } else {
                small(ui, "Turns on once the game is up.");
            }
        } else if cutin_skip::installed() {
            small(ui, "Off (hook stays until the game");
            small(ui, "closes, but lets every ult play)");
        }
    });
}

extern "C" fn row_size(ui: *mut c_void, _: *mut c_void) {
    let _ = catch_unwind(|| unsafe {
        let s = store::settings();
        small(ui, &format!("Size {}%", s.scale));
        if small_button(ui, "-") {
            store::update_settings(|x| x.scale = x.scale.saturating_sub(10).max(50));
        }
        if small_button(ui, "+") {
            store::update_settings(|x| x.scale = (x.scale + 10).min(200));
        }
    });
}

extern "C" fn row_height(ui: *mut c_void, _: *mut c_void) {
    let _ = catch_unwind(|| unsafe {
        let s = store::settings();
        small(ui, &format!("Height {}%", s.standings_y));
        if small_button(ui, "Up") {
            store::update_settings(|x| x.standings_y = x.standings_y.saturating_sub(10));
        }
        if small_button(ui, "Down") {
            store::update_settings(|x| x.standings_y = (x.standings_y + 10).min(100));
        }
    });
}

extern "C" fn row_logo(ui: *mut c_void, _: *mut c_void) {
    let _ = catch_unwind(|| unsafe {
        let s = store::settings();
        small(ui, &format!("Logo {}px", s.logo_size));
        if small_button(ui, "-  ") {
            store::update_settings(|x| x.logo_size = x.logo_size.saturating_sub(10).max(store::LOGO_MIN));
        }
        if small_button(ui, "+  ") {
            store::update_settings(|x| x.logo_size = (x.logo_size + 10).min(store::LOGO_MAX));
        }
    });
}

extern "C" fn row_opacity(ui: *mut c_void, _: *mut c_void) {
    let _ = catch_unwind(|| unsafe {
        let s = store::settings();
        small(ui, &format!("Opacity {}%", s.theme.opacity));
        if small_button(ui, "- ") {
            store::update_settings(|x| x.theme.opacity = x.theme.opacity.saturating_sub(10).max(theme::OPACITY_MIN));
        }
        if small_button(ui, "+ ") {
            store::update_settings(|x| x.theme.opacity = (x.theme.opacity + 10).min(theme::OPACITY_MAX));
        }
    });
}

// ---------------------------------------------------------------------------
// Themes: the menu section and the theme editor window
// ---------------------------------------------------------------------------

static THEME_WINDOW: Mutex<Option<i32>> = Mutex::new(None);
/// When the editor window last drew (ms_now); the preview runs while it's open.
static THEME_SEEN_MS: AtomicU64 = AtomicU64::new(0);
static PREVIEW_ON: AtomicBool = AtomicBool::new(true);
static DELETE_ARMED: Mutex<Option<(usize, Instant)>> = Mutex::new(None);

/// Every theme you can pick: the built-in ones, then your saved ones.
fn all_themes(st: &store::Settings) -> Vec<theme::Theme> {
    let mut v = theme::presets();
    v.extend(st.saved_themes.iter().cloned());
    v
}

/// The theme's name, with "(changed)" if you've edited it since picking it.
fn theme_title(st: &store::Settings) -> String {
    let t = &st.theme;
    let same = |o: &theme::Theme| o.colors == t.colors && o.opacity == t.opacity && o.corners == t.corners;
    let base = all_themes(st).into_iter().rev().find(|o| o.name.eq_ignore_ascii_case(&t.name));
    match base {
        Some(b) if same(&b) => t.name.clone(),
        _ => format!("{} (changed)", t.name),
    }
}

fn apply_theme(t: theme::Theme) {
    store::update_settings(|x| x.theme = t);
    // refresh the editor's text boxes
    NOTE_GENERATION.fetch_add(1, Ordering::AcqRel);
}

unsafe fn with_ud(ui: *mut c_void, cb: UiCb, ud: usize) {
    match api().ui_horizontal {
        Some(f) => {
            f(ui, Some(cb), ud as *mut c_void);
        }
        None => cb(ui, ud as *mut c_void),
    }
}

extern "C" fn sec_theme(ui: *mut c_void, _: *mut c_void) {
    let _ = catch_unwind(|| unsafe {
        let st = store::settings();
        let themes = all_themes(&st);
        match api().ui_combo_menu {
            Some(f) => {
                let mut names: Vec<CString> = themes.iter().map(|t| cstr(&t.name)).collect();
                let cur = themes.iter().rposition(|t| t.name.eq_ignore_ascii_case(&st.theme.name));
                // a theme that isn't in the list (never saved) shows as its own entry
                if cur.is_none() {
                    names.push(cstr(&st.theme.name));
                }
                let ptrs: Vec<*const c_char> = names.iter().map(|c| c.as_ptr()).collect();
                let mut sel: i32 = cur.unwrap_or(themes.len()) as i32;
                if f(ui, cstr("bc-theme-pick").as_ptr(), &mut sel, ptrs.as_ptr(), ptrs.len(), null_mut(), 0) {
                    if let Some(t) = themes.get(sel.max(0) as usize) {
                        apply_theme(t.clone());
                    }
                }
            }
            None => {
                // older Hachimi: step through the themes
                if small_button(ui, &format!("{} >", short(&st.theme.name, 20))) {
                    let i = themes.iter().rposition(|t| t.name.eq_ignore_ascii_case(&st.theme.name)).map(|i| i + 1).unwrap_or(0);
                    apply_theme(themes[i % themes.len()].clone());
                }
            }
        }
        small(ui, &short(&theme_title(&st), 30));
        row(ui, row_opacity);
        if button(ui, "Theme editor...") {
            open_theme_window();
        }
    });
}

fn open_theme_window() {
    let a = api();
    let (Some(new_id), Some(show)) = (a.new_window_id, a.show_window) else {
        notify("This Hachimi build can't open plugin windows");
        return;
    };
    let mut w = THEME_WINDOW.lock().unwrap();
    if let (Some(id), Some(close)) = (*w, a.close_window) {
        unsafe { close(id) };
    }
    unsafe {
        let id = new_id();
        *w = Some(id);
        show(id, cstr("BunnyCast · theme").as_ptr(), Some(theme_contents), Some(theme_bottom), null_mut());
    }
}

extern "C" fn theme_contents(ui: *mut c_void, _: *mut c_void) {
    THEME_SEEN_MS.store(ms_now().max(1), Ordering::Release);
    let _ = catch_unwind(|| unsafe {
        let st = store::settings();
        heading(ui, "Themes");
        let mut pv = PREVIEW_ON.load(Ordering::Acquire);
        if checkbox(ui, "Preview on screen (outside races)", &mut pv) {
            PREVIEW_ON.store(pv, Ordering::Release);
        }
        small(ui, "Built in:");
        let n = theme::presets().len();
        for start in (0..n).step_by(3) {
            with_ud(ui, preset_row, start);
        }
        if !st.saved_themes.is_empty() {
            small(ui, "Yours:");
            for i in 0..st.saved_themes.len() {
                with_ud(ui, saved_row, i);
            }
        }
        separator(ui);
        heading(ui, &short(&format!("Editing: {}", theme_title(&st)), 36));
        small(ui, "Colours are hex: #rrggbb, or #rrggbbaa to make them see-through.");
        for i in 0..theme::TEAM0 {
            with_ud(ui, color_row, i);
        }
        match api().ui_collapsing_header {
            Some(f) => {
                f(ui, cstr("bc-theme-teams").as_ptr(), cstr("Team colours").as_ptr(), false, Some(team_colors), null_mut());
            }
            None => {
                label(ui, "Team colours");
                team_colors(ui, null_mut());
            }
        }
        row(ui, row_opacity);
        row(ui, row_corners);
        separator(ui);
        small(ui, "Save these colours as your own theme:");
        row(ui, save_row);
    });
}

extern "C" fn team_colors(ui: *mut c_void, _: *mut c_void) {
    let _ = catch_unwind(|| unsafe {
        small(ui, "In your team list's order.");
        for i in theme::TEAM0..theme::SLOTS {
            with_ud(ui, color_row, i);
        }
    });
}

extern "C" fn preset_row(ui: *mut c_void, ud: *mut c_void) {
    let _ = catch_unwind(|| unsafe {
        let start = ud as usize;
        for p in theme::presets().into_iter().skip(start).take(3) {
            if small_button(ui, &p.name) {
                apply_theme(p);
            }
        }
    });
}

extern "C" fn saved_row(ui: *mut c_void, ud: *mut c_void) {
    let _ = catch_unwind(|| unsafe {
        let i = ud as usize;
        let st = store::settings();
        let Some(t) = st.saved_themes.get(i).cloned() else { return };
        colored(ui, t.color(theme::ACCENT), "■");
        if small_button(ui, &short(&t.name, 24)) {
            apply_theme(t.clone());
        }
        let armed = DELETE_ARMED.lock().unwrap().is_some_and(|(j, at)| j == i && at.elapsed() < Duration::from_secs(5));
        if small_button(ui, if armed { "Sure?" } else { "Delete" }) {
            if armed {
                store::update_settings(|x| {
                    if i < x.saved_themes.len() {
                        x.saved_themes.remove(i);
                    }
                });
                *DELETE_ARMED.lock().unwrap() = None;
            } else {
                *DELETE_ARMED.lock().unwrap() = Some((i, Instant::now()));
            }
        }
    });
}

/// One colour: a swatch, its hex code (editable), and what it's for.
extern "C" fn color_row(ui: *mut c_void, ud: *mut c_void) {
    let _ = catch_unwind(|| unsafe {
        let i = ud as usize;
        if i >= theme::SLOTS {
            return;
        }
        let st = store::settings();
        let [r, g, b, _] = st.theme.colors[i];
        colored(ui, egui::Color32::from_rgb(r, g, b), "■");
        let buf = note_buffer(&format!("\u{1}theme-color:{i}"), &st.theme.hex(i));
        if let Some(f) = api().ui_text_edit {
            if f(ui, buf, 10) {
                if let Some(c) = theme::parse_hex(&CStr::from_ptr(buf).to_string_lossy()) {
                    store::update_settings(|x| x.theme.colors[i] = c);
                }
            }
        } else {
            small(ui, &st.theme.hex(i));
        }
        small(ui, theme::SLOT_NAMES[i].1);
    });
}

extern "C" fn row_corners(ui: *mut c_void, _: *mut c_void) {
    let _ = catch_unwind(|| unsafe {
        let s = store::settings();
        small(ui, &format!("Corners {}px", s.theme.corners));
        if small_button(ui, " - ") {
            store::update_settings(|x| x.theme.corners = x.theme.corners.saturating_sub(2));
        }
        if small_button(ui, " + ") {
            store::update_settings(|x| x.theme.corners = (x.theme.corners + 2).min(theme::CORNERS_MAX));
        }
    });
}

extern "C" fn save_row(ui: *mut c_void, _: *mut c_void) {
    let _ = catch_unwind(|| unsafe {
        let st = store::settings();
        // starts as the current name, unless that's a built-in one
        let start = if theme::is_preset(&st.theme.name) { String::new() } else { st.theme.name.clone() };
        let buf = note_buffer("\u{1}theme-name", &start);
        if let Some(f) = api().ui_text_edit {
            f(ui, buf, 32);
        }
        if small_button(ui, "Save") {
            let name = CStr::from_ptr(buf).to_string_lossy().trim().to_string();
            if name.is_empty() {
                notify("BunnyCast: type a name for your theme first");
            } else if theme::is_preset(&name) {
                notify("BunnyCast: that name is a built-in theme, pick another");
            } else {
                store::update_settings(|x| {
                    x.theme.name = name.clone();
                    let t = x.theme.clone();
                    match x.saved_themes.iter_mut().find(|s| s.name.eq_ignore_ascii_case(&name)) {
                        Some(s) => *s = t,
                        None => x.saved_themes.push(t),
                    }
                });
                notify(&format!("BunnyCast: saved theme \"{name}\""));
            }
        }
    });
}

extern "C" fn theme_bottom(ui: *mut c_void, _: *mut c_void) {
    let _ = catch_unwind(|| unsafe {
        let st = store::settings();
        // undo your edits: back to the theme as it was picked or saved
        let base = all_themes(&st).into_iter().rev().find(|o| o.name.eq_ignore_ascii_case(&st.theme.name));
        if let Some(b) = base.filter(|b| *b != st.theme) {
            if button(ui, &format!("Undo changes (back to {})", short(&b.name, 20))) {
                apply_theme(b);
            }
        }
    });
}

// ---------------------------------------------------------------------------
// Player notes window: every player seen in a race, with a note per player
// ---------------------------------------------------------------------------

static PLAYERS_WINDOW: Mutex<Option<i32>> = Mutex::new(None);
/// Text buffers for the note boxes. Leaked on purpose: Hachimi keys each box by
/// its buffer's address, so a buffer must never move or be reused.
static NOTE_BUFFERS: Mutex<Vec<(String, u64, usize)>> = Mutex::new(Vec::new());
static NOTE_GENERATION: AtomicU64 = AtomicU64::new(1);
static RESET_ARMED: Mutex<Option<Instant>> = Mutex::new(None);
const NOTE_LEN: usize = 64;

fn note_buffer(player: &str, note: &str) -> *mut c_char {
    let generation = NOTE_GENERATION.load(Ordering::Acquire);
    let mut bufs = NOTE_BUFFERS.lock().unwrap();
    if let Some((_, _, p)) = bufs.iter().find(|(k, g, _)| k == player && *g == generation) {
        return *p as *mut c_char;
    }
    let b: &'static mut [u8; NOTE_LEN] = Box::leak(Box::new([0u8; NOTE_LEN]));
    let src = note.as_bytes();
    let n = src.len().min(NOTE_LEN - 1);
    b[..n].copy_from_slice(&src[..n]);
    let p = b.as_mut_ptr() as usize;
    bufs.push((player.to_string(), generation, p));
    p as *mut c_char
}

fn open_players_window() {
    let a = api();
    let (Some(new_id), Some(show)) = (a.new_window_id, a.show_window) else {
        notify("This Hachimi build can't open plugin windows");
        return;
    };
    let mut w = PLAYERS_WINDOW.lock().unwrap();
    if let (Some(id), Some(close)) = (*w, a.close_window) {
        unsafe { close(id) };
    }
    unsafe {
        let id = new_id();
        *w = Some(id);
        show(id, cstr("BunnyCast · teams").as_ptr(), Some(players_contents), Some(players_bottom), null_mut());
    }
}

extern "C" fn players_contents(ui: *mut c_void, _: *mut c_void) {
    let _ = catch_unwind(|| unsafe {
        let st = store::settings();
        heading(ui, "Teams");
        small(ui, "Make your tournament's teams, then pick a team for each player.");
        small(ui, "On the standings: Player [Team 3], with a stripe in the team colour.");
        for i in 0..st.teams.len() {
            TEAM_ROW.with(|t| t.set(i));
            row(ui, team_row);
        }
        if button(ui, "+ Add team") {
            store::add_team();
            NOTE_GENERATION.fetch_add(1, Ordering::AcqRel);
        }
        separator(ui);
        heading(ui, "Players");
        if st.labels.is_empty() {
            small(ui, "No players yet. They're added from each race file.");
            return;
        }
        let in_race = current_players();
        if !in_race.is_empty() {
            small(ui, "* = in the current race");
        }
        // one section per team, then everyone without a team
        for i in 0..=st.teams.len() {
            let (title, count) = if i < st.teams.len() {
                let n = st.labels.iter().filter(|(_, v)| v.trim() == st.teams[i]).count();
                (format!("{}  ({n})", st.teams[i]), n)
            } else {
                let n = st.labels.iter().filter(|(_, v)| !st.teams.iter().any(|t| t == v.trim())).count();
                (format!("No team  ({n})"), n)
            };
            if count == 0 && i < st.teams.len() {
                small(ui, &format!("{title}: nobody yet"));
                continue;
            }
            match api().ui_collapsing_header {
                Some(f) => {
                    f(ui, cstr(&format!("bc-team-sec-{i}")).as_ptr(), cstr(&title).as_ptr(), true, Some(team_section), i as *mut c_void);
                }
                None => {
                    label(ui, &title);
                    team_section(ui, i as *mut c_void);
                }
            }
        }
    });
}

thread_local! {
    static TEAM_ROW: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static ROW_PLAYER: std::cell::RefCell<(String, String, bool)> = const { std::cell::RefCell::new((String::new(), String::new(), false)) };
}

fn current_players() -> Vec<String> {
    store::CURRENT
        .lock()
        .unwrap()
        .as_ref()
        .map(|l| l.race.runners.iter().map(|r| store::player_key(&r.trainer, &r.name)).collect())
        .unwrap_or_default()
}

unsafe fn heading(ui: *mut c_void, text: &str) {
    if let Some(f) = api().ui_heading.or(api().ui_label) {
        f(ui, cstr(text).as_ptr());
    }
}
unsafe fn separator(ui: *mut c_void) {
    if let Some(f) = api().ui_separator {
        f(ui);
    }
}
unsafe fn warn(ui: *mut c_void, text: &str) {
    colored(ui, egui::Color32::from_rgb(0xff, 0xb0, 0x4a), text);
}
unsafe fn colored(ui: *mut c_void, c: egui::Color32, text: &str) {
    match api().ui_colored_label {
        Some(f) => {
            f(ui, c.r(), c.g(), c.b(), 255, cstr(text).as_ptr());
        }
        None => label(ui, text),
    }
}

/// A team: colour swatch, name box, remove.
extern "C" fn team_row(ui: *mut c_void, _: *mut c_void) {
    let _ = catch_unwind(|| unsafe {
        let i = TEAM_ROW.with(|t| t.get());
        let st = store::settings();
        let Some(name) = st.teams.get(i) else { return };
        colored(ui, st.theme.team(i), "■");
        let buf = note_buffer(&format!("\u{1}team:{i}"), name);
        if let Some(f) = api().ui_text_edit {
            if f(ui, buf, NOTE_LEN) {
                store::rename_team(i, &CStr::from_ptr(buf).to_string_lossy());
            }
        }
        if small_button(ui, "Remove") {
            store::remove_team(i);
            NOTE_GENERATION.fetch_add(1, Ordering::AcqRel);
        }
    });
}

/// Everyone in team `i` (i == number of teams: everyone without a team).
extern "C" fn team_section(ui: *mut c_void, ud: *mut c_void) {
    let _ = catch_unwind(|| unsafe {
        let i = ud as usize;
        let st = store::settings();
        let in_race = current_players();
        let members: Vec<&(String, String)> = st
            .labels
            .iter()
            .filter(|(_, v)| match st.teams.get(i) {
                Some(t) => v.trim() == t,
                None => !st.teams.iter().any(|t| t == v.trim()),
            })
            .collect();
        // players in the current race first
        let mut rows: Vec<&&(String, String)> = members.iter().filter(|(k, _)| in_race.contains(k)).collect();
        rows.extend(members.iter().filter(|(k, _)| !in_race.contains(k)));
        for (player, note) in rows {
            ROW_PLAYER.with(|r| *r.borrow_mut() = (player.clone(), note.clone(), in_race.contains(player)));
            row(ui, player_row);
        }
    });
}

/// A player: team picker, then the name.
extern "C" fn player_row(ui: *mut c_void, _: *mut c_void) {
    let _ = catch_unwind(|| unsafe {
        let (player, note, here) = ROW_PLAYER.with(|r| r.borrow().clone());
        let st = store::settings();
        let current = st.teams.iter().position(|t| t == note.trim());
        match api().ui_combo_menu {
            Some(f) => {
                let names: Vec<CString> = std::iter::once("No team".to_string()).chain(st.teams.iter().cloned()).map(|t| cstr(&t)).collect();
                let ptrs: Vec<*const c_char> = names.iter().map(|c| c.as_ptr()).collect();
                let mut sel: i32 = current.map(|i| i as i32 + 1).unwrap_or(0);
                if f(ui, cstr(&format!("bc-pick-{player}")).as_ptr(), &mut sel, ptrs.as_ptr(), ptrs.len(), null_mut(), 0) {
                    let team = if sel <= 0 { None } else { st.teams.get(sel as usize - 1).map(String::as_str) };
                    store::set_team(&player, team);
                }
            }
            None => {
                // older Hachimi: a button that moves the player to the next team
                let label_now = current.map(|i| st.teams[i].clone()).unwrap_or_else(|| "No team".into());
                if small_button(ui, &format!("{label_now} >")) {
                    let next = match current {
                        None => st.teams.first(),
                        Some(i) => st.teams.get(i + 1),
                    };
                    store::set_team(&player, next.map(String::as_str));
                }
            }
        }
        let name = format!("{}{}", if here { "* " } else { "" }, short(&player, 28));
        match current {
            Some(i) => colored(ui, st.theme.team(i), &name),
            None => label(ui, &name),
        }
    });
}

extern "C" fn players_bottom(ui: *mut c_void, _: *mut c_void) {
    let _ = catch_unwind(|| unsafe {
        let armed = RESET_ARMED.lock().unwrap().is_some_and(|t| t.elapsed() < Duration::from_secs(5));
        if button(ui, if armed { "Click again to clear all players and teams" } else { "Reset (tournament over)" }) {
            if armed {
                store::reset_roster();
                NOTE_GENERATION.fetch_add(1, Ordering::AcqRel);
                *RESET_ARMED.lock().unwrap() = None;
                notify("BunnyCast: players and teams cleared");
            } else {
                *RESET_ARMED.lock().unwrap() = Some(Instant::now());
            }
        }
    });
}

// ---------------------------------------------------------------------------
// Hide game UI: press Hachimi's own hide-UI key (Hachimi does the hiding)
// ---------------------------------------------------------------------------

#[cfg(windows)]
#[link(name = "user32")]
extern "system" {
    fn EnumWindows(cb: extern "system" fn(isize, isize) -> i32, lparam: isize) -> i32;
    fn GetWindowThreadProcessId(hwnd: isize, pid: *mut u32) -> u32;
    fn IsWindowVisible(hwnd: isize) -> i32;
    fn GetClassNameW(hwnd: isize, buf: *mut u16, len: i32) -> i32;
    fn PostMessageW(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> i32;
    fn MapVirtualKeyW(code: u32, map_type: u32) -> u32;
}
#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentProcessId() -> u32;
}

#[cfg(windows)]
static FOUND_HWND: Mutex<(isize, bool)> = Mutex::new((0, false));

#[cfg(windows)]
extern "system" fn enum_cb(hwnd: isize, _: isize) -> i32 {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid != GetCurrentProcessId() || IsWindowVisible(hwnd) == 0 {
            return 1;
        }
        let mut buf = [0u16; 64];
        let n = GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32).max(0) as usize;
        let is_unity = String::from_utf16_lossy(&buf[..n]) == "UnityWndClass";
        if let Ok(mut f) = FOUND_HWND.lock() {
            if is_unity {
                *f = (hwnd, true);
                return 0;
            }
            if f.0 == 0 {
                f.0 = hwnd;
            }
        }
        1
    }
}

#[cfg(windows)]
fn game_window() -> isize {
    if let Ok(mut f) = FOUND_HWND.lock() {
        *f = (0, false);
    }
    unsafe { EnumWindows(enum_cb, 0) };
    FOUND_HWND.lock().map(|f| f.0).unwrap_or(0)
}

/// Reads hachimi/config.json: (hide-UI hotkey enabled, key code).
/// A key anywhere in Hachimi's config (some live under "windows").
fn find_key<'a>(v: &'a serde_json::Value, key: &str) -> Option<&'a serde_json::Value> {
    let o = v.as_object()?;
    o.get(key).or_else(|| o.values().find_map(|c| find_key(c, key)))
}

fn hide_ui_hotkey() -> (bool, u32) {
    let mut enabled = false;
    let mut key = 0x2D; // VK_INSERT, Hachimi's default
    let base = api().get_base_dir.map(|f| unsafe { f() }).filter(|p| !p.is_null());
    if let Some(p) = base {
        let dir = unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned();
        let path = std::path::Path::new(&dir).join("config.json");
        if let Some(cfg) = std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()) {
            enabled = find_key(&cfg, "hide_ingame_ui_hotkey").and_then(|v| v.as_bool()).unwrap_or(false);
            if let Some(k) = find_key(&cfg, "hide_ingame_ui_hotkey_bind").and_then(|v| v.as_u64()) {
                key = k as u32;
            }
        }
    }
    (enabled, key)
}

#[cfg(not(windows))]
fn toggle_game_ui() -> bool {
    let (enabled, _) = hide_ui_hotkey();
    if enabled {
        UI_HIDDEN.fetch_xor(true, Ordering::AcqRel);
        log("game UI toggled (test build)");
    } else {
        notify("Turn on \"Hide in-game UI hotkey\" in Hachimi's settings first");
    }
    enabled
}

#[cfg(windows)]
fn toggle_game_ui() -> bool {
    let (enabled, key) = hide_ui_hotkey();
    if !enabled {
        notify("Turn on \"Hide ingame UI hotkey\" in Hachimi's settings, or use Danger Zone > Toggle game UI");
        return false;
    }
    let hwnd = game_window();
    if hwnd == 0 {
        notify("BunnyCast: game window not found");
        return false;
    }
    UI_HIDDEN.fetch_xor(true, Ordering::AcqRel);
    unsafe {
        let scan = MapVirtualKeyW(key, 0) as isize;
        const WM_KEYDOWN: u32 = 0x0100;
        const WM_KEYUP: u32 = 0x0101;
        PostMessageW(hwnd, WM_KEYDOWN, key as usize, 1 | (scan << 16));
        PostMessageW(hwnd, WM_KEYUP, key as usize, 1 | (scan << 16) | (1 << 30) | (1 << 31));
    }
    true
}

/// The player showed or hid the game UI themselves (menu button or Hachimi's
/// key). Shown during a race means "I want it back", e.g. to press Skip, so
/// auto hide leaves it shown for the rest of that race.
fn manual_ui_toggle() {
    *REFRESH.lock().unwrap() = Refresh::Idle;
    AUTO_HIDDEN.store(false, Ordering::Release);
    if !UI_HIDDEN.load(Ordering::Acquire) && IN_RACE.load(Ordering::Acquire) {
        AUTO_HIDE_DONE.store(true, Ordering::Release);
        log("game UI shown by the player: staying shown for this race");
    }
}

/// Watches for the player pressing Hachimi's hide-UI key themselves (Hachimi
/// toggles the UI on it), so our idea of hidden/shown stays right. Only reads
/// the keyboard state: our own posted key presses don't show up here.
#[derive(Default)]
struct KeyWatch {
    primed: bool,
    down: bool,
}

#[cfg(windows)]
#[link(name = "user32")]
extern "system" {
    fn GetAsyncKeyState(key: i32) -> i16;
    fn GetForegroundWindow() -> isize;
}

#[cfg(windows)]
fn watch_hide_key(w: &mut KeyWatch) {
    if !HIDE_UI_READY.load(Ordering::Acquire) {
        *w = KeyWatch::default();
        return;
    }
    let key = HIDE_UI_KEY.load(Ordering::Acquire);
    let st = unsafe { GetAsyncKeyState(key as i32) } as u16;
    let down = st & 0x8000 != 0;
    let tapped = st & 1 != 0; // pressed and released between two polls
    if !w.primed {
        // the first read can report an old press
        *w = KeyWatch { primed: true, down };
        return;
    }
    let pressed = !w.down && (down || tapped);
    w.down = down;
    if pressed && game_has_focus() {
        UI_HIDDEN.fetch_xor(true, Ordering::AcqRel);
        manual_ui_toggle();
    }
}

#[cfg(not(windows))]
fn watch_hide_key(_: &mut KeyWatch) {}

/// The key went to the game (not to OBS or a browser in front of it).
#[cfg(windows)]
fn game_has_focus() -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg == 0 {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, &mut pid);
        pid == GetCurrentProcessId()
    }
}

fn key_name(vk: u32) -> String {
    match vk {
        0x2D => "Insert".into(),
        0x2E => "Delete".into(),
        0x24 => "Home".into(),
        0x23 => "End".into(),
        0x21 => "Page Up".into(),
        0x22 => "Page Down".into(),
        0x13 => "Pause".into(),
        0x91 => "Scroll Lock".into(),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        0x30..=0x39 | 0x41..=0x5A => char::from(vk as u8).to_string(),
        _ => "Hachimi's hide-UI key".into(),
    }
}

/// Whether the game UI is hidden by our key presses (Hachimi's hide is a toggle).
static UI_HIDDEN: AtomicBool = AtomicBool::new(false);
/// This race's auto-hide is over (shown again at the finish); cleared when the race leaves.
static AUTO_HIDE_DONE: AtomicBool = AtomicBool::new(false);

/// Auto hide: hide the game UI when the gates open, show it again once everyone
/// has finished (for the win/lose scene), or when the race leaves the screen.
fn auto_hide_ui(in_race: bool, running: bool, t: f32) {
    let s = store::settings();
    let hidden = UI_HIDDEN.load(Ordering::Acquire);
    if !in_race {
        *REFRESH.lock().unwrap() = Refresh::Idle;
        AUTO_HIDE_DONE.store(false, Ordering::Release);
        if hidden && AUTO_HIDDEN.swap(false, Ordering::AcqRel) {
            toggle_game_ui();
        }
        return;
    }
    let last_finish = store::CURRENT
        .lock()
        .unwrap()
        .as_ref()
        .filter(|l| file_matches(l, t))
        .map(|l| l.race.runners.iter().map(|r| r.finish_time).filter(|f| f.is_finite()).fold(0.0f32, f32::max));
    let finished = last_finish.is_some_and(|f| f > 0.0 && t >= f + 0.5);
    // a race with no matching race file (e.g. a new kind of race horseACT
    // didn't save) is left alone: the game UI is only hidden for races we know
    let known = last_finish.is_some() && !safe_mode();
    if hidden && AUTO_HIDDEN.load(Ordering::Acquire) && finished {
        AUTO_HIDDEN.store(false, Ordering::Release);
        AUTO_HIDE_DONE.store(true, Ordering::Release);
        toggle_game_ui();
        return;
    }
    // Hiding the UI through an ult cut-in leaves the skill popups small and
    // centred until the UI is shown and hidden again, so do that right after
    // each cut-in (a split-second flicker). Shown and hidden with a few frames
    // in between so the game lays the UI out again.
    {
        let mut rf = REFRESH.lock().unwrap();
        let cutin = CUTIN.load(Ordering::Acquire);
        match *rf {
            Refresh::Idle if cutin && hidden => *rf = Refresh::InCutin,
            Refresh::InCutin if !cutin => *rf = Refresh::ShowAt(Instant::now() + Duration::from_millis(150)),
            Refresh::ShowAt(_) if cutin => *rf = Refresh::InCutin, // another ult right after: wait for that one too
            Refresh::ShowAt(at) if Instant::now() >= at => {
                *rf = Refresh::Idle;
                if hidden && toggle_game_ui() {
                    log("refreshing the game UI after a cut-in");
                    *rf = Refresh::HideAt(Instant::now() + Duration::from_millis(120));
                }
            }
            Refresh::HideAt(at) if Instant::now() >= at => {
                *rf = Refresh::Idle;
                if !UI_HIDDEN.load(Ordering::Acquire) {
                    if finished && AUTO_HIDDEN.swap(false, Ordering::AcqRel) {
                        AUTO_HIDE_DONE.store(true, Ordering::Release); // the race ended meanwhile: leave it shown
                    } else {
                        toggle_game_ui();
                    }
                }
            }
            _ => {}
        }
        if matches!(*rf, Refresh::HideAt(_)) {
            return; // mid-refresh: the UI is briefly shown on purpose
        }
    }
    if s.auto_hide_ui && known && !hidden && !AUTO_HIDE_DONE.load(Ordering::Acquire) && running && t > 0.3 && !finished && HIDE_UI_READY.load(Ordering::Acquire) {
        if toggle_game_ui() {
            AUTO_HIDDEN.store(true, Ordering::Release);
        }
    }
}
enum Refresh {
    Idle,
    InCutin,
    ShowAt(Instant),
    HideAt(Instant),
}
static REFRESH: Mutex<Refresh> = Mutex::new(Refresh::Idle);
/// The UI is hidden because auto hide did it (so auto hide may show it again).
static AUTO_HIDDEN: AtomicBool = AtomicBool::new(false);
