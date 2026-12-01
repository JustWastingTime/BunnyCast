//! Test harness: pretends to be Hachimi + the game so the plugin can be tested
//! without the game. Simulates a race clock (gates open, racing, a pause, the
//! end), calls the plugin's menu section like Hachimi's menu does, clicks
//! buttons, and prints what the plugin drew.
//!
//! Run (Linux/macOS/Windows host):  cargo run --example fake_host --target <host>
//! with BC_HACHIMI_DIR pointing at a folder holding Hachimi's config.json.

use std::ffi::{c_char, c_int, c_void, CStr};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicPtr, AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[repr(C)]
struct Obj {
    class: *mut c_void,
    cached_ptr: usize,
    a: *mut c_void, // _horseManager / _reader
    t: f32,         // _curTime
}

// classes and fields are just distinct addresses
static CLASSES: [u8; 8] = [0; 8];
fn class(i: usize) -> *mut c_void {
    &CLASSES[i] as *const u8 as *mut c_void
}
const RACE_MANAGER: usize = 0;
const REPLAY_MANAGER: usize = 1;
const READER: usize = 2;
const UNITY_OBJECT: usize = 3;
static FIELDS: [u8; 8] = [0; 8];
fn field(i: usize) -> *mut c_void {
    &FIELDS[i] as *const u8 as *mut c_void
}
const F_INSTANCE: usize = 0;
const F_HORSE_MANAGER: usize = 1;
const F_READER: usize = 2;
const F_CUR_TIME: usize = 3;
const F_CACHED_PTR: usize = 4;
static TYPE_RACE_MANAGER: u8 = 0;

static CURRENT_RM: AtomicPtr<Obj> = AtomicPtr::new(null_mut());
static READER_OBJ: AtomicPtr<Obj> = AtomicPtr::new(null_mut());
static GAME_T: AtomicU32 = AtomicU32::new(0);

static MENU: Mutex<Option<(extern "C" fn(*mut c_void, *mut c_void), usize)>> = Mutex::new(None);
static DRAWN: Mutex<Vec<String>> = Mutex::new(Vec::new());
static CLICK: Mutex<Option<String>> = Mutex::new(None);
static NOTES: Mutex<Vec<String>> = Mutex::new(Vec::new());

unsafe fn s(p: *const c_char) -> String {
    CStr::from_ptr(p).to_string_lossy().into_owned()
}

