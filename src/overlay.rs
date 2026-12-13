//! The in-game overlay: two pieces (standings and
//! the bottom race tracker), drawn with egui into the game's frame.
//!
//! Data comes straight from the horseACT race file (see race.rs), read at the
//! game's own race clock every frame, so runners move exactly with the game.

use egui::{Align2, Color32, CornerRadius, FontFamily, FontId, Pos2, Rect, Stroke, StrokeKind, Vec2};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Instant;

const MIN_SPAN: f64 = 40.0;
/// Tracker size at 1080p (it may cover the game's commentary line).
/// The tracker runs edge to edge, lined up with the standings box (40px in from the sides).
const TRACK_SIDE: f32 = 40.0;
const TRACK_H: f32 = 200.0;
const TRACK_BOTTOM: f32 = 20.0;
const DOT_R: f32 = 20.0;
/// Metres past the line where finished runners stay on the tracker.
const PAST_GOAL: f64 = 4.0;
/// Where the start line sits at the start, and where the goal settles (fraction of the width).
const START_AT: f64 = 0.03;
const GOAL_AT: f64 = 0.8;

#[derive(Clone, Default)]
pub struct Runner {
    pub id: String,
    pub name: String,
    pub gate: String,
    pub frame: Option<i64>,
    pub color: Option<String>,
    pub trainer: String,
    pub club: String,
    pub finished: bool,
    pub finish_place: Option<i64>,
    pub rank: i64,
    pub change: i64,
    pub track_distance: f64,
    pub lane: Option<f64>,
    pub finish_time: f32,
    pub style: String,
}

#[derive(Clone, Default)]
pub struct Look {
    pub right: bool,
    pub standings_y: f32,
    pub scale: f32,
    pub theme: crate::theme::Theme,
    pub accent: Color32,
    pub ranking: bool,
    pub tracker: bool,
    pub race_info: bool,
    pub subline: bool,
    pub changes: bool,
    pub gaps: bool,
    pub highlights: bool,
    pub style: bool,
    pub players_first: bool,
    pub labels: HashMap<String, String>,
    pub teams: Vec<String>,
    /// your own logo above the standings, and its height at 1080p
    pub logo: Option<egui::TextureHandle>,
    pub logo_h: f32,
}

#[derive(Default)]
pub struct Overlay {
    pub has_race: bool,
    race_key: String,
    pub race_name: String,
    pub race_meta: String,
    pub distance: f64,
    pub phase: String,
    pub ranking: Vec<Runner>,
    pub look: Look,
    // render-side smoothing state
    render_t: Option<f64>,
    last_frame: Option<Instant>,
    view: Option<(f64, f64)>,
    view_target_mid: Option<f64>,
    lane_scale: f64,
    row_y: HashMap<String, f32>,
    /// fades in when the gates open
    alpha: f32,
    /// last rank seen per runner, and a recent move: (net places gained, when)
    last_rank: HashMap<String, i64>,
    moves: HashMap<String, (i64, Instant)>,
    /// the race clock's furthest point, whether everyone has finished, and
    /// whether the overlay is done for this race (see draw_race)
    peak_t: f32,
    done: bool,
    ended: bool,
    stopped_since: Option<Instant>,
    /// runners about to make a big move (Highlights): id -> shown until
    highlight: HashMap<String, (Instant, i64)>, // until, the place they're heading for
}

/// How long a ▲/▼ stays up after a position change, and how long it fades.
const MOVE_SHOW: f32 = 2.5;
const MOVE_FADE: f32 = 0.6;
/// Race seconds after the gates open before ▲/▼ start (the break reshuffles everyone).
const SETTLE_T: f32 = 5.0;
/// Seconds the final result stays up once the race clock stops after the finish.
const END_HOLD: f32 = 8.0;
/// Highlights: how many race seconds ahead to look.
const HIGHLIGHT_AHEAD: f32 = 6.0;
fn running_phase(t: f32, running: bool) -> bool {
    t > 0.0 || running
}

pub static OVERLAY: Mutex<Option<Overlay>> = Mutex::new(None);

fn hex(c: &str) -> Option<Color32> {
    let c = c.strip_prefix('#')?;
    if c.len() != 6 {
        return None;
    }
    let n = u32::from_str_radix(c, 16).ok()?;
    Some(Color32::from_rgb((n >> 16) as u8, (n >> 8) as u8, n as u8))
}

fn look_from(st: &crate::store::Settings) -> Look {
    Look {
        right: st.right,
        standings_y: st.standings_y as f32 / 100.0,
        scale: st.scale as f32 / 100.0,
        theme: st.theme.clone(),
        accent: st.theme.color(crate::theme::ACCENT),
        ranking: st.standings,
        tracker: st.tracker,
        race_info: st.race_info,
        subline: st.subline,
        changes: st.changes,
        gaps: st.gaps,
        highlights: st.highlights,
        style: st.style,
        players_first: st.players_first,
        labels: st.labels.iter().cloned().collect(),
        teams: st.teams.clone(),
        logo: None,
        logo_h: 0.0,
    }
}

