//! Background jobs: exports run on their own threads so you can start several and keep
//! working (grade photos while a video exports). Each job reports progress through the
//! "job" event and can be cancelled on its own.

use grade_core::{lut, Settings};
use media_core::captions;
use media_core::deliver::Deliver;
use media_core::edit::{self, EditClip, ExportOptions, Segment};
use media_core::export::{self, RenderOptions};
use media_core::ffmpeg::{self, Tools};
use media_core::sync::Match;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager, State};

#[derive(Serialize, Clone, Debug)]
pub struct JobInfo {
    pub id: u64,
    pub kind: String,
    pub title: String,
    /// 0..1, or -1 while the length is unknown.
    pub progress: f32,
    /// "running" | "done" | "failed" | "cancelled"
    pub state: String,
    pub message: Option<String>,
    pub outputs: Vec<String>,
    pub started: u64,
    /// It failed and can be tried again with everything as it was.
    pub again: bool,
}

/// What a job does. Can be done again.
type Work = Arc<dyn Fn(&Ctx) -> Result<Vec<String>, String> + Send + Sync>;

#[derive(Default)]
pub struct Jobs {
    next: AtomicU64,
    map: Mutex<BTreeMap<u64, (JobInfo, Arc<AtomicBool>)>>,
    /// What the jobs that can be tried again did.
    work: Mutex<BTreeMap<u64, Work>>,
}

pub type JSt<'a> = State<'a, Arc<Jobs>>;

pub struct Ctx {
    id: u64,
    app: AppHandle,
    pub cancel: Arc<AtomicBool>,
    last: Mutex<Instant>,
}

impl Ctx {
    /// Report progress (throttled to ~6 updates a second).
    pub fn progress(&self, p: f32, message: Option<String>) {
        {
            let mut l = self.last.lock().unwrap();
            if l.elapsed().as_millis() < 160 && p < 1.0 {
                return;
            }
            *l = Instant::now();
        }
        let jobs = self.app.state::<Arc<Jobs>>();
        let info = {
            let mut m = jobs.map.lock().unwrap();
            let Some((j, _)) = m.get_mut(&self.id) else { return };
            j.progress = p;
            if message.is_some() {
                j.message = message;
            }
            j.clone()
        };
        let _ = self.app.emit("job", info);
        icon(&self.app);
    }
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

/// As `start`, for work that can be tried again if it fails.
pub fn start_often(app: &AppHandle, kind: &str, title: String, work: Work) -> u64 {
    let w = work.clone();
    begin(app, kind, title, Some(work), move |ctx| w(ctx))
}

/// Try a failed job again. What it had finished is used (see media_core::parts).
#[tauri::command]
pub fn job_again(app: AppHandle, id: u64) -> Option<u64> {
    let jobs = app.state::<Arc<Jobs>>();
    let work = jobs.work.lock().unwrap().remove(&id)?;
    let (old, _) = jobs.map.lock().unwrap().remove(&id)?;
    Some(start_often(&app, &old.kind, old.title, work))
}

/// Start a job on its own thread; returns its id straight away.
pub fn start(app: &AppHandle, kind: &str, title: String, work: impl FnOnce(&Ctx) -> Result<Vec<String>, String> + Send + 'static) -> u64 {
    begin(app, kind, title, None, work)
}

fn begin(app: &AppHandle, kind: &str, title: String, again: Option<Work>, work: impl FnOnce(&Ctx) -> Result<Vec<String>, String> + Send + 'static) -> u64 {
    let jobs = app.state::<Arc<Jobs>>();
    let id = jobs.next.fetch_add(1, Ordering::Relaxed) + 1;
    if let Some(w) = again {
        jobs.work.lock().unwrap().insert(id, w);
    }
    let cancel = Arc::new(AtomicBool::new(false));
    let info = JobInfo {
        id,
        kind: kind.into(),
        title,
        progress: -1.0,
        state: "running".into(),
        message: None,
        outputs: vec![],
        started: SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0),
        again: false,
    };
    jobs.map.lock().unwrap().insert(id, (info.clone(), cancel.clone()));
    let _ = app.emit("job", info);
    icon(app);
    let app = app.clone();
    std::thread::spawn(move || {
        let awake = crate::awake::Awake::hold();
        let ctx = Ctx { id, app: app.clone(), cancel: cancel.clone(), last: Mutex::new(Instant::now() - std::time::Duration::from_secs(1)) };
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&ctx))).unwrap_or_else(|_| Err("Something went wrong inside this job.".into()));
        drop(awake);
        let jobs = app.state::<Arc<Jobs>>();
        let failed = r.is_err() && !cancel.load(Ordering::Relaxed);
        if !failed {
            jobs.work.lock().unwrap().remove(&id);
        }
        let again = failed && jobs.work.lock().unwrap().contains_key(&id);
        let info = {
            let mut m = jobs.map.lock().unwrap();
            let Some((j, _)) = m.get_mut(&id) else { return };
            j.again = again;
            match r {
                Ok(outs) => {
                    j.state = "done".into();
                    j.progress = 1.0;
                    j.outputs = outs;
                    j.message = None;
                }
                Err(_) if cancel.load(Ordering::Relaxed) => {
                    j.state = "cancelled".into();
                    j.message = None;
                }
                Err(e) => {
                    j.state = "failed".into();
                    j.message = Some(e);
                }
            }
            j.clone()
        };
        let _ = app.emit("job", info);
        icon(&app);
    });
    id
}

