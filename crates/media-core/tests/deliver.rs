//! Every choice in the Export window gives the file it promises, from the Timeline and from Edit,
//! and the volume that was set is the volume that comes out.
use media_core::deliver::Deliver;
use media_core::edit::{self, EditClip, ExportOptions, Segment};
use media_core::ffmpeg::{self, Tools};
use media_core::multicam::{self, RenderSpec, Scene};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

fn made(t: &Tools, d: &Path) -> PathBuf {
    let p = d.join("in put 'x'.mp4");
    let ok = t.ffmpeg_cmd().args(["-y", "-f", "lavfi", "-i", "testsrc2=s=640x360:r=25:d=6,format=yuv420p", "-f", "lavfi", "-i", "sine=f=300:r=48000:d=6,volume=0.5,aformat=channel_layouts=stereo", "-c:v", "libx264", "-preset", "ultrafast", "-c:a", "aac", "-shortest"]).arg(&p).status().unwrap();
    assert!(ok.success());
    p
}
/// codec, width, height, speed | codec, rate, channels | seconds
fn says(t: &Tools, p: &Path) -> (String, String, f64) {
    let get = |s: &str, e: &str| {
        let o = Command::new(&t.ffprobe).args(["-v", "error", "-select_streams", s, "-show_entries", e, "-of", "csv=p=0"]).arg(p).output().unwrap();
        String::from_utf8_lossy(&o.stdout).trim().trim_end_matches(',').to_string()
    };
    (get("v:0", "stream=codec_name,codec_tag_string,width,height,r_frame_rate"), get("a:0", "stream=codec_name,sample_rate,channels"), ffmpeg::probe(t, p).unwrap().duration)
}
/// Mean loudness in dB of a stretch.
fn loud(t: &Tools, p: &Path, a: f64, len: f64) -> f64 {
    let o = Command::new(&t.ffmpeg).args(["-hide_banner", "-nostdin", "-ss", &a.to_string(), "-t", &len.to_string(), "-i"]).arg(p).args(["-vn", "-af", "volumedetect", "-f", "null", "-"]).output().unwrap();
    let s = String::from_utf8_lossy(&o.stderr).into_owned();
    s.split("mean_volume: ").nth(1).unwrap().split(' ').next().unwrap().parse().unwrap()
}

