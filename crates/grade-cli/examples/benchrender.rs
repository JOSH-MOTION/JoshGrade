//! Photo bench renderer: for each RAW, JoshGrade's renderings plus a face/skin mask, for
//! tools/photobench/photobench.py.   benchrender OUTDIR LONG_EDGE FILES...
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
    let long: u32 = a[2].parse().unwrap();
    std::fs::create_dir_all(out).unwrap();
    for f in &a[3..] {
        let p = Path::new(f);
        let stem = p.file_stem().unwrap().to_str().unwrap();
        let t = std::time::Instant::now();
        // JoshGrade Standard (fixed profile) and Camera Match (follows the in-camera JPEG)
        let mut photo = None;
        for profile in ["standard", "camera"] {
            let Ok((ph, _)) = process::with_profile(profile, || decode::load_preview(p, long)) else {
                eprintln!("{stem}: cannot read");
                continue;
            };
            let an = analyze(&ph);
            let pre = if profile == "standard" { "std" } else { "cam" };
            for (tag, auto, look) in [("asshot", false, "normal"), ("auto", true, "natural")] {
                let s = Settings { auto, look: look.into(), profile: profile.into(), ..Default::default() };
                let g = grade_with(&an, &s).unwrap();
                let lifted = facelift::apply(&ph, &an, &s, &masks::View::whole(&ph));
                save(&g.apply_exact(&lifted), &out.join(format!("{stem}__jg_{pre}_{tag}.png")));
            }
            photo = Some(ph);
        }
        let Some(photo) = photo else { continue };
        // skin mask: the middle of each face the face finder sees
        let faces = retouch::face_boxes(&photo);
        let (w, h) = (photo.width, photo.height);
        let mask = image::GrayImage::from_fn(w, h, |x, y| {
            for fb in &faces {
                let (cx, cy) = ((fb[0] + fb[2] * 0.5) * w as f32, (fb[1] + fb[3] * 0.55) * h as f32);
                let (rx, ry) = (fb[2] * w as f32 * 0.3, fb[3] * h as f32 * 0.3);
                let (dx, dy) = ((x as f32 - cx) / rx, (y as f32 - cy) / ry);
                if dx * dx + dy * dy <= 1.0 {
                    return image::Luma([255]);
                }
            }
            image::Luma([0])
        });
        mask.save(out.join(format!("{stem}__skin.png"))).unwrap();
        let info = info::read(p);
        std::fs::write(out.join(format!("{stem}__info.json")), serde_json::to_string(&info).unwrap()).unwrap();
        println!("{stem}: {} faces, {:?}", faces.len(), t.elapsed());
    }
}
