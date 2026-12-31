//! Auto cut: commands for the two-camera (or one-camera) automatic edit.

use crate::jobs;
use grade_core::Settings;
use media_core::edit::EditClip;
use media_core::ffmpeg::{self, Tools};
use media_core::lower::{self, Lower};
use media_core::multicam::{self, Cut, Plan, PlanOptions, Relink, Removed, RenderSpec, Scene, Watch};
use media_core::sync::SyncReport;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, State};

type Heard = Vec<(f64, Vec<f32>)>;

#[derive(Default)]
pub struct CutState {
    cancel: Arc<AtomicBool>,
    /// What was seen in each file so far (path -> looks), so changing the pace is instant.
    seen: Mutex<BTreeMap<String, Watch>>,
    /// Loudness of each section already listened to.
    heard: Mutex<BTreeMap<String, (f64, Vec<f32>)>>,
    /// Colour tables worked out for the paused picture.
    cubes: Mutex<BTreeMap<String, String>>,
}
pub type CSt<'a> = State<'a, Arc<CutState>>;

fn tools() -> Result<Tools, String> {
    Tools::locate().map_err(|e| e.to_string())
}
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

#[derive(Serialize, Clone)]
struct Step {
    step: String,
    p: f64,
}
fn say(app: &AppHandle, step: &str, p: f64) {
    let _ = app.emit("autocut-progress", Step { step: step.into(), p });
}

pub(crate) fn faces(width: u32, height: u32, rgb: &[u8]) -> Vec<[f32; 4]> {
    let data = rgb.chunks_exact(3).map(|c| [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0]).collect();
    grade_core::retouch::face_boxes(&grade_core::Photo { width, height, data, from_raw: false })
}

/// Watch one file, or remember what was seen last time (kept on disk, by size and date).
fn look(app: &AppHandle, st: &CutState, t: &Tools, path: &str, info: &ffmpeg::MediaInfo, cancel: &AtomicBool, progress: &mut dyn FnMut(f64)) -> Result<Watch, String> {
    if let Some(w) = st.seen.lock().unwrap().get(path) {
        return Ok(w.clone());
    }
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let m = std::fs::metadata(path).map_err(|e| format!("{}: {e}", ffmpeg::file_name(Path::new(path))))?;
    // the last number is the version of the watching itself
    (path, m.len(), m.modified().ok(), 1u32).hash(&mut h);
    let file = app.path().app_cache_dir().ok().map(|d| d.join("autocut").join(format!("{:016x}.json", h.finish())));
    let kept = file.as_ref().and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice::<Watch>(&b).ok());
    let w = match kept {
        Some(w) => w,
        None => {
            let w = multicam::watch(t, Path::new(path), info, 0.0, info.duration, &faces, cancel, progress).map_err(|e| e.to_string())?;
            if let Some(f) = file {
                let _ = std::fs::create_dir_all(f.parent().unwrap());
                let _ = std::fs::write(f, serde_json::to_vec(&w).unwrap_or_default());
            }
            w
        }
    };
    st.seen.lock().unwrap().insert(path.to_string(), w.clone());
    Ok(w)
}

#[derive(Serialize)]
pub struct Opened {
    scene: Option<Scene>,
    /// How many clips the timeline names, and some that weren't found.
    clips: usize,
    missing: Vec<String>,
}

