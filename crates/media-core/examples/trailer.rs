//! Render a trailer from a JSON spec, or suggest lines from a word list:
//!   trailer render SPEC.json OUT.mp4
//!   trailer suggest VIDEO WORDS.json SECONDS
//!   trailer layout ARGS.json | trailer templates
use media_core::{captions::Word, ffmpeg::Tools, trailer};
use std::path::Path;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let t = Tools::locate().unwrap();
    if a[1] == "render" {
        let spec: trailer::Spec = serde_json::from_str(&std::fs::read_to_string(&a[2]).unwrap()).unwrap();
        let s = std::time::Instant::now();
        trailer::render(&t, &spec, None, Path::new(&a[3]), &Default::default(), &mut |_| {}).unwrap();
        println!("{} in {:.1?}", a[3], s.elapsed());
    } else if a[1] == "layout" {
        // layout ARGS.json  {cues, design, width, height, scale, position}
        let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&a[2]).unwrap()).unwrap();
        let cues: Vec<media_core::captions::Cue> = serde_json::from_value(v["cues"].clone()).unwrap();
        let b = media_core::kinetic::layout(&cues, v["design"].as_str().unwrap(), v["width"].as_u64().unwrap() as u32, v["height"].as_u64().unwrap() as u32, v["scale"].as_f64().unwrap() as f32, v["position"].as_str().unwrap());
        println!("{}", serde_json::to_string(&b).unwrap());
    } else if a[1] == "burn" {
        // burn VIDEO WORDS.json TEMPLATE FONTS_DIR OUT_DIR
        let w: Vec<Word> = serde_json::from_str(&std::fs::read_to_string(&a[3]).unwrap()).unwrap();
        let st = media_core::templates::layout(media_core::templates::template(&a[4]).unwrap(), 1920, 1080, 1.0);
        let cues = media_core::captions::build_cues(&media_core::captions::spread_crammed(&w), &st);
        let style = media_core::captions::TemplateStyle { template: a[4].clone(), scale: 1.0, position: String::new() };
        println!("{:?}", media_core::captions::burn_template(&t, Path::new(&a[2]), &cues, &style, Some(Path::new(&a[5])), Path::new(&a[6]), &Default::default(), &mut |_| {}));
    } else if a[1] == "proxy" {
        // proxy VIDEO CACHE_DIR
        println!("{:?}", media_core::proxy::ensure_proxy(&t, Path::new(&a[2]), Path::new(&a[3]), false, &Default::default(), &mut |_| {}));
    } else if a[1] == "transcribe" {
        // transcribe MODEL.bin FILE LANGUAGE
        let ctx = media_core::captions::load_model(Path::new(&a[2])).unwrap();
        let o = media_core::captions::TranscribeOptions { language: a[4].clone(), translate: false };
        let r = media_core::captions::transcribe(&t, &ctx, Path::new(&a[3]), None, &o, &Default::default(), &mut |_| {}).unwrap();
        println!("{}", serde_json::to_string(&r.words).unwrap());
    } else if a[1] == "cues" {
        // cues WORDS.json TEMPLATE [WIDTH HEIGHT SCALE LINES WORDS_AT_ONCE], as the app does it
        let w: Vec<Word> = serde_json::from_str(&std::fs::read_to_string(&a[2]).unwrap()).unwrap();
        let n = |i: usize, d: f32| a.get(i).and_then(|v| v.parse().ok()).unwrap_or(d);
        let mut st = media_core::templates::layout(media_core::templates::template(&a[3]).unwrap(), n(4, 1920.0) as u32, n(5, 1080.0) as u32, n(6, 1.0));
        if n(7, 0.0) > 0.0 { st.max_lines = n(7, 0.0) as usize; }
        if n(8, 0.0) > 0.0 { st.max_words = n(8, 0.0) as usize; }
        println!("{}", serde_json::to_string(&media_core::captions::build_cues(&w, &st)).unwrap());
    } else if a[1] == "spread" {
        let w: Vec<Word> = serde_json::from_str(&std::fs::read_to_string(&a[2]).unwrap()).unwrap();
        println!("{}", serde_json::to_string(&media_core::captions::spread_crammed(&w)).unwrap());
    } else if a[1] == "templates" {
        println!("{}", serde_json::to_string(media_core::templates::TEMPLATES).unwrap());
    } else {
        let w: Vec<Word> = serde_json::from_str(&std::fs::read_to_string(&a[3]).unwrap()).unwrap();
        let e = trailer::energy(&t, Path::new(&a[2])).unwrap();
        println!("{}", serde_json::to_string(&trailer::suggest(&w, &e, a[4].parse().unwrap())).unwrap());
    }
}
