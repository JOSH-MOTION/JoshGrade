//! Simple video editing: keep parts of clips (trim, cut out, remove silences), join clips
//! into one video, and grade it with a LUT — all in one ffmpeg pass with progress.

use crate::deliver::{Deliver, Room};
use crate::ffmpeg::{self, MediaInfo, Tools};
use crate::Error;
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct Segment {
    pub start: f64,
    pub end: f64,
}

impl Segment {
    pub fn len(&self) -> f64 {
        (self.end - self.start).max(0.0)
    }
}

/// One clip on the edit: the file and the parts of it to keep, in order.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EditClip {
    pub path: String,
    #[serde(default)]
    pub info: Option<MediaInfo>,
    /// Parts to keep (seconds). Empty = the whole clip.
    #[serde(default)]
    pub keep: Vec<Segment>,
    /// How loud this clip is in the finished video (1 = as it is). None = 1.
    #[serde(default)]
    pub vol: Option<f64>,
}

/// Final loudness for online video.
pub const LOUDNESS: &str = "aresample=48000,loudnorm=I=-14:TP=-1.5:LRA=9,aresample=48000";

/// Voice clean-up for speech in a hall, set from this recording's own noise: rumble out, steady
/// hiss and fan noise down, the gaps between words quieter, mud down and clarity up, then gentle
/// compression so quiet words stay audible. `parts` = (start, length) of the pieces to measure.
/// (It lowers noise; it can't fully remove the echo of a big room.)
pub fn voice_chain(tools: &Tools, path: &Path, parts: &[(f64, f64)]) -> String {
    const STEP: usize = 1600;
    let mut lv: Vec<f32> = Vec::new();
    for (a, d) in parts {
        let (mut sum, mut n) = (0.0f64, 0usize);
        let _ = ffmpeg::stream_audio(tools, path, 16000, Some(*a), Some(*d), |c| {
            for v in c {
                sum += (*v as f64).powi(2);
                n += 1;
                if n == STEP {
                    lv.push((sum / STEP as f64).sqrt() as f32);
                    sum = 0.0;
                    n = 0;
                }
            }
        });
    }
    // digital silence says nothing about the room
    lv.retain(|v| *v > 1e-5);
    lv.sort_by(f32::total_cmp);
    let at = |q: f32| lv.get((lv.len() as f32 * q) as usize).copied();
    let (floor, speech) = (at(0.1).unwrap_or(0.001), at(0.9).unwrap_or(0.1));
    let nf = (20.0 * floor.max(1e-5).log10() + 6.0).clamp(-80.0, -20.0);
    let gate = (floor * 1.6).min(speech * 0.25).clamp(0.0005, 0.1);
    // the noise filter hands its sound on 25 ms late; take that back so lips and voice stay together
    format!("aresample=48000,highpass=f=85,apad=pad_dur=0.025,afftdn=nr=18:nf={nf:.1},asetpts=PTS-0.025/TB,atrim=start=0,agate=threshold={gate:.5}:ratio=2:range=0.2:attack=8:release=260:knee=6,equalizer=f=260:t=q:w=1.1:g=-3,equalizer=f=3400:t=q:w=1.0:g=2.5,acompressor=threshold=0.09:ratio=3:attack=12:release=220:makeup=2")
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ExportOptions {
    /// Clean the voice and bring the sound to a steady online level (-14 LUFS).
    pub voice: bool,
    /// .cube LUT to grade the picture with.
    pub lut: Option<String>,
    /// Output size; None = the first clip's size.
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// What to save it as. None = an H.264 video like the first clip.
    pub deliver: Option<Deliver>,
}

/// Normalise keep-lists: clamp to the clip, sort, merge overlaps, drop slivers.
pub fn clean(keep: &[Segment], duration: f64) -> Vec<Segment> {
    let mut v: Vec<Segment> = keep
        .iter()
        .map(|s| Segment { start: s.start.clamp(0.0, duration), end: s.end.clamp(0.0, duration) })
        .filter(|s| s.len() > 0.04)
        .collect();
    v.sort_by(|a, b| a.start.partial_cmp(&b.start).unwrap());
    let mut out: Vec<Segment> = Vec::new();
    for s in v {
        match out.last_mut() {
            Some(l) if s.start <= l.end + 0.02 => l.end = l.end.max(s.end),
            _ => out.push(s),
        }
    }
    if out.is_empty() && keep.is_empty() {
        out.push(Segment { start: 0.0, end: duration });
    }
    out
}

/// The computer's own video chip, best first. Being in ffmpeg's list says nothing about the
/// computer, so each is tried on a few real pictures of this size before it is used.
fn chips(hevc: bool) -> &'static [&'static str] {
    match (cfg!(target_os = "macos"), hevc) {
        (true, false) => &["h264_videotoolbox"],
        (true, true) => &["hevc_videotoolbox"],
        (false, false) => &["h264_nvenc", "h264_amf", "h264_qsv"],
        (false, true) => &["hevc_nvenc", "hevc_amf", "hevc_qsv"],
    }
}

