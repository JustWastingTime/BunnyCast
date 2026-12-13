//! An optional logo of your own (a PNG file) drawn above the standings.
//! Only reads the file; nothing here touches the game.
//!
//! The file is checked every couple of seconds, so a new or edited logo shows
//! up without restarting the game.

use egui::{ColorImage, TextureHandle, TextureOptions};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Instant, SystemTime};

/// Bigger images are scaled down on load (keeps GPU memory small).
const MAX_SIDE: u32 = 1024;
/// How often the file is checked for changes.
const RECHECK_SECS: f32 = 2.0;

pub const DEFAULT_FILE: &str = "bunnycast_logo.png";

#[derive(Default)]
struct State {
    path: PathBuf,
    modified: Option<SystemTime>,
    checked: Option<Instant>,
    tex: Option<TextureHandle>,
    status: String,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

/// The logo file: the setting as given if absolute, else next to bunnycast.json.
pub fn resolve(setting: &str) -> PathBuf {
    let name = if setting.trim().is_empty() { DEFAULT_FILE } else { setting.trim() };
    let p = PathBuf::from(name.trim_matches('"'));
    if p.is_absolute() {
        return p;
    }
    match crate::store::base_dir() {
        Some(d) => d.join(p),
        None => p,
    }
}

/// A short line for the menu: what the logo is doing .
pub fn status(setting: &str) -> String {
    let path = resolve(setting);
    if let Some(s) = STATE.lock().unwrap().as_ref().filter(|s| s.path == path && !s.status.is_empty()) {
        return s.status.clone();
    }
    if path.is_file() { "Logo found: shows in races".into() } else { format!("Add {} to", file_name(&path)) }
}

/// Forget the loaded logo so it is read again on the next frame.
pub fn reload() {
    if let Some(s) = STATE.lock().unwrap().as_mut() {
        s.modified = None;
        s.checked = None;
        s.tex = None;
    }
}

/// The logo texture to draw this frame, if there is one.
pub fn texture(ctx: &egui::Context, setting: &str) -> Option<TextureHandle> {
    let mut g = STATE.lock().unwrap();
    let s = g.get_or_insert_with(State::default);
    let path = resolve(setting);
    if path != s.path {
        *s = State { path: path.clone(), ..Default::default() };
    }
    let due = s.checked.is_none_or(|c| c.elapsed().as_secs_f32() >= RECHECK_SECS);
    if due {
        s.checked = Some(Instant::now());
        match std::fs::metadata(&path).and_then(|m| m.modified()) {
            Err(_) => {
                s.tex = None;
                s.modified = None;
                s.status = format!("Add {} to", file_name(&path));
            }
            Ok(m) if s.modified != Some(m) => {
                s.modified = Some(m);
                match decode(&path) {
                    Ok(img) => {
                        let [w, h] = img.size;
                        s.tex = Some(ctx.load_texture("bunnycast-logo", img, TextureOptions::LINEAR));
                        s.status = format!("Logo loaded ({w}x{h})");
                    }
                    Err(e) => {
                        s.tex = None;
                        s.status = format!("Couldn't load: {e}");
                        crate::log(&format!("logo {}: {e}", path.display()));
                    }
                }
            }
            Ok(_) => {}
        }
    }
    s.tex.clone()
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string())
}

/// Read a PNG into RGBA, scaled down if it is very large.
pub fn decode(path: &Path) -> Result<ColorImage, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut dec = png::Decoder::new(std::io::BufReader::new(file));
    dec.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = dec.read_info().map_err(|_| "not a PNG file".to_string())?;
    let mut buf = vec![0; reader.output_buffer_size().ok_or("image too large")?];
    let info = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
    let (w, h) = (info.width as usize, info.height as usize);
    let bytes = &buf[..info.buffer_size()];
    let rgba: Vec<u8> = match info.color_type {
        png::ColorType::Rgba => bytes.to_vec(),
        png::ColorType::Rgb => bytes.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        png::ColorType::GrayscaleAlpha => bytes.chunks_exact(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        png::ColorType::Grayscale => bytes.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => return Err("unsupported PNG colours".into()),
    };
    if w == 0 || h == 0 {
        return Err("empty image".into());
    }
    let (w, h, rgba) = shrink(w, h, rgba);
    Ok(ColorImage::from_rgba_unmultiplied([w, h], &rgba))
}

/// Box-filter the image down so neither side is over MAX_SIDE.
fn shrink(w: usize, h: usize, rgba: Vec<u8>) -> (usize, usize, Vec<u8>) {
    let f = (w.max(h) as u32).div_ceil(MAX_SIDE) as usize;
    if f <= 1 {
        return (w, h, rgba);
    }
    let (nw, nh) = ((w / f).max(1), (h / f).max(1));
    let mut out = vec![0u8; nw * nh * 4];
    for y in 0..nh {
        for x in 0..nw {
            // average with alpha weighting so transparent edges don't go dark
            let mut acc = [0u32; 4];
            for sy in y * f..(y * f + f).min(h) {
                for sx in x * f..(x * f + f).min(w) {
                    let p = &rgba[(sy * w + sx) * 4..][..4];
                    let a = p[3] as u32;
                    acc[0] += p[0] as u32 * a;
                    acc[1] += p[1] as u32 * a;
                    acc[2] += p[2] as u32 * a;
                    acc[3] += a;
                }
            }
            let n = (f * f) as u32;
            let o = &mut out[(y * nw + x) * 4..][..4];
            if acc[3] > 0 {
                o[0] = (acc[0] / acc[3]) as u8;
                o[1] = (acc[1] / acc[3]) as u8;
                o[2] = (acc[2] / acc[3]) as u8;
            }
            o[3] = (acc[3] / n) as u8;
        }
    }
    (nw, nh, out)
}
