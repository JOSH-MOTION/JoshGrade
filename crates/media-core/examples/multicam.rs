//! Auto cut from the command line, for testing:
//!   multicam scene FILE.xml FOLDER OUT.json
//!   multicam sync OUT.json FILE...       (JoshGrade's own sync, saved as a scene)
//!   multicam cut SCENE.json PACE OUT.mp4 [tall] [draft]
use media_core::{ffmpeg::{self, Tools}, multicam::*};
use std::collections::BTreeMap;
use std::path::Path;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let t = Tools::locate().unwrap();
    let never = Default::default();
    match a[1].as_str() {
        "scene" => {
            // scene FILE.xml FOLDER OUT.json
            let x = std::fs::read_to_string(&a[2]).unwrap();
            let mut link = Relink::new(&[a[3].clone().into()]);
            let mut s = Scene::from_xml(&x, &mut |p| ffmpeg::probe(&t, &link.find(p)?).ok()).unwrap();
            println!("{} clips, {} missing, cameras {:?}, {} sections, {} in doubt", s.sources.len(), s.missing.len(), s.cameras, s.sections.len(), s.suspects().len());
            s.check_sync(&t, &never, &mut |_| {});
            println!("sections {:?}\nextra {:?}", s.sections, s.extra);
            std::fs::write(&a[4], serde_json::to_string(&s).unwrap()).unwrap();
        }
        "sync" => {
            let v: Vec<std::path::PathBuf> = a[3..].iter().map(Into::into).collect();
            let r = media_core::sync::sync(&t, &v, &[], &never, &mut |_| {}).unwrap();
            for m in &r.matches { println!("{} -> {:?} {:.3}s", m.clip.rsplit('/').next().unwrap(), m.reference.as_deref().and_then(|r| r.rsplit('/').next()), m.offset); }
            std::fs::write(&a[2], serde_json::to_string(&Scene::from_report(&r)).unwrap()).unwrap();
        }
        "watch" => {
            let i = ffmpeg::probe(&t, Path::new(&a[2])).unwrap();
            let v = watch(&t, Path::new(&a[2]), &i, 0.0, i.duration, &faces, &never, &mut |_| {}).unwrap();
            println!("{}", v.bad.iter().map(|b| ['.', 'B', 'F', 'M', 'E'][*b as usize]).collect::<String>());
        }
        "cut" => {
            let s: Scene = serde_json::from_str(&std::fs::read_to_string(&a[2]).unwrap()).unwrap();
            let k = std::time::Instant::now();
            let mut w = BTreeMap::new();
            for (i, x) in s.sources.iter().enumerate().filter(|x| x.1.camera.is_some()) {
                let v = watch(&t, Path::new(&x.path), &x.info, x.at(x.from), x.at(x.to), &faces, &never, &mut |_| {}).unwrap();
                println!("{} cam {:?} {:.1}..{:.1}: {}", x.path.rsplit('/').next().unwrap(), x.camera, x.from, x.to, v.bad.iter().map(|b| ['.', 'B', 'F', 'M', 'E'][*b as usize]).collect::<String>());
                w.insert(i, v);
            }
            println!("watched in {:.1?}", k.elapsed());
            let snd = listen(&t, &s, 0, &s.sections, &never);
            let p = plan(&s, &w, &snd, &PlanOptions { pace: a[3].clone(), ..Default::default() });
            println!("main {}", s.cameras[p.main]);
            for c in &p.cuts { println!("{:8.2} {:8.2} {:6.2}s  {} {:?}", c.start, c.end, c.end - c.start, s.cameras[c.camera], c.note); }
            for r in &p.removed { println!("  out {:.1}-{:.1} {}", r.start, r.end, r.why); }
            let k = std::time::Instant::now();
            let spec = RenderSpec { cuts: p.cuts.clone(), main: p.main, voice: true, tall: a.contains(&"tall".into()), draft: a.contains(&"draft".into()), ..Default::default() };
            render(&t, &s, &spec, None, Path::new(&a[4]), &never, &mut |_| {}).unwrap();
            println!("rendered in {:.1?}", k.elapsed());
            std::fs::write(Path::new(&a[4]).with_extension("xml"), cut_xml(&s, &p.cuts, p.main)).unwrap();
        }
        _ => {}
    }
}
fn faces(width: u32, height: u32, rgb: &[u8]) -> Vec<[f32; 4]> {
    let data = rgb.chunks_exact(3).map(|c| [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0]).collect();
    grade_core::retouch::face_boxes(&grade_core::Photo { width, height, data, from_raw: false })
}
