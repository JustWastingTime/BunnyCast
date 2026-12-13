//! Reads horseACT race files (the JSON in Documents\Saved races) and answers
//! "where is everyone at race time t". Same rules as BunnyCast's replay source:
//! finishers are locked in the official finish order at their official finish
//! time; everyone else is ranked by distance.

use serde_json::Value;
use std::io::Read;

const TRACKS: [(i64, &str); 15] = [
    (10001, "Sapporo"),
    (10002, "Hakodate"),
    (10003, "Niigata"),
    (10004, "Fukushima"),
    (10005, "Nakayama"),
    (10006, "Tokyo"),
    (10007, "Chukyo"),
    (10008, "Kyoto"),
    (10009, "Hanshin"),
    (10010, "Kokura"),
    (10101, "Ooi"),
    (10103, "Kawasaki"),
    (10104, "Funabashi"),
    (10105, "Morioka"),
    (10201, "Longchamp"),
];

#[derive(Clone, Debug)]
pub struct Runner {
    pub name: String,
    pub gate: i64,          // horse number
    pub frame: Option<i64>, // bracket (waku) 1-8
    pub trainer: String,
    pub club: String,
    pub finish_order: i64, // 1 = winner
    pub finish_time: f32,
    /// running style: "Front", "Pace", "Late", "End" (or "Runaway"); empty if unknown
    pub style: String,
}

#[derive(Debug)]
pub struct Race {
    pub name: String,
    pub meta: String,
    pub distance: f32,
    pub runners: Vec<Runner>,
    times: Vec<f32>,
    /// per frame, per horse: (distance, lane 0..1)
    pos: Vec<Vec<(f32, f32)>>,
    pub duration: f32,
    start_rank: Vec<i64>,
}

#[derive(Clone, Debug)]
pub struct View {
    pub idx: usize,
    pub rank: i64,
    pub finished: bool,
    pub distance: f32, // keeps going past the line, for drawing
    pub lane: f32,
    pub change: i64,
}

fn b64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let mut acc = 0u32;
    let mut bits = 0;
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b'\r' | b'\n' | b' ' => continue,
            _ => return None,
        } as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

struct Rd<'a> {
    b: &'a [u8],
    o: usize,
}
impl Rd<'_> {
    fn need(&self, n: usize) -> Result<(), String> {
        if self.o + n > self.b.len() {
            Err("race data is cut off".into())
        } else {
            Ok(())
        }
    }
    fn i32(&mut self) -> Result<i32, String> {
        self.need(4)?;
        let v = i32::from_le_bytes(self.b[self.o..self.o + 4].try_into().unwrap());
        self.o += 4;
        Ok(v)
    }
    fn f32(&mut self) -> Result<f32, String> {
        Ok(f32::from_bits(self.i32()? as u32))
    }
    fn skip_padding(&mut self) -> Result<(), String> {
        let n = self.i32()?.max(0) as usize;
        self.need(n)?;
        self.o += n;
        Ok(())
    }
}
fn f32_at(b: &[u8], p: usize) -> f32 {
    f32::from_le_bytes(b[p..p + 4].try_into().unwrap())
}
fn u16_at(b: &[u8], p: usize) -> u16 {
    u16::from_le_bytes(b[p..p + 2].try_into().unwrap())
}

/// "Bakushin＠BUNS" -> ("Bakushin", "BUNS")
pub fn split_trainer(name: &str) -> (String, String) {
    for sep in ['＠', '@'] {
        if let Some(i) = name.rfind(sep) {
            let (a, b) = (name[..i].trim(), name[i + sep.len_utf8()..].trim());
            if !a.is_empty() && !b.is_empty() {
                return (a.into(), b.into());
            }
        }
    }
    (name.trim().into(), String::new())
}

