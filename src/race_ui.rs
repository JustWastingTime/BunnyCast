//! Hide single pieces of the game's race UI (commentary, the race progress
//! bar, the umas on the left, the buttons) while leaving the rest alone.
//!
//! Only while the race is actually running (see HIDE_PIECES_NOW in lib.rs):
//! nothing in the race UI is read or touched while the race loads, in the
//! pre-race, or after the finish.
//!
//! No hooks. On the game's main thread (the same scheduled call that reads the
//! race clock) BunnyCast finds the race screen's `Gallop.RaceUI` through field
//! reads (RaceManager -> RaceMainViewController -> _raceUI) and reads only the
//! named fields below. A piece is hidden by shrinking it to scale 0 and shown
//! again by putting its scale back. It is never switched off
//! (SetActive(false)): that stops the piece's scripts and animations, which
//! the game may be waiting on. The game can put a scale back itself during an
//! animation, so this runs again on every sample.

use std::ffi::{c_char, c_void, CStr};
use std::ptr::null_mut;
use std::sync::{Mutex, OnceLock};

use crate::{find_class, find_field, is_alive, log, read_obj, store, sym, Race, FIELD_ATTRIBUTE_STATIC};

/// The game's RaceUI fields for each menu option, as logged by the game
/// itself (2026-12-22). Anything not named here is never read or touched.
const COMMENTARY: &[&str] = &["_jikkyouWindowGroup"];
const PROGRESS: &[&str] = &["_minimap"];
const UMAS: &[&str] = &["_rankUIRoot"];
const BUTTONS: &[&str] = &[
    "_skipBtn",
    "_skipButtonCommon",
    "_pauseBtn",
    "_pauseButtonCommon",
    "_fastForwardUI",
    "_changeCameraBtn",
    "_cameraButtonCommon",
    "_photoButton",
    "_changeMarkerVisibleButton",
];

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Debug)]
struct Vec3 {
    x: f32,
    y: f32,
    z: f32,
}
const ZERO: Vec3 = Vec3 { x: 0.0, y: 0.0, z: 0.0 };

type Want = fn(&store::Settings) -> bool;

struct Ui {
    main_view_class: *mut c_void,
    race_ui_class: *mut c_void,
    component: *mut c_void,
    game_object: *mut c_void,
    /// RaceManager field holding the RaceMainViewController
    f_main_view: *mut c_void,
    /// RaceMainViewController._raceUI
    f_race_ui: *mut c_void,
    /// (menu option, RaceUI field) for every name above that the game has
    pieces: Vec<(Want, *mut c_void)>,
    get_transform: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    /// GameObject.transform (some buttons are GameObject fields)
    go_transform: Option<unsafe extern "C" fn(*mut c_void) -> *mut c_void>,
    get_scale: unsafe extern "C" fn(*mut c_void, *mut Vec3),
    set_scale: unsafe extern "C" fn(*mut c_void, *const Vec3),
}
unsafe impl Send for Ui {}
unsafe impl Sync for Ui {}

static UI: OnceLock<Option<Ui>> = OnceLock::new();

struct State {
    /// the RaceUI the hidden pieces belong to
    race_ui: *mut c_void,
    /// (transform, its scale before BunnyCast shrank it)
    hidden: Vec<(*mut c_void, Vec3)>,
}
unsafe impl Send for State {}

static STATE: Mutex<State> = Mutex::new(State { race_ui: null_mut(), hidden: vec![] });

