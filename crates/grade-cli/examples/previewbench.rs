//! Time one live-preview render, full vs. quick (half-size) draft: previewbench PHOTO
use grade_core::*;
use std::time::Instant;
fn render(p: &Photo, a: &Analysis, s: &Settings, full_long: u32, draft: bool) -> std::time::Duration {
    let t = Instant::now();
    let g = grade_with(a, s).unwrap();
    let after = g.apply(p);
    let k = after.width.max(after.height) as f32 / full_long as f32;
    let after = detail::apply(&after, &s.detail, k);
    let f = detail::Frame::of_crop(&s.crop, after.width as f32, after.height as f32);
    let after = detail::finish_frame(&after, &s.detail, &f, k);
    let _j = encode::jpeg_bytes(&after, if draft { 80 } else { 88 }).unwrap();
    if !draft {
        let _ = scopes::compute(&after);
        let _ = report::measure(&after);
    }
    t.elapsed()
}
fn main() {
    let path = std::env::args().nth(1).unwrap();
    let (photo, full) = decode::load_preview(std::path::Path::new(&path), ANALYSIS_SIZE).unwrap();
    let a = analyze(&photo);
    let small = output::resize_long(&photo, photo.width.max(photo.height) / 2);
    let mut s: Settings = serde_json::from_str(r#"{"auto":true,"look":"natural","strength":1.0}"#).unwrap();
    for (name, clar) in [("plain edit", false), ("with clarity + noise reduction", true)] {
        if clar {
            s.detail.clarity = 30.0;
            s.detail.noise = 30.0;
        }
        let fl = full.0.max(full.1);
        let mut f = vec![];
        let mut d = vec![];
        for i in 0..4 {
            s.adjust.exposure = i as f32 * 5.0;
            f.push(render(&photo, &a, &s, fl, false).as_secs_f64() * 1000.0);
            d.push(render(&small, &a, &s, fl, true).as_secs_f64() * 1000.0);
        }
        let med = |v: &mut Vec<f64>| { v.sort_by(|a, b| a.partial_cmp(b).unwrap()); v[v.len() / 2] };
        println!("{name}: full {:.0} ms, quick {:.0} ms", med(&mut f), med(&mut d));
    }
}