pub fn parse(text: &str) -> Result<Race, String> {
    let json: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| format!("not JSON ({e})"))?;
    let sim64 = json["simDataBase64"].as_str().filter(|s| !s.is_empty()).ok_or("no simDataBase64 race data")?;
    let gz = b64(sim64).ok_or("bad base64")?;
    let mut buf = Vec::new();
    flate2::read::GzDecoder::new(&gz[..]).read_to_end(&mut buf).map_err(|e| format!("bad gzip ({e})"))?;

    let mut r = Rd { b: &buf, o: 0 };
    let header = r.i32()?.max(0) as usize;
    r.need(header)?;
    r.o += header;
    r.f32()?; // distanceDiffMax
    let horse_num = r.i32()?;
    let horse_frame = r.i32()?;
    let horse_result = r.i32()?;
    r.skip_padding()?;
    let frame_count = r.i32()?;
    let frame_size = r.i32()?;
    if !(1..=30).contains(&horse_num) || horse_frame < 10 || frame_size != 4 + horse_num * horse_frame || frame_count < 1 {
        return Err(format!("unrecognised race data layout ({horse_num}, {horse_frame}, {frame_size})"));
    }
    let (hn, hf, fs) = (horse_num as usize, horse_frame as usize, frame_size as usize);
    let mut times = Vec::with_capacity(frame_count as usize);
    let mut raw = Vec::with_capacity(frame_count as usize);
    let mut lane_max = 1u16;
    for _ in 0..frame_count {
        r.need(fs)?;
        let s = r.o;
        times.push(f32_at(&buf, s));
        let mut hs = Vec::with_capacity(hn);
        for h in 0..hn {
            let p = s + 4 + h * hf;
            let lane = u16_at(&buf, p + 4);
            lane_max = lane_max.max(lane);
            let d = f32_at(&buf, p);
            hs.push((if d.is_finite() { d } else { 0.0 }, lane));
        }
        raw.push(hs);
        r.o = s + fs;
    }
    let pos: Vec<Vec<(f32, f32)>> = raw.into_iter().map(|hs| hs.into_iter().map(|(d, l)| (d, l as f32 / lane_max as f32)).collect()).collect();
    r.skip_padding()?;
    let mut results = Vec::with_capacity(hn);
    for _ in 0..hn {
        let size = horse_result.max(31) as usize;
        r.need(size)?;
        let p = r.o;
        results.push((i32::from_le_bytes(buf[p..p + 4].try_into().unwrap()) as i64, f32_at(&buf, p + 27)));
        r.o = p + size;
    }

    let horses = json["raceHorse"].as_array().cloned().unwrap_or_default();
    let mut runners = Vec::with_capacity(hn);
    for i in 0..hn {
        let h = horses.iter().find(|x| x["horseIndex"].as_i64() == Some(i as i64)).or(horses.get(i)).cloned().unwrap_or(Value::Null);
        let tn = h["trainerName"].as_str().or(h["responseHorseData"]["trainer_name"].as_str()).unwrap_or("");
        let (trainer, club) = split_trainer(tn);
        let (res_order, res_time) = results[i];
        runners.push(Runner {
            name: h["charaName"].as_str().map(str::to_string).unwrap_or_else(|| format!("Runner {}", i + 1)),
            gate: i as i64 + 1,
            frame: h["postNumber"].as_i64(),
            trainer,
            club,
            finish_order: h["finishOrder"].as_i64().unwrap_or(res_order),
            finish_time: h["finishTimeRaw"].as_f64().map(|x| x as f32).unwrap_or(res_time),
            style: style_name(&h),
        });
    }

    // horseACT writes finishOrder from 0 (0 = winner); make 1 the winner
    if runners.iter().any(|r| r.finish_order == 0) {
        for r in runners.iter_mut() {
            r.finish_order += 1;
        }
    }

    let course = &json["raceCourseSet"];
    let distance = course["distance"].as_f64().or(json["phaseCalculator"]["courseDistance"].as_f64()).filter(|d| d.is_finite() && *d > 0.0).unwrap_or(2000.0) as f32;
    let race_type = json["raceType"].as_str().filter(|t| *t != "None").unwrap_or("Race");
    let dist_type = json["courseDistanceType"].as_str().map(str::to_string).unwrap_or_else(|| format!("{distance}m"));
    let track = TRACKS.iter().find(|(id, _)| Some(*id) == course["raceTrackId"].as_i64()).map(|x| x.1).unwrap_or("");
    let ground = if course["ground"].as_i64() == Some(2) { "Dirt" } else { "Turf" };
    let track_s = [track, ground].iter().filter(|x| !x.is_empty()).copied().collect::<Vec<_>>().join(" ");
    let meta = [track_s, format!("{distance}m"), json["groundCondition"].as_str().unwrap_or("").to_string()]
        .into_iter()
        .filter(|x| !x.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");

    let duration = *times.last().unwrap_or(&0.0);
    let mut race = Race { name: format!("{race_type} · {dist_type}"), meta, distance, runners, times, pos, duration, start_rank: vec![] };
    race.set_start_rank();
    Ok(race)
}

