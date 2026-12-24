//! Hard-lighting checks for Auto, on real photos made difficult on purpose:
//!   tungsten  — a strong orange cast (about 3000 K light on a daylight setting)
//!   backlit   — the faces 1.5 stops darker than the rest (window / sun behind the couple)
//!   mixed     — warm light from the left, cool daylight from the right
//!   under     — the whole photo 1.3 stops under
//! For each, Auto's result is compared with Auto on the untouched photo: skin hue / colourfulness
//! (OKLCh), how grey the near-neutral areas stay, highlight texture, face brightness.
//!   scenarios OUTDIR FILES...
use grade_core::color::{luma, oklab, to_display, to_linear};
use grade_core::*;
use std::path::Path;

fn save(p: &Photo, path: &Path) {
    let img = image::RgbImage::from_fn(p.width, p.height, |x, y| {
        let c = p.data[(y * p.width + x) as usize];
        image::Rgb(c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8))
    });
    img.save(path).unwrap();
}

fn faces_mask(p: &Photo, faces: &[[f32; 4]]) -> Vec<bool> {
    let (w, h) = (p.width as f32, p.height as f32);
    (0..p.data.len())
        .map(|i| {
            let (x, y) = ((i as u32 % p.width) as f32, (i as u32 / p.width) as f32);
            faces.iter().any(|f| {
                let (cx, cy) = ((f[0] + f[2] * 0.5) * w, (f[1] + f[3] * 0.55) * h);
                let (rx, ry) = (f[2] * w * 0.3, f[3] * h * 0.3);
                let (dx, dy) = ((x - cx) / rx, (y - cy) / ry);
                dx * dx + dy * dy <= 1.0
            })
        })
        .collect()
}

struct M {
    skin_hue: f32,
    skin_c: f32,
    face_l: f32,
    neutral_cast: f32,
    hl_tex: f32,
}

fn measure(p: &Photo, skin: &[bool], neutral: &[bool], bright: &[bool]) -> M {
    let (mut ha, mut hb, mut c, mut l, mut n) = (0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64);
    let (mut na, mut nb, mut nn) = (0.0f64, 0.0f64, 0.0f64);
    for (i, px) in p.data.iter().enumerate() {
        let o = oklab(*px);
        if skin[i] {
            ha += o[1] as f64;
            hb += o[2] as f64;
            c += (o[1] * o[1] + o[2] * o[2]).sqrt() as f64;
            l += o[0] as f64;
            n += 1.0;
        }
        if neutral[i] {
            na += o[1] as f64;
            nb += o[2] as f64;
            nn += 1.0;
        }
    }
    let w = p.width as usize;
    let (mut t, mut tn) = (0.0f64, 0.0f64);
    for i in 0..p.data.len().saturating_sub(w + 1) {
        if bright[i] {
            let y = luma(p.data[i]);
            t += ((luma(p.data[i + 1]) - y).abs() + (luma(p.data[i + w]) - y).abs()) as f64;
            tn += 1.0;
        }
    }
    let n = n.max(1.0);
    M {
        skin_hue: (hb / n).atan2(ha / n).to_degrees() as f32,
        skin_c: (c / n) as f32,
        face_l: (l / n) as f32,
        neutral_cast: (((na / nn.max(1.0)).powi(2) + (nb / nn.max(1.0)).powi(2)).sqrt() * 100.0) as f32,
        hl_tex: (t / tn.max(1.0)) as f32,
    }
}