unsafe fn init(r: &Race) -> Option<Ui> {
    let icall: unsafe extern "C" fn(*const c_char) -> *mut c_void = sym("il2cpp_resolve_icall")?;
    let ic = |s: &CStr| {
        let p = icall(s.as_ptr());
        if p.is_null() {
            log(&format!("race UI pieces: {} not found", s.to_string_lossy()));
        }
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
    let go_transform = {
        let p = icall(c"UnityEngine.GameObject::get_transform()".as_ptr());
        if p.is_null() {
            log("race UI pieces: GameObject.transform not found, GameObject pieces skipped");
            None
        } else {
            Some(std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void) -> *mut c_void>(p))
        }
    };
    // only fields that exist and are declared as a Component or GameObject
    // (an object reference with a transform); anything else is left alone
    let groups: [(&[&str], Want); 4] = [
        (COMMENTARY, |s| s.hide_commentary),
        (PROGRESS, |s| s.hide_progress),
        (UMAS, |s| s.hide_umas),
        (BUTTONS, |s| s.hide_buttons),
    ];
    let mut pieces: Vec<(Want, *mut c_void)> = vec![];
    let mut missing: Vec<String> = vec![];
    let class_name: unsafe extern "C" fn(*mut c_void) -> *const c_char = sym("il2cpp_class_get_name")?;
    for (names, want) in groups {
        for n in names {
            let f = find_field_deep(r, race_ui_class, n);
            let ty = if f.is_null() { std::ptr::null() } else { (r.il.field_get_type)(f) };
            let k = if ty.is_null() { null_mut() } else { (r.il.class_from_type)(ty) };
            let is_go = !k.is_null() && go_transform.is_some() && (r.il.class_is_assignable_from)(game_object, k);
            if !k.is_null() && (r.il.field_get_flags)(f) & FIELD_ATTRIBUTE_STATIC == 0 && ((r.il.class_is_assignable_from)(component, k) || is_go) {
                pieces.push((want, f));
            } else if f.is_null() {
                missing.push(format!("{n} (no such field)"));
            } else {
                let ty = if k.is_null() { "?".to_string() } else { CStr::from_ptr(class_name(k)).to_string_lossy().into_owned() };
                missing.push(format!("{n} (type {ty})"));
            }
        }
    }
    if !missing.is_empty() {
        log(&format!("race UI pieces: skipped: {}", missing.join(", ")));
    }
    let ui = Ui {
        main_view_class,
        race_ui_class,
        component,
        game_object,
        f_main_view,
        f_race_ui,
        pieces,
        go_transform,
        get_transform: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void) -> *mut c_void>(ic(c"UnityEngine.Component::get_transform()")?),
        get_scale: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void, *mut Vec3)>(ic(c"UnityEngine.Transform::get_localScale_Injected(UnityEngine.Vector3&)")?),
        set_scale: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void, *const Vec3)>(ic(c"UnityEngine.Transform::set_localScale_Injected(UnityEngine.Vector3&)")?),
    };
    log(&format!("race UI pieces: ready ({} pieces)", ui.pieces.len()));
    Some(ui)
}

/// A field by name on the class or one of its base classes (some RaceUI
/// buttons are declared on a base class).
unsafe fn find_field_deep(r: &Race, class: *mut c_void, name: &str) -> *mut c_void {
    let mut k = class;
    for _ in 0..6 {
        if k.is_null() {
            break;
        }
        let f = find_field(k, name);
        if !f.is_null() {
            return f;
        }
        k = (r.il.class_get_parent)(k);
    }
    null_mut()
}

/// The live transform of a piece (a Component or GameObject field's value), or None.
unsafe fn transform_of(r: &Race, ui: &Ui, value: *mut c_void) -> Option<*mut c_void> {
    if value.is_null() || !is_alive(r, value) {
        return None;
    }
    let k = (r.il.object_get_class)(value);
    let t = if (r.il.class_is_assignable_from)(ui.component, k) {
        (ui.get_transform)(value)
    } else if let (true, Some(f)) = ((r.il.class_is_assignable_from)(ui.game_object, k), ui.go_transform) {
        f(value)
    } else {
        return None;
    };
    (!t.is_null() && is_alive(r, t)).then_some(t)
}

/// Runs on every sample while a race is on screen (main thread). `now` says
/// whether the picked pieces should be hidden right now.
pub(crate) unsafe fn apply(r: &Race, rm: *mut c_void, now: bool) {
    let mut st = STATE.lock().unwrap();
    if !now && st.hidden.is_empty() {
        return; // nothing hidden and nothing to hide: don't touch the game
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
        st.race_ui = race_ui;
        st.hidden.clear(); // a different race screen: the old pieces are gone
    }
    let s = store::settings();
    let mut keep: Vec<(*mut c_void, Vec3)> = vec![];
    for (want, f) in &ui.pieces {
        let Some(t) = transform_of(r, ui, read_obj(race_ui, *f)) else { continue };
        let ours = st.hidden.iter().find(|(h, _)| *h == t).map(|(_, sc)| *sc);
        if now && want(&s) {
            let mut sc = ZERO;
            (ui.get_scale)(t, &mut sc);
            if sc != ZERO {
                (ui.set_scale)(t, &ZERO);
            }
            // keep the scale from before we first shrank it (or a newer one
            // the game set meanwhile)
            let orig = if sc != ZERO { sc } else { ours.unwrap_or(sc) };
            if orig != ZERO && !keep.iter().any(|(h, _)| *h == t) {
                keep.push((t, orig));
            }
        } else if let Some(orig) = ours {
            (ui.set_scale)(t, &orig); // shown again: put back what was there
        }
    }
    st.hidden = keep;
}

/// The race scene is gone: its objects go with it.
pub(crate) fn left_race() {
    if let Ok(mut st) = STATE.try_lock() {
        if !st.race_ui.is_null() {
            st.race_ui = null_mut();
            st.hidden.clear();
        }
    }
}
