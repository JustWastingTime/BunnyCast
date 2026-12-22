//! Finds horseACT's race files and keeps the newest one loaded, and keeps the
//! overlay's look settings in hachimi/bunnycast.json. Only reads and writes
//! files; nothing here touches the game.

use crate::race::{self, Race};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

#[derive(Clone)]
pub struct Loaded {
    pub race: Arc<Race>,
    pub file: String,
    pub modified: SystemTime,
}

pub static CURRENT: Mutex<Option<Loaded>> = Mutex::new(None);
pub static FOLDER: Mutex<String> = Mutex::new(String::new());
pub static LAST_ERROR: Mutex<String> = Mutex::new(String::new());

// ---------------------------------------------------------------------------
// settings
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct Settings {
    pub enabled: bool,
    pub standings: bool,
    pub tracker: bool,
    pub race_info: bool,
    pub subline: bool,
    pub changes: bool,
    /// gap to the runner ahead on each standings row
    pub gaps: bool,
    /// flag runners about to make a big move on the tracker
    pub highlights: bool,
    /// running style tag on the standings
    pub style: bool,
    /// player name as the main line, uma name under it
    pub players_first: bool,
    /// race UI pieces BunnyCast switches off while a race runs
    pub hide_commentary: bool,
    pub hide_progress: bool,
    pub hide_umas: bool,
    pub hide_buttons: bool,
    /// skip ult cut-ins (the only option that hooks the game; off by default)
    pub skip_cutins: bool,
    pub right: bool,
    pub standings_y: u32, // percent: 0 top, 50 middle, 100 bottom
    pub scale: u32,   // percent
    /// colours, panel opacity and corners the overlay is drawn with
    pub theme: crate::theme::Theme,
    /// your own saved themes (the built-in ones aren't stored)
    pub saved_themes: Vec<crate::theme::Theme>,
    /// Player roster: every player seen in a race, with your note (may be empty).
    pub labels: Vec<(String, String)>,
    /// The tournament's teams, in order (team 1 first). A player's note is their team.
    pub teams: Vec<String>,
    pub folder: String, // optional override for the race files folder
    /// show your own PNG logo above the standings (only if the file exists)
    pub logo: bool,
    /// the logo file: a name in the hachimi folder, or a full path
    pub logo_file: String,
    /// logo height at 1080p, in pixels
    pub logo_size: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            enabled: true,
            standings: true,
            tracker: true,
            race_info: true,
            subline: true,
            changes: true,
            gaps: true,
            highlights: true,
            style: true,
            players_first: false,
            hide_commentary: true,
            hide_progress: false,
            hide_umas: true,
            hide_buttons: false,
            skip_cutins: false,
            right: false,
            standings_y: 50,
            scale: 100,
            theme: crate::theme::Theme::default(),
            saved_themes: vec![],
            labels: vec![],
            teams: vec![],
            folder: String::new(),
            logo: true,
            logo_file: crate::logo::DEFAULT_FILE.into(),
            logo_size: 80,
        }
    }
}

/// Logo height limits (pixels at 1080p).
pub const LOGO_MIN: u32 = 30;
pub const LOGO_MAX: u32 = 300;

pub static SETTINGS: Mutex<Option<Settings>> = Mutex::new(None);
static SETTINGS_PATH: Mutex<Option<PathBuf>> = Mutex::new(None);

/// The folder bunnycast.json lives in (Hachimi's folder), once known.
pub fn base_dir() -> Option<PathBuf> {
    SETTINGS_PATH.lock().unwrap().as_ref().and_then(|p| p.parent().map(Path::to_path_buf))
}

pub fn settings() -> Settings {
    SETTINGS.lock().unwrap().clone().unwrap_or_default()
}