/// The game clock as the renderer should show it this frame: follows the game's
/// race time, runs on smoothly between samples, and eases out small corrections.
fn render_clock(o: &mut Overlay, game_t: f32, running: bool, age: f32, dt: f64) -> f64 {
    let target = game_t as f64 + if running { age.min(0.25) as f64 } else { 0.0 };
    let rt = match o.render_t {
        Some(rt) if (target - rt).abs() <= 1.0 => {
            let mut rt = rt + if running { dt } else { 0.0 };
            rt += (target - rt) * (1.0 - (-dt * 6.0).exp());
            rt
        }
        _ => target,
    };
    o.render_t = Some(rt);
    rt
}

/// Draw one frame of the overlay for `race` at the game's clock.
pub fn draw_race(ctx: &egui::Context, size: Vec2, race: &crate::race::Race, key: &str, game_t: f32, running: bool, age: f32, st: &crate::store::Settings) {
    let mut g = OVERLAY.lock().unwrap();
    let o = g.get_or_insert_with(Overlay::default);
    if o.race_key != key {
        *o = Overlay { race_key: key.to_string(), ..Default::default() };
    }
    let now = Instant::now();
    let dt = o.last_frame.map(|l| (now - l).as_secs_f64().min(0.1)).unwrap_or(0.0);
    o.last_frame = Some(now);
    // After everyone has finished, the overlay never goes back in time: a skip
    // or the results screen can leave the game's clock behind or frozen. It
    // shows the final result, then fades out once the clock jumps back or has
    // stood still for END_HOLD seconds. A fresh run from the start (a replay)
    // brings it back.
    if o.ended && running && game_t < 5.0 {
        o.ended = false;
        o.done = false;
        o.peak_t = 0.0;
        o.render_t = None;
    }
    let last_finish = race.runners.iter().map(|r| r.finish_time).filter(|f| f.is_finite()).fold(0.0f32, f32::max);
    if !o.done && last_finish > 0.0 && game_t >= last_finish {
        o.done = true;
    }
    if o.done {
        if game_t < o.peak_t - 1.0 {
            o.ended = true;
        }
        if running && game_t >= o.peak_t {
            o.stopped_since = None;
        } else if o.stopped_since.get_or_insert(now).elapsed().as_secs_f32() > END_HOLD {
            o.ended = true;
        }
    }
    o.peak_t = o.peak_t.max(game_t);
    let game_t = if o.done { o.peak_t } else { game_t };
    let t = render_clock(o, game_t, running, age, dt).clamp(0.0, race.duration as f64) as f32;

    o.look = look_from(st);
    if st.logo && st.standings {
        o.look.logo = crate::logo::texture(ctx, &st.logo_file);
        o.look.logo_h = st.logo_size as f32;
    }
    o.has_race = true;
    o.race_name = race.name.clone();
    o.race_meta = race.meta.clone();
    o.distance = race.distance as f64;
    let views = race.view_at(t);
    // Highlights: the race file knows what happens next. Flag a runner who is
    // about to make a real move: 3+ places in the next HIGHLIGHT_AHEAD seconds,
    // or 2+ places into the top 3. The "!" stays until the move is done.
    if o.look.highlights && running_phase(t, running) && t >= SETTLE_T && t + 0.5 < race.duration {
        let future = race.view_at((t + HIGHLIGHT_AHEAD).min(race.duration));
        let mut moves: Vec<(usize, i64, i64)> = views
            .iter()
            .filter(|v| !v.finished)
            .filter_map(|v| future.iter().find(|f| f.idx == v.idx).map(|f| (v.idx, v.rank - f.rank, f.rank)))
            .filter(|&(_, gain, to)| gain >= 3 || (gain >= 2 && to <= 3))
            .collect();
        moves.sort_by(|a, b| b.1.cmp(&a.1));
        for (idx, _, to) in moves {
            if o.highlight.len() >= 2 {
                break;
            }
            o.highlight.entry(idx.to_string()).or_insert((now + std::time::Duration::from_secs(9), to));
        }
    }
    if !o.look.highlights || t < SETTLE_T {
        o.highlight.clear();
    }
    // done once they reach the place they were heading for (plus a moment)
    for v in &views {
        if let Some(h) = o.highlight.get_mut(&v.idx.to_string()) {
            if v.rank <= h.1 {
                h.0 = h.0.min(now + std::time::Duration::from_millis(1200));
            }
        }
    }
    o.highlight.retain(|id, h| h.0 > now && views.iter().any(|v| v.idx.to_string() == *id && !v.finished));
    o.phase = if t <= 0.0 && !running {
        "gate".into()
    } else if views.iter().all(|v| v.finished) || t >= race.duration {
        "finished".into()
    } else {
        "running".into()
    };
    let mut pos = HashMap::new();
    o.ranking = views
        .iter()
        .map(|v| {
            let r = &race.runners[v.idx];
            let id = v.idx.to_string();
            pos.insert(id.clone(), (v.distance as f64, Some(v.lane as f64)));
            Runner {
                id,
                name: r.name.clone(),
                gate: r.gate.to_string(),
                frame: r.frame,
                color: None,
                trainer: r.trainer.clone(),
                club: r.club.clone(),
                finished: v.finished,
                finish_place: v.finished.then_some(r.finish_order),
                rank: v.rank,
                change: v.change,
                track_distance: v.distance as f64,
                lane: Some(v.lane as f64),
                finish_time: r.finish_time,
                style: r.style.clone(),
            }
        })
        .collect();

    // hidden in the lineup, fades in when the gates open
    let target = if o.phase == "gate" || o.ended { 0.0 } else { 1.0 };
    o.alpha += (target - o.alpha) * (1.0 - (-dt * 4.0).exp()) as f32;
    if (o.alpha - target).abs() < 0.01 {
        o.alpha = target;
    }

    // position changes: only while racing, shown briefly after each change
    // (not during the break: the field sorts itself out from gate order first)
    if o.phase == "running" && t >= SETTLE_T {
        for r in &o.ranking {
            if r.finished {
                o.moves.remove(&r.id);
                continue;
            }
            if let Some(&prev) = o.last_rank.get(&r.id) {
                if prev != r.rank {
                    let net = o.moves.get(&r.id).filter(|m| m.1.elapsed().as_secs_f32() < MOVE_SHOW).map(|m| m.0).unwrap_or(0) + (prev - r.rank);
                    o.moves.insert(r.id.clone(), (net, now));
                }
            }
        }
    } else {
        o.moves.clear();
    }
    o.last_rank = o.ranking.iter().map(|r| (r.id.clone(), r.rank)).collect();
    if o.alpha <= 0.0 {
        return;
    }

    let k = (size.x / 1920.0).min(size.y / 1080.0) * o.look.scale;
    let mut painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("bunnycast")));
    painter.set_opacity(o.alpha);
    set_palette(&o.look.theme);
    let [pr, pg, pb, _] = o.look.theme.colors[crate::theme::PANEL];
    let panel = Color32::from_rgba_unmultiplied(pr, pg, pb, (o.look.theme.opacity.min(100) as f32 / 100.0 * 255.0) as u8);
    if o.look.ranking {
        draw_standings(o, &painter, k, size, panel, dt);
    }
    if o.look.tracker {
        draw_tracker(o, &painter, k, size, panel, dt, &pos);
    }
}