/// Open a synced timeline (PluralEyes, Premiere, Resolve XML). `folder`: where the clips are,
/// if they aren't next to the XML or where it says.
#[tauri::command]
pub async fn cut_open_xml(app: AppHandle, state: CSt<'_>, path: String, folder: Option<String>) -> Result<Opened, String> {
    let st = Arc::clone(&state);
    st.cancel.store(false, Ordering::Relaxed);
    blocking(move || {
        let t = tools()?;
        let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
        let xml = String::from_utf8_lossy(&bytes);
        let mut roots: Vec<PathBuf> = folder.iter().map(PathBuf::from).collect();
        roots.extend(Path::new(&path).parent().map(Path::to_path_buf));
        let mut link = Relink::new(&roots);
        let total = xml.matches("<pathurl>").count().max(1);
        let mut n = 0usize;
        let scene = Scene::from_xml(&xml, &mut |p| {
            n += 1;
            say(&app, "Finding the clips…", n as f64 / total as f64);
            if st.cancel.load(Ordering::Relaxed) {
                return None;
            }
            ffmpeg::probe(&t, &link.find(p)?).ok()
        });
        if st.cancel.load(Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        let mut scene = match scene {
            Ok(s) => s,
            Err(e) if n > 0 => {
                // named clips, none found: the app asks for their folder
                let _ = e;
                return Ok(Opened { scene: None, clips: n, missing: vec![] });
            }
            Err(e) => return Err(e.to_string()),
        };
        scene.check_sync(&t, &st.cancel, &mut |p| say(&app, "Checking the sync by sound…", p));
        if st.cancel.load(Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        let missing = scene.missing.clone();
        Ok(Opened { scene: Some(scene), clips: n, missing })
    })
    .await
}

/// The clips just synced in the Sync tab.
#[tauri::command]
pub fn cut_open_sync(report: SyncReport) -> Result<Scene, String> {
    let s = Scene::from_report(&report);
    if s.sections.is_empty() { Err("No synced video clips.".into()) } else { Ok(s) }
}

/// Plain videos on the timeline, without syncing anything.
#[tauri::command]
pub async fn cut_open_videos(paths: Vec<String>) -> Result<Scene, String> {
    blocking(move || {
        let t = tools()?;
        let infos: Vec<_> = paths.iter().filter_map(|p| ffmpeg::probe(&t, Path::new(p)).ok()).filter(|i| i.has_video && i.duration > 0.5).collect();
        if infos.is_empty() { Err("Those files aren't videos JoshGrade can read.".into()) } else { Ok(Scene::from_videos(infos)) }
    })
    .await
}

/// How loud each stretch is (10 values a second), for drawing the sound on the timeline.
#[tauri::command]
pub async fn cut_levels(state: CSt<'_>, scene: Scene, main: usize, parts: Vec<(f64, f64)>) -> Result<Heard, String> {
    let st = Arc::clone(&state);
    blocking(move || {
        let t = tools()?;
        let never = AtomicBool::new(false);
        Ok(parts.iter().map(|p| hear(&st, &t, &scene, main, *p, &never)).collect())
    })
    .await
}

fn hear(st: &CutState, t: &Tools, scene: &Scene, main: usize, p: (f64, f64), cancel: &AtomicBool) -> (f64, Vec<f32>) {
    let key = format!("{p:?}|{main}|{:?}", scene.sources.iter().filter(|s| s.from < p.1 && p.0 < s.to).map(|s| &s.path).collect::<Vec<_>>());
    if let Some(v) = st.heard.lock().unwrap().get(&key) {
        return v.clone();
    }
    let v = multicam::listen(t, scene, main, &[p], cancel).pop().unwrap_or((p.0, vec![]));
    if !cancel.load(Ordering::Relaxed) {
        st.heard.lock().unwrap().insert(key, v.clone());
    }
    v
}

#[tauri::command]
pub fn cut_cancel(state: CSt<'_>) {
    state.cancel.store(true, Ordering::Relaxed);
}

fn chosen(scene: &Scene, o: &PlanOptions) -> Vec<usize> {
    if !o.sections.is_empty() {
        return o.sections.iter().copied().filter(|i| *i < scene.sections.len()).collect();
    }
    let synced: Vec<usize> = (0..scene.sections.len()).filter(|i| !scene.extra.get(*i).copied().unwrap_or(false)).collect();
    if synced.is_empty() { (0..scene.sections.len()).collect() } else { synced }
}

/// Watch and listen to the chosen sections, then make the cut. Anything already watched is
/// remembered, so changing the pace afterwards takes no time.
#[tauri::command]
pub async fn cut_plan(app: AppHandle, state: CSt<'_>, scene: Scene, options: PlanOptions) -> Result<Plan, String> {
    let st = Arc::clone(&state);
    st.cancel.store(false, Ordering::Relaxed);
    blocking(move || {
        let t = tools()?;
        let parts: Vec<(f64, f64)> = chosen(&scene, &options).into_iter().map(|i| scene.sections[i]).collect();
        let need: Vec<usize> = (0..scene.sources.len())
            .filter(|i| {
                let s = &scene.sources[*i];
                s.camera.is_some_and(|c| !options.off.contains(&c)) && parts.iter().any(|p| s.from < p.1 && p.0 < s.to)
            })
            .collect();
        let long: f64 = need.iter().map(|i| scene.sources[*i].info.duration).sum::<f64>().max(1.0);
        let mut done = 0.0;
        let mut watched = BTreeMap::new();
        for (k, i) in need.iter().enumerate() {
            let s = &scene.sources[*i];
            let label = format!("Watching {} ({} of {})", ffmpeg::file_name(Path::new(&s.path)), k + 1, need.len());
            say(&app, &label, done / long);
            let w = look(&app, &st, &t, &s.path, &s.info, &st.cancel, &mut |p| say(&app, &label, (done + p * s.info.duration) / long))?;
            if st.cancel.load(Ordering::Relaxed) {
                return Err("cancelled".into());
            }
            done += s.info.duration;
            watched.insert(*i, w);
        }
        let main = options.main.unwrap_or(0);
        let mut sound: Heard = Vec::new();
        for (k, p) in parts.iter().enumerate() {
            say(&app, "Listening for speech and pauses…", k as f64 / parts.len() as f64);
            let v = hear(&st, &t, &scene, main, *p, &st.cancel);
            if st.cancel.load(Ordering::Relaxed) {
                return Err("cancelled".into());
            }
            sound.push(v);
        }
        Ok(multicam::plan(&scene, &watched, &sound, &options))
    })
    .await
}

/// Notes and face positions for cuts the user changed by hand.
#[tauri::command]
pub fn cut_describe(state: CSt<'_>, scene: Scene, mut cuts: Vec<Cut>) -> Vec<Cut> {
    multicam::describe(&scene, &seen(&state, &scene), &mut cuts);
    cuts
}

/// Where the parts of a lower third go, for the live preview.
#[tauri::command]
pub fn lower_layout(lower: Lower, width: u32, height: u32) -> Vec<lower::Part> {
    lower::layout(&lower, width, height)
}

/// Colour tables, one per file; removed when done with.
struct Luts(BTreeMap<String, String>);
impl Drop for Luts {
    fn drop(&mut self) {
        for f in self.0.values() {
            let _ = std::fs::remove_file(f);
        }
    }
}

fn whole(s: &multicam::Source) -> [EditClip; 1] {
    [EditClip { path: s.path.clone(), info: Some(s.info.clone()), keep: vec![], vol: None }]
}

/// The colour table for one file. A second camera is first matched to the main one, by a face
/// both see at the same moment, and then graded exactly like it; without such a moment (or for
/// the main camera itself) the file is corrected on its own.
fn file_cube(t: &Tools, scene: &Scene, seen: &BTreeMap<usize, Watch>, main: usize, i: usize, g: &Settings) -> Result<String, String> {
    let s = &scene.sources[i];
    if g.auto && s.camera != Some(main) {
        if let Some((m, moments)) = multicam::shared_faces(scene, seen, main, i, 7) {
            let tone = |path: &str, at: f64| {
                let (width, height, rgb) = media_core::edit::frame_rgb(t, Path::new(path), at, 640).ok()?;
                let found = faces(width, height, &rgb);
                let data = rgb.chunks_exact(3).map(|c| [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0]).collect();
                grade_core::camera_match::face_tone(&grade_core::Photo { width, height, data, from_raw: false }, &found)
            };
            let pairs: Vec<_> = moments.iter().filter_map(|(a, b)| Some((tone(&scene.sources[m].path, *a)?, tone(&s.path, *b)?))).collect();
            if let Some(k) = grade_core::camera_match::gains(&pairs) {
                return Ok(grade_core::camera_match::matched_cube(&jobs::video_grade(t, &whole(&scene.sources[m]), g)?, k, 33));
            }
        }
    }
    Ok(grade_core::lut::cube_string(&jobs::video_grade(t, &whole(s), g)?, 33, "JoshGrade video"))
}

fn luts(t: &Tools, scene: &Scene, seen: &BTreeMap<usize, Watch>, spec: &mut RenderSpec, grade: &Option<Settings>, cancel: &AtomicBool, progress: &mut dyn FnMut(f64)) -> Result<Luts, String> {
    let mut made = Luts(BTreeMap::new());
    spec.luts = vec![];
    let Some(g) = grade else { return Ok(made) };
    let n = spec.cuts.len().max(1);
    for (k, c) in spec.cuts.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        progress(k as f64 / n as f64);
        let Some(i) = scene.shot(c.camera, c.start + 0.01).or_else(|| scene.shot(c.camera, (c.start + c.end) / 2.0)) else {
            spec.luts.push(None);
            continue;
        };
        let path = &scene.sources[i].path;
        if media_core::fx::is_picture(path) {
            spec.luts.push(None);
            continue;
        }
        if !made.0.contains_key(path) {
            let f = jobs::write_cube(&file_cube(t, scene, seen, spec.main, i, g)?)?;
            made.0.insert(path.clone(), f.to_string_lossy().into_owned());
        }
        spec.luts.push(made.0.get(path).cloned());
    }
    for o in spec.overs.iter_mut().filter(|o| !media_core::fx::is_picture(&o.path)) {
        if cancel.load(Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        if !made.0.contains_key(&o.path) {
            let clip = [EditClip { path: o.path.clone(), info: Some(o.info.clone()), keep: vec![], vol: None }];
            let c = grade_core::lut::cube_string(&jobs::video_grade(t, &clip, g)?, 33, "JoshGrade video");
            made.0.insert(o.path.clone(), jobs::write_cube(&c)?.to_string_lossy().into_owned());
        }
        o.lut = made.0.get(&o.path).cloned();
    }
    Ok(made)
}

fn seen(st: &CutState, scene: &Scene) -> BTreeMap<usize, Watch> {
    let all = st.seen.lock().unwrap();
    scene.sources.iter().enumerate().filter_map(|(i, s)| Some((i, all.get(&s.path)?.clone()))).collect()
}

/// The paused picture with the same colour the export will have.
#[tauri::command]
pub async fn cut_graded_frame(state: CSt<'_>, scene: Scene, main: usize, file: usize, time: f64, grade: Settings) -> Result<String, String> {
    use base64::Engine;
    let st = Arc::clone(&state);
    blocking(move || {
        let t = tools()?;
        let s = scene.sources.get(file).ok_or("no such clip")?;
        let key = format!("{}|{}|{main}|{}", s.path, media_core::tone::of(&t, Path::new(&s.path)).turned(), serde_json::to_string(&grade).unwrap_or_default());
        let had = st.cubes.lock().unwrap().get(&key).cloned();
        let cube = match had {
            Some(c) => c,
            None => {
                let c = file_cube(&t, &scene, &seen(&st, &scene), main, file, &grade)?;
                let mut m = st.cubes.lock().unwrap();
                if m.len() > 60 {
                    m.clear();
                }
                m.insert(key, c.clone());
                c
            }
        };
        let f = jobs::write_cube(&cube)?;
        let r = media_core::edit::frame_jpeg(&t, Path::new(&s.path), time, 1280, Some(&f));
        let _ = std::fs::remove_file(&f);
        Ok(format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(r.map_err(|e| e.to_string())?)))
    })
    .await
}

fn fonts(app: &AppHandle) -> Option<PathBuf> {
    app.path().resource_dir().ok().map(|d| d.join("fonts")).filter(|d| d.is_dir())
}

/// A quick small render of (part of) the cut with its real sound, colour and lower thirds.
#[tauri::command]
pub async fn cut_draft(app: AppHandle, state: CSt<'_>, scene: Scene, mut spec: RenderSpec, grade: Option<Settings>) -> Result<String, String> {
    let st = Arc::clone(&state);
    st.cancel.store(false, Ordering::Relaxed);
    blocking(move || {
        let t = tools()?;
        let dir = app.path().app_cache_dir().map_err(|e| e.to_string())?.join("autocut-draft");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        for f in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let _ = if f.path().is_dir() { std::fs::remove_dir_all(f.path()) } else { std::fs::remove_file(f.path()) };
        }
        spec.draft = true;
        let _luts = luts(&t, &scene, &seen(&st, &scene), &mut spec, &grade, &st.cancel, &mut |p| say(&app, "Working out the colour…", p * 0.2))?;
        let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
        let out = dir.join(format!("draft-{ms}.mp4"));
        multicam::render(&t, &scene, &spec, fonts(&app).as_deref(), &out, &st.cancel, &mut |p| say(&app, "Making the preview…", 0.2 + p as f64 * 0.8))
            .map(|p| p.to_string_lossy().into_owned())
            .map_err(|e| e.to_string())
    })
    .await
}

