//! Prints, for each race second, the biggest gain in places over the next 4s
//! (what the Highlights toggle looks for).
//!   cargo run --example gains --target <host> -- race.json
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let race = bunnycast::race::parse(&std::fs::read_to_string(&a[1]).unwrap()).unwrap();
    let mut t = 5.0;
    while t < race.duration {
        let now = race.view_at(t);
        let fut = race.view_at((t + 4.0).min(race.duration));
        let best = now
            .iter()
            .filter(|v| !v.finished)
            .filter_map(|v| fut.iter().find(|f| f.idx == v.idx).map(|f| (v.rank - f.rank, race.runners[v.idx].gate)))
            .max();
        println!("{t:5.1}s  best gain {:?}", best);
        t += 2.0;
    }
}
