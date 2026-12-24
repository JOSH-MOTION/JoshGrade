//! Render with process version 1 (old edits) for the compatibility check: pvcheck OUTDIR FILES...
use grade_core::*;
use std::path::Path;

fn save(p: &Photo, path: &Path) {
    let img = image::RgbImage::from_fn(p.width, p.height, |x, y| {
        let c = p.data[(y * p.width + x) as usize];
        image::Rgb(c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8))
    });
    img.save(path).unwrap();
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let out = Path::new(&a[1]);
    std::fs::create_dir_all(out).unwrap();
    for f in &a[2..] {
        let p = Path::new(f);
        let stem = p.file_stem().unwrap().to_str().unwrap();
        let (photo, an) = process::with_process(1, || {
            let (photo, _) = decode::load_preview(p, 900).unwrap();
            let an = analyze(&photo);
            (photo, an)
        }); // PV1-LINE
        let mut edited = Adjust::default();
        edited.contrast = 40.0;
        edited.highlights = -30.0;
        edited.sat[0] = 30.0;
        edited.hue[4] = 20.0;
        edited.temp = 15.0;
        for (tag, auto, look, adj) in [("asshot", false, "normal", Adjust::default()), ("auto", true, "natural", Adjust::default()), ("edit", true, "warm", edited)] {
            let s = Settings { auto, look: look.into(), adjust: adj, process: 1, ..Default::default() };
            let g = grade_with(&an, &s).unwrap();
            save(&g.apply_exact(&photo), &out.join(format!("{stem}__{tag}.png")));
        }
    }
}