/// Only the timeline, for Premiere Pro / DaVinci Resolve.
#[tauri::command]
pub async fn cut_save_xml(scene: Scene, spec: RenderSpec, name: String, dest: String) -> Result<String, String> {
    blocking(move || {
        std::fs::write(&dest, multicam::timeline_xml(&scene, &spec, &name, &[])).map_err(|e| e.to_string())?;
        Ok(dest)
    })
    .await
}

/// A folder for Premiere Pro / DaVinci Resolve: timeline, see-through captions and names, SRT.
#[tauri::command]
pub fn job_premiere(app: AppHandle, scene: Scene, spec: RenderSpec, png: bool, out_dir: String, name: String) -> u64 {
    let f = fonts(&app);
    jobs::start(&app, "premiere", format!("For Premiere – {name}"), move |ctx| {
        let t = tools()?;
        let mut dir = Path::new(&out_dir).join(format!("{name} for Premiere"));
        let mut k = 2;
        while dir.exists() {
            dir = Path::new(&out_dir).join(format!("{name} for Premiere {k}"));
            k += 1;
        }
        multicam::premiere(&t, &scene, &spec, png, f.as_deref(), &dir, &name, &ctx.cancel, &mut |p, s| ctx.progress(p, Some(s.into())))
            .map(|v| v.iter().map(|p| p.to_string_lossy().into_owned()).collect())
            .map_err(|e| {
                // nothing half made is left behind
                let _ = std::fs::remove_dir_all(&dir);
                e.to_string()
            })
    })
}

