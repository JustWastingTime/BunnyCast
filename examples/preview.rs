//! Renders the in-game overlay to an image on the CPU, so its look can be checked
//! without the game. Reads a horseACT race file, plays it up to time T like the
//! game clock would (60 frames a second), and writes a PPM image.
//!
//!   cargo run --example preview --target <host> -- out.ppm WIDTH HEIGHT race.json T

use std::collections::HashMap;
use std::time::Duration;

use egui::epaint::{ImageData, Primitive};
use egui::TextureId;

struct Tex {
    w: usize,
    h: usize,
    px: Vec<[f32; 4]>, // premultiplied rgba 0..1
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let out = &args[1];
    let (w, h): (usize, usize) = (args[2].parse().unwrap(), args[3].parse().unwrap());
    // "demo" plays the theme editor's made-up race
    let race = if args[4] == "demo" { bunnycast::race::demo() } else { bunnycast::race::parse(&std::fs::read_to_string(&args[4]).unwrap()).unwrap() };
    let t_end: f32 = args[5].parse().unwrap();
    println!("{} | {} | {} runners, {:.2}s", race.name, race.meta, race.runners.len(), race.duration);
    let mut fin: Vec<_> = race.runners.iter().collect();
    fin.sort_by_key(|r| r.finish_order);
    println!("finish order (horse numbers): {:?}", fin.iter().map(|r| r.gate).collect::<Vec<_>>());
    let mut settings = bunnycast::store::Settings::default();
    settings.players_first = std::env::var("BC_PLAYERS_FIRST").is_ok();
    // BC_THEME=Daylight draws with that built-in theme
    if let Ok(name) = std::env::var("BC_THEME") {
        settings.theme = bunnycast::theme::presets().into_iter().find(|t| t.name.eq_ignore_ascii_case(&name)).expect("no such theme");
    }
    // BC_NOTES="Player=Team 3;Other=Team 1" shows notes like the roster would
    for pair in std::env::var("BC_NOTES").unwrap_or_default().split(';').filter(|p| p.contains('=')) {
        let (k, v) = pair.split_once('=').unwrap();
        settings.labels.push((k.to_string(), v.to_string()));
    }

    let ctx = egui::Context::default();
    bunnycast::overlay::install_fonts(&ctx);
    let size = egui::vec2(w as f32, h as f32);
    let mut textures: HashMap<TextureId, Tex> = HashMap::new();
    let mut last = None;

    // the last second before T, frame by frame (the clock is sampled every 50ms)
    let frames = 60;
    for i in 0..=frames {
        {
            std::thread::sleep(Duration::from_millis(16));
            let t = (t_end - 1.0 + i as f32 / frames as f32).max(0.0);
            let sampled = (t * 20.0).floor() / 20.0;
            ctx.begin_pass(egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)), ..Default::default() });
            bunnycast::overlay::draw_race(&ctx, size, &race, "preview", sampled, true, t - sampled, &settings);
            let o = ctx.end_pass();
            for (id, delta) in o.textures_delta.set {
                let ImageData::Color(img) = &delta.image;
                let [iw, ih] = img.size;
                let pix: Vec<[f32; 4]> = img.pixels.iter().map(|c| [c.r() as f32 / 255.0, c.g() as f32 / 255.0, c.b() as f32 / 255.0, c.a() as f32 / 255.0]).collect();
                match delta.pos {
                    None => {
                        textures.insert(id, Tex { w: iw, h: ih, px: pix });
                    }
                    Some([x0, y0]) => {
                        let t = textures.get_mut(&id).unwrap();
                        for y in 0..ih {
                            for x in 0..iw {
                                t.px[(y0 + y) * t.w + x0 + x] = pix[y * iw + x];
                            }
                        }
                    }
                }
            }
            last = Some(ctx.tessellate(o.shapes, o.pixels_per_point));
        }
    }

    // background: a dull "race track" so the panel transparency shows
    let mut fb: Vec<[f32; 3]> = (0..w * h)
        .map(|i| {
            let y = (i / w) as f32 / h as f32;
            [0.32 + 0.1 * y, 0.52 - 0.12 * y, 0.30]
        })
        .collect();
    for cp in last.unwrap() {
        let Primitive::Mesh(m) = cp.primitive else { continue };
        let clip = cp.clip_rect;
        let tex = &textures[&m.texture_id];
        for tri in m.indices.chunks(3) {
            let v = [&m.vertices[tri[0] as usize], &m.vertices[tri[1] as usize], &m.vertices[tri[2] as usize]];
            let minx = v.iter().map(|p| p.pos.x).fold(f32::MAX, f32::min).max(clip.min.x).max(0.0).floor() as i64;
            let maxx = v.iter().map(|p| p.pos.x).fold(f32::MIN, f32::max).min(clip.max.x).min(w as f32 - 1.0).ceil() as i64;
            let miny = v.iter().map(|p| p.pos.y).fold(f32::MAX, f32::min).max(clip.min.y).max(0.0).floor() as i64;
            let maxy = v.iter().map(|p| p.pos.y).fold(f32::MIN, f32::max).min(clip.max.y).min(h as f32 - 1.0).ceil() as i64;
            let area = (v[1].pos.x - v[0].pos.x) * (v[2].pos.y - v[0].pos.y) - (v[2].pos.x - v[0].pos.x) * (v[1].pos.y - v[0].pos.y);
            if area.abs() < 1e-6 {
                continue;
            }
            for y in miny..=maxy {
                for x in minx..=maxx {
                    let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                    if px < clip.min.x || px > clip.max.x || py < clip.min.y || py > clip.max.y {
                        continue;
                    }
                    let e = |a: &egui::epaint::Vertex, b: &egui::epaint::Vertex| (b.pos.x - a.pos.x) * (py - a.pos.y) - (b.pos.y - a.pos.y) * (px - a.pos.x);
                    let w0 = e(v[1], v[2]) / area;
                    let w1 = e(v[2], v[0]) / area;
                    let w2 = e(v[0], v[1]) / area;
                    if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                        continue;
                    }
                    let u = w0 * v[0].uv.x + w1 * v[1].uv.x + w2 * v[2].uv.x;
                    let vv = w0 * v[0].uv.y + w1 * v[1].uv.y + w2 * v[2].uv.y;
                    let tx = ((u * tex.w as f32) as usize).min(tex.w - 1);
                    let ty = ((vv * tex.h as f32) as usize).min(tex.h - 1);
                    let t = tex.px[ty * tex.w + tx];
                    let mut c = [0f32; 4];
                    for k in 0..4 {
                        let vc = w0 * v[0].color[k] as f32 + w1 * v[1].color[k] as f32 + w2 * v[2].color[k] as f32;
                        c[k] = vc / 255.0 * t[k];
                    }
                    let d = &mut fb[y as usize * w + x as usize];
                    for k in 0..3 {
                        d[k] = c[k] + d[k] * (1.0 - c[3]);
                    }
                }
            }
        }
    }
    let mut ppm = format!("P6 {w} {h} 255\n").into_bytes();
    for p in fb {
        for k in 0..3 {
            ppm.push((p[k].clamp(0.0, 1.0) * 255.0) as u8);
        }
    }
    std::fs::write(out, ppm).unwrap();
}