pub fn load_settings(hachimi_dir: Option<&Path>) {
    let path = hachimi_dir.map(|d| d.join("bunnycast.json"));
    let mut s = Settings::default();
    if let Some(v) = path.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| serde_json::from_str::<Value>(&t).ok()) {
        let b = |k: &str, d: bool| v[k].as_bool().unwrap_or(d);
        s.enabled = b("enabled", s.enabled);
        s.standings = b("standings", s.standings);
        s.tracker = b("tracker", s.tracker);
        s.race_info = b("raceInfo", s.race_info);
        s.subline = b("subline", s.subline);
        s.changes = b("changes", s.changes);
        s.gaps = b("gaps", s.gaps);
        s.highlights = b("highlights", s.highlights);
        s.style = b("style", s.style);
        s.players_first = b("playersFirst", s.players_first);
        s.hide_commentary = b("hideCommentary", s.hide_commentary);
        s.hide_progress = b("hideProgress", s.hide_progress);
        s.hide_umas = b("hideUmas", s.hide_umas);
        s.hide_buttons = b("hideButtons", s.hide_buttons);
        s.skip_cutins = b("skipCutins", s.skip_cutins);
        s.right = v["side"].as_str() == Some("right");
        s.standings_y = v["standingsY"].as_u64().unwrap_or(50).min(100) as u32;
        s.scale = v["scale"].as_u64().unwrap_or(100).clamp(50, 200) as u32;
        match crate::theme::Theme::from_json(&v["theme"]) {
            Some(t) => s.theme = t,
            // older files: the default theme with their accent and opacity
            None => {
                if let Some(a) = v["accent"].as_str().and_then(crate::theme::parse_hex) {
                    s.theme.colors[crate::theme::ACCENT] = a;
                }
                if let Some(o) = v["opacity"].as_u64() {
                    s.theme.opacity = (o as u32).clamp(crate::theme::OPACITY_MIN, crate::theme::OPACITY_MAX);
                }
            }
        }
        if let Some(a) = v["savedThemes"].as_array() {
            s.saved_themes = a.iter().filter_map(crate::theme::Theme::from_json).collect();
        }
        if let Some(l) = v["labels"].as_object() {
            s.labels = l.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect();
        }
        // newest-seen order is kept separately (JSON objects don't keep order everywhere)
        if let Some(order) = v["playerOrder"].as_array() {
            let pos = |k: &str| order.iter().position(|x| x.as_str() == Some(k)).unwrap_or(usize::MAX);
            s.labels.sort_by_key(|(k, _)| pos(k));
        }
        s.folder = v["raceFolder"].as_str().unwrap_or("").into();
        s.logo = b("logo", s.logo);
        if let Some(f) = v["logoFile"].as_str() {
            s.logo_file = f.into();
        }
        s.logo_size = v["logoSize"].as_u64().unwrap_or(s.logo_size as u64).clamp(LOGO_MIN as u64, LOGO_MAX as u64) as u32;
        match v["teams"].as_array() {
            Some(t) => s.teams = t.iter().filter_map(|x| x.as_str()).map(str::to_string).collect(),
            // older files had only notes: make a team for each note
            None => s.teams = teams_from_notes(&s.labels),
        }
    }
    *SETTINGS_PATH.lock().unwrap() = path;
    *SETTINGS.lock().unwrap() = Some(s);
    if SETTINGS_PATH.lock().unwrap().as_ref().is_some_and(|p| !p.exists()) {
        save_settings();
    }
}

pub fn update_settings(f: impl FnOnce(&mut Settings)) {
    {
        let mut g = SETTINGS.lock().unwrap();
        f(g.get_or_insert_with(Settings::default));
    }
    ROSTER_VERSION.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    save_settings();
}

fn save_settings() {
    let s = settings();
    let Some(path) = SETTINGS_PATH.lock().unwrap().clone() else { return };
    let labels: serde_json::Map<String, Value> = s.labels.iter().map(|(k, v)| (k.clone(), Value::String(v.clone()))).collect();
    let v = json!({
        "enabled": s.enabled,
        "standings": s.standings,
        "tracker": s.tracker,
        "raceInfo": s.race_info,
        "subline": s.subline,
        "changes": s.changes,
        "gaps": s.gaps,
        "highlights": s.highlights,
        "style": s.style,
        "playersFirst": s.players_first,
        "hideCommentary": s.hide_commentary,
        "hideProgress": s.hide_progress,
        "hideUmas": s.hide_umas,
        "hideButtons": s.hide_buttons,
        "skipCutins": s.skip_cutins,
        "side": if s.right { "right" } else { "left" },
        "standingsY": s.standings_y,
        "scale": s.scale,
        "theme": s.theme.to_json(),
        "savedThemes": s.saved_themes.iter().map(|t| t.to_json()).collect::<Vec<_>>(),
        "labels": labels,
        "teams": s.teams,
        "playerOrder": s.labels.iter().map(|(k, _)| k.clone()).collect::<Vec<_>>(),
        "raceFolder": s.folder,
        "logo": s.logo,
        "logoFile": s.logo_file,
        "logoSize": s.logo_size,
    });
    let _ = std::fs::write(path, serde_json::to_string_pretty(&v).unwrap_or_default());
}