/// The captions of one video as a see-through video of the same size, speed and length.
#[tauri::command]
pub fn job_caption_clear(app: AppHandle, path: String, captions: multicam::Captions, png: bool, dest: String) -> u64 {
    let f = fonts(&app);
    let title = format!("Captions for Premiere – {}", ffmpeg::file_name(Path::new(&path)));
    jobs::start(&app, "premiere", title, move |ctx| {
        let t = tools()?;
        let i = ffmpeg::probe(&t, Path::new(&path)).map_err(|e| e.to_string())?;
        let tpl = media_core::templates::template(&captions.template).ok_or("Unknown caption design.")?;
        let ok = i.has_video && i.fps() > 1.0;
        let (w, h) = if i.has_video { (i.width, i.height) } else { (1920, 1080) };
        let (fps, fps_s) = if ok { (i.fps(), format!("{}/{}", i.fps_num, i.fps_den)) } else { (25.0, "25/1".into()) };
        let ass = media_core::templates::to_ass(&captions.cues, tpl, &media_core::templates::RenderOpts { width: w, height: h, scale: if captions.scale > 0.0 { captions.scale } else { 1.0 }, position: captions.position.clone() });
        let out = Path::new(&dest);
        multicam::clear_video(&t, &ass, (w, h), &fps_s, (i.duration * fps).round().max(1.0) as usize, png, f.as_deref(), out, &ctx.cancel, &mut |p| ctx.progress(p, Some("Making the captions".into()))).map_err(|e| e.to_string())?;
        // the same captions as text beside it, to change in Premiere itself
        let srt = out.with_extension("srt");
        std::fs::write(&srt, media_core::captions::to_srt(&captions.cues)).map_err(|e| e.to_string())?;
        Ok(vec![dest.clone(), srt.to_string_lossy().into_owned()])
    })
}