/// A made-up race for the theme editor's preview: twelve runners over 1600m,
/// front runners fading and closers coming late, so the standings reshuffle.
pub fn demo() -> Race {
    const FIELD: [(&str, &str, &str, &str); 12] = [
        ("Velvet Comet", "Aki", "BUNS", "Runaway"),
        ("Lucky Clover", "Mochi", "BUNS", "Front"),
        ("Silver Ribbon", "Kei", "STAR", "Pace"),
        ("Moonlit Waltz", "Rin", "STAR", "Pace"),
        ("Crimson Dash", "Haru", "", "Late"),
        ("Starry Bell", "Yuzu", "CLVR", "Late"),
        ("Thunder Tulip", "Nao", "CLVR", "End"),
        ("Pocket Rocket", "Sora", "", "Front"),
        ("Maple Breeze", "Ren", "MPL", "Pace"),
        ("Sugar Storm", "Hina", "MPL", "Late"),
        ("Night Parade", "Tomo", "", "End"),
        ("Honey Arrow", "Mika", "BUNS", "Pace"),
    ];
    let n = FIELD.len();
    let distance = 1600.0f32;
    let dt = 0.1f32;
    let mut d = vec![0.0f32; n];
    let mut finish = vec![f32::INFINITY; n];
    let (mut times, mut pos) = (Vec::new(), Vec::new());
    let mut t = 0.0f32;
    loop {
        times.push(t);
        pos.push(
            (0..n)
                .map(|i| {
                    let base = (i as f32 * 0.37).fract() * 0.7 + 0.1;
                    (d[i], (base + 0.08 * (t * 0.2 + i as f32).sin()).clamp(0.0, 1.0))
                })
                .collect::<Vec<_>>(),
        );
        if finish.iter().all(|f| f.is_finite()) && t > finish.iter().fold(0.0f32, |a, &b| a.max(b)) + 2.0 {
            break;
        }
        for i in 0..n {
            let p = (d[i] / distance).min(1.0);
            let early = match FIELD[i].3 {
                "Runaway" => 1.0,
                "Front" => 0.6,
                "Pace" => 0.2,
                "Late" => -0.4,
                _ => -0.8,
            };
            let speed = 16.0 + early * (0.6 - p) * 1.6 + 0.25 * (t * 0.3 + i as f32).sin() + (i % 5) as f32 * 0.05;
            let before = d[i];
            d[i] += speed * dt;
            if before < distance && d[i] >= distance {
                finish[i] = t + dt * (distance - before) / (d[i] - before);
            }
        }
        t += dt;
    }
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| finish[a].total_cmp(&finish[b]));
    let runners = (0..n)
        .map(|i| Runner {
            name: FIELD[i].0.into(),
            gate: i as i64 + 1,
            frame: Some((i * 8 / n) as i64 + 1),
            trainer: FIELD[i].1.into(),
            club: FIELD[i].2.into(),
            finish_order: order.iter().position(|&x| x == i).unwrap() as i64 + 1,
            finish_time: finish[i],
            style: FIELD[i].3.into(),
        })
        .collect();
    let duration = *times.last().unwrap_or(&0.0);
    let mut race = Race { name: "Preview · Mile".into(), meta: "Tokyo Turf · 1600m · Good".into(), distance, runners, times, pos, duration, start_rank: vec![] };
    race.set_start_rank();
    race
}

