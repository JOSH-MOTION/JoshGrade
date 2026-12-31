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
        "names" => {
            // names FILE.xml INFOS.json: how a timeline is understood, without its files
            let m: BTreeMap<String, ffmpeg::MediaInfo> = serde_json::from_str(&std::fs::read_to_string(&a[3]).unwrap()).unwrap();
            let mut s = Scene::from_xml(&std::fs::read_to_string(&a[2]).unwrap(), &mut |p| m.get(p.trim_start_matches('/')).cloned()).unwrap();
            let d = s.suspects();
            println!("{} clips, {} missing, cameras {:?}, {} parts, {} to check by ear", s.sources.len(), s.missing.len(), s.cameras, s.sections.len(), d.len());
            s.set_apart(&d);
            let v: Vec<f64> = s.sections.iter().zip(&s.extra).filter(|x| !x.1).map(|x| x.0 .1 - x.0 .0).collect();
            println!("if none of those match: {} synced parts of {:.0?} s, {} apart", v.len(), v, s.extra.iter().filter(|e| **e).count());
        }
        "same" => {
            // same A B SECONDS_B_STARTS_AFTER_A
            let mk = |p: &str, start: f64, cam| { let i = ffmpeg::probe(&t, Path::new(p)).unwrap(); Source { path: p.into(), camera: Some(cam), start, rate: 1.0, from: start, to: start + i.duration, info: i } };
            println!("{:?}", same_moment(&t, &mk(&a[2], 0.0, 0), &mk(&a[3], a[4].parse().unwrap(), 1)));
        }
        // the app's commands, for the UI test: json plan ARGS.json | render ARGS.json OUT | lower ARGS.json | xml ARGS.json OUT
        "json" => {
            let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&a[3]).unwrap()).unwrap();
            let s: Scene = serde_json::from_value(v["scene"].clone()).unwrap_or_default();
            if let Ok(l) = serde_json::from_value::<std::collections::HashMap<std::path::PathBuf, String>>(v["log"].clone()) {
                media_core::tone::say_log(l);
            }
            match a[2].as_str() {
                "plan" => {
                    let w: BTreeMap<usize, Watch> = s.sources.iter().enumerate().filter(|x| x.1.camera.is_some()).map(|(i, x)| (i, watch(&t, Path::new(&x.path), &x.info, 0.0, x.info.duration, &faces, &never, &mut |_| {}).unwrap())).collect();
                    let o: PlanOptions = serde_json::from_value(v["options"].clone()).unwrap();
                    println!("{}", serde_json::to_string(&plan(&s, &w, &listen(&t, &s, 0, &s.sections, &never), &o)).unwrap());
                }
                "render" => {
                    let r: RenderSpec = serde_json::from_value(v["spec"].clone()).unwrap();
                    render(&t, &s, &r, a.get(5).map(Path::new), Path::new(&a[4]), &never, &mut |_| {}).unwrap();
                }
                "videos" => println!("{}", serde_json::to_string(&Scene::from_videos(v["paths"].as_array().unwrap().iter().map(|p| ffmpeg::probe(&t, Path::new(p.as_str().unwrap())).unwrap()).collect())).unwrap()),
                "levels" => {
                    let p: Vec<(f64, f64)> = serde_json::from_value(v["parts"].clone()).unwrap();
                    println!("{}", serde_json::to_string(&listen(&t, &s, v["main"].as_u64().unwrap() as usize, &p, &never)).unwrap());
                }
                "lower" => println!("{}", serde_json::to_string(&media_core::lower::layout(&serde_json::from_value(v["lower"].clone()).unwrap(), v["width"].as_u64().unwrap() as u32, v["height"].as_u64().unwrap() as u32)).unwrap()),
                "premiere" => {
                    let png = v["png"].as_bool().unwrap_or(false);
                    for f in premiere(&t, &s, &serde_json::from_value(v["spec"].clone()).unwrap(), png, None, Path::new(&a[4]), "Test", &never, &mut |_, _| {}).unwrap() { println!("{}", f.display()); }
                }
                _ => {
                    let c: Vec<Cut> = serde_json::from_value(v["cuts"].clone()).unwrap();
                    std::fs::write(&a[4], cut_xml(&s, &c, v["main"].as_u64().unwrap() as usize)).unwrap();
                }
            }
        }
        // told FILE...: what the camera wrote about log
        "told" => for p in &a[2..] { println!("{:?}", media_core::log::told(Path::new(p)).map(|t| t.log.unwrap_or("normal"))); },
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
            let mut spec = spec;
            if a.contains(&"captioned".into()) {
                // a caption every second and a half, over every kind of cut
                let end: f64 = spec.cuts.iter().map(|c| c.end - c.start).sum();
                let cues = (0..(end / 1.5) as usize).map(|i| media_core::captions::Cue { start: i as f64 * 1.5, end: i as f64 * 1.5 + 1.5, text: format!("caption {i}"), words: vec![] }).collect();
                spec.captions = Some(Captions { cues, template: "box".into(), scale: 1.0, position: "bottom".into() });
            }
            if a.contains(&"graded".into()) {
                // the same correction the app makes: one per file
                let g = grade_core::Settings { adjust: grade_core::Adjust { vibrance: 15.0, ..Default::default() }, ..Default::default() };
                let grab = |p: &str, at: f64| {
                    let (width, height, rgb) = media_core::edit::frame_rgb(&t, Path::new(p), at, 640).unwrap();
                    let f = faces(width, height, &rgb);
                    (grade_core::Photo { width, height, data: rgb.chunks_exact(3).map(|c| [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0]).collect(), from_raw: false }, f)
                };
                let look = |x: &Source| {
                    let v: Vec<_> = (0..5).map(|k| grab(&x.path, x.info.duration * (k as f64 + 0.5) / 5.0).0).collect();
                    let p = grade_core::Photo { width: v[0].width, height: v[0].height * 5, data: v.into_iter().flat_map(|p| p.data).collect(), from_raw: false };
                    grade_core::grade_for(&p, &g).unwrap().1
                };
                for (i, x) in s.sources.iter().enumerate().filter(|x| x.1.camera.is_some()) {
                    let m = if x.camera == Some(spec.main) { None } else { shared_faces(&s, &w, spec.main, i, 7) };
                    let cube = match m {
                        Some((m, v)) => {
                            let tone = |p: &str, at| { let (p, f) = grab(p, at); grade_core::camera_match::face_tone(&p, &f) };
                            let k = grade_core::camera_match::gains(&v.iter().filter_map(|(a, b)| Some((tone(&s.sources[m].path, *a)?, tone(&x.path, *b)?))).collect::<Vec<_>>());
                            println!("matched {} by {k:?}", x.path);
                            grade_core::camera_match::matched_cube(&look(&s.sources[m]), k.unwrap_or([1.0; 3]), 33)
                        }
                        None => grade_core::lut::cube_string(&look(x), 33, "x"),
                    };
                    std::fs::write(format!("/tmp/cam{i}.cube"), cube).unwrap();
                }
                spec.luts = spec.cuts.iter().map(|c| s.shot(c.camera, c.start + 0.01).map(|i| format!("/tmp/cam{i}.cube"))).collect();
            }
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
