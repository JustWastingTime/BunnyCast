//! Optional: skip ult (skill cut-in) animations. OFF by default.
//!
//! This is the one part of BunnyCast that hooks the game, so it only exists
//! when the user turns it on. Nothing is hooked until the first time the
//! setting is on; turning it off again lets every cut-in through (the hook
//! stays in place until the game closes, passing calls straight on).
//!
//! How: the race queues each cut-in through
//! `Gallop.RaceSkillCutInReserveCreator.AddCutInInfo` (two overloads, 4 and 5
//! arguments). If nothing is queued, the race never enters its cut-in state and
//! just carries on with the skill banner, like the mobile client. The idea is
//! the same one honse-tracker uses; this code is our own.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

static INSTALLED: AtomicBool = AtomicBool::new(false);
static FAILED: AtomicBool = AtomicBool::new(false);
static ORIG4: AtomicUsize = AtomicUsize::new(0);
static ORIG5: AtomicUsize = AtomicUsize::new(0);
static SKIPPED: AtomicUsize = AtomicUsize::new(0);
/// Mirror of the setting, so the hook only reads an atomic (no locks, no
/// allocation, nothing that can panic on the game's thread).
static ENABLED: AtomicBool = AtomicBool::new(false);

fn skipping() -> bool {
    let on = ENABLED.load(Ordering::Acquire);
    if on {
        SKIPPED.fetch_add(1, Ordering::Relaxed);
    }
    on
}

// AddCutInInfo(HorseData, RaceManager.CutInCategory, int skillId, float time) + MethodInfo*
type Add4 = extern "C" fn(*mut c_void, *mut c_void, i32, i32, f32, *mut c_void);
extern "C" fn add4(this: *mut c_void, horse: *mut c_void, cat: i32, skill: i32, time: f32, m: *mut c_void) {
    if skipping() {
        return;
    }
    // every argument, including IL2CPP's MethodInfo*, goes on to the game untouched
    let p = ORIG4.load(Ordering::Acquire);
    if p != 0 {
        let f: Add4 = unsafe { std::mem::transmute(p) };
        f(this, horse, cat, skill, time, m)
    }
}

// AddCutInInfo(HorseData, RaceManager.CutInCategory, int skillId, string cutInName, float time) + MethodInfo*
type Add5 = extern "C" fn(*mut c_void, *mut c_void, i32, i32, *mut c_void, f32, *mut c_void);
extern "C" fn add5(this: *mut c_void, horse: *mut c_void, cat: i32, skill: i32, name: *mut c_void, time: f32, m: *mut c_void) {
    if skipping() {
        return;
    }
    let p = ORIG5.load(Ordering::Acquire);
    if p != 0 {
        let f: Add5 = unsafe { std::mem::transmute(p) };
        f(this, horse, cat, skill, name, time, m)
    }
}

pub fn installed() -> bool {
    INSTALLED.load(Ordering::Acquire)
}
pub fn failed() -> bool {
    FAILED.load(Ordering::Acquire)
}
pub fn skipped() -> usize {
    SKIPPED.load(Ordering::Relaxed)
}

/// Install the hooks if the setting is on and they aren't in yet. Both must
/// land, or neither is used (a half-installed skip would look broken).
pub fn sync() {
    let want = crate::store::settings().skip_cutins && !crate::safe_mode();
    ENABLED.store(want && installed(), Ordering::Release);
    if installed() || failed() || !want {
        return;
    }
    let ok = unsafe { install() };
    match ok {
        Ok(()) => {
            INSTALLED.store(true, Ordering::Release);
            ENABLED.store(true, Ordering::Release);
            crate::log("ult animation skip: hooked AddCutInInfo (both overloads)");
        }
        Err(e) => {
            FAILED.store(true, Ordering::Release);
            crate::log(&format!("ult animation skip unavailable: {e}"));
            crate::notify_pub("BunnyCast: couldn't turn on ult skipping (see log)");
        }
    }
}

/// Runs on the game's main thread, the same thread that queues cut-ins, so no
/// cut-in can arrive between a hook going in and its trampoline being stored.
unsafe fn install() -> Result<(), String> {
    let class = crate::find_class("umamusume.dll", "Gallop", "RaceSkillCutInReserveCreator");
    if class.is_null() {
        return Err("RaceSkillCutInReserveCreator not found".into());
    }
    let m4 = crate::method_code(class, "AddCutInInfo", 4).ok_or("AddCutInInfo/4 not found")?;
    let m5 = crate::method_code(class, "AddCutInInfo", 5).ok_or("AddCutInInfo/5 not found")?;
    let hook = crate::interceptor_hook_fn().ok_or("this Hachimi build doesn't offer hooks to plugins")?;
    let t4 = hook(m4, add4 as *mut c_void);
    if t4.is_null() {
        return Err("hook failed for AddCutInInfo/4 (another mod may already hook it)".into());
    }
    ORIG4.store(t4 as usize, Ordering::Release);
    let t5 = hook(m5, add5 as *mut c_void);
    if t5.is_null() {
        // undo the first so nothing is left half-done
        if let Some(unhook) = crate::interceptor_unhook_fn() {
            unhook(add4 as *mut c_void);
        }
        return Err("hook failed for AddCutInInfo/5 (another mod may already hook it)".into());
    }
    ORIG5.store(t5 as usize, Ordering::Release);
    Ok(())
}
