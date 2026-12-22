//! Render RAW files as JoshGrade shows them: rawcompare OUTDIR FILES...  -> NAME_asshot.jpg, NAME_auto.jpg
use grade_core::*;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let out = std::path::Path::new(&a[1]);
    for f in &a[2..] {
        let p = std::path::Path::new(f);
        let t = std::time::Instant::now();
        let (photo, _) = decode::load_preview(p, 1600).unwrap();
        let an = analyze(&photo);
        let stem = p.file_stem().unwrap().to_str().unwrap();
        for (tag, auto) in [("asshot", false), ("auto", true)] {
            let s = Settings { auto, ..Default::default() };
            let g = grade_with(&an, &s).unwrap();
            let o = g.apply_exact(&photo);
            encode::save(&o, &out.join(format!("{stem}_{tag}.jpg")), OutputFormat::Jpeg, 90, None).unwrap();
        }
        println!("{stem}: {:?} notes {:?}", t.elapsed(), an.notes);
    }
}