unsafe extern "C" fn log(_l: i32, _t: *const c_char, m: *const c_char) {
    println!("  [plugin log] {}", s(m));
}
unsafe extern "C" fn get_image(_n: *const c_char) -> *const c_void {
    1 as _
}
unsafe extern "C" fn get_class(_i: *const c_void, _ns: *const c_char, n: *const c_char) -> *mut c_void {
    match s(n).as_str() {
        "RaceManager" => class(RACE_MANAGER),
        "RaceHorseManagerReplay" => class(REPLAY_MANAGER),
        "RaceSimulateReader" => class(READER),
        "Object" => class(UNITY_OBJECT),
        "RaceManagerReplayBase" => class(REPLAY_BASE),
        "RaceSkillCutInReserveCreator" => class(CUTIN_CREATOR),
        _ => null_mut(),
    }
}
unsafe extern "C" fn get_field(_c: *mut c_void, n: *const c_char) -> *mut c_void {
    match s(n).as_str() {
        "_horseManager" => field(F_HORSE_MANAGER),
        "_reader" => field(F_READER),
        "_curTime" => field(F_CUR_TIME),
        "m_CachedPtr" => field(F_CACHED_PTR),
        _ => null_mut(),
    }
}
unsafe extern "C" fn get_field_value(obj: *mut c_void, f: *mut c_void, out: *mut c_void) {
    let o = obj as *mut Obj;
    if f == field(F_CACHED_PTR) {
        *(out as *mut usize) = (*o).cached_ptr;
    } else if f == field(F_HORSE_MANAGER) || f == field(F_READER) {
        *(out as *mut *mut c_void) = (*o).a;
    } else if f == field(F_CUR_TIME) {
        *(out as *mut f32) = f32::from_bits(GAME_T.load(Ordering::Acquire));
    }
}
unsafe extern "C" fn get_static_field_value(f: *mut c_void, out: *mut c_void) {
    assert_eq!(f, field(F_INSTANCE));
    *(out as *mut *mut c_void) = CURRENT_RM.load(Ordering::Acquire) as _;
}
unsafe extern "C" fn object_get_class(o: *mut c_void) -> *mut c_void {
    (*(o as *mut Obj)).class
}
const RACE_MANAGER_SUBCLASS: usize = 5;
const REPLAY_BASE: usize = 6;
const CUTIN_CREATOR: usize = 7;
// the game's AddCutInInfo overloads: count how many cut-ins really got queued
static QUEUED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
extern "C" fn game_add4(_t: *mut c_void, _h: *mut c_void, _c: i32, skill: i32, time: f32, _m: *mut c_void) {
    assert_eq!((skill, time), (100101, 12.5));
    QUEUED.fetch_add(1, Ordering::AcqRel);
}
extern "C" fn game_add5(_t: *mut c_void, _h: *mut c_void, _c: i32, skill: i32, _n: *mut c_void, time: f32, _m: *mut c_void) {
    assert_eq!((skill, time), (100102, 20.0));
    QUEUED.fetch_add(1, Ordering::AcqRel);
}
static ADD4_METHOD: [extern "C" fn(*mut c_void, *mut c_void, i32, i32, f32, *mut c_void); 1] = [game_add4];
static ADD5_METHOD: [extern "C" fn(*mut c_void, *mut c_void, i32, i32, *mut c_void, f32, *mut c_void); 1] = [game_add5];
// installed hooks: (original, hook)
static HOOKS: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());
unsafe extern "C" fn hachimi_instance() -> *const c_void {
    7 as _
}
unsafe extern "C" fn get_interceptor(h: *const c_void) -> *const c_void {
    assert_eq!(h as usize, 7);
    8 as _
}
unsafe extern "C" fn interceptor_hook(i: *const c_void, orig: *mut c_void, hook: *mut c_void) -> *mut c_void {
    assert_eq!(i as usize, 8);
    HOOKS.lock().unwrap().push((orig as usize, hook as usize));
    orig // the "trampoline" just calls the original
}
unsafe extern "C" fn interceptor_unhook(_i: *const c_void, _hook: *mut c_void) -> *mut c_void {
    null_mut()
}
/// what the game would do when a unique skill fires: call AddCutInInfo (through any hook)
fn game_queues_cutins() {
    let hooks = HOOKS.lock().unwrap().clone();
    let find = |orig: usize| hooks.iter().find(|h| h.0 == orig).map(|h| h.1).unwrap_or(orig);
    let a4: extern "C" fn(*mut c_void, *mut c_void, i32, i32, f32, *mut c_void) = unsafe { std::mem::transmute(find(ADD4_METHOD[0] as usize)) };
    let a5: extern "C" fn(*mut c_void, *mut c_void, i32, i32, *mut c_void, f32, *mut c_void) = unsafe { std::mem::transmute(find(ADD5_METHOD[0] as usize)) };
    a4(null_mut(), null_mut(), 2, 100101, 12.5, null_mut());
    a5(null_mut(), null_mut(), 3, 100102, null_mut(), 20.0, null_mut());
}
// a skill cut-in is playing (read through the game's IsPlayingCutIn getter)
static CUTIN_FAKE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
unsafe extern "C" fn is_playing_cutin(this: *mut c_void, _m: *mut c_void) -> bool {
    assert_eq!((*(this as *mut Obj)).class, class(RACE_MANAGER_SUBCLASS));
    CUTIN_FAKE.load(Ordering::Acquire)
}
// a MethodInfo starts with its code pointer
static CUTIN_METHOD: [unsafe extern "C" fn(*mut c_void, *mut c_void) -> bool; 1] = [is_playing_cutin];
unsafe extern "C" fn get_method_from_name(k: *mut c_void, n: *const c_char, args: c_int) -> *mut c_void {
    if k == class(REPLAY_BASE) && s(n) == "get_IsPlayingCutIn" && args == 0 {
        CUTIN_METHOD.as_ptr() as *mut c_void
    } else if k == class(CUTIN_CREATOR) && s(n) == "AddCutInInfo" && args == 4 {
        ADD4_METHOD.as_ptr() as *mut c_void
    } else if k == class(CUTIN_CREATOR) && s(n) == "AddCutInInfo" && args == 5 {
        ADD5_METHOD.as_ptr() as *mut c_void
    } else {
        null_mut()
    }
}
unsafe extern "C" fn is_assignable(k: *mut c_void, o: *mut c_void) -> bool {
    // the live instance is a subclass of RaceManager, like in the real game
    k == o || ((k == class(RACE_MANAGER) || k == class(REPLAY_BASE)) && o == class(RACE_MANAGER_SUBCLASS))
}
unsafe extern "C" fn class_get_fields(k: *mut c_void, iter: *mut *mut c_void) -> *mut c_void {
    // RaceManager has one static field of type RaceManager
    if k == class(RACE_MANAGER) && (*iter).is_null() {
        *iter = 1 as _;
        return field(F_INSTANCE);
    }
    null_mut()
}
unsafe extern "C" fn class_get_parent(_k: *mut c_void) -> *mut c_void {
    null_mut()
}
unsafe extern "C" fn field_get_flags(f: *mut c_void) -> c_int {
    if f == field(F_INSTANCE) { 0x10 } else { 0 }
}
unsafe extern "C" fn field_get_type(_f: *mut c_void) -> *const c_void {
    &TYPE_RACE_MANAGER as *const u8 as _
}
unsafe extern "C" fn class_from_type(t: *const c_void) -> *mut c_void {
    if t == &TYPE_RACE_MANAGER as *const u8 as *const c_void { class(RACE_MANAGER) } else { null_mut() }
}
static ATTACHED: Mutex<Vec<String>> = Mutex::new(Vec::new());
unsafe extern "C" fn domain_get() -> *mut c_void {
    1 as _
}
unsafe extern "C" fn thread_attach(_d: *mut c_void) -> *mut c_void {
    ATTACHED.lock().unwrap().push(std::thread::current().name().unwrap_or("?").to_string());
    2 as _
}
static DETACHES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
unsafe extern "C" fn thread_detach(_t: *mut c_void) {
    let me = std::thread::current().name().unwrap_or("?").to_string();
    let mut a = ATTACHED.lock().unwrap();
    let i = a.iter().position(|x| *x == me).expect("detach without attach");
    a.remove(i);
    DETACHES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}
