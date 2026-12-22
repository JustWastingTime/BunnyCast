//! Hide single pieces of the game's race UI (commentary, the race progress
//! bar, the umas on the left, the buttons) while leaving the rest alone.
//!
//! Only from the gates opening until the finish (see HIDE_PIECES_NOW): nothing
//! in the race UI is read or touched while the race loads or in the pre-race.
//!
//! No hooks. On the game's main thread (the same scheduled call that reads the
//! race clock) BunnyCast finds the race screen's `Gallop.RaceUI` through field
//! reads, lists the UI pieces it holds, and turns the ones picked in the menu
//! off with Unity's own `GameObject.SetActive(false)`, the same kind of switch
//! Hachimi's hide-UI key uses. The game may turn a piece back on (a new
//! commentary line), so this runs again on every sample.

use std::ffi::{c_char, c_void, CStr};
use std::ptr::null_mut;
use std::sync::{Mutex, OnceLock};

use crate::{find_class, find_field, is_alive, log, read_obj, store, sym, Race, FIELD_ATTRIBUTE_STATIC};

struct Ui {
    main_view_class: *mut c_void,
    race_ui_class: *mut c_void,
    component: *mut c_void,
    game_object: *mut c_void,
    /// RaceManager field holding the RaceMainViewController
    f_main_view: *mut c_void,
    /// RaceMainViewController._raceUI
    f_race_ui: *mut c_void,
    field_get_name: unsafe extern "C" fn(*mut c_void) -> *const c_char,
    class_get_name: unsafe extern "C" fn(*mut c_void) -> *const c_char,
    set_active: unsafe extern "C" fn(*mut c_void, bool),
    active_self: unsafe extern "C" fn(*mut c_void) -> bool,
    get_game_object: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
}
unsafe impl Send for Ui {}
unsafe impl Sync for Ui {}

static UI: OnceLock<Option<Ui>> = OnceLock::new();

/// One piece of the race UI: a RaceUI field holding a component or object.
struct Piece {
    name: String,
    go: *mut c_void,
}

struct State {
    /// the RaceUI the pieces below belong to
    race_ui: *mut c_void,
    /// RaceUI's own fields that can hold a piece: (field, name)
    fields: Vec<(*mut c_void, String)>,
    /// objects BunnyCast turned off (so it can turn them back on when unticked)
    hidden: Vec<*mut c_void>,
}
unsafe impl Send for State {}

static STATE: Mutex<State> = Mutex::new(State { race_ui: null_mut(), fields: vec![], hidden: vec![] });

/// The menu's groups. A piece belongs to a group by its field name in the
/// game's RaceUI; the names are matched loosely since we can't see them
/// ahead of time. Every race logs which piece went to which group.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Group {
    Buttons,
    Commentary,
    Progress,
    Umas,
}

fn group_of(field: &str) -> Option<Group> {
    let n = field.to_ascii_lowercase();
    let has = |w: &[&str]| w.iter().any(|x| n.contains(x));
    if has(&["skip", "button", "btn", "speed", "pause"]) {
        Some(Group::Buttons)
    } else if has(&["jikkyo", "comment", "message", "telop", "subtitle"]) {
        Some(Group::Commentary)
    } else if has(&["progress", "phase", "minimap", "map", "course", "distance", "remain", "section"]) {
        Some(Group::Progress)
    } else if has(&["rank", "order", "position", "chara", "horse", "icon", "place", "face"]) {
        Some(Group::Umas)
    } else {
        None
    }
}

fn wanted(g: Group, s: &store::Settings) -> bool {
    match g {
        Group::Buttons => s.hide_buttons,
        Group::Commentary => s.hide_commentary,
        Group::Progress => s.hide_progress,
        Group::Umas => s.hide_umas,
    }
}