// ---------------------------------------------------------------------------
// colours
// ---------------------------------------------------------------------------

const WAKU: [(u32, u32); 8] = [
    (0xf4f4f4, 0x111111),
    (0x1b1b1f, 0xffffff),
    (0xe2392f, 0xffffff),
    (0x2f6fe0, 0xffffff),
    (0xf5cf1f, 0x111111),
    (0x2c9e4d, 0xffffff),
    (0xf08424, 0xffffff),
    (0xf06aa8, 0xffffff),
];
const PASTELS: [u32; 18] = [
    0xff9ec7, 0xa5d8ff, 0xb9f3c6, 0xffd59e, 0xd6b8ff, 0xffb3a7, 0x9ee9e4, 0xfff19e, 0xffc4e1, 0xc3d1ff, 0xd4f7a8, 0xf7c6ff, 0xffcf9e, 0xa8e6ff,
    0xe0c3fc, 0xffe0a3, 0xb8f2e6, 0xffadad,
];
fn rgb(n: u32) -> Color32 {
    Color32::from_rgb((n >> 16) as u8, (n >> 8) as u8, n as u8)
}
fn num_colors(r: &Runner) -> (Color32, Color32) {
    if let Some(f) = r.frame.filter(|f| (1..=8).contains(f)) {
        let (bg, fg) = WAKU[(f - 1) as usize];
        return (rgb(bg), rgb(fg));
    }
    let bg = r.color.as_deref().and_then(hex).unwrap_or_else(|| {
        let g: i64 = r.gate.parse().unwrap_or(1);
        rgb(PASTELS[((g - 1).rem_euclid(PASTELS.len() as i64)) as usize])
    });
    (bg, rgb(0x111111))
}

/// The theme's colours for this frame (set at the start of draw_race).
#[derive(Clone, Copy)]
struct Palette {
    text: Color32,
    subtext: Color32,
    muted: Color32,
    line: Color32,
    up: Color32,
    down: Color32,
    panel_rgb: [u8; 3],
    corners: f32,
    teams: [Color32; crate::theme::TEAMS],
}
thread_local! {
    static PALETTE: std::cell::Cell<Option<Palette>> = const { std::cell::Cell::new(None) };
}
fn set_palette(t: &crate::theme::Theme) {
    use crate::theme::*;
    let [r, g, b, _] = t.colors[PANEL];
    PALETTE.with(|p| {
        p.set(Some(Palette {
            text: t.color(TEXT),
            subtext: t.color(SUBTEXT),
            muted: t.color(MUTED),
            line: t.color(BORDER),
            up: t.color(UP),
            down: t.color(DOWN),
            panel_rgb: [r, g, b],
            corners: t.corners as f32,
            teams: std::array::from_fn(|i| t.team(i)),
        }))
    });
}
fn pal() -> Palette {
    PALETTE.with(|p| p.get()).unwrap_or_else(|| {
        set_palette(&crate::theme::Theme::default());
        PALETTE.with(|p| p.get()).unwrap()
    })
}
fn text_c() -> Color32 {
    pal().text
}
/// the second line (player or uma): brighter than muted so it reads on stream
fn subtext_c() -> Color32 {
    pal().subtext
}
fn muted() -> Color32 {
    pal().muted
}
fn line() -> Color32 {
    pal().line
}
/// The text colour at a given alpha, for faint rules and ticks (works on light panels too).
fn ink(a: u8) -> Color32 {
    let t = pal().text;
    Color32::from_rgba_unmultiplied(t.r(), t.g(), t.b(), a)
}
fn corner_radius(k: f32) -> CornerRadius {
    CornerRadius::same((pal().corners * k).round().clamp(0.0, 255.0) as u8)
}