unsafe extern "C" fn resolve_symbol(n: *const c_char) -> *mut c_void {
    match s(n).as_str() {
        "il2cpp_object_get_class" => object_get_class as _,
        "il2cpp_class_is_assignable_from" => is_assignable as _,
        "il2cpp_class_get_fields" => class_get_fields as _,
        "il2cpp_class_get_parent" => class_get_parent as _,
        "il2cpp_class_from_type" => class_from_type as _,
        "il2cpp_field_get_flags" => field_get_flags as _,
        "il2cpp_field_get_type" => field_get_type as _,
        "il2cpp_domain_get" => domain_get as _,
        "il2cpp_thread_attach" => thread_attach as _,
        "il2cpp_thread_detach" => thread_detach as _,
        "il2cpp_class_get_method_from_name" => get_method_from_name as _,
        _ => null_mut(),
    }
}
unsafe extern "C" fn main_thread() -> *mut c_void {
    1 as _
}
unsafe extern "C" fn schedule(_t: *mut c_void, cb: unsafe extern "C" fn()) {
    let me = std::thread::current().name().unwrap_or("?").to_string();
    assert!(ATTACHED.lock().unwrap().contains(&me), "schedule called from a thread not attached to the runtime: {me}");
    cb(); // the "main thread" runs it right away
}
unsafe extern "C" fn reg_section(cb: Option<extern "C" fn(*mut c_void, *mut c_void)>, ud: *mut c_void) -> bool {
    *MENU.lock().unwrap() = Some((cb.unwrap(), ud as usize));
    true
}
unsafe extern "C" fn reg_init(cb: Option<unsafe extern "C" fn(*mut c_void)>, ud: *mut c_void) -> bool {
    cb.unwrap()(ud);
    true
}
unsafe extern "C" fn notify(m: *const c_char) -> bool {
    NOTES.lock().unwrap().push(s(m));
    true
}
unsafe extern "C" fn text(_ui: *mut c_void, t: *const c_char) -> bool {
    DRAWN.lock().unwrap().push(s(t));
    true
}
unsafe extern "C" fn separator(_ui: *mut c_void) -> bool {
    true
}
unsafe extern "C" fn btn(_ui: *mut c_void, t: *const c_char) -> bool {
    let label = s(t);
    DRAWN.lock().unwrap().push(format!("[{label}]"));
    let mut c = CLICK.lock().unwrap();
    if c.as_deref() == Some(label.as_str()) {
        *c = None;
        return true;
    }
    false
}
unsafe extern "C" fn checkbox(_ui: *mut c_void, t: *const c_char, v: *mut bool) -> bool {
    DRAWN.lock().unwrap().push(format!("[{}] {}", if *v { "x" } else { " " }, s(t)));
    let hit = CLICK.lock().unwrap().as_deref() == Some(s(t).as_str());
    if hit {
        *v = !*v;
    }
    hit
}
unsafe extern "C" fn horizontal(ui: *mut c_void, cb: Option<extern "C" fn(*mut c_void, *mut c_void)>, ud: *mut c_void) -> bool {
    cb.unwrap()(ui, ud);
    true
}
type Cb = extern "C" fn(*mut c_void, *mut c_void);
static WINDOW: Mutex<Option<(Cb, Cb, usize)>> = Mutex::new(None);
static TYPE_INTO: Mutex<Option<(String, String)>> = Mutex::new(None); // (row label, text)
static LAST_LABEL: Mutex<String> = Mutex::new(String::new());
unsafe extern "C" fn new_window_id() -> i32 {
    7
}
unsafe extern "C" fn show_window(_id: i32, t: *const c_char, c: Option<Cb>, b: Option<Cb>, ud: *mut c_void) -> bool {
    NOTES.lock().unwrap().push(format!("window opened: {}", s(t)));
    *WINDOW.lock().unwrap() = Some((c.unwrap(), b.unwrap(), ud as usize));
    true
}
unsafe extern "C" fn close_window(_id: i32) {}
unsafe extern "C" fn scroll_area(ui: *mut c_void, _id: *const c_char, _h: bool, _v: bool, _w: f32, _hh: f32, cb: Option<Cb>, ud: *mut c_void) -> bool {
    cb.unwrap()(ui, ud);
    true
}
// the plugin draws the text box before the player's name, so the fake host
// types into the next box after the label it was asked about
unsafe extern "C" fn text_edit(_ui: *mut c_void, buf: *mut c_char, len: usize) -> bool {
    let cur = s(buf);
    let mut t = TYPE_INTO.lock().unwrap();
    let hit = t.as_ref().is_some_and(|(row, _)| row == "*next*");
    if hit {
        let (_, text) = t.take().unwrap();
        let b = text.as_bytes();
        let n = b.len().min(len - 1);
        std::ptr::copy_nonoverlapping(b.as_ptr(), buf as *mut u8, n);
        *buf.add(n) = 0;
        DRAWN.lock().unwrap().push(format!("<{}>", text));
        return true;
    }
    DRAWN.lock().unwrap().push(format!("<{cur}>"));
    false
}
static PICK: Mutex<Option<(String, i32)>> = Mutex::new(None); // (player, index)
unsafe extern "C" fn combo(_ui: *mut c_void, id: *const c_char, sel: *mut i32, items: *const *const c_char, n: usize, _s: *mut c_char, _l: usize) -> bool {
    let id = s(id);
    let names: Vec<String> = (0..n).map(|i| s(*items.add(i))).collect();
    DRAWN.lock().unwrap().push(format!("({} of {:?})", names[*sel as usize], names));
    let mut p = PICK.lock().unwrap();
    if let Some((who, i)) = p.as_ref() {
        if id == format!("bc-pick-{who}") {
            *sel = *i;
            *p = None;
            return true;
        }
    }
    false
}
unsafe extern "C" fn collapsing(ui: *mut c_void, _id: *const c_char, t: *const c_char, _o: bool, cb: Option<Cb>, ud: *mut c_void) -> bool {
    DRAWN.lock().unwrap().push(format!("v {}", s(t)));
    cb.unwrap()(ui, ud);
    true
}
unsafe extern "C" fn colored_label(_ui: *mut c_void, r: u8, g: u8, b: u8, _a: u8, t: *const c_char) -> bool {
    DRAWN.lock().unwrap().push(format!("#{r:02x}{g:02x}{b:02x} {}", s(t)));
    true
}
fn draw_window(click: Option<&str>, type_first: Option<&str>) -> Vec<String> {
    *CLICK.lock().unwrap() = click.map(str::to_string);
    *TYPE_INTO.lock().unwrap() = type_first.map(|t| ("*next*".to_string(), t.to_string()));
    DRAWN.lock().unwrap().clear();
    let (c, b, ud) = WINDOW.lock().unwrap().expect("no window");
    c(0x1 as _, ud as _);
    DRAWN.lock().unwrap().push("--".into());
    b(0x1 as _, ud as _);
    let _ = &LAST_LABEL;
    DRAWN.lock().unwrap().clone()
}
static BASE_DIR: std::sync::OnceLock<std::ffi::CString> = std::sync::OnceLock::new();
unsafe extern "C" fn base_dir() -> *const c_char {
    BASE_DIR.get_or_init(|| std::ffi::CString::new(std::env::var("BC_HACHIMI_DIR").unwrap_or_else(|_| "/nonexistent".into())).unwrap()).as_ptr()
}