unsafe fn init(r: &Race) -> Option<Ui> {
    let icall: unsafe extern "C" fn(*const c_char) -> *mut c_void = sym("il2cpp_resolve_icall")?;
    let ic = |s: &CStr| {
        let p = icall(s.as_ptr());
        (!p.is_null()).then_some(p)
    };
    let main_view_class = find_class("umamusume.dll", "Gallop", "RaceMainViewController");
    let race_ui_class = find_class("umamusume.dll", "Gallop", "RaceUI");
    let component = find_class("UnityEngine.CoreModule.dll", "UnityEngine", "Component");
    let game_object = find_class("UnityEngine.CoreModule.dll", "UnityEngine", "GameObject");
    if main_view_class.is_null() || race_ui_class.is_null() || component.is_null() || game_object.is_null() {
        log("race UI pieces: classes not found");
        return None;
    }
    // RaceManager (or a base class) has an instance field of type RaceMainViewController
    let mut f_main_view = null_mut();
    let mut class = r.race_manager;
    'outer: for _ in 0..6 {
        if class.is_null() {
            break;
        }
        let mut iter = null_mut();
        loop {
            let f = (r.il.class_get_fields)(class, &mut iter);
            if f.is_null() {
                break;
            }
            if (r.il.field_get_flags)(f) & FIELD_ATTRIBUTE_STATIC != 0 {
                continue;
            }
            let ty = (r.il.field_get_type)(f);
            let k = if ty.is_null() { null_mut() } else { (r.il.class_from_type)(ty) };
            if !k.is_null() && (r.il.class_is_assignable_from)(main_view_class, k) {
                f_main_view = f;
                break 'outer;
            }
        }
        class = (r.il.class_get_parent)(class);
    }
    let f_race_ui = find_field(main_view_class, "_raceUI");
    if f_main_view.is_null() || f_race_ui.is_null() {
        log("race UI pieces: RaceManager -> RaceMainViewController -> _raceUI not found");
        return None;
    }
    let ui = Ui {
        main_view_class,
        race_ui_class,
        component,
        game_object,
        f_main_view,
        f_race_ui,
        field_get_name: sym("il2cpp_field_get_name")?,
        class_get_name: sym("il2cpp_class_get_name")?,
        set_active: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void, bool)>(ic(c"UnityEngine.GameObject::SetActive(System.Boolean)")?),
        active_self: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void) -> bool>(ic(c"UnityEngine.GameObject::get_activeSelf()")?),
        get_game_object: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void) -> *mut c_void>(ic(c"UnityEngine.Component::get_gameObject()")?),
    };
    log("race UI pieces: ready");
    Some(ui)
}

unsafe fn name_of(p: *const c_char) -> String {
    if p.is_null() {
        String::new()
    } else {
        CStr::from_ptr(p).to_string_lossy().into_owned()
    }
}

/// RaceUI's instance fields (its own and its game base classes') whose
/// declared type is a Component or GameObject, so their value is always an
/// object reference. Fields of any other type (numbers, structs, lists) are
/// only named in the log and never read: reading a number as an object
/// pointer is what crashed the first test build.
unsafe fn list_fields(r: &Race, ui: &Ui, race_ui: *mut c_void) -> (Vec<(*mut c_void, String)>, Vec<String>) {
    let mut out = vec![];
    let mut other = vec![];
    let mut class = (r.il.object_get_class)(race_ui);
    for _ in 0..4 {
        if class.is_null() || name_of((ui.class_get_name)(class)) == "MonoBehaviour" {
            break;
        }
        let mut iter = null_mut();
        loop {
            let f = (r.il.class_get_fields)(class, &mut iter);
            if f.is_null() {
                break;
            }
            if (r.il.field_get_flags)(f) & FIELD_ATTRIBUTE_STATIC != 0 {
                continue;
            }
            let name = name_of((ui.field_get_name)(f));
            let ty = (r.il.field_get_type)(f);
            let k = if ty.is_null() { null_mut() } else { (r.il.class_from_type)(ty) };
            if k.is_null() {
                other.push(name);
                continue;
            }
            let kind = name_of((ui.class_get_name)(k));
            if (r.il.class_is_assignable_from)(ui.component, k) || (r.il.class_is_assignable_from)(ui.game_object, k) {
                out.push((f, name));
            } else {
                other.push(format!("{name}: {kind}"));
            }
        }
        class = (r.il.class_get_parent)(class);
    }
    (out, other)
}