// ---------------------------------------------------------------------------
// player roster
// ---------------------------------------------------------------------------

/// Bumped whenever the roster changes.
pub static ROSTER_VERSION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// Who a note belongs to: the player (trainer) name, or the uma's name if a file has none.
pub fn player_key(trainer: &str, uma: &str) -> String {
    if trainer.trim().is_empty() { uma.trim().to_string() } else { trainer.trim().to_string() }
}

/// Add everyone in this race to the roster (new players go to the top).
pub fn remember_players(race: &Race) {
    let keys: Vec<String> = race.runners.iter().map(|r| player_key(&r.trainer, &r.name)).filter(|k| !k.is_empty()).collect();
    let mut added = false;
    update_settings_if(|s| {
        for k in keys.iter().rev() {
            if !s.labels.iter().any(|(n, _)| n == k) {
                s.labels.insert(0, (k.clone(), String::new()));
                added = true;
            }
        }
        added
    });
}

pub fn set_note(player: &str, note: &str) {
    update_settings(|s| match s.labels.iter_mut().find(|(n, _)| n == player) {
        Some(e) => e.1 = note.to_string(),
        None => s.labels.insert(0, (player.to_string(), note.to_string())),
    });
}

pub fn reset_roster() {
    update_settings(|s| {
        s.labels.clear();
        s.teams.clear();
    });
}

/// "Team 2" before "Team 10": by the number in the name, then by name.
fn team_order(a: &str, b: &str) -> std::cmp::Ordering {
    let num = |s: &str| s.chars().skip_while(|c| !c.is_ascii_digit()).take_while(|c| c.is_ascii_digit()).collect::<String>().parse::<u64>().ok();
    match (num(a), num(b)) {
        (Some(x), Some(y)) if x != y => x.cmp(&y),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        _ => a.to_lowercase().cmp(&b.to_lowercase()),
    }
}

pub fn teams_from_notes(labels: &[(String, String)]) -> Vec<String> {
    let mut t: Vec<String> = Vec::new();
    for (_, n) in labels {
        let n = n.trim();
        if !n.is_empty() && !t.iter().any(|x| x == n) {
            t.push(n.to_string());
        }
    }
    t.sort_by(|a, b| team_order(a, b));
    t
}

/// Adds "Team N" (the first free number).
pub fn add_team() {
    update_settings(|s| {
        let mut n = s.teams.len() + 1;
        while s.teams.iter().any(|t| t == &format!("Team {n}")) {
            n += 1;
        }
        s.teams.push(format!("Team {n}"));
    });
}

/// Renames a team, and every player in it.
pub fn rename_team(i: usize, name: &str) {
    let name = name.trim().to_string();
    update_settings_if(|s| {
        let Some(old) = s.teams.get(i).cloned() else { return false };
        if name.is_empty() || name == old || s.teams.iter().any(|t| t == &name) {
            return false;
        }
        s.teams[i] = name.clone();
        for (_, n) in s.labels.iter_mut() {
            if n.trim() == old {
                *n = name.clone();
            }
        }
        true
    });
}

/// Removes a team; its players go back to "no team".
pub fn remove_team(i: usize) {
    update_settings_if(|s| {
        if i >= s.teams.len() {
            return false;
        }
        let old = s.teams.remove(i);
        for (_, n) in s.labels.iter_mut() {
            if n.trim() == old {
                n.clear();
            }
        }
        true
    });
}

/// Puts a player in a team (None = no team).
pub fn set_team(player: &str, team: Option<&str>) {
    set_note(player, team.unwrap_or(""));
}