/// Room for the picture in kbit/s. High is ~0.2 bits per pixel per frame: visually clean for
/// edited footage. H.265 needs about 6/10 of what H.264 does. The Export window works out the
/// size of the file with the same numbers (src/deliver.ts).
pub fn kbps(room: Room, hevc: bool, w: u32, h: u32, fps: f64) -> f64 {
    let bits = |b: f64, least: f64| ((w as f64 * h as f64 * fps.max(24.0) * b) / 1000.0).clamp(least, 80_000.0) * if hevc { 0.6 } else { 1.0 };
    match room {
        Room::High => bits(0.2, 4_000.0),
        Room::Medium => bits(0.1, 2_000.0),
        Room::Small => bits(0.045, 900.0),
        Room::Mbps(m) => m * 1000.0,
    }
}

fn chip_args(enc: &str, room: Room, w: u32, h: u32, fps: f64) -> Vec<String> {
    let hevc = enc.starts_with("hevc");
    let k = kbps(room, hevc, w, h, fps);
    let profile = if hevc { "main" } else { "high" };
    // a fixed quality for High, Medium and Small; a number of megabits when one was asked for
    let exact = matches!(room, Room::Mbps(_));
    let step = match room { Room::Medium => 5, Room::Small => 10, _ => 0 } + if hevc { 2 } else { 0 };
    let cap = [format!("-maxrate"), format!("{:.0}k", k * 1.5), "-bufsize".into(), format!("{:.0}k", k * 2.0)];
    let mut a: Vec<String> = match enc {
        "h264_videotoolbox" | "hevc_videotoolbox" => ["-b:v", &format!("{k:.0}k"), "-allow_sw", "1", "-profile:v", profile].map(String::from).to_vec(),
        "h264_nvenc" | "hevc_nvenc" if exact => ["-preset", "p5", "-tune", "hq", "-rc", "vbr", "-b:v", &format!("{k:.0}k"), "-spatial-aq", "1", "-profile:v", profile].map(String::from).into_iter().chain(cap).collect(),
        "h264_nvenc" | "hevc_nvenc" => ["-preset", "p5", "-tune", "hq", "-rc", "vbr", "-cq", &(19 + step).to_string(), "-b:v", "0", "-spatial-aq", "1", "-profile:v", profile].map(String::from).to_vec(),
        "h264_amf" | "hevc_amf" if exact => ["-usage", "transcoding", "-quality", "quality", "-rc", "vbr_peak", "-b:v", &format!("{k:.0}k"), "-profile:v", profile].map(String::from).into_iter().chain(cap).collect(),
        "h264_amf" | "hevc_amf" => ["-usage", "transcoding", "-quality", "quality", "-rc", "cqp", "-qp_i", &(18 + step).to_string(), "-qp_p", &(20 + step).to_string(), "-profile:v", profile].map(String::from).to_vec(),
        _ if exact => ["-preset", "medium", "-b:v", &format!("{k:.0}k"), "-profile:v", profile].map(String::from).into_iter().chain(cap).collect(),
        _ => ["-preset", "medium", "-global_quality", &(19 + step).to_string(), "-profile:v", profile].map(String::from).to_vec(),
    };
    if hevc {
        a.extend(["-tag:v".into(), "hvc1".into()]); // or Apple's players don't open it
    }
    ["-c:v".to_string(), enc.to_string()].into_iter().chain(a).collect()
}

