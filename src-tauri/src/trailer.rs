//! Smooth playback copies, and the trailer maker's commands.

use crate::jobs;
use grade_core::Settings;
use media_core::captions::{Cue, Word};
use media_core::edit::{self, EditClip, Segment};
use media_core::ffmpeg::Tools;
use media_core::trailer::{self, Line, Pick, Spec};
use media_core::{kinetic, proxy};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, State};

#[derive(Default)]
pub struct TrailerState {
    /// One preview copy at a time: two at once make both slow.
    making: Mutex<()>,
    cancel_draft: Arc<AtomicBool>,
}

pub type TSt<'a> = State<'a, Arc<TrailerState>>;

fn tools() -> Result<Tools, String> {
    Tools::locate().map_err(|e| e.to_string())
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

fn cache(app: &AppHandle, sub: &str) -> Result<PathBuf, String> {
    Ok(app.path().app_cache_dir().map_err(|e| e.to_string())?.join(sub))
}

#[derive(Serialize)]
pub struct PreviewSource {
    /// The file the player should use.
    src: String,
    /// Why a light copy is used; None = playing the original.
    reason: Option<String>,
}

#[derive(Serialize, Clone)]
struct ProxyProgress {
    path: String,
    progress: f32,
    reason: String,
}

/// The file to play for a video: itself, or a light copy when it is too heavy to play smoothly.
/// Making the copy reports "proxy-progress"; the original can be shown meanwhile.
#[tauri::command]
pub async fn preview_source(app: AppHandle, state: TSt<'_>, path: String, force: Option<bool>) -> Result<PreviewSource, String> {
    let dir = cache(&app, "preview")?;
    let st = Arc::clone(&state);
    blocking(move || {
        let t = tools()?;
        let src = Path::new(&path);
        let info = media_core::ffmpeg::probe(&t, src).map_err(|e| e.to_string())?;
        let force = force.unwrap_or(false);
        let Some(reason) = proxy::why(&t, src, &info).or_else(|| (force && info.has_video).then(|| proxy::STRUGGLES.to_string())) else { return Ok(PreviewSource { src: path.clone(), reason: None }) };
        let emit = |progress: f32| {
            let _ = app.emit("proxy-progress", ProxyProgress { path: path.clone(), progress, reason: reason.clone() });
        };
        emit(0.0);
        let _one = st.making.lock().unwrap_or_else(|e| e.into_inner());
        proxy::clean_cache(&dir, 30);
        let mut last = 0.0f32;
        let (p, _) = proxy::ensure_proxy(&t, src, &dir, force, &AtomicBool::new(false), &mut |v| {
            if v - last > 0.005 || v >= 1.0 {
                last = v;
                emit(v);
            }
        })
        .map_err(|e| e.to_string())?;
        Ok(PreviewSource { src: p.to_string_lossy().into_owned(), reason: Some(reason.clone()) })
    })
    .await
}

/// Positions of the big cinematic words, for the live preview.
#[tauri::command]
pub fn kinetic_layout(cues: Vec<Cue>, design: String, width: u32, height: u32, scale: f32, position: String) -> Vec<kinetic::Block> {
    kinetic::layout(&cues, &design, width, height, scale, &position)
}

/// The strongest lines of a sermon for a trailer of about `seconds`.
#[tauri::command]
pub async fn trailer_suggest(path: String, words: Vec<Word>, seconds: f64) -> Result<Vec<Pick>, String> {
    blocking(move || {
        let e = trailer::energy(&tools()?, Path::new(&path)).unwrap_or_default();
        Ok(trailer::suggest(&words, &e, seconds))
    })
    .await
}

/// Where the speaker's face is, left to right (0..1), in the middle of a line.
fn face_x(t: &Tools, l: &Line) -> Option<f64> {
    let mut xs: Vec<f64> = [0.2, 0.5, 0.8]
        .iter()
        .filter_map(|k| {
            let (width, height, rgb) = edit::frame_rgb(t, Path::new(&l.path), l.start + (l.end - l.start) * k, 960).ok()?;
            let data = rgb.chunks_exact(3).map(|c| [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0]).collect();
            let faces = grade_core::retouch::face_boxes(&grade_core::Photo { width, height, data, from_raw: false });
            // the biggest face is the speaker
            faces.into_iter().max_by(|a, b| (a[2] * a[3]).total_cmp(&(b[2] * b[3]))).map(|f| (f[0] + f[2] / 2.0) as f64)
        })
        .collect();
    xs.sort_by(f64::total_cmp);
    xs.get(xs.len() / 2).copied()
}

/// Speaker position for each line (None = no face found), for the tall version.
#[tauri::command]
pub async fn trailer_focus(lines: Vec<Line>) -> Result<Vec<Option<f64>>, String> {
    blocking(move || {
        let t = tools()?;
        Ok(lines.iter().map(|l| face_x(&t, l)).collect())
    })
    .await
}

fn prepare(t: &Tools, spec: &mut Spec, grade: &Option<Settings>) -> Result<(), String> {
    if spec.tall {
        for l in spec.lines.iter_mut().filter(|l| l.focus.is_none()) {
            l.focus = face_x(t, l);
        }
    }
    if let (Some(g), None) = (grade, &spec.lut) {
        let clips: Vec<EditClip> = spec.lines.iter().map(|l| EditClip { path: l.path.clone(), info: None, keep: vec![Segment { start: l.start, end: l.end }], vol: None }).collect();
        spec.lut = Some(jobs::video_lut(t, &clips, g)?.to_string_lossy().into_owned());
    }
    Ok(())
}

fn fonts(app: &AppHandle) -> Option<PathBuf> {
    app.path().resource_dir().ok().map(|d| d.join("fonts")).filter(|d| d.is_dir())
}

#[tauri::command]
pub fn trailer_draft_cancel(state: TSt<'_>) {
    state.cancel_draft.store(true, Ordering::Relaxed);
}

/// A quick small render of the whole trailer, exactly as it will export. Returns the file.
#[tauri::command]
pub async fn trailer_draft(app: AppHandle, state: TSt<'_>, mut spec: Spec, grade: Option<Settings>) -> Result<String, String> {
    let dir = cache(&app, "drafts")?;
    state.cancel_draft.store(false, Ordering::Relaxed);
    let cancel = Arc::clone(&state.cancel_draft);
    let proxies = cache(&app, "preview")?;
    blocking(move || {
        let t = tools()?;
        let _ = std::fs::remove_dir_all(&dir);
        prepare(&t, &mut spec, &grade)?;
        spec.draft = true;
        // light copies make the quick version quicker
        for l in &mut spec.lines {
            let p = proxy::proxy_path(&t, &proxies, Path::new(&l.path));
            if p.exists() {
                l.path = p.to_string_lossy().into_owned();
            }
        }
        // a new name each time, or the player shows the old one
        let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
        let out = dir.join(format!("draft-{ms}.mp4"));
        let r = trailer::render(&t, &spec, fonts(&app).as_deref(), &out, &cancel, &mut |p| {
            let _ = app.emit("draft-progress", p);
        });
        if let Some(l) = &spec.lut {
            let _ = std::fs::remove_file(l);
        }
        r.map(|p| p.to_string_lossy().into_owned()).map_err(|e| e.to_string())
    })
    .await
}

/// Export the trailer in the background: wide, tall, or both from the same edit.
#[tauri::command]
pub fn job_trailer(app: AppHandle, spec: Spec, grade: Option<Settings>, wide: bool, tall: bool, out_dir: String, name: String) -> u64 {
    let f = fonts(&app);
    let kinds: Vec<bool> = [(wide, false), (tall, true)].into_iter().filter(|k| k.0).map(|k| k.1).collect();
    jobs::start(&app, "trailer", format!("Trailer – {name}"), move |ctx| {
        let t = tools()?;
        let mut outs = Vec::new();
        let mut spec = spec;
        for (i, is_tall) in kinds.iter().enumerate() {
            spec.tall = *is_tall;
            ctx.progress(i as f32 / kinds.len() as f32, Some("Finding the speaker and working out the colour…".into()));
            prepare(&t, &mut spec, &grade)?;
            let label = if *is_tall { "9x16" } else { "16x9" };
            let mut out = Path::new(&out_dir).join(format!("{name}_{label}.mp4"));
            let mut k = 2;
            while out.exists() {
                out = Path::new(&out_dir).join(format!("{name}_{label}_{k}.mp4"));
                k += 1;
            }
            let msg = if *is_tall { "Rendering the tall version…" } else { "Rendering the wide version…" };
            let r = trailer::render(&t, &spec, f.as_deref(), &out, &ctx.cancel, &mut |p| ctx.progress((i as f32 + p * 0.999) / kinds.len() as f32, Some(msg.into())));
            match r {
                Ok(p) => outs.push(p.to_string_lossy().into_owned()),
                Err(e) => {
                    if let Some(l) = &spec.lut {
                        let _ = std::fs::remove_file(l);
                    }
                    return Err(e.to_string());
                }
            }
        }
        if let Some(l) = &spec.lut {
            let _ = std::fs::remove_file(l);
        }
        Ok(outs)
    })
}
