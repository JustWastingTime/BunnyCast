//! Plays a race file through draw_race like the game would, including a skip
//! at the end that sends the clock back, and prints when the overlay shows.
//!   cargo run --example endcheck --target <host> -- race.json
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let race = bunnycast::race::parse(&std::fs::read_to_string(&a[1]).unwrap()).unwrap();
    let st = bunnycast::store::Settings::default();
    let ctx = egui::Context::default();
    bunnycast::overlay::install_fonts(&ctx);
    let size = egui::vec2(1920.0, 1080.0);
    let frame = |t: f32, running: bool| {
        ctx.begin_pass(egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)), ..Default::default() });
        bunnycast::overlay::draw_race(&ctx, size, &race, "k", t, running, 0.0, &st);
        let _ = ctx.end_pass();
        std::thread::sleep(std::time::Duration::from_millis(16));
    };
    let report = |label: &str| println!("{label:40} visible {:.2}", bunnycast::overlay::visibility());
    for _ in 0..30 { frame(0.0, false); }
    report("lineup");
    let d = race.duration;
    let mut t = 10.0;
    while t < d { frame(t, true); t += 1.0; }
    for _ in 0..30 { frame(d, true); }
    report("finished");
    for _ in 0..60 { frame(40.0, true); }
    report("skip sends the clock back to 40s");
    for _ in 0..30 { frame(1.0, true); }
    for _ in 0..60 { frame(10.0, true); }
    report("replay from the start");
}