/// How far all running jobs are together, 0..=100. None = nothing is running.
fn whole(jobs: &Jobs) -> Option<u64> {
    let m = jobs.map.lock().unwrap();
    let v: Vec<f32> = m.values().filter(|(j, _)| j.state == "running").map(|(j, _)| j.progress.max(0.0)).collect();
    (!v.is_empty()).then(|| (v.iter().sum::<f32>() / v.len() as f32 * 100.0).floor().clamp(0.0, 99.0) as u64)
}

/// The same percentage on the app's icon, in the Dock or on the taskbar.
fn icon(app: &AppHandle) {
    static SHOWN: Mutex<Option<u64>> = Mutex::new(None);
    let now = whole(&app.state::<Arc<Jobs>>());
    let mut was = SHOWN.lock().unwrap();
    if *was == now {
        return;
    }
    *was = now;
    if cfg!(any(windows, target_os = "macos")) {
        if let Some(w) = app.get_webview_window("main") {
            use tauri::window::{ProgressBarState, ProgressBarStatus};
            let _ = w.set_progress_bar(ProgressBarState { status: Some(if now.is_some() { ProgressBarStatus::Normal } else { ProgressBarStatus::None }), progress: now });
        }
    }
}

#[tauri::command]
pub fn jobs_list(jobs: JSt<'_>) -> Vec<JobInfo> {
    jobs.map.lock().unwrap().values().map(|(j, _)| j.clone()).collect()
}

#[tauri::command]
pub fn job_cancel(jobs: JSt<'_>, id: u64) {
    if let Some((_, c)) = jobs.map.lock().unwrap().get(&id) {
        c.store(true, Ordering::Relaxed);
    }
}

/// Forget finished jobs (the files stay where they are).
#[tauri::command]
pub fn jobs_clear(jobs: JSt<'_>) {
    let gone: Vec<u64> = jobs.map.lock().unwrap().iter().filter(|(_, (j, _))| j.state != "running").map(|(i, _)| *i).collect();
    jobs.work.lock().unwrap().retain(|i, _| !gone.contains(i));
    jobs.map.lock().unwrap().retain(|_, (j, _)| j.state == "running");
}

fn tools() -> Result<Tools, String> {
    Tools::locate().map_err(|e| e.to_string())
}

fn base(p: &str) -> String {
    ffmpeg::file_name(Path::new(p))
}

// ------------------------------------------------------------------ sync & captions as jobs