fn auto_render(p: &Photo) -> Photo {
    let an = analyze(p);
    let s = Settings::default();
    let g = grade_with(&an, &s).unwrap();
    g.apply_exact(&facelift::apply(p, &an, &s, &masks::View::whole(p)))
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let out = Path::new(&a[1]);
    std::fs::create_dir_all(out).unwrap();
    println!("{:10} {:9} {:>9} {:>9} {:>9} {:>10} {:>9}", "photo", "scene", "skin hue", "skin C", "face L", "grey cast", "hl tex");
    for f in &a[2..] {
        let p = Path::new(f);
        let stem = p.file_stem().unwrap().to_str().unwrap();
        let Ok((photo, _)) = decode::load_preview(p, 1000) else { continue };
        let faces = retouch::face_boxes(&photo);
        if faces.is_empty() {
            println!("{stem}: no faces, skipped");
            continue;
        }
        let skin = faces_mask(&photo, &faces);
        let base = auto_render(&photo);
        // reference areas from the untouched result: near-greys and bright texture
        let neutral: Vec<bool> = base.data.iter().map(|c| {
            let o = oklab(*c);
            o[0] > 0.35 && o[0] < 0.92 && (o[1] * o[1] + o[2] * o[2]).sqrt() < 0.02
        }).collect();
        let bright: Vec<bool> = photo.data.iter().map(|c| luma(*c) > 0.75 && c.iter().cloned().fold(0.0, f32::max) < 0.97).collect();
        let row = |name: &str, m: &M, b: &M| {
            println!(
                "{:10} {:9} {:>+8.1}° {:>8.2}x {:>+9.3} {:>10.2} {:>8.2}x",
                stem,
                name,
                m.skin_hue - b.skin_hue,
                m.skin_c / b.skin_c.max(1e-4),
                m.face_l - b.face_l,
                m.neutral_cast,
                m.hl_tex / b.hl_tex.max(1e-6)
            );
        };
        let mb = measure(&base, &skin, &neutral, &bright);
        row("as is", &mb, &mb);
        save(&base, &out.join(format!("{stem}__as_is.jpg")));
        let w = photo.width as f32;
        // soft area around the people (face and body below it) for the backlit test
        let (pw, ph) = (photo.width as f32, photo.height as f32);
        let soft: Vec<f32> = (0..photo.data.len())
            .map(|i| {
                let (x, y) = ((i as u32 % photo.width) as f32 / pw, (i as u32 / photo.width) as f32 / ph);
                faces.iter().map(|f| {
                    let (cx, cy) = (f[0] + f[2] * 0.5, f[1] + f[3] * 0.5);
                    let dx = (x - cx) * pw / ph / (f[3] * 1.4);
                    let dy = (y - cy) / f[3];
                    let dy = if dy > 0.0 { dy / 3.0 } else { dy / 1.4 };
                    let d = (dx * dx + dy * dy).sqrt();
                    (1.0 - ((d - 0.6) / 0.6).clamp(0.0, 1.0)).powi(2)
                }).fold(0.0f32, f32::max)
            })
            .collect();
        let fm = &soft;
        let scenes: [(&str, Box<dyn Fn(usize, [f32; 3]) -> [f32; 3]>); 4] = [
            ("tungsten", Box::new(|_, c: [f32; 3]| [c[0] * 1.45, c[1], c[2] * 0.58])),
            ("backlit", Box::new(move |i, c: [f32; 3]| {
                // faces and the area around them 1.5 stops down, softly
                let k = 1.0 - 0.65 * fm[i];
                c.map(|v| v * k)
            })),
            ("mixed", Box::new(move |i, c: [f32; 3]| {
                let x = (i as u32 % photo.width) as f32 / w;
                let t = x.clamp(0.0, 1.0);
                [c[0] * (1.35 - 0.45 * t), c[1], c[2] * (0.7 + 0.5 * t)]
            })),
            ("under", Box::new(|_, c: [f32; 3]| c.map(|v| v * 0.41))),
        ];
        for (name, f) in scenes.iter() {
            let mut q = photo.clone();
            for (i, px) in q.data.iter_mut().enumerate() {
                let lin = px.map(to_linear);
                *px = f(i, lin).map(|v| to_display(v.max(0.0)).min(1.0));
            }
            let r = auto_render(&q);
            let m = measure(&r, &skin, &neutral, &bright);
            row(name, &m, &mb);
            save(&r, &out.join(format!("{stem}__{name}.jpg")));
        }
    }
}