/// The processor's own settings: quick when a chip was wanted and there is none, thorough when
/// the best picture was asked for.
fn own_args(hevc: bool, room: Room, quick: bool, w: u32, h: u32, fps: f64) -> Vec<String> {
    let k = kbps(room, hevc, w, h, fps);
    let crf = match room { Room::Medium => 23, Room::Small => 28, _ => 18 } + if hevc { 2 } else { 0 } - if !quick && room == Room::High { 1 } else { 0 };
    let mut a: Vec<String> = ["-c:v", if hevc { "libx265" } else { "libx264" }, "-preset", if quick { "veryfast" } else if hevc { "medium" } else { "slow" }].map(String::from).to_vec();
    match room {
        Room::Mbps(_) => a.extend(["-b:v".into(), format!("{k:.0}k")]),
        _ => a.extend(["-crf".into(), crf.to_string()]),
    }
    if room != Room::High {
        a.extend(["-maxrate".into(), format!("{:.0}k", k * 1.5), "-bufsize".into(), format!("{:.0}k", k * 2.0)]);
    }
    if hevc {
        a.extend(["-tag:v".into(), "hvc1".into(), "-x265-params".into(), "log-level=error".into()]);
    }
    a
}

/// Encodes half a second and reads it back: the chip must be there, take this size, and give
/// back every picture looking like the one it was given.
fn chip_works(tools: &Tools, args: &[String], (w, h): (u32, u32), fps: f64) -> bool {
    static N: AtomicU64 = AtomicU64::new(0);
    let f = std::env::temp_dir().join(format!("joshgrade-chip-{}-{}.mp4", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let mut cmd = tools.ffmpeg_cmd();
    cmd.args(["-y", "-f", "lavfi", "-i", &format!("testsrc2=s={w}x{h}:r={fps:.3},format=yuv420p"), "-frames:v", "12"]).args(args).args(["-pix_fmt", "yuv420p", "-bf", "0"]).arg(&f);
    let ok = finishes(cmd, 20).is_some_and(|_| {
        let mut cmd = tools.ffmpeg_cmd();
        cmd.args(["-i"]).arg(&f).args(["-f", "lavfi", "-i", &format!("testsrc2=s={w}x{h}:r={fps:.3},format=yuv420p"), "-frames:v", "12", "-filter_complex", "[0:v]setpts=N/TB,settb=1[a];[1:v]setpts=N/TB,settb=1[b];[a][b]psnr=stats_file=-:shortest=1", "-f", "null", "-"]);
        let v: Vec<f64> = finishes(cmd, 20).unwrap_or_default().split_whitespace().filter_map(|x| x.strip_prefix("psnr_avg:")).map(|x| x.parse().unwrap_or(99.0)).collect();
        v.len() == 12 && v.iter().all(|p| *p > 20.0)
    });
    let _ = std::fs::remove_file(&f);
    ok
}

/// What a command prints, if it ends well within `secs`. A stuck driver mustn't stop an export.
fn finishes(mut cmd: std::process::Command, secs: u64) -> Option<String> {
    let mut child = cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut out = child.stdout.take()?;
    let read = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = out.read_to_string(&mut s);
        s
    });
    let end = std::time::Instant::now() + std::time::Duration::from_secs(secs);
    loop {
        match child.try_wait() {
            Ok(Some(s)) => return s.success().then(|| read.join().unwrap_or_default()),
            Ok(None) if std::time::Instant::now() < end => std::thread::sleep(std::time::Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

static CHIP_USED: AtomicBool = AtomicBool::new(false);
static CHIP_OFF: AtomicBool = AtomicBool::new(false);

/// H.264 settings for a finished video: the computer's video chip if it has one that works, else
/// the processor.
pub fn video_codec(tools: &Tools, w: u32, h: u32, fps: f64) -> Vec<String> {
    codec(tools, false, Room::High, true, w, h, fps)
}

/// The picture's arguments for what was chosen in the Export window, with its pixel form.
pub fn picture_args(tools: &Tools, d: &Deliver, w: u32, h: u32, fps: f64) -> Vec<String> {
    if d.prores() {
        // made for cutting again: every picture whole, with more colour than MP4 keeps
        return ["-c:v", "prores_ks", "-profile:v", if d.format == "prores_hq" { "3" } else { "2" }, "-vendor", "apl0", "-pix_fmt", "yuv422p10le"].map(String::from).to_vec();
    }
    let mut a = codec(tools, d.hevc(), d.room(), d.chip, w, h, fps);
    a.extend(["-pix_fmt".into(), "yuv420p".into()]);
    a
}

fn codec(tools: &Tools, hevc: bool, room: Room, chip: bool, w: u32, h: u32, fps: f64) -> Vec<String> {
    type Known = std::sync::Mutex<Option<std::collections::HashMap<String, Option<Vec<String>>>>>;
    static KNOWN: Known = std::sync::Mutex::new(None);
    if chip && !CHIP_OFF.load(Ordering::Relaxed) && std::env::var_os("JOSHGRADE_NO_CHIP").is_none() {
        let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
        let found = known.get_or_insert_with(Default::default).entry(format!("{hevc} {room:?} {w} {h} {fps:.3}")).or_insert_with(|| {
            let mut cmd = crate::ffmpeg::command(&tools.ffmpeg);
            cmd.args(["-hide_banner", "-encoders"]);
            let list = finishes(cmd, 20).unwrap_or_default();
            let fps = if fps > 1.0 { fps } else { 25.0 };
            chips(hevc).iter().filter(|e| list.contains(&format!(" {e} "))).map(|e| chip_args(e, room, w, h, fps)).find(|a| chip_works(tools, a, (w, h), fps))
        });
        if let Some(a) = found {
            CHIP_USED.store(true, Ordering::Relaxed);
            return a.clone();
        }
    }
    own_args(hevc, room, chip, w, h, fps)
}

/// Runs an export; if it fails while the video chip was in use (a driver giving up half way, or
/// another program holding the chip), once more on the processor alone.
pub fn hardware_or_not<T>(mut f: impl FnMut() -> Result<T, Error>) -> Result<T, Error> {
    CHIP_USED.store(false, Ordering::Relaxed);
    match f() {
        Err(Error::Other(_)) if CHIP_USED.load(Ordering::Relaxed) && !CHIP_OFF.swap(true, Ordering::Relaxed) => f(),
        r => r,
    }
}

/// Escape a path for use inside an ffmpeg filter argument.
pub fn filter_path(p: &str) -> String {
    p.replace('\\', "/").replace(':', "\\:").replace('\'', "\\'")
}

/// Export the edit as one MP4. `progress(fraction)` is called as it renders.
pub fn export(
    tools: &Tools,
    clips: &[EditClip],
    opts: &ExportOptions,
    out: &Path,
    cancel: &AtomicBool,
    mut progress: impl FnMut(f32),
) -> Result<PathBuf, Error> {
    hardware_or_not(|| export_once(tools, clips, opts, out, cancel, &mut progress))
}

fn export_once(tools: &Tools, clips: &[EditClip], opts: &ExportOptions, out: &Path, cancel: &AtomicBool, progress: &mut dyn FnMut(f32)) -> Result<PathBuf, Error> {
    let mut infos = Vec::new();
    for c in clips {
        let info = match &c.info {
            Some(i) if i.duration > 0.0 => i.clone(),
            _ => ffmpeg::probe(tools, Path::new(&c.path))?,
        };
        infos.push(info);
    }
    let first = infos.iter().find(|i| i.has_video).ok_or_else(|| Error::Other("Add at least one video.".into()))?;
    let d = opts.deliver.clone().unwrap_or(Deliver { level: opts.voice.then_some(-14.0), ..Default::default() });
    let (picture, sound) = (!d.sound_only(), d.has_sound());
    let (mut w, mut h) = (opts.width.unwrap_or(first.width).max(16), opts.height.unwrap_or(first.height).max(16));
    if d.short > 0 {
        // the same shape, another size
        let k = d.short as f64 / w.min(h) as f64;
        (w, h) = ((w as f64 * k).round() as u32, (h as f64 * k).round() as u32);
    }
    let (w, h) = (w / 2 * 2, h / 2 * 2);
    let own = if first.fps() > 1.0 && first.fps_den > 0 { (first.fps(), format!("{}/{}", first.fps_num, first.fps_den)) } else { (30.0, "30".into()) };
    let (fps, fps_str) = d.speed().unwrap_or(own);

    let mut graph = String::new();
    let mut parts: Vec<(String, String)> = Vec::new(); // (video label, audio label) in order
    let mut total = 0.0;
    let mut loud: Vec<(f64, f64, f64)> = Vec::new(); // (from, length, volume) of each clip in the result
    for (i, (c, info)) in clips.iter().zip(&infos).enumerate() {
        let began = total;
        let segs = clean(&c.keep, info.duration);
        if segs.is_empty() {
            continue;
        }
        let n = segs.len();
        if info.has_video && picture {
            graph.push_str(&format!("[{i}:v:0]split={n}"));
            for k in 0..n {
                graph.push_str(&format!("[sv{i}_{k}]"));
            }
            graph.push(';');
        }
        if info.has_audio && sound {
            let clean = if opts.voice {
                // listen to a few stretches of the clip rather than all of it
                let d = info.duration;
                format!("{},", voice_chain(tools, Path::new(&c.path), &[(0.0, 25.0), (d * 0.35, 25.0), (d * 0.7, 25.0)]))
            } else {
                String::new()
            };
            graph.push_str(&format!("[{i}:a:0]{clean}asplit={n}"));
            for k in 0..n {
                graph.push_str(&format!("[sa{i}_{k}]"));
            }
            graph.push(';');
        }
        for (k, s) in segs.iter().enumerate() {
            let (v, a) = (format!("v{i}_{k}"), format!("a{i}_{k}"));
            if !picture {
            } else if info.has_video {
                let form = crate::tone::of(tools, Path::new(&c.path)).bring(&format!("{w}:{h}:force_original_aspect_ratio=decrease"), &format!("pad={w}:{h}:(ow-iw)/2:(oh-ih)/2,setsar=1,fps={fps_str},"))?;
                graph.push_str(&format!("[sv{i}_{k}]trim=start={:.4}:end={:.4},setpts=PTS-STARTPTS,{form}[{v}];", s.start, s.end));
            } else {
                graph.push_str(&format!("color=c=black:s={w}x{h}:r={fps_str}:d={:.4},format=yuv420p,{}[{v}];", s.len(), crate::tone::TAG));
            }
            if !sound {
            } else if info.has_audio {
                // tiny fades so cuts never click
                let fade = (s.len() / 4.0).min(0.012);
                graph.push_str(&format!(
                    "[sa{i}_{k}]atrim=start={:.4}:end={:.4},asetpts=PTS-STARTPTS,aresample=48000,aformat=channel_layouts=stereo,afade=t=in:d={fade:.4},afade=t=out:st={:.4}:d={fade:.4}[{a}];",
                    s.start, s.end, (s.len() - fade).max(0.0)
                ));
            } else {
                graph.push_str(&format!("anullsrc=r=48000:cl=stereo,atrim=duration={:.4}[{a}];", s.len()));
            }
            parts.push((v, a));
            total += s.len();
        }
        loud.push((began, total - began, c.vol.unwrap_or(1.0)));
    }
    if parts.is_empty() {
        return Err(Error::Other("Nothing left to export: every part was cut.".into()));
    }
    for (v, a) in &parts {
        if picture {
            graph.push_str(&format!("[{v}]"));
        }
        if sound {
            graph.push_str(&format!("[{a}]"));
        }
    }
    graph.push_str(&format!("concat=n={}:v={}:a={}{}{}", parts.len(), picture as u8, sound as u8, if picture { "[cv]" } else { "" }, if sound { "[ca]" } else { "" }));
    let vout = if let Some(l) = opts.lut.as_ref().filter(|_| picture) {
        graph.push_str(&format!(";[cv]{}[gv]", crate::tone::lut(l)));
        "[gv]"
    } else {
        "[cv]"
    };
    // a clip's own volume comes after levelling, or levelling would undo it
    let vol = crate::fx::volumes(&loud);
    let aout = if sound && (d.level.is_some() || vol.is_some()) {
        graph.push_str(&format!(";[ca]{}{}[va]", d.loudness(), vol.map(|v| format!(",{v}")).unwrap_or_default()));
        "[va]"
    } else {
        "[ca]"
    };
    // Long filter graphs go in a file (command lines have a length limit).
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let tmp = std::env::temp_dir().join(format!("joshgrade-edit-{}-{}.txt", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    std::fs::write(&tmp, &graph)?;
    if let Some(d) = out.parent() {
        std::fs::create_dir_all(d)?;
    }
    let mut cmd = tools.ffmpeg_cmd();
    cmd.arg("-y");
    for c in clips {
        cmd.arg("-i").arg(&c.path);
    }
    cmd.arg(if script_flag_new(tools) { "-/filter_complex" } else { "-filter_complex_script" }).arg(&tmp);
    if picture {
        cmd.args(["-map", vout]).args(picture_args(tools, &d, w, h, fps)).args(crate::tone::LABEL);
    }
    if sound {
        cmd.args(["-map", aout]).args(d.sound_args());
    }
    if matches!(d.ext(), "mp4" | "mov" | "m4a") {
        cmd.args(["-movflags", "+faststart"]);
    }
    cmd.arg(out);
    let r = run_with_progress(cmd, total, cancel, progress);
    let _ = std::fs::remove_file(&tmp);
    if r.is_err() {
        let _ = std::fs::remove_file(out);
    }
    r.map(|_| out.to_path_buf())
}

/// Run ffmpeg, reporting progress (0..1) from its `-progress` output; cancellable.
pub fn run_with_progress(mut cmd: std::process::Command, total: f64, cancel: &AtomicBool, progress: &mut dyn FnMut(f32)) -> Result<(), Error> {
    cmd.args(["-progress", "pipe:1", "-nostats"]);
    let mut child = cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let stderr = child.stderr.take().unwrap();
    let err_thread = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = BufReader::new(stderr).read_to_string(&mut s);
        s
    });
    let stdout = child.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Error::Cancelled);
        }
        match rx.recv_timeout(std::time::Duration::from_millis(200)) {
            Ok(line) => {
                if let Some(v) = line.strip_prefix("out_time_us=").or_else(|| line.strip_prefix("out_time_ms=")) {
                    if let Ok(us) = v.trim().parse::<f64>() {
                        progress(((us / 1e6) / total.max(0.01)).clamp(0.0, 1.0) as f32);
                    }
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    let status = child.wait()?;
    let err = err_thread.join().unwrap_or_default();
    if status.success() {
        progress(1.0);
        Ok(())
    } else {
        let last = err.lines().filter(|l| !l.trim().is_empty()).last().unwrap_or("unknown error").to_string();
        Err(Error::Other(format!("Export failed: {last}")))
    }
}

/// Find pauses: stretches quieter than `threshold_db` for at least `min_len` seconds.
pub fn find_silences(tools: &Tools, input: &Path, threshold_db: f64, min_len: f64, cancel: &AtomicBool) -> Result<Vec<Segment>, Error> {
    let mut cmd = crate::ffmpeg::command(&tools.ffmpeg);
    cmd.args(["-hide_banner", "-nostdin", "-i"]).arg(input);
    cmd.args(["-vn", "-sn", "-dn", "-af", &format!("silencedetect=noise={threshold_db}dB:d={min_len}"), "-f", "null", "-"]);
    let mut child = cmd.stdout(Stdio::null()).stderr(Stdio::piped()).spawn()?;
    let stderr = child.stderr.take().unwrap();
    let mut out = Vec::new();
    let mut start: Option<f64> = None;
    for line in BufReader::new(stderr).lines().map_while(Result::ok) {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            return Err(Error::Cancelled);
        }
        if let Some(i) = line.find("silence_start: ") {
            start = line[i + 15..].split_whitespace().next().and_then(|v| v.parse().ok());
        } else if let Some(i) = line.find("silence_end: ") {
            let end: Option<f64> = line[i + 13..].split_whitespace().next().and_then(|v| v.parse().ok());
            if let (Some(s), Some(e)) = (start.take(), end) {
                out.push(Segment { start: s.max(0.0), end: e });
            }
        }
    }
    let _ = child.wait();
    if let Some(s) = start {
        // silence running to the end of the file
        if let Ok(info) = ffmpeg::probe(tools, input) {
            out.push(Segment { start: s, end: info.duration });
        }
    }
    Ok(out)
}

/// The parts to keep once the pauses are taken out. `pad` seconds of each pause stay on
/// both sides so speech never sounds clipped and breaths feel natural.
pub fn keep_without(silences: &[Segment], duration: f64, pad: f64) -> Vec<Segment> {
    let mut keep = Vec::new();
    let mut t = 0.0;
    for s in silences {
        let (a, b) = (s.start + pad, s.end - pad);
        if b - a < 0.1 {
            continue; // too short to bother cutting once padded
        }
        if a > t {
            keep.push(Segment { start: t, end: a });
        }
        t = b;
    }
    if t < duration {
        keep.push(Segment { start: t, end: duration });
    }
    clean(&keep, duration)
}

/// Grab one frame as a small RGB image (for previews and for analysing the grade).
pub fn frame_rgb(tools: &Tools, input: &Path, t: f64, max_side: u32) -> Result<(u32, u32, Vec<u8>), Error> {
    let info = ffmpeg::probe(tools, input)?;
    let s = max_side as f64 / info.width.max(info.height).max(1) as f64;
    let (w, h) = (((info.width as f64 * s).round() as u32).max(2) / 2 * 2, ((info.height as f64 * s).round() as u32).max(2) / 2 * 2);
    let mut cmd = tools.ffmpeg_cmd();
    if t > 0.0 {
        cmd.args(["-ss", &format!("{t:.3}")]); // a photo can't be asked for a moment, not even the first
    }
    let out = cmd
        .arg("-i")
        .arg(input)
        .args(["-frames:v", "1", "-vf", &crate::tone::of(tools, input).rgb(&format!("{w}:{h}"))?, "-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
        .output()?;
    if out.stdout.len() < (w * h * 3) as usize {
        return Err(Error::Other(format!("couldn't read a frame from {}", ffmpeg::file_name(input))));
    }
    Ok((w, h, out.stdout[..(w * h * 3) as usize].to_vec()))
}

/// One frame as a JPEG, through a .cube if given: the same colour path as an export.
pub fn frame_jpeg(tools: &Tools, input: &Path, t: f64, width: u32, cube: Option<&Path>) -> Result<Vec<u8>, Error> {
    let form = crate::tone::of(tools, input).bring(&format!("{width}:-2"), "")?;
    let lut = cube.map(|c| format!(",{}", crate::tone::lut(&c.to_string_lossy()))).unwrap_or_default();
    let mut cmd = tools.ffmpeg_cmd();
    if t > 0.0 {
        cmd.args(["-ss", &format!("{t:.3}")]);
    }
    let out = cmd
        .arg("-i")
        .arg(input)
        .args(["-frames:v", "1", "-vf", &format!("{form}{lut},scale=in_color_matrix=bt709:in_range=tv:out_color_matrix=bt601:out_range=pc,format=yuvj420p"), "-c:v", "mjpeg", "-q:v", "3", "-f", "image2pipe", "-"])
        .output()?;
    if out.stdout.is_empty() {
        return Err(Error::Other(format!("couldn't read a frame from {}", ffmpeg::file_name(input))));
    }
    Ok(out.stdout)
}

/// ffmpeg 7.1+ reads option values from files with `-/option`; older ones use `-filter_complex_script`.
pub fn script_flag_new(tools: &Tools) -> bool {
    let out = crate::ffmpeg::command(&tools.ffmpeg).arg("-version").output();
    let v = out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    // "ffmpeg version 7.1.1 ..." / "ffmpeg version N-118000-g..." (git builds are new)
    let ver = v.split_whitespace().nth(2).unwrap_or("");
    if ver.starts_with('N') {
        return true;
    }
    let mut it = ver.trim_start_matches(['n', 'v']).split(['.', '-']).map(|x| x.parse::<u32>().unwrap_or(0));
    let (maj, min) = (it.next().unwrap_or(0), it.next().unwrap_or(0));
    maj > 7 || (maj == 7 && min >= 1)
}