#[derive(serde::Serialize)]
pub struct Media {
    path: String,
    kind: &'static str,
    info: Option<media_core::ffmpeg::MediaInfo>,
}

/// Clips, pictures and sound for the Project panel. Files that can't be read are left out.
#[tauri::command]
pub async fn project_media(paths: Vec<String>) -> Result<Vec<Media>, String> {
    blocking(move || {
        let t = tools()?;
        Ok(paths
            .into_iter()
            .filter_map(|p| {
                let mut i = ffmpeg::probe(&t, Path::new(&p)).ok()?;
                let photo = media_core::fx::is_picture(&p);
                if photo {
                    (i.duration, i.has_audio) = (0.0, false);
                }
                let kind = if photo { "photo" } else if i.has_video { "video" } else if i.has_audio { "sound" } else { return None };
                Some(Media { path: p, kind, info: Some(i) })
            })
            .collect())
    })
    .await
}

/// A small picture of a clip, for the timeline and the Project panel.
#[tauri::command]
pub async fn clip_thumb(path: String, time: f64) -> Result<String, String> {
    use base64::Engine;
    blocking(move || {
        let t = tools()?;
        let j = media_core::edit::frame_jpeg(&t, Path::new(&path), time, 160, None).map_err(|e| e.to_string())?;
        Ok(format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(j)))
    })
    .await
}

#[derive(Deserialize)]
pub struct Shape {
    wide: bool,
    tall: bool,
    /// Lines are shorter on a tall video, so it has its own captions.
    #[serde(default)]
    tall_captions: Option<multicam::Captions>,
}

