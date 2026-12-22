//! Retouch faces and save before/after crops of each face: retouchcheck OUTDIR FILES...
use grade_core::*;
fn main() {
    retouch::set_model_dir("/home/claude/models".into());
    let a: Vec<String> = std::env::args().collect();
    let out = std::path::Path::new(&a[1]);
    for f in &a[2..] {
        let p = std::path::Path::new(f);
        let stem = p.file_stem().unwrap().to_str().unwrap();
        let (photo, _) = decode::load_preview(p, 3000).unwrap();
        let faces = retouch::find_faces(&photo).unwrap();
        let s = RetouchSettings { enabled: true, ..Default::default() };
        let t = std::time::Instant::now();
        let r = retouch::apply(&photo, &faces, &s);
        println!("{stem}: {} faces, {:?}", faces.len(), t.elapsed());
        for (k, fc) in faces.iter().enumerate() {
            let (w, h) = (photo.width as f32, photo.height as f32);
            let side = (fc.bbox[2].max(fc.bbox[3] * h / w) * w * 1.6) as u32;
            let cx = ((fc.bbox[0] + fc.bbox[2] / 2.0) * w) as i64;
            let cy = ((fc.bbox[1] + fc.bbox[3] / 2.0) * h) as i64;
            let x0 = (cx - side as i64 / 2).clamp(0, photo.width as i64 - side as i64) as u32;
            let y0 = (cy - side as i64 / 2).clamp(0, photo.height as i64 - side as i64) as u32;
            let crop = |ph: &Photo| -> image::RgbImage {
                image::RgbImage::from_fn(side, side, |x, y| {
                    let c = ph.data[((y0 + y) * ph.width + x0 + x) as usize];
                    image::Rgb(c.map(|v| (v.clamp(0.0, 1.0) * 255.0) as u8))
                })
            };
            let (b, af) = (crop(&photo), crop(&r));
            let mut both = image::RgbImage::new(side * 2 + 8, side);
            image::imageops::overlay(&mut both, &b, 0, 0);
            image::imageops::overlay(&mut both, &af, side as i64 + 8, 0);
            both.save(out.join(format!("{stem}_face{k}.jpg"))).unwrap();
        }
    }
}