#[tauri::command]
pub fn job_sync_render(app: AppHandle, matches: Vec<Match>, out_dir: String, options: RenderOptions) -> u64 {
    let n = matches.len();
    let title = format!("Save {n} synced video{}", if n == 1 { "" } else { "s" });
    start(&app, "sync", title, move |ctx| {
        let t = tools()?;
        let mut outs = vec![];
        let mut errors = vec![];
        for (i, m) in matches.iter().enumerate() {
            if ctx.cancelled() {
                return Err("cancelled".into());
            }
            ctx.progress(i as f32 / n.max(1) as f32, Some(base(&m.clip)));
            let mut part = |p: f32| ctx.progress((i as f32 + p) / n.max(1) as f32, None);
            match export::render_synced(&t, m, Path::new(&out_dir), &options, &ctx.cancel, &mut part) {
                Ok(p) => outs.push(p.to_string_lossy().into_owned()),
                Err(e) => errors.push(format!("{}: {e}", base(&m.clip))),
            }
        }
        if outs.is_empty() && !errors.is_empty() {
            return Err(errors.join("\n"));
        }
        Ok(outs)
    })
}

#[derive(Deserialize)]
pub struct CaptionJob {
    path: String,
    cues: Vec<captions::Cue>,
    language: String,
    mode: String,
    style: captions::TemplateStyle,
    out_dir: String,
}

#[tauri::command]
pub fn job_caption_video(app: AppHandle, req: CaptionJob) -> u64 {
    let fonts = app.path().resource_dir().ok().map(|d| d.join("fonts")).filter(|d| d.exists());
    let title = format!("{} – {}", if req.mode == "burn" { "Burn captions" } else { "Add caption track" }, base(&req.path));
    start_often(&app, "captions", title, Arc::new(move |ctx: &Ctx| {
        let t = tools()?;
        let out = if req.mode == "burn" {
            if !t.can_burn_subtitles() {
                return Err("This copy of ffmpeg can't burn in captions. Use 'caption track' instead.".into());
            }
            captions::burn_template(&t, Path::new(&req.path), &req.cues, &req.style, fonts.as_deref(), Path::new(&req.out_dir), &ctx.cancel, &mut |p| ctx.progress(p, None))
        } else {
            captions::add_caption_track(&t, Path::new(&req.path), &req.cues, &req.language, Path::new(&req.out_dir), &ctx.cancel, &mut |p| ctx.progress(p, None))
        };
        out.map(|p| vec![p.to_string_lossy().into_owned()]).map_err(|e| e.to_string())
    }))
}

// ------------------------------------------------------------------ video editing

/// Analyse a video for grading from frames spread through it (one grade for the whole edit,
/// so the look stays consistent from shot to shot).
fn video_photo(t: &Tools, clips: &[EditClip]) -> Result<grade_core::Photo, String> {
    let mut data = Vec::new();
    let mut width = 0;
    let mut height = 0;
    let n_per = (8 / clips.len().max(1)).clamp(1, 5);
    for c in clips {
        let info = match &c.info {
            Some(i) if i.duration > 0.0 => i.clone(),
            _ => ffmpeg::probe(t, Path::new(&c.path)).map_err(|e| e.to_string())?,
        };
        if !info.has_video {
            continue;
        }
        let segs = edit::clean(&c.keep, info.duration);
        let total: f64 = segs.iter().map(|s| s.len()).sum();
        for k in 0..n_per {
            // evenly through the kept parts
            let mut want = total * (k as f64 + 0.5) / n_per as f64;
            let mut at = 0.0;
            for s in &segs {
                if want <= s.len() {
                    at = s.start + want;
                    break;
                }
                want -= s.len();
            }
            let (w, h, rgb) = edit::frame_rgb(t, Path::new(&c.path), at, 400).map_err(|e| e.to_string())?;
            // stack frames vertically, padding to the widest
            if width == 0 {
                width = w;
            }
            for y in 0..h {
                for x in 0..width {
                    let px = if x < w { let i = ((y * w + x) * 3) as usize; [rgb[i] as f32 / 255.0, rgb[i + 1] as f32 / 255.0, rgb[i + 2] as f32 / 255.0] } else { [0.5; 3] };
                    data.push(px);
                }
            }
            height += h;
        }
    }
    if data.is_empty() {
        return Err("No video to grade.".into());
    }
    Ok(grade_core::Photo { width, height, data, from_raw: false })
}