fn bold(px: f32) -> FontId {
    FontId::new(px, FontFamily::Name("bold".into()))
}
fn reg(px: f32) -> FontId {
    FontId::new(px, FontFamily::Proportional)
}

// ---------------------------------------------------------------------------
// drawing
// ---------------------------------------------------------------------------

/// Second line under a name: "Player - Team 3" when you gave that player a note,
/// otherwise "Player · Club". Returns (muted part, accent part).
fn subline(r: &Runner, labels: &HashMap<String, String>) -> Option<(String, String)> {
    let key = crate::store::player_key(&r.trainer, &r.name);
    if let Some(l) = labels.get(&key).filter(|l| !l.trim().is_empty()) {
        let who = if r.trainer.is_empty() { String::new() } else { format!("{}  ", r.trainer) };
        return Some((who, l.trim().to_string()));
    }
    let t = [r.trainer.as_str(), r.club.as_str()].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ");
    (!t.is_empty()).then_some((t, String::new()))
}

/// Each team gets its own colour (from the theme). "Team 3" (any note with a
/// number) always gets colour 3, so colours stay the same from race to race;
/// other notes are hashed.
pub fn team_color(note: &str, teams: &[String]) -> Color32 {
    let colors = pal().teams;
    // a defined team: its place in your team list
    if let Some(i) = teams.iter().position(|t| t.trim() == note.trim()) {
        return colors[i % colors.len()];
    }
    let digits: String = note.chars().skip_while(|c| !c.is_ascii_digit()).take_while(|c| c.is_ascii_digit()).collect();
    let i = match digits.parse::<usize>() {
        Ok(n) if n > 0 => n - 1,
        _ => note.trim().to_lowercase().bytes().fold(7usize, |h, b| h.wrapping_mul(31).wrapping_add(b as usize)),
    };
    colors[i % colors.len()]
}

fn elide(painter: &egui::Painter, text: &str, font: FontId, max_w: f32) -> String {
    let w = |s: &str| painter.layout_no_wrap(s.to_string(), font.clone(), Color32::WHITE).size().x;
    if w(text) <= max_w {
        return text.to_string();
    }
    let mut chars: Vec<char> = text.chars().collect();
    while !chars.is_empty() {
        chars.pop();
        let s: String = chars.iter().collect::<String>() + "…";
        if w(&s) <= max_w {
            return s;
        }
    }
    String::new()
}

fn num_badge(painter: &egui::Painter, c: Pos2, radius: f32, r: &Runner, font_px: f32, ring: Option<Color32>) {
    let (bg, fg) = num_colors(r);
    painter.circle_filled(c, radius, bg);
    painter.circle_stroke(c, radius - radius * 0.07, Stroke::new(radius * 0.1, Color32::from_black_alpha(64)));
    if let Some(ring) = ring {
        painter.circle_stroke(c, radius + radius * 0.13, Stroke::new(radius * 0.13, ring));
    }
    painter.text(c, Align2::CENTER_CENTER, &r.gate, bold(font_px), fg);
}