extern "C" fn get_api(name: *const c_char) -> *mut c_void {
    let n = unsafe { s(name) };
    match n.as_str() {
        "log" => log as _,
        "il2cpp_get_assembly_image" => get_image as _,
        "il2cpp_get_class" => get_class as _,
        "il2cpp_get_field_from_name" => get_field as _,
        "il2cpp_get_field_value" => get_field_value as _,
        "il2cpp_get_static_field_value" => get_static_field_value as _,
        "il2cpp_resolve_symbol" => resolve_symbol as _,
        "il2cpp_get_main_thread" => main_thread as _,
        "il2cpp_schedule_on_thread" => schedule as _,
        "gui_register_menu_section" => reg_section as _,
        "hachimi_register_on_game_initialized" => reg_init as _,
        "gui_show_notification" => notify as _,
        "gui_ui_heading" | "gui_ui_label" | "gui_ui_small" => text as _,
        "gui_ui_separator" => separator as _,
        "gui_ui_button" | "gui_ui_small_button" => btn as _,
        "gui_ui_checkbox" => checkbox as _,
        "gui_ui_horizontal" => horizontal as _,
        "hachimi_get_base_dir" => base_dir as _,
        "hachimi_instance" => hachimi_instance as _,
        "hachimi_get_interceptor" => get_interceptor as _,
        "interceptor_hook" => interceptor_hook as _,
        "interceptor_unhook" => interceptor_unhook as _,
        "gui_new_window_id" => new_window_id as _,
        "gui_show_window" => show_window as _,
        "gui_close_window" => close_window as _,
        "gui_ui_scroll_area" => scroll_area as _,
        "gui_ui_text_edit_singleline" => text_edit as _,
        "gui_ui_combo_menu" => combo as _,
        "gui_ui_collapsing_header" => collapsing as _,
        "gui_ui_colored_label" => colored_label as _,
        // the plugin must never ask for the interceptor (hooks)
        n if n.starts_with("interceptor") || n == "hachimi_get_interceptor" => panic!("plugin asked for a hook API: {n}"),
        _ => null_mut(),
    }
}

