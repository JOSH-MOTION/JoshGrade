use grade_core::*;
fn main() {
    let path = std::env::args().nth(1).unwrap();
    let (photo, _) = decode::load_preview(std::path::Path::new(&path), ANALYSIS_SIZE).unwrap();
    let a = analyze(&photo);
    let s = Settings { auto: true, ..Default::default() };
    let g = grade_with(&a, &s).unwrap();
    for n in [33, 41] {
        let t = std::time::Instant::now();
        let l = g.bake(n);
        println!("bake {n}: {:?} ({} entries)", t.elapsed(), l.len());
    }
    let t = std::time::Instant::now();
    let _ = g.apply(&photo);
    println!("apply (bake + lookup) 1600px: {:?}", t.elapsed());
}
