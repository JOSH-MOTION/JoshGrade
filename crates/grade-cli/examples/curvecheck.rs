//! Print the Auto tone curve's steepness on a grey ramp: curvecheck RAW
use grade_core::*;
fn main() {
    let p = std::env::args().nth(1).unwrap();
    let (photo, _) = decode::load_preview(std::path::Path::new(&p), 800).unwrap();
    let an = analyze(&photo);
    println!("{:?}", an.params);
    for (tag, auto, look) in [("asshot", false, "normal"), ("auto", true, "natural")] {
        let s = Settings { auto, look: look.into(), ..Default::default() };
        let g = grade_with(&an, &s).unwrap();
        let line: Vec<String> = [0.3f32, 0.5, 0.7, 0.8, 0.85, 0.9, 0.95, 0.98]
            .iter()
            .map(|&v| {
                let a = g.apply_px([v, v, v])[1];
                let b = g.apply_px([v + 0.01, v + 0.01, v + 0.01])[1];
                format!("{v}->{a:.3} (x{:.2})", (b - a) / 0.01)
            })
            .collect();
        println!("{tag}: {}", line.join("  "));
    }
}