fn draw_menu(click: Option<&str>) -> Vec<String> {
    *CLICK.lock().unwrap() = click.map(str::to_string);
    DRAWN.lock().unwrap().clear();
    let (cb, ud) = MENU.lock().unwrap().unwrap();
    cb(0x1 as _, ud as _);
    DRAWN.lock().unwrap().clone()
}

fn main() {
    let r = bunnycast::hachimi_init_v3(get_api, 3);
    assert!(matches!(r, bunnycast::InitResult::Ok));
    std::thread::sleep(Duration::from_millis(1500));
    println!("menu (lobby): {:?}", draw_menu(None));

    // race scene appears: RaceManager -> replay horse manager -> reader
    let reader = Box::into_raw(Box::new(Obj { class: class(READER), cached_ptr: 1, a: null_mut(), t: 0.0 }));
    READER_OBJ.store(reader, Ordering::Release);
    let hm = Box::into_raw(Box::new(Obj { class: class(REPLAY_MANAGER), cached_ptr: 1, a: reader as _, t: 0.0 }));
    let rm = Box::into_raw(Box::new(Obj { class: class(RACE_MANAGER_SUBCLASS), cached_ptr: 1, a: hm as _, t: 0.0 }));
    GAME_T.store(0f32.to_bits(), Ordering::Release);
    CURRENT_RM.store(rm, Ordering::Release);
    println!("SCENE race loaded, clock at 0 (gates closed)");
    std::thread::sleep(Duration::from_millis(1500));

    // gates open: clock runs at real speed for 4s
    println!("SCENE gates open");
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(4) {
        GAME_T.store(start.elapsed().as_secs_f32().to_bits(), Ordering::Release);
        std::thread::sleep(Duration::from_millis(16));
    }
    println!("GAME_T {:.2}", f32::from_bits(GAME_T.load(Ordering::Acquire)));
    println!("menu (racing): {:?}", draw_menu(None));
    println!("in-game overlay would draw: {}", bunnycast::overlay_ready());

    // a skipped cut-in: clock jumps ahead by 2s, keeps running 1s
    println!("SCENE clock jumps +2s");
    let base = 6.0f32;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(1) {
        GAME_T.store((base + start.elapsed().as_secs_f32()).to_bits(), Ordering::Release);
        std::thread::sleep(Duration::from_millis(16));
    }
    println!("GAME_T {:.2}", f32::from_bits(GAME_T.load(Ordering::Acquire)));
    std::thread::sleep(Duration::from_millis(400)); // let the post land

    // pause in game for 1.5s
    // ult skip: off by default, so nothing is hooked and cut-ins queue as normal
    assert!(HOOKS.lock().unwrap().is_empty(), "hooked while the ult skip is off");
    game_queues_cutins();
    assert_eq!(QUEUED.load(Ordering::Acquire), 2);
    println!("menu (ult skip on): {:?}", draw_menu(Some("Skip ult animations")).iter().filter(|l| l.contains("ult") || l.contains("Hooks") || l.contains("game")).collect::<Vec<_>>());
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(HOOKS.lock().unwrap().len(), 2, "both AddCutInInfo overloads hooked");
    game_queues_cutins();
    assert_eq!(QUEUED.load(Ordering::Acquire), 2, "cut-ins were skipped");
    println!("menu (ult skip working): {:?}", draw_menu(None).iter().filter(|l| l.contains("Skip") || l.contains("Skipped")).collect::<Vec<_>>());
    draw_menu(Some("Skip ult animations"));
    std::thread::sleep(Duration::from_millis(100));
    game_queues_cutins();
    assert_eq!(QUEUED.load(Ordering::Acquire), 4, "turned off: cut-ins pass through the hook");
    println!("menu (ult skip off again): {:?}", draw_menu(None).iter().filter(|l| l.contains("Skip") || l.contains("Off") || l.contains("closes")).collect::<Vec<_>>());
    println!("SCENE ult cut-in");
    CUTIN_FAKE.store(true, Ordering::Release);
    std::thread::sleep(Duration::from_millis(700));
    CUTIN_FAKE.store(false, Ordering::Release);
    std::thread::sleep(Duration::from_millis(700));
    println!("SCENE game paused");
    std::thread::sleep(Duration::from_millis(1500));
    println!("GAME_T {:.2}", f32::from_bits(GAME_T.load(Ordering::Acquire)));

    // buttons
    draw_menu(Some("+"));
    std::thread::sleep(Duration::from_millis(400));
    println!("menu (after Size +): {:?}", draw_menu(None));
    draw_menu(None);
    std::thread::sleep(Duration::from_millis(400));
    draw_menu(Some("Hide/show now"));

    // teams window: add two teams, rename one, put players in them
    println!("menu players line: {:?}", draw_menu(None).iter().filter(|l| l.contains("Players") || l.contains("Teams")).collect::<Vec<_>>());
    draw_menu(Some("Teams..."));
    draw_window(Some("+ Add team"), None);
    draw_window(Some("+ Add team"), None);
    draw_window(None, Some("Red Team")); // types into the first box: team 1's name
    *PICK.lock().unwrap() = Some(("Benjamin Ghazi".into(), 2));
    draw_window(None, None);
    *PICK.lock().unwrap() = Some(("HexSing".into(), 1));
    draw_window(None, None);
    *PICK.lock().unwrap() = Some(("Luna".into(), 2));
    draw_window(None, None);
    std::thread::sleep(Duration::from_millis(300));
    println!("window: {:#?}", draw_window(None, None));
    if let Ok(dir) = std::env::var("BC_HACHIMI_DIR") {
        let j: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(format!("{dir}/bunnycast.json")).unwrap()).unwrap();
        println!("teams: {}  notes: {}", j["teams"], j["labels"]);
    }
    draw_window(Some("Remove"), None);
    println!("after removing team 1: {:?}", draw_window(None, None).iter().filter(|l| l.starts_with("v ") || l.starts_with('#')).collect::<Vec<_>>());
    draw_window(Some("Reset (tournament over)"), None);
    draw_window(Some("Click again to clear all players and teams"), None);
    std::thread::sleep(Duration::from_millis(300));
    println!("window after reset: {:?}", draw_window(None, None));
    println!("notifications: {:?}", NOTES.lock().unwrap());

    // race scene destroyed
    unsafe { (*rm).cached_ptr = 0 };
    std::thread::sleep(Duration::from_millis(600));
    println!("menu (after race): {:?}", draw_menu(None));
    println!("in-game overlay would draw after the race: {}", bunnycast::overlay_ready());
    std::thread::sleep(std::time::Duration::from_millis(200));
    let left = ATTACHED.lock().unwrap().clone();
    let n = DETACHES.load(std::sync::atomic::Ordering::Relaxed);
    println!("attach/detach pairs: {n}, still attached between calls: {left:?}");
    assert!(n > 0, "worker never attached");
    assert!(left.len() <= 1, "worker thread stays attached (game would hang on quit): {left:?}");
    println!("DONE");
}