fn draw_standings(o: &mut Overlay, painter: &egui::Painter, k: f32, size: Vec2, panel: Color32, dt: f64) {
    let row_h = 42.0 * k;
    let w = if o.look.gaps { 336.0 * k } else { 300.0 * k };
    let head = 36.0 * k;
    let h = head + o.ranking.len() as f32 * row_h + 8.0 * k;
    let x0 = if o.look.right { size.x - 40.0 * k - w } else { 40.0 * k };
    // your logo sits centred above the box, no wider than it, and moves with it
    let logo = o.look.logo.as_ref().map(|tex| {
        let [tw, th] = tex.size();
        let aspect = tw as f32 / th.max(1) as f32;
        let mut lh = o.look.logo_h * k;
        if lh * aspect > w {
            lh = w / aspect;
        }
        (tex.id(), Vec2::new(lh * aspect, lh))
    });
    let logo_space = logo.map(|(_, s)| s.y + 10.0 * k).unwrap_or(0.0);
    // vertical place: 0% = top, 50% = centred in the space above the tracker, 100% = just above it
    let top = 24.0 * k;
    let bottom = if o.look.tracker { size.y - (TRACK_BOTTOM + TRACK_H + 24.0) * k } else { size.y - 24.0 * k };
    let y0 = (top + (bottom - top - h - logo_space).max(0.0) * o.look.standings_y).max(top) + logo_space;
    let rect = Rect::from_min_size(Pos2::new(x0, y0), Vec2::new(w, h));
    if let Some((id, ls)) = logo {
        let lr = Rect::from_center_size(Pos2::new(rect.center().x, y0 - logo_space + ls.y / 2.0), ls);
        painter.image(id, lr, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
    }
    let rad = corner_radius(k);
    painter.rect_filled(rect.translate(Vec2::new(0.0, 6.0 * k)), rad, Color32::from_black_alpha(40));
    painter.rect_filled(rect, rad, panel);
    painter.rect_stroke(rect, rad, Stroke::new(1.0, line()), StrokeKind::Inside);

    // header
    painter.circle_filled(rect.min + Vec2::new(17.0 * k, head / 2.0), 3.5 * k, o.look.accent);
    painter.text(rect.min + Vec2::new(28.0 * k, head / 2.0), Align2::LEFT_CENTER, "STANDINGS", bold(12.0 * k), muted());
    let (label, live) = match o.phase.as_str() {
        "running" => ("LIVE", true),
        "finished" => ("FINAL", false),
        _ => ("READY", false),
    };
    let (pill, pill_text) = if live { (o.look.accent, crate::theme::ink_on(o.look.accent)) } else { (ink(20), text_c()) };
    let ptext = painter.layout_no_wrap(label.into(), bold(11.0 * k), pill_text);
    let pr = Rect::from_min_size(
        Pos2::new(rect.max.x - 15.0 * k - ptext.size().x - 14.0 * k, rect.min.y + head / 2.0 - 9.0 * k),
        Vec2::new(ptext.size().x + 14.0 * k, 18.0 * k),
    );
    painter.rect_filled(pr, CornerRadius::same(((4.0 * k).min(pal().corners * k)) as u8), pill);
    painter.galley(pr.center() - ptext.size() / 2.0, ptext, pill_text);
    painter.hline(rect.x_range(), rect.min.y + head, Stroke::new(1.0, line()));

    // rows, sliding to their new place
    let ease = 1.0 - (-dt * 10.0).exp() as f32;
    for (i, r) in o.ranking.iter().enumerate() {
        let target = i as f32 * row_h;
        let y = o.row_y.entry(r.id.clone()).or_insert(target);
        *y += (target - *y) * ease;
        let top = rect.min.y + head + 4.0 * k + *y;
        let mid = top + row_h / 2.0;
        let sub = if o.look.subline { subline(r, &o.look.labels) } else { None };
        let team = sub.as_ref().filter(|s| !s.1.is_empty()).map(|s| team_color(&s.1, &o.look.teams));
        if let Some(tc) = team {
            // a solid stripe in the team colour on the row's left
            let bar = Rect::from_min_size(Pos2::new(rect.min.x + 6.0 * k, top + 6.0 * k), Vec2::new(4.0 * k, row_h - 12.0 * k));
            painter.rect_filled(bar, CornerRadius::same((2.0 * k) as u8), tc);
        }
        let place = if r.finished { r.finish_place.unwrap_or(r.rank) } else { r.rank };
        // the place number stays in its slot; only the runner slides past it
        let slot_mid = rect.min.y + head + 4.0 * k + target + row_h / 2.0;
        painter.text(Pos2::new(rect.min.x + 26.0 * k, slot_mid), Align2::CENTER_CENTER, place.to_string(), bold(15.0 * k), muted());
        num_badge(painter, Pos2::new(rect.min.x + 52.0 * k, mid), 11.0 * k, r, 12.0 * k, None);
        let name_x = rect.min.x + 72.0 * k;
        let gap_w = if o.look.gaps { 46.0 * k } else { 0.0 };
        let max_w = rect.max.x - name_x - 46.0 * k - gap_w;
        if o.look.gaps && i > 0 {
            // the gap to the runner ahead: metres while racing, seconds once both have finished
            let ahead = &o.ranking[i - 1];
            let text = if r.finished && ahead.finished {
                format!("+{:.2}s", (r.finish_time - ahead.finish_time).max(0.0))
            } else if !r.finished {
                format!("+{:.1}m", (ahead.track_distance.min(o.distance) - r.track_distance).max(0.0))
            } else {
                String::new()
            };
            painter.text(Pos2::new(rect.max.x - 14.0 * k, mid), Align2::RIGHT_CENTER, text, reg(11.0 * k), muted());
        }
        // two lines: the uma and the player (either can be the main line), then the
        // team tag and the running style
        let team_note = sub.as_ref().map(|s| s.1.clone()).unwrap_or_default();
        let player_first = o.look.players_first && !r.trainer.is_empty();
        let (main, second) = if player_first {
            (r.trainer.clone(), r.name.clone())
        } else if !o.look.subline {
            (r.name.clone(), String::new())
        } else {
            let second = if team_note.is_empty() {
                [r.trainer.as_str(), r.club.as_str()].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ")
            } else {
                r.trainer.clone()
            };
            (r.name.clone(), second)
        };
        let style_tag = if o.look.style { style_icon_kind(&r.style) } else { None };
        let has_second = !second.is_empty() || !team_note.is_empty() || style_tag.is_some();
        let name_y = if has_second { mid - 8.0 * k } else { mid };
        let main_c = if r.finished { muted() } else { text_c() };
        let main = elide(painter, &main, bold(15.0 * k), max_w);
        painter.text(Pos2::new(name_x, name_y), Align2::LEFT_CENTER, main, bold(15.0 * k), main_c);
        if has_second {
            let y = mid + 9.0 * k;
            let dark = crate::theme::ink_on(team.unwrap_or(o.look.accent));
            let pad = 5.0 * k;
            // tags first (they always show in full), the name gives way
            let tag = (!team_note.is_empty()).then(|| painter.layout_no_wrap(elide(painter, &team_note, bold(11.0 * k), max_w * 0.6), bold(11.0 * k), dark));
            let sty = style_tag;
            let tag_w = tag.as_ref().map(|g| g.size().x + pad * 2.0 + 5.0 * k).unwrap_or(0.0);
            let sty_w = if sty.is_some() { 22.0 * k } else { 0.0 };
            let sec_font = bold(12.5 * k);
            let sec_c = if r.finished { muted() } else { subtext_c() };
            let second = elide(painter, &second, sec_font.clone(), (max_w - tag_w - sty_w).max(0.0));
            let sw = if second.is_empty() { 0.0 } else { painter.layout_no_wrap(second.clone(), sec_font.clone(), sec_c).size().x };
            painter.text(Pos2::new(name_x, y), Align2::LEFT_CENTER, second, sec_font, sec_c);
            let mut x = name_x + sw + if sw > 0.0 { 5.0 * k } else { 0.0 };
            if let Some(g) = tag {
                let tc = team.unwrap_or(o.look.accent);
                let tr = Rect::from_min_size(Pos2::new(x, y - 8.0 * k), Vec2::new(g.size().x + pad * 2.0, 16.0 * k));
                painter.rect_filled(tr, CornerRadius::same((4.0 * k) as u8), tc);
                painter.galley(tr.center() - g.size() / 2.0, g, dark);
                x = tr.max.x + 5.0 * k;
            }
            if let Some((lit, col)) = sty {
                style_icon(painter, Pos2::new(x + 8.5 * k, y), 8.5 * k, lit, col);
            }
        }
        let mv = o.moves.get(&r.id).map(|&(n, at)| (n, at.elapsed().as_secs_f32())).filter(|&(n, age)| n != 0 && age < MOVE_SHOW);
        if let (true, Some((change, age))) = (o.look.changes, mv) {
            // ▲3 / ▼2 for a moment after a change, with the triangle drawn as a shape (not every font has the glyph)
            let fade = ((MOVE_SHOW - age) / MOVE_FADE).clamp(0.0, 1.0);
            let up = change > 0;
            let col = if up { pal().up } else { pal().down }.gamma_multiply(fade);
            let num = painter.layout_no_wrap(change.abs().to_string(), bold(11.0 * k), col);
            let nx = rect.max.x - 14.0 * k - gap_w - num.size().x;
            painter.galley(Pos2::new(nx, mid - num.size().y / 2.0), num, col);
            let (tw, th) = (7.0 * k, 6.0 * k);
            let cx = nx - 2.0 * k - tw / 2.0;
            let pts = if up {
                vec![Pos2::new(cx, mid - th / 2.0), Pos2::new(cx + tw / 2.0, mid + th / 2.0), Pos2::new(cx - tw / 2.0, mid + th / 2.0)]
            } else {
                vec![Pos2::new(cx - tw / 2.0, mid - th / 2.0), Pos2::new(cx + tw / 2.0, mid - th / 2.0), Pos2::new(cx, mid + th / 2.0)]
            };
            painter.add(egui::Shape::convex_polygon(pts, col, Stroke::NONE));
        }
        if i > 0 {
            painter.hline(rect.x_range().shrink(1.0), top, Stroke::new(1.0, ink(10)));
        }
    }
    let live: std::collections::HashSet<&String> = o.ranking.iter().map(|r| &r.id).collect();
    o.row_y.retain(|id, _| live.contains(id));
}

/// Running style as an icon: four arrows, the lit one shows where they run
/// (End = back, then Late, Pace, Front), in that style's colour.
fn style_icon_kind(style: &str) -> Option<(usize, Color32)> {
    Some(match style {
        "End" => (0, Color32::from_rgb(0xf0, 0x7d, 0x1a)),
        "Late" => (1, Color32::from_rgb(0xf2, 0xb8, 0x0c)),
        "Pace" => (2, Color32::from_rgb(0x3d, 0xc0, 0x3a)),
        "Front" => (3, Color32::from_rgb(0x3a, 0x8d, 0xea)),
        "Runaway" => (3, Color32::from_rgb(0xe0, 0x3a, 0x5a)),
        _ => return None,
    })
}

fn style_icon(painter: &egui::Painter, c: Pos2, r: f32, lit: usize, col: Color32) {
    painter.circle_filled(c, r, Color32::WHITE);
    painter.circle_stroke(c, r - r * 0.09, Stroke::new(r * 0.18, col));
    let (w, h) = (r * 0.34, r * 0.72);
    let x0 = c.x - w * 2.0 - r * 0.04;
    for i in 0..4 {
        let x = x0 + i as f32 * w;
        let pts = vec![Pos2::new(x, c.y - h / 2.0), Pos2::new(x + w * 0.95, c.y), Pos2::new(x, c.y + h / 2.0)];
        let fill = if i == lit { col } else { Color32::from_rgb(0xa8, 0xab, 0xb3) };
        painter.add(egui::Shape::convex_polygon(pts, fill, Stroke::NONE));
    }
}

/// A white "!" tag above the runner's circle, clear of the team ring.
fn highlight_badge(painter: &egui::Painter, c: Pos2, k: f32) {
    let pulse = ((START.get_or_init(Instant::now).elapsed().as_secs_f32() * 6.0).sin() * 0.5 + 0.5) * 2.0 * k;
    let b = Pos2::new(c.x + DOT_R * 0.8 * k, c.y - DOT_R * 1.05 * k - pulse);
    let r = 10.0 * k;
    painter.circle_filled(b, r + 1.5 * k, Color32::from_black_alpha(90));
    painter.circle_filled(b, r, Color32::WHITE);
    painter.text(b, Align2::CENTER_CENTER, "!", bold(15.0 * k), Color32::from_rgb(0xe1, 0x1d, 0x48));
}
static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

fn nice_step(span: f64) -> f64 {
    for st in [5.0, 10.0, 25.0, 50.0, 100.0, 200.0, 400.0] {
        if span / st <= 6.0 {
            return st;
        }
    }
    800.0
}

fn draw_tracker(o: &mut Overlay, painter: &egui::Painter, k: f32, size: Vec2, panel: Color32, dt: f64, pos: &HashMap<String, (f64, Option<f64>)>) {
    let w = size.x - 2.0 * TRACK_SIDE * k;
    let h = TRACK_H * k;
    let rect = Rect::from_min_size(Pos2::new((size.x - w) / 2.0, size.y - TRACK_BOTTOM * k - h), Vec2::new(w, h));
    // the info box text was laid out for a 132px-tall bar: centre it in this one
    let oy = (h - 132.0 * k) / 2.0;
    let rad = corner_radius(k);
    painter.rect_filled(rect.translate(Vec2::new(0.0, 6.0 * k)), rad, Color32::from_black_alpha(40));
    painter.rect_filled(rect, rad, panel);
    painter.rect_stroke(rect, rad, Stroke::new(1.0, line()), StrokeKind::Inside);

    let d_total = o.distance;
    let ds: Vec<(&Runner, f64, Option<f64>)> = o
        .ranking
        .iter()
        .map(|r| {
            let (d, lane) = pos.get(&r.id).copied().unwrap_or((r.track_distance, r.lane));
            // past the goal, runners pull up just after the line (the camera doesn't follow them off)
            (r, if r.finished { d.min(d_total + PAST_GOAL) } else { d.min(d_total - 0.01) }, lane)
        })
        .collect();
    let lead = ds.first().map(|x| x.1).unwrap_or(0.0);

    // info box
    let info_w = if o.look.race_info { 210.0 * k } else { 0.0 };
    if o.look.race_info {
        painter.rect_filled(
            Rect::from_min_size(rect.min + Vec2::new(14.0 * k, 24.0 * k), Vec2::new(3.0 * k, h - 48.0 * k)),
            CornerRadius::same((2.0 * k) as u8),
            o.look.accent,
        );
        let x = rect.min.x + 28.0 * k;
        let maxw = info_w - 40.0 * k;
        let name = elide(painter, &o.race_name.to_uppercase(), bold(12.0 * k), maxw);
        painter.text(Pos2::new(x, rect.min.y + oy + 36.0 * k), Align2::LEFT_CENTER, name, bold(12.0 * k), muted());
        let togo = (d_total - lead).max(0.0).ceil() as i64;
        let big = painter.layout_no_wrap(togo.to_string(), bold(34.0 * k), text_c());
        let bw = big.size().x;
        painter.galley(Pos2::new(x, rect.min.y + oy + 66.0 * k - big.size().y / 2.0), big, text_c());
        painter.text(Pos2::new(x + bw + 5.0 * k, rect.min.y + oy + 72.0 * k), Align2::LEFT_CENTER, "M TO GO", reg(12.0 * k), muted());
        let meta = elide(painter, &o.race_meta, reg(11.5 * k), maxw);
        painter.text(Pos2::new(x, rect.min.y + oy + 98.0 * k), Align2::LEFT_CENTER, meta, reg(11.5 * k), muted());
        painter.vline(rect.min.x + info_w, rect.y_range(), Stroke::new(1.0, line()));
    }

    let track = Rect::from_min_max(Pos2::new(rect.min.x + info_w + 26.0 * k, rect.min.y), Pos2::new(rect.max.x - 26.0 * k, rect.max.y));
    let rail = Stroke::new(1.0, ink(56));
    painter.hline(track.x_range(), track.min.y + 16.0 * k, rail);
    painter.hline(track.x_range(), track.max.y - 16.0 * k, rail);

    // camera: follows the pack, eases pan faster than zoom
    let mut lo = ds.iter().map(|x| x.1).fold(f64::INFINITY, f64::min);
    let mut hi = ds.iter().map(|x| x.1).fold(f64::NEG_INFINITY, f64::max);
    if ds.iter().any(|x| x.0.finished) {
        lo = lo.min(d_total);
        hi = hi.max(d_total);
    }
    // the leader runs at GOAL_AT of the width with the field behind, so they
    // come in from the left and move right, like the race itself
    let span = MIN_SPAN.max((hi - lo) / (GOAL_AT - START_AT - 0.02));
    // The start line stays pinned to the left edge until the field leaves it, and
    // the goal comes in from the right and then stays put at GOAL_AT of the width
    // (however the zoom changes as slow runners come in). Applied to the eased
    // view too, so neither line ever drifts.
    let pin = |m: f64, s: f64| m.max(s * (0.5 - START_AT)).min(d_total - s * (GOAL_AT - 0.5));
    let mid = pin(hi - span * (GOAL_AT - 0.5), span);
    let (vf, vt) = match o.view {
        None => (mid - span / 2.0, mid + span / 2.0),
        Some((f, t)) => {
            let (cm, cs) = ((f + t) / 2.0, t - f);
            // move with the pack (no lag at race speed), then ease out what's left
            let cm = cm + o.view_target_mid.map(|p| mid - p).filter(|d| d.abs() < 20.0).unwrap_or(0.0);
            let nm = cm + (mid - cm) * (1.0 - (-dt * 5.0).exp());
            let ns = cs + (span - cs) * (1.0 - (-dt * 1.5).exp());
            let nm = pin(nm, ns);
            (nm - ns / 2.0, nm + ns / 2.0)
        }
    };
    o.view = Some((vf, vt));
    o.view_target_mid = Some(mid);
    let x = |d: f64| track.min.x + ((d - vf) / (vt - vf)) as f32 * track.width();

    let clip = painter.with_clip_rect(track);
    let step = nice_step(vt - vf);
    let mut marks: Vec<f64> = Vec::new();
    let mut m = (vf / step).ceil() * step;
    while m <= vt {
        if m >= 0.0 && m <= d_total {
            marks.push(m);
        }
        m += step;
    }
    if d_total > vf && d_total < vt && !marks.contains(&d_total) {
        marks.push(d_total);
    }
    for m in marks {
        let px = x(m);
        let goal = (m - d_total).abs() < 1e-6;
        if goal {
            // chequered post
            let mut y = track.min.y + 10.0 * k;
            let mut white = true;
            while y < track.max.y - 10.0 * k {
                let y2 = (y + 5.0 * k).min(track.max.y - 10.0 * k);
                clip.rect_filled(Rect::from_min_max(Pos2::new(px, y), Pos2::new(px + 3.0 * k, y2)), 0, if white { Color32::from_rgb(0xf4, 0xf5, 0xf8) } else { rgb(0x111111) });
                white = !white;
                y = y2;
            }
        } else {
            let mut y = track.min.y + 10.0 * k;
            while y < track.max.y - 10.0 * k {
                clip.vline(px, y..=(y + 3.0 * k), Stroke::new(1.0, ink(46)));
                y += 6.0 * k;
            }
        }
        let label = if goal { "GOAL".to_string() } else { format!("{}", (d_total - m).round() as i64) };
        clip.text(Pos2::new(px + 5.0 * k, track.min.y + 9.0 * k), Align2::LEFT_TOP, label, bold(10.5 * k), if goal { text_c() } else { muted() });
    }

    // runners: fill the strip with however wide the field is spread
    let wide = ds.iter().filter_map(|x| x.2).fold(0.3, f64::max) * 1.08;
    if o.lane_scale <= 0.0 {
        o.lane_scale = wide;
    }
    o.lane_scale += (wide - o.lane_scale) * (1.0 - (-dt * 1.5).exp());
    let (top, bottom) = (track.min.y + 36.0 * k, track.max.y - 34.0 * k);
    let lead_id = o.ranking.first().map(|r| r.id.clone());
    let mut order: Vec<&(&Runner, f64, Option<f64>)> = ds.iter().collect();
    order.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut flagged: Vec<Pos2> = Vec::new();
    for (r, d, lane) in order {
        let lane = match lane {
            Some(l) => (l / o.lane_scale).min(1.0) as f32,
            None => (r.gate.parse::<i64>().unwrap_or(0) % 6) as f32 / 6.0,
        };
        let c = Pos2::new(x(*d), top + lane * (bottom - top));
        // team members wear their team colour; otherwise the leader gets the accent ring
        let team = subline(r, &o.look.labels).filter(|s| !s.1.is_empty()).map(|s| team_color(&s.1, &o.look.teams));
        let ring = team.or_else(|| (Some(&r.id) == lead_id.as_ref()).then_some(o.look.accent));
        if r.finished {
            // dim finished runners
            num_badge(&clip, c, DOT_R * k, r, 18.0 * k, ring);
            let [pr, pg, pb] = pal().panel_rgb;
            clip.circle_filled(c, DOT_R * k, Color32::from_rgba_unmultiplied(pr, pg, pb, 110));
        } else {
            num_badge(&clip, c, DOT_R * k, r, 18.0 * k, ring);
            if o.highlight.contains_key(&r.id) {
                flagged.push(c);
            }
        }
    }
    // on top of everyone, so a "!" is never hidden behind another runner
    for c in flagged {
        highlight_badge(&clip, c, k);
    }
}

/// Fonts: Segoe UI (+ Semibold for bold) from Windows, with Japanese fallbacks,
/// over egui's built-in fonts. Missing files are skipped.
pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let dir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into()) + "\\Fonts\\";
    let mut load = |key: &str, files: &[&str]| -> bool {
        for f in files {
            if let Ok(bytes) = std::fs::read(format!("{dir}{f}")) {
                fonts.font_data.insert(key.into(), egui::FontData::from_owned(bytes).into());
                return true;
            }
        }
        false
    };
    let has_ui = load("ui", &["segoeui.ttf"]);
    let has_bold = load("ui-bold", &["seguisb.ttf", "segoeuib.ttf"]);
    let has_jp = load("jp", &["YuGothM.ttc", "meiryo.ttc", "msgothic.ttc"]);
    let base = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let mut prop = Vec::new();
    if has_ui {
        prop.push("ui".to_string());
    }
    prop.extend(base.iter().cloned());
    if has_jp {
        prop.push("jp".to_string());
    }
    let mut boldf = Vec::new();
    if has_bold {
        boldf.push("ui-bold".to_string());
    }
    boldf.extend(prop.iter().cloned());
    fonts.families.insert(FontFamily::Proportional, prop);
    fonts.families.insert(FontFamily::Name("bold".into()), boldf);
    ctx.set_fonts(fonts);
}

/// How visible the in-game overlay is right now (0 hidden .. 1 shown); for tests.
pub fn visibility() -> f32 {
    OVERLAY.lock().unwrap().as_ref().map(|o| o.alpha).unwrap_or(0.0)
}
