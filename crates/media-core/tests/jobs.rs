//! Every long job must stop when asked, soon, and leave nothing behind. Needs ffmpeg; without it
//! there is nothing to test.
use media_core::captions::{self, Cue, TemplateStyle};
use media_core::edit::{self, EditClip, ExportOptions};
use media_core::ffmpeg::{self, Tools};
use media_core::multicam::{self, RenderSpec, Scene};
use media_core::{export, proxy, trailer, Error};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn long_clip(t: &Tools, dir: &Path) -> PathBuf {
    let p = dir.join("long.mp4");
    let ok = t.ffmpeg_cmd().args(["-y", "-f", "lavfi", "-i", "testsrc2=s=1280x720:r=25:d=240", "-f", "lavfi", "-i", "sine=f=300:d=240", "-c:v", "libx264", "-preset", "ultrafast", "-crf", "30", "-c:a", "aac"]).arg(&p).status().unwrap();
    assert!(ok.success());
    p
}

fn cues() -> Vec<Cue> {
    (0..80).map(|i| serde_json::from_value(serde_json::json!({ "start": i as f64 * 3.0, "end": i as f64 * 3.0 + 2.5, "text": "one two three", "words": [] })).unwrap()).collect()
}

#[test]
fn every_long_job_stops_when_asked() {
    let Ok(t) = Tools::locate() else { return };
    let d = Dir(std::env::temp_dir().join(format!("jg-stop-{}", std::process::id())));
    std::fs::create_dir_all(&d.0).unwrap();
    let clip = long_clip(&t, &d.0);
    let path = clip.to_string_lossy().into_owned();
    let info = ffmpeg::probe(&t, &clip).unwrap();
    let scene: Scene = Scene::from_videos(vec![info.clone()]);
    let spec = |v: serde_json::Value| -> RenderSpec {
        let mut s = serde_json::json!({ "cuts": [{ "start": 0.0, "end": 240.0, "camera": 0 }], "main": 0, "tall": false, "voice": false, "captions": { "cues": cues(), "template": "box", "scale": 1.0, "position": "" }, "lowers": [], "overs": [], "tracks": [], "luts": [] });
        s.as_object_mut().unwrap().extend(v.as_object().unwrap().clone());
        serde_json::from_value(s).unwrap()
    };
    let style = TemplateStyle { template: "box".into(), scale: 1.0, position: String::new() };
    let trailer_spec: trailer::Spec = serde_json::from_value(serde_json::json!({ "lines": (0..12).map(|i| serde_json::json!({ "path": path, "start": i as f64 * 19.0, "end": i as f64 * 19.0 + 18.0, "text": "one two three", "words": [] })).collect::<Vec<_>>(), "style": "sermon-impact", "position": "", "scale": 1.0 })).unwrap();

    let try_it = |name: &str, wait: u64, f: &mut dyn FnMut(&Path, &AtomicBool) -> Result<(), Error>| {
        let out = d.0.join(name);
        std::fs::create_dir_all(&out).unwrap();
        let stop = AtomicBool::new(false);
        let mut asked = None;
        let r = std::thread::scope(|s| {
            let h = s.spawn(|| {
                std::thread::sleep(Duration::from_millis(wait));
                stop.store(true, Ordering::Relaxed);
                Instant::now()
            });
            let r = f(&out, &stop);
            let end = Instant::now();
            asked = Some(end.saturating_duration_since(h.join().unwrap()));
            r
        });
        let left: Vec<_> = std::fs::read_dir(&out).unwrap().flatten().map(|e| e.file_name()).collect();
        println!("{name}: {:?} after being asked, left behind {left:?}", asked.unwrap());
        assert!(matches!(r, Err(Error::Cancelled)), "{name}: {r:?}");
        assert!(asked.unwrap() < Duration::from_secs(3), "{name} took {asked:?} to stop");
        assert!(left.is_empty(), "{name} left {left:?}");
    };
    let mut quiet = |_: f32| {};
    try_it("burn captions", 900, &mut |o, c| captions::burn_template(&t, &clip, &cues(), &style, None, o, c, &mut quiet).map(drop));
    try_it("edit export", 900, &mut |o, c| edit::export(&t, &[EditClip { path: path.clone(), info: Some(info.clone()), keep: vec![], vol: None }], &ExportOptions::default(), &o.join("x.mp4"), c, |_| {}).map(drop));
    try_it("timeline export", 900, &mut |o, c| multicam::render(&t, &scene, &spec(serde_json::json!({})), None, &o.join("x.mp4"), c, &mut quiet).map(drop));
    try_it("captions for premiere", 900, &mut |o, c| multicam::clear_video(&t, &media_core::templates::to_ass(&cues(), media_core::templates::template("karaoke").unwrap(), &media_core::templates::RenderOpts { width: 1920, height: 1080, scale: 1.0, position: String::new() }), (1920, 1080), "25/1", 6000, true, None, &o.join("x.mov"), c, &mut quiet).map(drop));
    try_it("trailer", 900, &mut |o, c| trailer::render(&t, &trailer_spec, None, &o.join("x.mp4"), c, &mut quiet).map(drop));
    try_it("light copy", 900, &mut |o, c| proxy::ensure_proxy(&t, &clip, o, true, c, &mut quiet).map(drop));
    let synced: media_core::sync::Match = serde_json::from_value(serde_json::json!({ "clip": path, "clip_info": info, "reference": path, "offset": 0.5, "score": 1.0, "confidence": "high", "drift_ppm": 40.0, "overlap": 200.0, "envelope": [] })).unwrap();
    try_it("saving a synced video", 60, &mut |o, c| export::render_synced(&t, &synced, o, &export::RenderOptions { keep_camera_audio: true, fix_drift: true }, c, &mut quiet).map(drop));
}

/// Two videos captioned at the same time each get their own words.
#[test]
fn two_at_once_keep_their_own_words() {
    let Ok(t) = Tools::locate() else { return };
    let d = Dir(std::env::temp_dir().join(format!("jg-two-{}", std::process::id())));
    std::fs::create_dir_all(&d.0).unwrap();
    let clip = d.0.join("grey.mp4");
    assert!(t.ffmpeg_cmd().args(["-y", "-f", "lavfi", "-i", "color=c=gray:s=640x360:r=25:d=4", "-c:v", "libx264"]).arg(&clip).status().unwrap().success());
    let one = |text: &str, dir: &str| {
        let cue: Cue = serde_json::from_value(serde_json::json!({ "start": 0.0, "end": 4.0, "text": text, "words": [] })).unwrap();
        captions::burn_template(&t, &clip, &[cue], &TemplateStyle { template: "box".into(), scale: 1.0, position: String::new() }, None, &d.0.join(dir), &AtomicBool::new(false), &mut |_| {}).unwrap()
    };
    let look = |p: &Path| edit::frame_rgb(&t, p, 2.0, 640).unwrap().2;
    let (a, b) = (look(&one("I", "a")), look(&one("WWWWWWWWWWWW", "b")));
    let (x, y) = std::thread::scope(|s| {
        let h = s.spawn(|| one("I", "c"));
        let y = one("WWWWWWWWWWWW", "d");
        (h.join().unwrap(), y)
    });
    let off = |p: &[u8], q: &[u8]| p.iter().zip(q).map(|(x, y)| x.abs_diff(*y) as f64).sum::<f64>() / p.len() as f64;
    assert!(off(&a, &b) > 1.0, "the two texts look different");
    assert!(off(&a, &look(&x)) < 0.2 && off(&b, &look(&y)) < 0.2);
}