/// The GameObject behind a field's value, if it is a live component or object.
unsafe fn piece_object(r: &Race, ui: &Ui, value: *mut c_void) -> Option<(*mut c_void, String)> {
    if value.is_null() || !is_alive(r, value) {
        return None;
    }
    let k = (r.il.object_get_class)(value);
    let kind = name_of((ui.class_get_name)(k));
    if (r.il.class_is_assignable_from)(ui.game_object, k) {
        return Some((value, kind));
    }
    if (r.il.class_is_assignable_from)(ui.component, k) {
        let go = (ui.get_game_object)(value);
        if !go.is_null() && is_alive(r, go) {
            return Some((go, kind));
        }
    }
    None
}

/// Runs on every sample while a race is on screen (main thread).
pub(crate) unsafe fn apply(r: &Race, rm: *mut c_void) {
    let now = crate::HIDE_PIECES_NOW.load(std::sync::atomic::Ordering::Acquire);
    let mut st = STATE.lock().unwrap();
    if !now && st.hidden.is_empty() {
        return; // before the gates, or after the finish with nothing to undo
    }
    let Some(ui) = UI.get_or_init(|| init(r)).as_ref() else { return };
    let main_view = read_obj(rm, ui.f_main_view);
    if main_view.is_null() || !is_alive(r, main_view) || !(r.il.class_is_assignable_from)(ui.main_view_class, (r.il.object_get_class)(main_view)) {
        return;
    }
    let race_ui = read_obj(main_view, ui.f_race_ui);
    if race_ui.is_null() || !is_alive(r, race_ui) || !(r.il.class_is_assignable_from)(ui.race_ui_class, (r.il.object_get_class)(race_ui)) {
        return;
    }
    if st.race_ui != race_ui {
        // a new race screen: list its pieces once (and log them, to check the groups)
        st.race_ui = race_ui;
        st.hidden.clear();
        log("race UI pieces: reading the race screen");
        let (fields, other) = list_fields(r, ui, race_ui);
        st.fields = fields;
        log(&format!("race UI other fields: {}", other.join(", ")));
        let lines: Vec<String> = st.fields.iter().map(|(_, n)| format!("{n} -> {:?}", group_of(n))).collect();
        log(&format!("race UI pieces ({}): {}", st.fields.len(), lines.join(", ")));
    }
    let s = store::settings();
    let mut pieces: Vec<Piece> = vec![];
    for (f, name) in &st.fields {
        if let Some((go, _)) = piece_object(r, ui, read_obj(race_ui, *f)) {
            pieces.push(Piece { name: name.clone(), go });
        }
    }
    for p in &pieces {
        let hide = now && group_of(&p.name).is_some_and(|g| wanted(g, &s));
        let ours = st.hidden.contains(&p.go);
        if hide {
            if (ui.active_self)(p.go) {
                (ui.set_active)(p.go, false);
                if !ours {
                    st.hidden.push(p.go);
                }
            }
        } else if ours {
            // finished, or unticked: give back only what BunnyCast took away
            (ui.set_active)(p.go, true);
            st.hidden.retain(|g| *g != p.go);
        }
    }
    if !now {
        st.hidden.clear(); // anything left wasn't found again (gone with its object)
    }
}

/// The race scene is gone: its objects go with it.
pub(crate) fn left_race() {
    if let Ok(mut st) = STATE.try_lock() {
        if !st.race_ui.is_null() {
            st.race_ui = null_mut();
            st.fields.clear();
            st.hidden.clear();
        }
    }
}