#[test]
fn every_kind_of_export() {
    let Ok(t) = Tools::locate() else { return };
    let dir = std::env::temp_dir().join(format!("jg-deliver-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = made(&t, &dir);
    let info = ffmpeg::probe(&t, &src).unwrap();
    let scene = Scene::from_videos(vec![info.clone()]);
    let never = AtomicBool::new(false);
    let cut = |a: f64, b: f64, vol: f64| serde_json::from_value(serde_json::json!({"start": a, "end": b, "camera": 0, "ops": [{"k": "vol", "v": [vol]}]})).unwrap();
    let d = |j: &str| serde_json::from_str::<Deliver>(j).unwrap();
    // (settings, picture, sound)
    let kinds = [
        ("{}", "h264,avc1,1280,720,25/1", "aac,48000,2"),
        (r#"{"format":"h264","short":480,"fps":[30,1],"quality":"small","kbps":128,"rate":44100}"#, "h264,avc1,854,480,30/1", "aac,44100,2"),
        (r#"{"format":"h264","short":360,"mbps":1.5,"chip":false,"channels":1}"#, "h264,avc1,640,360,25/1", "aac,48000,1"),
        (r#"{"format":"hevc","short":360,"quality":"medium"}"#, "hevc,hvc1,640,360,25/1", "aac,48000,2"),
        (r#"{"format":"prores","short":360}"#, "prores,apcn,640,360,25/1", "pcm_s24le,48000,2"),
        (r#"{"format":"prores_hq","short":360,"bits":16,"fps":[30000,1001]}"#, "prores,apch,640,360,30000/1001", "pcm_s16le,48000,2"),
        (r#"{"format":"h264","short":360,"audio":false}"#, "h264,avc1,640,360,25/1", ""),
        (r#"{"format":"mp3","kbps":192}"#, "", "mp3,48000,2"),
        (r#"{"format":"wav","bits":16,"rate":44100}"#, "", "pcm_s16le,44100,2"),
        (r#"{"format":"wav"}"#, "", "pcm_s24le,48000,2"),
        (r#"{"format":"m4a","channels":1}"#, "", "aac,48000,1"),
        (r#"{"format":"flac"}"#, "", "flac,48000,2"),
    ];
    for (i, (j, picture, sound)) in kinds.iter().enumerate() {
        let want = d(j);
        let out = dir.join(format!("t{i}.{}", want.ext()));
        let spec = RenderSpec { cuts: vec![cut(0.0, 2.0, 1.0), cut(3.0, 5.0, 1.0)], deliver: (i > 0).then(|| want.clone()), ..Default::default() };
        let mut far = 0f32;
        multicam::render(&t, &scene, &spec, None, &out, &never, &mut |p| {
            assert!(p >= far - 0.011 && p <= 1.0001, "progress went from {far} to {p} in {j}");
            far = far.max(p);
        })
        .unwrap();
        assert!(far > 0.99, "{j} ended at {far}");
        let s = says(&t, &out);
        assert_eq!((s.0.as_str(), s.1.as_str()), (*picture, *sound), "timeline {j}");
        assert!((s.2 - 4.0).abs() < 0.12, "timeline {j}: {} s", s.2);
        // the same from the Edit tab, which keeps the size of the clip unless told otherwise
        let out = dir.join(format!("e{i}.{}", want.ext()));
        let clips = [EditClip { path: src.to_string_lossy().into_owned(), info: Some(info.clone()), keep: vec![Segment { start: 0.0, end: 2.0 }, Segment { start: 3.0, end: 5.0 }], vol: None }];
        edit::export(&t, &clips, &ExportOptions { deliver: (i > 0).then(|| want.clone()), ..Default::default() }, &out, &never, |_| {}).unwrap();
        let e = says(&t, &out);
        let shape = if i == 0 { "h264,avc1,640,360,25/1" } else { picture };
        let shape = shape.replace("854,480", "852,480"); // 640×360 made larger is 853.3 wide: an even number below
        assert_eq!((e.0.replace("854,480", "852,480"), e.1.as_str()), (shape, *sound), "edit {j}");
        assert!((e.2 - 4.0).abs() < 0.12, "edit {j}: {} s", e.2);
    }
    // ---- volume: each clip its own, the whole track, silence, and nothing changed when left alone
    let level = |vols: [f64; 2], levels, d: Option<Deliver>| {
        let out = dir.join("v.wav");
        let d = d.unwrap_or(Deliver { format: "wav".into(), ..Default::default() });
        multicam::render(&t, &scene, &RenderSpec { cuts: vec![cut(0.0, 3.0, vols[0]), cut(3.0, 6.0, vols[1])], levels, deliver: Some(d), ..Default::default() }, None, &out, &never, &mut |_| {}).unwrap();
        [loud(&t, &out, 0.4, 2.2), loud(&t, &out, 3.4, 2.2)]
    };
    let raw = Deliver { format: "wav".into(), level: None, ..Default::default() };
    let was = loud(&t, &src, 0.4, 2.2);
    let near = |a: [f64; 2], b: [f64; 2]| assert!((a[0] - b[0]).abs() < 0.6 && (a[1] - b[1]).abs() < 0.6, "{a:?} should be {b:?}");
    near(level([1.0, 1.0], None, Some(raw.clone())), [was, was]);
    near(level([0.5, 1.0], None, Some(raw.clone())), [was - 6.02, was]);
    near(level([0.5, 0.5], Some((0.5, 1.0)), Some(raw.clone())), [was - 12.04, was - 12.04]);
    let full = level([1.0, 1.0], None, None)[0];
    near(level([0.25, 1.0], None, None), [full - 12.04, full]);
    assert!(level([0.0, 1.0], None, None)[0] < -80.0);
    // Edit: two clips, one lowered, with and without cleaning the voice
    for voice in [false, true] {
        let clip = |v| EditClip { path: src.to_string_lossy().into_owned(), info: Some(info.clone()), keep: vec![Segment { start: 0.0, end: 3.0 }], vol: v };
        let out = dir.join("ev.mp4");
        edit::export(&t, &[clip(Some(0.5)), clip(None)], &ExportOptions { voice, ..Default::default() }, &out, &never, |_| {}).unwrap();
        let (a, b) = (loud(&t, &out, 0.8, 2.0), loud(&t, &out, 3.8, 2.0));
        assert!((b - a - 6.02).abs() < 1.2, "voice {voice}: {a} and {b}");
    }
    // a short video without any sound, and a short part of a loud one
    let mute = dir.join("drone.mp4");
    assert!(t.ffmpeg_cmd().args(["-y", "-f", "lavfi", "-i", "testsrc2=s=640x360:r=25:d=2,format=yuv420p", "-c:v", "libx264", "-preset", "ultrafast"]).arg(&mute).status().unwrap().success());
    let i = ffmpeg::probe(&t, &mute).unwrap();
    for (len, src) in [(1.0, &mute), (0.4, &mute), (1.0, &src)] {
        let s = Scene::from_videos(vec![if src == &mute { i.clone() } else { info.clone() }]);
        let music = serde_json::from_value(serde_json::json!({"path": src, "info": info, "start": 0.0, "len": len, "vol": 0.5})).unwrap();
        for tracks in [vec![], if src == &mute { vec![] } else { vec![music] }] {
            let out = dir.join("short.mp4");
            multicam::render(&t, &s, &RenderSpec { cuts: vec![cut(0.0, len, 1.0)], tracks, ..Default::default() }, None, &out, &never, &mut |_| {}).unwrap();
            assert!((ffmpeg::probe(&t, &out).unwrap().duration - len).abs() < 0.12);
        }
        let clip = [EditClip { path: src.to_string_lossy().into_owned(), info: None, keep: vec![Segment { start: 0.0, end: len }], vol: Some(0.5) }];
        edit::export(&t, &clip, &ExportOptions { voice: true, ..Default::default() }, &dir.join("short.mp4"), &never, |_| {}).unwrap();
    }
    // the timeline for Premiere carries the volume too
    let x = multicam::timeline_xml(&scene, &RenderSpec { cuts: vec![cut(0.0, 3.0, 0.5), cut(3.0, 6.0, 1.0)], levels: Some((0.5, 1.0)), ..Default::default() }, "x", &[]);
    assert!(x.contains("<value>0.25000</value>") && x.contains("<value>0.50000</value>"));
    std::fs::remove_dir_all(&dir).unwrap();
}