pub fn video_grade(t: &Tools, clips: &[EditClip], settings: &Settings) -> Result<grade_core::Grade, String> {
    Ok(grade_core::grade_for(&video_photo(t, clips)?, settings).map_err(|e| e.to_string())?.1)
}

pub fn video_lut(t: &Tools, clips: &[EditClip], settings: &Settings) -> Result<PathBuf, String> {
    let grade = video_grade(t, clips, settings)?;
    write_cube(&lut::cube_string(&grade, 33, "JoshGrade video"))
}

pub fn write_cube(text: &str) -> Result<PathBuf, String> {
    static N: AtomicU64 = AtomicU64::new(0);
    let p = std::env::temp_dir().join(format!("joshgrade-video-{}-{}.cube", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    std::fs::write(&p, text).map_err(|e| e.to_string())?;
    Ok(p)
}

#[tauri::command]
pub fn job_edit_export(app: AppHandle, clips: Vec<EditClip>, grade: Option<Settings>, dest: String, voice: Option<bool>, deliver: Option<Deliver>) -> u64 {
    let title = format!("Export {}", base(&dest));
    start_often(&app, "edit", title, Arc::new(move |ctx: &Ctx| {
        let t = tools()?;
        let picture = deliver.as_ref().is_none_or(|d| !d.sound_only());
        let mut opts = ExportOptions { voice: voice.unwrap_or(false), deliver: deliver.clone(), ..Default::default() };
        let lut = match grade.as_ref().filter(|_| picture) {
            Some(s) => {
                ctx.progress(0.0, Some("Working out the grade".into()));
                Some(video_lut(&t, &clips, s)?)
            }
            None => None,
        };
        opts.lut = lut.as_ref().map(|p| p.to_string_lossy().into_owned());
        let say = if picture { "Making the video" } else { "Making the sound" };
        ctx.progress(0.01, Some(say.into()));
        let r = edit::export(&t, &clips, &opts, Path::new(&dest), &ctx.cancel, |p| ctx.progress(0.01 + p * 0.989, Some(say.into())));
        if let Some(l) = lut {
            let _ = std::fs::remove_file(l);
        }
        r.map(|p| vec![p.to_string_lossy().into_owned()]).map_err(|e| e.to_string())
    }))
}

#[derive(Serialize)]
pub struct Pauses {
    silences: Vec<Segment>,
    keep: Vec<Segment>,
}

/// Find the pauses in a clip and the parts to keep without them.
#[tauri::command]
pub async fn edit_find_pauses(path: String, threshold_db: f64, min_len: f64, pad: f64) -> Result<Pauses, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let t = tools()?;
        let info = ffmpeg::probe(&t, Path::new(&path)).map_err(|e| e.to_string())?;
        let silences = edit::find_silences(&t, Path::new(&path), threshold_db, min_len, &AtomicBool::new(false)).map_err(|e| e.to_string())?;
        let keep = edit::keep_without(&silences, info.duration, pad);
        Ok(Pauses { silences, keep })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// One frame of a video, graded with `settings` (for the grade preview), as a JPEG data URL.
/// The grade is worked out from frames across the whole clip, like the export.
#[tauri::command]
pub async fn edit_graded_frame(path: String, time: f64, settings: Option<Settings>) -> Result<String, String> {
    use base64::Engine;
    tauri::async_runtime::spawn_blocking(move || {
        let t = tools()?;
        let (w, h, rgb) = edit::frame_rgb(&t, Path::new(&path), time, 960).map_err(|e| e.to_string())?;
        let mut photo = grade_core::Photo { width: w, height: h, data: rgb.chunks_exact(3).map(|c| [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0]).collect(), from_raw: false };
        if let Some(s) = settings {
            let clip = EditClip { path: path.clone(), info: None, keep: vec![], vol: None };
            let key = format!("{path}|{}", media_core::tone::of(&t, Path::new(&path)).turned());
            let analysis = {
                static CACHE: Mutex<Option<(String, grade_core::Analysis)>> = Mutex::new(None);
                let mut c = CACHE.lock().unwrap();
                match &*c {
                    Some((k, a)) if *k == key => a.clone(),
                    _ => {
                        let a = grade_core::analyze(&video_photo(&t, &[clip])?);
                        *c = Some((key, a.clone()));
                        a
                    }
                }
            };
            let g = grade_core::grade_with(&analysis, &s).map_err(|e| e.to_string())?;
            photo = g.apply(&photo);
        }
        let bytes = grade_core::encode::jpeg_bytes(&photo, 85).map_err(|e| e.to_string())?;
        Ok(format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An SDR colour as the HLG signal of the same scene (white of paper at 203 nits).
    fn to_hlg(c: [f32; 3]) -> [f32; 3] {
        let l = c.map(|v| v.powf(2.4) * 203.0 / 1000.0);
        let w = [0.6274 * l[0] + 0.3293 * l[1] + 0.0433 * l[2], 0.0691 * l[0] + 0.9195 * l[1] + 0.0114 * l[2], 0.0164 * l[0] + 0.0880 * l[1] + 0.8956 * l[2]];
        let y = (0.2627 * w[0] + 0.6780 * w[1] + 0.0593 * w[2]).max(1e-6);
        w.map(|v| {
            let e = (v * y.powf(-1.0 / 6.0)).max(0.0);
            if e <= 1.0 / 12.0 { (3.0 * e).sqrt() } else { 0.178_832_77 * (12.0 * e - 0.284_668_92).ln() + 0.559_910_7 }
        })
    }

    /// The same scene filmed in SDR and in HDR must look the same after an automatic grade, in the
    /// paused preview and in the export.
    #[test]
    fn hdr_is_graded_like_sdr() {
        let Ok(t) = Tools::locate() else { return };
        let dir = std::env::temp_dir().join(format!("jg-hdr-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (w, h) = (320usize, 180usize);
        // a dull scene: a dark room, a face, green leaves, a pale shirt, a lamp
        let scene = |x: usize, y: usize| -> [f32; 3] {
            let s = 0.75 + 0.25 * (y as f32 / h as f32);
            let c = match (x * 5 / w, y * 2 / h) {
                (0, 0) => [0.20, 0.17, 0.15], (1, 0) => [0.55, 0.40, 0.32], (2, 0) => [0.30, 0.42, 0.22], (3, 0) => [0.62, 0.64, 0.70], (4, 0) => [0.72, 0.68, 0.55],
                (0, 1) => [0.10, 0.09, 0.09], (1, 1) => [0.36, 0.25, 0.20], (2, 1) => [0.45, 0.45, 0.45], (3, 1) => [0.25, 0.28, 0.42], _ => [0.52, 0.30, 0.28],
            };
            c.map(|v: f32| v * s)
        };
        let make = |name: &str, hlg: bool| {
            let mut raw = Vec::new();
            for y in 0..h {
                for x in 0..w {
                    let c = scene(x, y);
                    for v in if hlg { to_hlg(c) } else { c } {
                        raw.extend(((v.clamp(0.0, 1.0) * 65535.0) as u16).to_le_bytes());
                    }
                }
            }
            let (r, p) = (dir.join("raw"), dir.join(name));
            std::fs::write(&r, raw).unwrap();
            let (m, tr, pr) = if hlg { ("bt2020nc", "arib-std-b67", "bt2020") } else { ("bt709", "bt709", "bt709") };
            let ok = t.ffmpeg_cmd().args(["-y", "-f", "rawvideo", "-pix_fmt", "rgb48le", "-s", "320x180", "-r", "25", "-stream_loop", "24", "-i"]).arg(&r)
                .args(["-vf", &format!("scale=out_color_matrix={}:out_range=tv,format=yuv420p10le,setparams=range=tv:colorspace={m}:color_trc={tr}:color_primaries={pr}", if hlg { "bt2020" } else { "bt709" })])
                .args(["-c:v", "ffv1", "-colorspace", m, "-color_trc", tr, "-color_primaries", pr, "-color_range", "tv"]).arg(&p).status().unwrap();
            assert!(ok.success());
            p.to_string_lossy().into_owned()
        };
        let mean = |f: &Path| -> Vec<[f32; 3]> {
            let (w, _, d) = edit::frame_rgb(&t, f, if f.extension().is_some_and(|e| e == "jpg") { 0.0 } else { 0.4 }, 320).unwrap();
            (0..10).map(|i| {
                let (cx, cy) = ((i % 5) * 64 + 32, (i / 5) * 90 + 45);
                let mut s = [0f32; 3];
                for y in cy - 8..cy + 8 { for x in cx - 8..cx + 8 { for c in 0..3 { s[c] += d[(y * w as usize + x) * 3 + c] as f32 / 256.0; } } }
                s
            }).collect()
        };
        let far = |a: &[[f32; 3]], b: &[[f32; 3]]| a.iter().flatten().zip(b.iter().flatten()).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max);
        let settings = Settings { auto: true, ..Default::default() };
        let (mut plain, mut graded, mut seen) = (Vec::new(), Vec::new(), Vec::new());
        for (name, hlg) in [("sdr.mkv", false), ("hdr.mkv", true)] {
            let p = make(name, hlg);
            let clips = [EditClip { path: p.clone(), info: None, keep: vec![], vol: None }];
            let cube = video_lut(&t, &clips, &settings).unwrap();
            for lut in [None, Some(cube.to_string_lossy().into_owned())] {
                let out = dir.join("out.mp4");
                edit::export(&t, &clips, &ExportOptions { lut: lut.clone(), ..Default::default() }, &out, &AtomicBool::new(false), |_| {}).unwrap();
                if lut.is_some() { graded.push(mean(&out)) } else { plain.push(mean(&out)) }
            }
            // what the screen shows: the paused, graded picture of each tab, and the light copy
            let small = |j: Vec<u8>| { let f = dir.join("seen.jpg"); std::fs::write(&f, j).unwrap(); mean(&f) };
            let (fw, fh, rgb) = edit::frame_rgb(&t, Path::new(&p), 0.4, 320).unwrap();
            let photo = grade_core::Photo { width: fw, height: fh, data: rgb.chunks_exact(3).map(|c| [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0]).collect(), from_raw: false };
            let paused = small(grade_core::encode::jpeg_bytes(&video_grade(&t, &clips, &settings).unwrap().apply(&photo), 95).unwrap());
            let timeline = small(edit::frame_jpeg(&t, Path::new(&p), 0.4, 320, Some(&cube)).unwrap());
            let (light, _) = media_core::proxy::ensure_proxy(&t, Path::new(&p), &dir, true, &AtomicBool::new(false), &mut |_| {}).unwrap();
            seen.push([far(&paused, graded.last().unwrap()), far(&timeline, graded.last().unwrap()), far(&mean(&light), plain.last().unwrap())]);
            let _ = std::fs::remove_file(cube);
        }
        std::fs::remove_dir_all(&dir).unwrap();
        println!("plain {:.1} graded {:.1}", far(&plain[0], &plain[1]), far(&graded[0], &graded[1]));
        println!("screen against export: paused in Edit, paused on the Timeline, light copy: {seen:.1?}");
        assert!(far(&plain[0], &plain[1]) < 4.0 && far(&graded[0], &graded[1]) < 5.0);
        assert!(seen.iter().flatten().all(|d| *d < 6.0));
    }
}
