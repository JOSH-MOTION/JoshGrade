//! Match one photo to a reference and print the slider values: matchcheck PHOTO REFERENCE
use grade_core::*;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (photo, _) = decode::load_preview(std::path::Path::new(&a[1]), 1200).unwrap();
    let (reference, _) = decode::load_preview(std::path::Path::new(&a[2]), 800).unwrap();
    let an = analyze(&photo);
    let s = Settings { auto: true, look: "natural".into(), ..Default::default() };
    let t = std::time::Instant::now();
    let (adj, ratio) = matching::match_reference(&photo, &an, &s, &reference);
    println!("{:?}\nleft {:.0}% of the difference, {:?}", adj, ratio * 100.0, t.elapsed());
    if let Some(out) = a.get(3) {
        let s = Settings { adjust: adj, ..s };
        let g = grade_with(&an, &s).unwrap();
        std::fs::write(out, encode::jpeg_bytes(&g.apply_exact(&photo), 90).unwrap()).unwrap();
    }
}