impl Race {
    /// Places at the first moment of the race, for the ▲▼ arrows.
    fn set_start_rank(&mut self) {
        let first = self.times.iter().copied().find(|&t| t > 0.0).unwrap_or(0.0);
        let mut sr = vec![0; self.runners.len()];
        for v in &self.view_at(first) {
            sr[v.idx] = v.rank;
        }
        self.start_rank = sr;
    }

    /// Everyone at race time t (seconds since the gates opened), in ranking order.
    pub fn view_at(&self, t: f32) -> Vec<View> {
        let n = self.runners.len();
        let t = t.clamp(0.0, self.duration.max(0.0));
        // frame pair around t
        let i = match self.times.binary_search_by(|x| x.partial_cmp(&t).unwrap_or(std::cmp::Ordering::Less)) {
            Ok(i) => i,
            Err(i) => i,
        }
        .min(self.times.len() - 1);
        let a = i.saturating_sub(1);
        let (ta, tb) = (self.times[a], self.times[i]);
        let k = if tb > ta { ((t - ta) / (tb - ta)).clamp(0.0, 1.0) } else { 1.0 };
        let mut v: Vec<View> = (0..n)
            .map(|h| {
                let (da, la) = self.pos[a][h];
                let (db, lb) = self.pos[i][h];
                let r = &self.runners[h];
                View {
                    idx: h,
                    rank: 0,
                    finished: r.finish_time.is_finite() && r.finish_time > 0.0 && r.finish_time <= t,
                    distance: da + (db - da) * k,
                    lane: la + (lb - la) * k,
                    change: 0,
                }
            })
            .collect();
        v.sort_by(|x, y| match (x.finished, y.finished) {
            (true, true) => self.runners[x.idx].finish_order.cmp(&self.runners[y.idx].finish_order),
            (true, false) => std::cmp::Ordering::Less,
            (false, true) => std::cmp::Ordering::Greater,
            // total_cmp: a strict order even for odd values (sort panics without one)
            _ => y.distance.total_cmp(&x.distance).then(self.runners[x.idx].gate.cmp(&self.runners[y.idx].gate)),
        });
        for (i, x) in v.iter_mut().enumerate() {
            x.rank = i as i64 + 1;
            if !x.finished {
                // ranking never shows anyone past the line until their official finish
                x.distance = x.distance.min(self.distance - 0.01);
            }
            if let Some(&s) = self.start_rank.get(x.idx) {
                x.change = s - x.rank;
            }
        }
        v
    }
}

fn style_name(h: &Value) -> String {
    if h["runningStyleEx"].as_str().is_some_and(|x| x.eq_ignore_ascii_case("oonige")) {
        return "Runaway".into();
    }
    match h["responseHorseData"]["running_style"].as_i64() {
        Some(1) => "Front",
        Some(2) => "Pace",
        Some(3) => "Late",
        Some(4) => "End",
        _ => "",
    }
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn trainer_split() {
        assert_eq!(split_trainer("Bakushin＠BUNS"), ("Bakushin".into(), "BUNS".into()));
        assert_eq!(split_trainer("Luna"), ("Luna".into(), "".into()));
    }
    #[test]
    fn demo_race_finishes() {
        let r = demo();
        assert_eq!(r.runners.len(), 12);
        assert!(r.duration > 60.0 && r.duration < 150.0);
        assert!(r.runners.iter().all(|x| x.finish_time.is_finite()));
        assert!(r.view_at(r.duration).iter().all(|v| v.finished));
    }
    #[test]
    fn base64() {
        assert_eq!(b64("aGVsbG8=").unwrap(), b"hello");
    }
}