/// A name that isn't taken yet: "Sunday", "Sunday_2", …
fn free(dir: &Path, name: &str, ext: &str) -> PathBuf {
    let clean: String = name.trim().trim_matches('.').chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { '_' } else { c }).collect();
    let clean = if clean.is_empty() { "Video".to_string() } else { clean };
    (1..).map(|k| dir.join(if k == 1 { format!("{clean}.{ext}") } else { format!("{clean}_{k}.{ext}") })).find(|p| !p.exists()).unwrap()
}

/// Export the finished cut in the background: the picture with its sound, or the sound alone.
#[tauri::command]
pub fn job_autocut(app: AppHandle, state: CSt<'_>, scene: Scene, spec: RenderSpec, grade: Option<Settings>, shape: Shape, srt: Option<Vec<media_core::captions::Cue>>, out_dir: String, name: String) -> u64 {
    let f = fonts(&app);
    let mut spec = spec;
    let watched = seen(&state, &scene);
    multicam::describe(&scene, &watched, &mut spec.cuts);
    let d = spec.deliver.clone().unwrap_or_default();
    let alone = d.sound_only();
    let title = format!("{} – {name}", if alone { "Sound" } else { "Video" });
    jobs::start_often(&app, "autocut", title, Arc::new(move |ctx: &jobs::Ctx| {
        let t = tools()?;
        let dir = Path::new(&out_dir);
        let mut spec = spec.clone();
        let grade = grade.clone().filter(|_| !alone);
        let first = if grade.is_some() { 0.05 } else { 0.0 };
        let _luts = luts(&t, &scene, &watched, &mut spec, &grade, &ctx.cancel, &mut |p| ctx.progress(p as f32 * first, Some("Matching the colour of each camera".into())))?;
        let kinds: Vec<bool> = if alone { vec![false] } else { [(shape.wide, false), (shape.tall, true)].into_iter().filter(|k| k.0).map(|k| k.1).collect() };
        let mut outs = Vec::new();
        for (i, tall) in kinds.iter().enumerate() {
            spec.tall = *tall;
            if *tall {
                spec.captions = shape.tall_captions.clone();
            }
            // only one of two needs to say that it is the tall one
            let out = free(dir, &if *tall && kinds.len() > 1 { format!("{name}_9x16") } else { name.clone() }, d.ext());
            let msg = match (alone, *tall, kinds.len()) { (true, ..) => "Making the sound", (_, true, 2) => "Making the tall video", (_, false, 2) => "Making the wide video", _ => "Making the video" };
            let n = kinds.len() as f32;
            let p = multicam::render(&t, &scene, &spec, f.as_deref(), &out, &ctx.cancel, &mut |p| ctx.progress(first + (0.999 - first) * (i as f32 + p) / n, Some(msg.into()))).map_err(|e| e.to_string())?;
            outs.push(p.to_string_lossy().into_owned());
        }
        if let Some(c) = srt.as_ref().filter(|c| !c.is_empty()) {
            let out = free(dir, &name, "srt");
            std::fs::write(&out, media_core::captions::to_srt(c)).map_err(|e| e.to_string())?;
            outs.push(out.to_string_lossy().into_owned());
        }
        Ok(outs)
    }))
}

/// The unusable parts of one clip (Edit tab: "Remove bad scenes").
#[tauri::command]
pub async fn edit_find_bad(app: AppHandle, state: CSt<'_>, path: String) -> Result<Vec<Removed>, String> {
    let st = Arc::clone(&state);
    st.cancel.store(false, Ordering::Relaxed);
    blocking(move || {
        let t = tools()?;
        let info = ffmpeg::probe(&t, Path::new(&path)).map_err(|e| e.to_string())?;
        let w = look(&app, &st, &t, &path, &info, &st.cancel, &mut |p| say(&app, "Watching the clip…", p))?;
        let d = info.duration;
        let loud = if info.has_audio {
            let s = multicam::Source { path: path.clone(), info, camera: Some(0), start: 0.0, rate: 1.0, from: 0.0, to: d };
            multicam::listen(&t, &Scene { sources: vec![s], cameras: vec!["A".into()], sections: vec![(0.0, d)], ..Default::default() }, 0, &[(0.0, d)], &st.cancel).pop().map(|x| x.1).unwrap_or_default()
        } else {
            vec![]
        };
        Ok(multicam::bad_parts(&w, &loud, d))
    })
    .await
}