fn update_settings_if(f: impl FnOnce(&mut Settings) -> bool) {
    let changed = {
        let mut g = SETTINGS.lock().unwrap();
        f(g.get_or_insert_with(Settings::default))
    };
    if changed {
        ROSTER_VERSION.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        save_settings();
    }
}

// ---------------------------------------------------------------------------
// race files
// ---------------------------------------------------------------------------

fn expand(p: &str) -> String {
    let mut out = p.to_string();
    for var in ["USERPROFILE", "HOMEDRIVE", "HOMEPATH", "APPDATA", "LOCALAPPDATA", "ONEDRIVE"] {
        if let Ok(v) = std::env::var(var) {
            out = out.replace(&format!("%{var}%"), &v);
        }
    }
    out
}

/// Where horseACT saves races: its outputPath setting + "Saved races", else Documents.
pub fn race_folder(hachimi_dir: Option<&Path>) -> Option<PathBuf> {
    let custom = settings().folder;
    if !custom.trim().is_empty() {
        return Some(PathBuf::from(expand(custom.trim())));
    }
    let mut candidates = Vec::new();
    if let Some(dir) = hachimi_dir {
        for cfg in [dir.join("horseACTConfig.json"), dir.parent().map(|p| p.join("hachimi").join("horseACTConfig.json")).unwrap_or_default()] {
            if let Some(out) = std::fs::read_to_string(&cfg).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).and_then(|v| v["outputPath"].as_str().map(str::to_string)) {
                if !out.trim().is_empty() {
                    candidates.push(PathBuf::from(expand(&out)).join("Saved races"));
                }
            }
        }
    }
    if let Ok(home) = std::env::var("USERPROFILE") {
        candidates.push(Path::new(&home).join("Documents").join("Saved races"));
        candidates.push(Path::new(&home).join("OneDrive").join("Documents").join("Saved races"));
    }
    candidates.iter().find(|p| p.is_dir()).cloned().or_else(|| candidates.first().cloned())
}

fn newest(dir: &Path, depth: u32, best: &mut Option<(PathBuf, SystemTime, u64)>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let Ok(md) = e.metadata() else { continue };
        if md.is_dir() {
            if depth < 4 {
                newest(&p, depth + 1, best);
            }
        } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("json")) {
            let m = md.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            if best.as_ref().is_none_or(|b| m > b.1) {
                *best = Some((p, m, md.len()));
            }
        }
    }
}

/// Runs forever on its own thread: loads each new race file as horseACT writes it.
pub fn watch(hachimi_dir: Option<PathBuf>) {
    let mut seen: Option<(PathBuf, SystemTime)> = None;
    let mut pending: Option<(PathBuf, u64, u32)> = None;
    loop {
        let folder = race_folder(hachimi_dir.as_deref());
        *FOLDER.lock().unwrap() = folder.as_ref().map(|f| f.display().to_string()).unwrap_or_default();
        if let Some(folder) = folder {
            let mut best = None;
            newest(&folder, 0, &mut best);
            if let Some((path, modified, size)) = best {
                let is_new = seen.as_ref().is_none_or(|(p, m)| *p != path || *m != modified);
                if is_new {
                    // wait until the file stops growing (horseACT may still be writing it)
                    match &mut pending {
                        Some((p, s, tries)) if *p == path && *s == size => {
                            match std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|t| race::parse(&t)) {
                                Ok(race) => {
                                    let file = path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
                                    crate::log(&format!("loaded race file {file}: {} runners, {:.1}s", race.runners.len(), race.duration));
                                    remember_players(&race);
                                    *CURRENT.lock().unwrap() = Some(Loaded { race: Arc::new(race), file, modified });
                                    LAST_ERROR.lock().unwrap().clear();
                                    seen = Some((path.clone(), modified));
                                    pending = None;
                                }
                                Err(e) => {
                                    *tries += 1;
                                    if *tries >= 4 {
                                        crate::log(&format!("could not read {}: {e}", path.display()));
                                        *LAST_ERROR.lock().unwrap() = format!("Couldn't read the newest race file ({e})");
                                        seen = Some((path.clone(), modified));
                                        pending = None;
                                    }
                                }
                            }
                        }
                        _ => pending = Some((path, size, 0)),
                    }
                }
            }
        }
        std::thread::sleep(Duration::from_millis(1000));
    }
}
