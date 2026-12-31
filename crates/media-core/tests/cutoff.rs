//! An export must never start again from zero. A stand-in for ffmpeg breaks on purpose: for a
//! moment, for good, near the end, or because the drive is full; and the app is "closed" half way.
#![cfg(unix)]
use media_core::edit::{self, EditClip, ExportOptions};
use media_core::ffmpeg::{self, Tools};
use media_core::multicam::{self, RenderSpec, Scene};
use media_core::Error;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

struct Bench {
    dir: PathBuf,
    real: Tools,
    tools: Tools,
}
impl Drop for Bench {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
impl Bench {
    /// `rule`: shell that runs before ffmpeg. It knows N (the how-manieth part of a picture this
    /// is), PART (1 for a part), JOIN (1 for the last step), and may `die "why"`.
    fn new(name: &str) -> Option<Bench> {
        std::env::set_var("JOSHGRADE_QUICK", "1");
        let real = Tools::locate().ok()?;
        let dir = std::env::temp_dir().join(format!("jg-cutoff-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        std::fs::create_dir_all(dir.join("out")).unwrap();
        // pictures that count: every frame has its number as black and white blocks
        let count = (0..14).map(|b| format!("drawbox=x={}:y=0:w=40:h=90:c=white:t=fill:enable='mod(floor(n/{}),2)'", b * 40, 1 << b)).collect::<Vec<_>>().join(",");
        let ok = real.ffmpeg_cmd().args(["-y", "-f", "lavfi", "-i", &format!("color=c=black:s=640x360:r=30000/1001:d=170,format=yuv420p,{count}"), "-f", "lavfi", "-i", "sine=f=440:r=48000:d=170", "-c:v", "libx264", "-preset", "ultrafast", "-g", "60", "-bf", "2", "-c:a", "aac", "-shortest"]).arg(dir.join("count.mp4")).status().unwrap();
        assert!(ok.success());
        let tools = Tools { ffmpeg: dir.join("bin/ffmpeg"), ffprobe: real.ffprobe.clone() };
        Some(Bench { dir, real, tools })
    }
    fn rule(&self, rule: &str) {
        let f = self.dir.join("bin/ffmpeg");
        let s = format!(
            r#"#!/bin/bash
D="{d}"; die() {{ echo "$1" >&2; exit 1; }}
ALL=" $* "; PART=0; JOIN=0; CHIP=0
[[ "$ALL" == *".half."* ]] && PART=1
[[ "$ALL" == *" v.txt "* || "$ALL" == *" a.txt "* ]] && JOIN=1
[[ "$ALL" == *" h264_nvenc "* ]] && CHIP=1
if [[ "$ALL" == *" -encoders "* ]]; then "{real}" "$@"; exit; fi
if [ $PART = 1 ]; then echo x >> "$D/parts"; N=$(wc -l < "$D/parts"); echo "$N chip=$CHIP" >> "$D/log"; fi
{rule}
# the video chip of this stand-in is x264 with other settings
A=(); skip=0
for a in "$@"; do
  if [ $skip = 1 ]; then skip=0; continue; fi
  case "$a" in
    h264_nvenc) A+=(libx264 -preset ultrafast -crf 22 -level 5.1);;
    -tune|-rc|-cq|-spatial-aq) skip=1;;
    p5) A+=(superfast);;
    *) A+=("$a");;
  esac
done
exec "{real}" "${{A[@]}}"
"#,
            d = self.dir.display(),
            real = self.real.ffmpeg.display(),
        );
        let _ = std::fs::remove_file(self.dir.join("parts"));
        let _ = std::fs::remove_file(self.dir.join("log"));
        std::fs::write(&f, s).unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    fn parts(&self) -> usize {
        std::fs::read_to_string(self.dir.join("parts")).unwrap_or_default().lines().count()
    }
    fn left(&self) -> Vec<String> {
        std::fs::read_dir(self.dir.join("out")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()
    }
    fn go(&self, stop_after: usize, name: &str) -> Result<PathBuf, Error> {
        let info = ffmpeg::probe(&self.real, &self.dir.join("count.mp4")).unwrap();
        let scene = Scene::from_videos(vec![info]);
        let cuts = serde_json::from_value(serde_json::json!([{"start": 1.0, "end": 151.0, "camera": 0}, {"start": 160.0, "end": 168.0, "camera": 0}])).unwrap();
        let spec = RenderSpec { cuts, frame: Some((640, 360)), ..Default::default() };
        let stop = AtomicBool::new(false);
        multicam::render(&self.tools, &scene, &spec, None, &self.dir.join("out").join(name), &stop, &mut |_| {
            if stop_after > 0 && self.parts() > stop_after {
                stop.store(true, Ordering::Relaxed);
            }
        })
    }
    /// The numbers of the frames in a video.
    fn numbers(&self, f: &Path) -> Vec<u32> {
        let o = self.real.ffmpeg_cmd().arg("-i").arg(f).args(["-vf", "crop=560:80:0:4,scale=14:1:flags=area,format=gray", "-fps_mode", "passthrough", "-f", "rawvideo", "-"]).output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        o.stdout.chunks_exact(14).map(|c| c.iter().enumerate().map(|(i, v)| ((*v > 127) as u32) << i).sum()).collect()
    }
    /// Every frame once, in order, over all the seams; picture and sound equally long.
    fn whole(&self, f: &Path) {
        let n = self.numbers(f);
        let want: Vec<u32> = [(1.0f64, 151.0f64), (160.0, 168.0)].iter().flat_map(|(a, b)| { let r = 30000.0 / 1001.0; ((a * r).round() as u32)..((b * r).round() as u32) }).collect();
        assert!(n.len().abs_diff(want.len()) <= 1, "{} frames, should be {}", n.len(), want.len());
        let wrong: Vec<_> = n.iter().zip(&want).enumerate().filter(|(_, (a, b))| a != b).map(|(i, (a, b))| (i, *a, *b)).take(5).collect();
        assert!(wrong.is_empty(), "place, frame there, frame that should be there: {wrong:?}");
        let i = ffmpeg::probe(&self.real, f).unwrap();
        assert!((i.duration - want.len() as f64 * 1001.0 / 30000.0).abs() < 0.1 && i.has_audio);
    }
}

#[test]
fn never_from_zero() {
    let Some(b) = Bench::new("all") else { return };
    // as it should go: 150 s in short parts, joined without a frame missing or doubled
    b.rule("");
    let f = b.go(0, "a.mp4").unwrap();
    b.whole(&f);
    let all = b.parts();
    assert_eq!((all, b.left()), (5, vec!["a.mp4".to_string()]), "150 s = 4 parts, and the 8 s after the cut");

    // the chip stops for a moment in the last part, as when the computer slept
    b.rule(r#"[ $PART = 1 ] && [ $N = 5 ] && die "Error encoding frame: -12903""#);
    b.whole(&b.go(0, "b.mp4").unwrap());
    assert_eq!(b.parts(), all + 1, "only the broken part was made again");

    // the last step fails twice (a drive that wakes up slowly): no picture is made again
    b.rule(r#"if [ $JOIN = 1 ]; then echo x >> "$D/joins"; [ $(wc -l < "$D/joins") -le 2 ] && die "Input/output error"; fi"#);
    b.whole(&b.go(0, "c.mp4").unwrap());
    assert_eq!(b.parts(), all);

    // it fails for good near the end: the reason is said, the parts are kept, and go on from there
    b.rule(r#"[ $PART = 1 ] && [ $N -ge 5 ] && die "Something is very wrong""#);
    let e = b.go(0, "d.mp4").unwrap_err().to_string();
    assert!(e.contains("Something is very wrong") && e.contains("goes on from there"), "{e}");
    assert!(b.left().iter().any(|n| n.starts_with(".joshgrade-")) && !b.left().contains(&"d.mp4".to_string()));
    b.rule("");
    b.whole(&b.go(0, "d.mp4").unwrap());
    assert_eq!(b.parts(), 1, "only the missing part");
    assert!(!b.left().iter().any(|n| n.starts_with('.')), "{:?}", b.left());

    // a full drive is not tried again and again
    b.rule(r#"[ $PART = 1 ] && [ $N -ge 3 ] && die "v1.mp4: No space left on device""#);
    let e = b.go(0, "e.mp4").unwrap_err().to_string();
    assert!(e.contains("is full") && b.parts() == 3, "{e}");
    b.rule("");
    b.whole(&b.go(0, "e.mp4").unwrap());
    assert_eq!(b.parts(), 3);

    // stopped by hand: nothing stays
    assert!(matches!(b.go(2, "f.mp4"), Err(Error::Cancelled)));
    assert!(!b.left().iter().any(|n| n.starts_with('.') || n == "f.mp4"), "{:?}", b.left());

    // the app is closed in the middle: the folder stays, a half written part is not used
    b.rule(r#"[ $PART = 1 ] && [ $N -ge 4 ] && die "gone""#);
    let _ = b.go(0, "g.mp4");
    let w = b.left().into_iter().find(|n| n.starts_with('.')).unwrap();
    std::fs::write(b.dir.join("out").join(&w).join("v0_3.mp4.half.mp4"), "half").unwrap();
    b.rule("");
    b.whole(&b.go(0, "g.mp4").unwrap());
    assert_eq!(b.parts(), 2);

    // Edit: the same, for a clip in two pieces
    b.rule(r#"[ $PART = 1 ] && [ $N = 5 ] && die "Error encoding frame: -12903""#);
    let c = EditClip { path: b.dir.join("count.mp4").to_string_lossy().into_owned(), info: None, keep: vec![edit::Segment { start: 1.0, end: 151.0 }, edit::Segment { start: 160.0, end: 168.0 }], vol: None };
    b.whole(&edit::export(&b.tools, &[c], &ExportOptions::default(), &b.dir.join("out/h.mp4"), &AtomicBool::new(false), |_| {}).unwrap());
    assert_eq!(b.parts(), 6);

    // Captions: the same
    let cues = vec![serde_json::from_value(serde_json::json!({"start": 100.0, "end": 104.0, "text": "one two", "words": []})).unwrap()];
    b.rule(r#"[ $PART = 1 ] && [ $N = 5 ] && die "Error encoding frame: -12903""#);
    let f = media_core::captions::burn_template(&b.tools, &b.dir.join("count.mp4"), &cues, &media_core::captions::TemplateStyle { template: "box".into(), scale: 1.0, position: "bottom".into() }, None, &b.dir.join("out"), &AtomicBool::new(false), &mut |_| {}).unwrap();
    assert_eq!(b.parts(), 6, "170 s = 5 parts, one of them twice");
    let n = b.numbers(&f);
    assert!((5090..5098).contains(&n.len()) && n[..5090].iter().enumerate().all(|(i, v)| i as u32 == *v), "every frame once: {} {:?}", n.len(), n.iter().enumerate().find(|(i, v)| *i as u32 != **v));

    // ---- a chip (played by x264 with other settings) that is lost for good after the third part
    if !cfg!(target_os = "macos") {
        let list = String::from_utf8_lossy(&std::process::Command::new(&b.real.ffmpeg).args(["-hide_banner", "-encoders"]).output().unwrap().stdout).contains("h264_nvenc");
        if list {
            std::env::remove_var("JOSHGRADE_NO_CHIP");
            b.rule(r#"[ $CHIP = 1 ] && [ -e "$D/lost" ] && die "No capable devices found"; [ $CHIP = 1 ] && [ $PART = 1 ] && [ $N = 4 ] && { touch "$D/lost"; die "No capable devices found"; }"#);
            let f = b.go(0, "i.mp4").unwrap();
            b.whole(&f);
            let log = std::fs::read_to_string(b.dir.join("log")).unwrap();
            assert!(log.starts_with("1 chip=1\n2 chip=1\n3 chip=1\n4 chip=1\n"), "{log}");
            assert_eq!(log.lines().filter(|l| l.ends_with("chip=0")).count(), 2, "the processor makes only what was missing: {log}");
        }
    }
}
