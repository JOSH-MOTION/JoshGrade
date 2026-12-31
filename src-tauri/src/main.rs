// Hide the console window on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use base64::Engine;
use grade_core::scopes::{self, Scopes};
use grade_core::report::{self, Line, Measure};
use grade_core::retouch::{self, Face, RetouchSettings};
use grade_core::output::ExportOptions;
use grade_core::{decode, encode, geometry, lut, masks, Adjust, Analysis, Grade, OutputFormat, Photo, Settings};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tauri::{Emitter, State};

mod autocut;
mod awake;
mod jobs;
mod media;
mod project;
mod trailer;
mod video;

/// Decoded preview-size photo + analysis + "before" data, so sliders re-render instantly.
struct Entry {
    photo: Photo,
    analysis: Analysis,
    before_url: String,
    before_scopes: Scopes,
    before_measure: Measure,
    /// Faces found for retouching (found once, the first time retouch is used).
    faces: Mutex<Option<Arc<Vec<Face>>>>,
    /// Full-resolution size (upright), for 100% zoom.
    full_dims: (u32, u32),
    /// The last retouched copy, so moving a grade slider doesn't redo the retouch.
    retouched: Mutex<Option<(RetouchSettings, Arc<Photo>)>>,
    /// Where the person and the sky are (found the first time an AI mask is used).
    seg: Mutex<Option<(grade_core::lens::Lens, Arc<masks::Segments>)>>,
    /// Lateral chromatic aberration found in this photo (red, blue scale), when asked for.
    ca: Mutex<Option<(f32, f32)>>,
    /// Half-size copy for quick renders while a slider is moving.
    small: std::sync::OnceLock<Photo>,
}

impl Entry {
    /// Person / sky maps, when a mask needs them.
    fn segments(&self, m: &[masks::Mask], lens: &grade_core::lens::Lens) -> Result<Option<Arc<masks::Segments>>, String> {
        if !masks::needs_ai(m) {
            return Ok(None);
        }
        // geometry changes (lens / transform) move the person and sky, so look again
        let key = if lens.geometric() { *lens } else { grade_core::lens::Lens::default() };
        let mut g = self.seg.lock().unwrap();
        if let Some((k, s)) = &*g {
            if *k == key {
                return Ok(Some(s.clone()));
            }
        }
        let src = if lens.geometric() { grade_core::lens::apply(&self.photo, &key) } else { self.photo.clone() };
        let s = Arc::new(masks::segment(&src).map_err(|e| if e == "model-missing" { "mask-model-missing".to_string() } else { e })?);
        *g = Some((key, s.clone()));
        Ok(Some(s))
    }

    fn ca(&self) -> (f32, f32) {
        *self.ca.lock().unwrap().get_or_insert_with(|| grade_core::lens::estimate_ca(&self.photo))
    }

    fn small(&self) -> &Photo {
        self.small.get_or_init(|| grade_core::output::resize_long(&self.photo, (self.photo.width.max(self.photo.height) / 2).max(400)))
    }

    /// Lens corrections on a whole photo-sized buffer (no copy when there are none).
    fn lensed<'p>(&self, p: &'p Photo, l: &grade_core::lens::Lens) -> std::borrow::Cow<'p, Photo> {
        if !l.active() {
            return std::borrow::Cow::Borrowed(p);
        }
        let ca = if l.remove_ca { self.ca() } else { (0.0, 0.0) };
        std::borrow::Cow::Owned(grade_core::lens::apply_window(p, l, ca, &grade_core::lens::Window::whole(p), p.width as usize, p.height as usize))
    }

    /// The photo to grade: the original, or the retouched copy when retouch is on.
    fn base(&self, r: &RetouchSettings) -> Result<(Option<Arc<Photo>>, Option<RetouchInfo>), String> {
        if !r.active() {
            return Ok((None, None));
        }
        if let Some((rs, p)) = &*self.retouched.lock().unwrap() {
            if rs == r {
                let n = self.faces.lock().unwrap().as_ref().map(|f| f.len()).unwrap_or(0);
                return Ok((Some(p.clone()), Some(RetouchInfo { faces: n })));
            }
        }
        let faces = {
            let mut g = self.faces.lock().unwrap();
            match &*g {
                Some(f) => f.clone(),
                None => {
                    let f = Arc::new(retouch::find_faces(&self.photo).map_err(|e| match e {
                        retouch::RetouchError::ModelMissing => "retouch-model-missing".to_string(),
                        e => e.to_string(),
                    })?);
                    *g = Some(f.clone());
                    f
                }
            }
        };
        let p = Arc::new(retouch::apply(&self.photo, &faces, r));
        *self.retouched.lock().unwrap() = Some((*r, p.clone()));
        Ok((Some(p), Some(RetouchInfo { faces: faces.len() })))
    }
}

#[derive(Serialize, Clone)]
struct RetouchInfo {
    faces: usize,
}

#[derive(Default)]
struct AppState {
    cache: Mutex<HashMap<String, Arc<Entry>>>,
    /// Paths in the cache, oldest first (the oldest is dropped when it is full).
    order: Mutex<std::collections::VecDeque<String>>,
    cancel: Mutex<bool>,
    /// Full-resolution copy of the photo being zoomed into (path + retouch settings).
    full: Mutex<Option<(String, RetouchSettings, Arc<Photo>)>>,
}

type St<'a> = State<'a, Arc<AppState>>;

#[derive(Serialize)]
struct LookInfo {
    id: String,
    name: String,
    description: String,
}

#[derive(Serialize)]
struct Collected {
    photos: Vec<String>,
    skipped: Vec<String>,
}

#[derive(Serialize)]
struct PreviewResult {
    before: Option<String>,
    after: String,
    overlay: Option<String>,
    width: u32,
    height: u32,
    /// Measured before → after report for the current settings.
    report: Vec<Line>,
    /// The automatic correction in slider units (what the sliders start at).
    auto_adjust: Adjust,
    scopes_before: Scopes,
    scopes_after: Scopes,
    /// Set when retouch is on: how many faces were retouched.
    retouch: Option<RetouchInfo>,
    /// Full-resolution size of the (turned) photo, for 100% zoom.
    full_width: u32,
    full_height: u32,
    /// A quick half-size render made while a slider moves (scopes and report not updated).
    draft: bool,
}

#[derive(Deserialize)]
struct BatchItem {
    path: String,
    settings: Settings,
}

#[derive(Deserialize)]
struct BatchRequest {
    items: Vec<BatchItem>,
    format: OutputFormat,
    write_lut: bool,
    out_dir: String,
    #[serde(default)]
    opts: ExportOptions,
}

#[derive(Serialize, Clone)]
struct Progress {
    index: usize,
    total: usize,
    file: String,
    ok: bool,
    output: Option<String>,
    error: Option<String>,
}

fn jpeg_url(photo: &Photo, quality: u8) -> Result<String, String> {
    let bytes = encode::jpeg_bytes(photo, quality).map_err(|e| e.to_string())?;
    Ok(format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

fn png_url(img: &image::RgbaImage) -> Result<String, String> {
    let mut buf = std::io::Cursor::new(Vec::new());
    img.write_to(&mut buf, image::ImageFormat::Png).map_err(|e| e.to_string())?;
    Ok(format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(buf.into_inner())))
}

/// Photos kept decoded at once: the one being edited and its neighbours.
/// Each holds about 25–70 MB (more with retouch or AI masks).
const CACHE_PHOTOS: usize = 3;

fn cached(state: &AppState, path: &str, pv: u8, profile: &str) -> Result<Arc<Entry>, String> {
    // version 1 always followed the camera's JPEG
    let profile = if pv < 2 { "camera" } else { profile };
    grade_core::process::with_process(pv, || grade_core::process::with_profile(profile, || cached_pv(state, path, pv, profile)))
}

/// One cache slot per photo and process version (old edits decode the way they always did).
fn cached_pv(state: &AppState, file: &str, pv: u8, profile: &str) -> Result<Arc<Entry>, String> {
    let key = format!("{file}\u{0}{pv}{profile}");
    let path = key.as_str();
    if let Some(v) = state.cache.lock().unwrap().get(path) {
        let mut o = state.order.lock().unwrap();
        o.retain(|p| p != path);
        o.push_back(path.to_string());
        return Ok(v.clone());
    }
    // decoded straight to screen size (RAW: shrunk before the slow colour steps)
    let (photo, full_dims) = decode::load_preview(Path::new(file), grade_core::ANALYSIS_SIZE).map_err(|e| e.to_string())?;
    let analysis = grade_core::analyze(&photo);
    let before_url = jpeg_url(&photo, 88)?;
    let before_scopes = scopes::compute(&photo);
    let before_measure = report::measure(&photo);
    let entry = Arc::new(Entry { photo, analysis, before_url, before_scopes, before_measure, faces: Mutex::new(None), retouched: Mutex::new(None), seg: Mutex::new(None), ca: Mutex::new(None), full_dims, small: Default::default() });
    let mut c = state.cache.lock().unwrap();
    let mut o = state.order.lock().unwrap();
    while c.len() >= CACHE_PHOTOS {
        match o.pop_front() {
            Some(old) => {
                c.remove(&old);
            }
            None => {
                c.clear();
                break;
            }
        }
    }
    c.insert(path.to_string(), entry.clone());
    o.push_back(path.to_string());
    Ok(entry)
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

/// Get the next photos ready in the background (like Lightroom's preview cache), so moving
/// to them is instant.
#[tauri::command]
async fn prefetch(state: St<'_>, paths: Vec<String>) -> Result<(), String> {
    let st = Arc::clone(&state);
    blocking(move || {
        for p in paths.iter().take(2) {
            let _ = cached(&st, p, grade_core::process::CURRENT, "camera");
        }
        Ok(())
    })
    .await
}

#[tauri::command]
fn list_looks() -> Vec<LookInfo> {
    grade_core::all_looks()
        .into_iter()
        .map(|l| LookInfo { id: l.id.into(), name: l.name.into(), description: l.description.into() })
        .collect()
}

/// Expand dropped/selected files and folders (incl. subfolders) into supported photo paths.
#[tauri::command]
async fn collect_photos(paths: Vec<String>) -> Result<Collected, String> {
    blocking(move || {
        let p: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
        let (photos, skipped) = grade_core::collect_inputs(&p);
        let s = |v: Vec<PathBuf>| v.into_iter().map(|p| p.to_string_lossy().into_owned()).collect();
        Ok(Collected { photos: s(photos), skipped: s(skipped) })
    })
    .await
}

#[tauri::command]
async fn thumbnail(path: String) -> Result<String, String> {
    blocking(move || {
        let t = decode::thumbnail(Path::new(&path), 240).map_err(|e| e.to_string())?;
        jpeg_url(&t, 80)
    })
    .await
}

#[tauri::command]
async fn preview(state: St<'_>, path: String, settings: Settings, with_before: bool, clipping: bool, draft: Option<bool>) -> Result<PreviewResult, String> {
    let st = Arc::clone(&state);
    blocking(move || {
        // the full-resolution zoom copy is big (hundreds of MB): let it go once another photo is shown
        {
            let mut f = st.full.lock().unwrap();
            if f.as_ref().is_some_and(|(p, _, _)| *p != format!("{path}\u{0}{}{}", settings.process, settings.profile)) {
                *f = None;
            }
        }
        let e = cached(&st, &path, settings.process, &settings.profile)?;
        let grade = grade_core::grade_with(&e.analysis, &settings).map_err(|e| e.to_string())?;
        let cr = settings.crop;
        let turned = cr.rot90 % 4 != 0 || cr.flip_h;
        // quick render while dragging: half size, no scopes. (Retouch and AI masks are made
        // for the full preview, so those always render in full.)
        let draft = draft.unwrap_or(false) && !settings.retouch.active() && !masks::active(&settings.masks);
        let (base, retouch) = if draft { (None, None) } else { e.base(&settings.retouch)? };
        let src: &Photo = if draft { e.small() } else { base.as_deref().unwrap_or(&e.photo) };
        let lensed = e.lensed(src, &settings.lens);
        let spotted = if settings.spots.is_empty() { lensed } else { std::borrow::Cow::Owned(grade_core::spots::apply_whole(&lensed, &settings.spots)) };
        let after = grade.apply(&grade_core::facelift::apply(&spotted, &e.analysis, &settings, &masks::View::whole(&spotted)));
        drop(spotted);
        let seg = if !draft && masks::active(&settings.masks) { e.segments(&settings.masks, &settings.lens)? } else { None };
        let after = if draft { after } else { masks::apply(&after, &settings.masks, seg.as_deref(), &masks::View::whole(&after)) };
        // detail at preview scale (sharpening only shows at 100% zoom, like Lightroom)
        let k = after.width.max(after.height) as f32 / e.full_dims.0.max(e.full_dims.1).max(1) as f32;
        let after = grade_core::detail::apply(&after, &settings.detail, k);
        // Quarter turns are applied here; straighten + crop are shown by the viewer.
        let after = geometry::turn(&after, cr.rot90, cr.flip_h);
        let frame = grade_core::detail::Frame::of_crop(&cr, after.width as f32, after.height as f32);
        let after = grade_core::detail::finish_frame(&after, &settings.detail, &frame, k);
        let overlay = if clipping && !draft { Some(png_url(&scopes::clipping_overlay(&after))?) } else { None };
        let (fw, fh) = if cr.rot90 % 2 == 1 { (e.full_dims.1, e.full_dims.0) } else { e.full_dims };
        // report the full preview size even for a draft, so the viewer's layout doesn't move
        let (pw, ph) = if cr.rot90 % 2 == 1 { (e.photo.height, e.photo.width) } else { (e.photo.width, e.photo.height) };
        Ok(PreviewResult {
            full_width: fw,
            full_height: fh,
            before: if !with_before { None } else if turned { Some(jpeg_url(&geometry::turn(&e.photo, cr.rot90, cr.flip_h), 88)?) } else { Some(e.before_url.clone()) },
            after: jpeg_url(&after, if draft { 80 } else { 88 })?,
            overlay,
            width: pw,
            height: ph,
            report: if draft { Vec::new() } else { report::compare(&e.before_measure, &report::measure(&after)) },
            auto_adjust: if settings.auto { grade_core::auto_sliders(&e.analysis.params) } else { Adjust::default() },
            scopes_before: e.before_scopes.clone(),
            scopes_after: if draft { e.before_scopes.clone() } else { scopes::compute(&after) },
            retouch,
            draft,
        })
    })
    .await
}

/// The photo before colour grading (lens corrections, spot removal and retouch done, turned),
/// for the graphics-chip preview: it is sent once, then each slider move only sends the grade
/// as a small 3D colour table (`grade_lut`) and the graphics chip redraws instantly.
#[tauri::command]
async fn gpu_base(state: St<'_>, path: String, settings: Settings) -> Result<String, String> {
    let st = Arc::clone(&state);
    blocking(move || {
        let e = cached(&st, &path, settings.process, &settings.profile)?;
        let (base, _) = e.base(&settings.retouch)?;
        let src: &Photo = base.as_deref().unwrap_or(&e.photo);
        let lensed = e.lensed(src, &settings.lens);
        let p = if settings.spots.is_empty() { lensed.into_owned() } else { grade_core::spots::apply_whole(&lensed, &settings.spots) };
        let p = grade_core::facelift::apply(&p, &e.analysis, &settings, &masks::View::whole(&p)).into_owned();
        let cr = settings.crop;
        let p = geometry::turn(&p, cr.rot90, cr.flip_h);
        jpeg_url(&p, 94)
    })
    .await
}

/// The colour grade for these settings as a 33×33×33 table (8-bit RGB, red fastest), base64.
#[tauri::command]
async fn grade_lut(state: St<'_>, path: String, settings: Settings) -> Result<String, String> {
    let st = Arc::clone(&state);
    blocking(move || {
        let e = cached(&st, &path, settings.process, &settings.profile)?;
        let grade = grade_core::grade_with(&e.analysis, &settings).map_err(|e| e.to_string())?;
        let lut = grade.bake(33);
        let bytes: Vec<u8> = lut.iter().flat_map(|c| c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)).collect();
        Ok(base64::engine::general_purpose::STANDARD.encode(bytes))
    })
    .await
}

/// A sharp, full-resolution piece of the photo for zooming in. `region` = x, y, w, h as
/// fractions of the (turned) photo; the result is at most `max_px` on its long side.
#[tauri::command]
async fn preview_region(state: St<'_>, path: String, settings: Settings, region: [f32; 4], max_px: u32, before: bool) -> Result<String, String> {
    let st = Arc::clone(&state);
    blocking(move || {
        let e = cached(&st, &path, settings.process, &settings.profile)?;
        let file = path.clone();
        // the zoom copy is kept per process version too
        let path = format!("{path}\u{0}{}{}", settings.process, settings.profile);
        let r = if before { RetouchSettings::default() } else { settings.retouch };
        // full-resolution (retouched) base, cached for the photo being zoomed
        let base = {
            let hit = st.full.lock().unwrap().as_ref().filter(|(p, rs, _)| *p == path && (*rs == r || !r.active() && !rs.active())).map(|x| x.2.clone());
            match hit {
                Some(b) => b,
                None => {
                    *st.full.lock().unwrap() = None; // free the old one first
                    let prof = if settings.process < 2 { "camera" } else { settings.profile.as_str() };
                    let mut full = grade_core::process::with_process(settings.process, || grade_core::process::with_profile(prof, || decode::load(Path::new(&file), None, true))).map_err(|e| e.to_string())?;
                    if r.active() {
                        let faces = retouch::find_faces(&e.photo).map_err(|e| e.to_string())?;
                        full = retouch::apply(&full, &faces, &r);
                    }
                    let b = Arc::new(full);
                    *st.full.lock().unwrap() = Some((path.clone(), r, b.clone()));
                    b
                }
            }
        };
        // region in the turned frame -> the stored (upright) frame
        let cr = settings.crop;
        let map = |x: f32, y: f32| -> (f32, f32) {
            let x = if cr.flip_h { 1.0 - x } else { x };
            match cr.rot90 % 4 {
                0 => (x, y),
                1 => (y, 1.0 - x),
                2 => (1.0 - x, 1.0 - y),
                _ => (1.0 - y, x),
            }
        };
        let [rx, ry, rw, rh] = region;
        let (a, b) = (map(rx, ry), map(rx + rw, ry + rh));
        let (x0, x1) = (a.0.min(b.0).clamp(0.0, 1.0), a.0.max(b.0).clamp(0.0, 1.0));
        let (y0, y1) = (a.1.min(b.1).clamp(0.0, 1.0), a.1.max(b.1).clamp(0.0, 1.0));
        let (bw, bh) = (base.width as f32, base.height as f32);
        let (px0, py0) = ((x0 * bw) as u32, (y0 * bh) as u32);
        let pw = (((x1 - x0) * bw).ceil() as u32).clamp(1, base.width - px0.min(base.width - 1));
        let ph = (((y1 - y0) * bh).ceil() as u32).clamp(1, base.height - py0.min(base.height - 1));
        let lens = if before { grade_core::lens::Lens::default() } else { settings.lens };
        let mut piece = if lens.active() {
            let ca = if lens.remove_ca { e.ca() } else { (0.0, 0.0) };
            let win = grade_core::lens::Window { full_w: bw, full_h: bh, x0: px0 as f32, y0: py0 as f32, step: 1.0 };
            grade_core::lens::apply_window(&base, &lens, ca, &win, pw as usize, ph as usize)
        } else {
            let mut piece = grade_core::Photo { width: pw, height: ph, data: Vec::with_capacity((pw * ph) as usize), from_raw: base.from_raw };
            for y in py0..py0 + ph {
                let row = (y * base.width + px0) as usize;
                piece.data.extend_from_slice(&base.data[row..row + pw as usize]);
            }
            piece
        };
        if !before && !settings.spots.is_empty() {
            let f = grade_core::lens::sampler(&base, &settings.lens, bw, bh);
            let win = grade_core::lens::Window { full_w: bw, full_h: bh, x0: px0 as f32, y0: py0 as f32, step: 1.0 };
            grade_core::spots::apply(&mut piece, &settings.spots, &win, &f);
        }
        if !before {
            let grade = grade_core::grade_with(&e.analysis, &settings).map_err(|e| e.to_string())?;
            let seg = if masks::active(&settings.masks) { e.segments(&settings.masks, &settings.lens)? } else { None };
            let view = masks::View { full_w: bw, full_h: bh, x0: px0 as f32, y0: py0 as f32, step: 1.0 };
            let lifted = grade_core::facelift::apply(&piece, &e.analysis, &settings, &view);
            let graded = masks::apply(&grade.apply(&lifted), &settings.masks, seg.as_deref(), &view);
            drop(lifted);
            piece = grade_core::detail::apply(&graded, &settings.detail, 1.0);
        }
        let mut piece = geometry::turn(&piece, cr.rot90, cr.flip_h);
        if !before && settings.detail.framed() {
            // vignette / grain measured on the whole crop frame, shifted to this piece
            let (tw, th) = if cr.rot90 % 2 == 1 { (base.height as f32, base.width as f32) } else { (base.width as f32, base.height as f32) };
            let mut f = grade_core::detail::Frame::of_crop(&cr, tw, th);
            let (ox, oy) = (rx.clamp(0.0, 1.0) * tw, ry.clamp(0.0, 1.0) * th);
            f.cx -= ox;
            f.cy -= oy;
            f.px -= ox;
            f.py -= oy;
            piece = grade_core::detail::finish_frame(&piece, &settings.detail, &f, 1.0);
        }
        if piece.width.max(piece.height) > max_px {
            piece = shrink(&piece, max_px);
        }
        jpeg_url(&piece, 90)
    })
    .await
}

#[derive(Serialize)]
struct LookThumb {
    id: String,
    image: String,
}

/// The current photo rendered small in every look (with your adjustments), for the look picker.
#[tauri::command]
async fn look_thumbs(state: St<'_>, path: String, settings: Settings) -> Result<Vec<LookThumb>, String> {
    let st = Arc::clone(&state);
    blocking(move || {
        let e = cached(&st, &path, settings.process, &settings.profile)?;
        let small = shrink(&e.photo, 260);
        let small = grade_core::facelift::apply(&small, &e.analysis, &settings, &masks::View::whole(&small)).into_owned();
        grade_core::all_looks()
            .into_iter()
            .map(|l| {
                let auto = if settings.auto { e.analysis.params } else { grade_core::AutoParams::identity() };
                let g = grade_core::process::with_process(settings.process, || Grade::with_adjust(&auto, &l.params, &settings.adjust, settings.strength));
                Ok(LookThumb { id: l.id.into(), image: jpeg_url(&g.apply(&small), 80)? })
            })
            .collect()
    })
    .await
}

/// Box-filter downscale (fast, good enough for thumbnails).
fn shrink(p: &Photo, max: u32) -> Photo {
    let f = ((p.width.max(p.height) as f32) / max as f32).ceil().max(1.0) as u32;
    let (w, h) = ((p.width / f).max(1), (p.height / f).max(1));
    let mut data = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0f32; 3];
            for dy in 0..f {
                for dx in 0..f {
                    let px = p.data[((y * f + dy) * p.width + x * f + dx) as usize];
                    for c in 0..3 {
                        acc[c] += px[c];
                    }
                }
            }
            let n = (f * f) as f32;
            data.push(acc.map(|v| v / n));
        }
    }
    Photo { width: w, height: h, data, from_raw: p.from_raw }
}

/// Save the photo's grade as a .cube LUT (for Photoshop's Color Lookup layer).
#[tauri::command]
async fn export_lut(state: St<'_>, path: String, settings: Settings, dest: String) -> Result<String, String> {
    let st = Arc::clone(&state);
    blocking(move || {
        let e = cached(&st, &path, settings.process, &settings.profile)?;
        let grade = grade_core::grade_with(&e.analysis, &settings).map_err(|e| e.to_string())?;
        let stem = Path::new(&path).file_stem().and_then(|s| s.to_str()).unwrap_or("photo").to_string();
        std::fs::write(&dest, lut::cube_string(&grade, 33, &format!("{stem} - {}", settings.look))).map_err(|e| e.to_string())?;
        Ok(dest)
    })
    .await
}

fn format_for(dest: &Path, fallback: OutputFormat) -> OutputFormat {
    match dest.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref() {
        Some("jpg") | Some("jpeg") => OutputFormat::Jpeg,
        Some("tif") | Some("tiff") => OutputFormat::Tiff,
        Some("png") => OutputFormat::Png,
        _ => fallback,
    }
}

/// Save one photo, full resolution, exactly where you chose.
#[tauri::command]
async fn save_photo(path: String, settings: Settings, dest: String, format: OutputFormat, write_lut: bool, opts: Option<ExportOptions>) -> Result<String, String> {
    blocking(move || {
        let dest = PathBuf::from(dest);
        let fmt = format_for(&dest, format);
        let opts = opts.unwrap_or_default();
        let r = grade_core::save_graded_with(Path::new(&path), &dest, &settings, fmt, &opts, write_lut).map_err(|e| e.to_string())?;
        Ok(r.output.to_string_lossy().into_owned())
    })
    .await
}

/// Save the graded photo as a 16-bit TIFF next to the original and open it in Photoshop.
#[tauri::command]
async fn open_in_photoshop(path: String, settings: Settings) -> Result<String, String> {
    blocking(move || {
        let input = PathBuf::from(&path);
        let dir = input.parent().map(|d| d.join("JoshGrade for Photoshop")).ok_or("bad path")?;
        let dest = grade_core::unique_output(&input, &dir, OutputFormat::Tiff);
        let r = grade_core::save_graded(&input, &dest, &settings, OutputFormat::Tiff, 95, false).map_err(|e| e.to_string())?;
        let out = r.output.to_string_lossy().into_owned();
        #[cfg(target_os = "macos")]
        {
            let by_id = std::process::Command::new("open").args(["-b", "com.adobe.Photoshop"]).arg(&out).status().map(|s| s.success()).unwrap_or(false);
            let ok = by_id
                || ["Adobe Photoshop 2026", "Adobe Photoshop 2025", "Adobe Photoshop 2024", "Adobe Photoshop"]
                    .iter()
                    .any(|app| std::process::Command::new("open").args(["-a", app]).arg(&out).status().map(|s| s.success()).unwrap_or(false));
            if !ok {
                return Err(format!("Saved {} but couldn't find Photoshop on this Mac.", r.output.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()));
            }
        }
        #[cfg(target_os = "windows")]
        {
            let _ = std::process::Command::new("cmd").args(["/C", "start", "", "photoshop.exe"]).arg(&out).status();
        }
        Ok(out)
    })
    .await
}

#[tauri::command]
fn cancel_batch(state: St<'_>) {
    *state.cancel.lock().unwrap() = true;
}

/// Save many photos (each with its own settings) into one folder, reporting "save-progress" events.
#[tauri::command]
async fn save_batch(app: tauri::AppHandle, state: St<'_>, req: BatchRequest) -> Result<usize, String> {
    *state.cancel.lock().unwrap() = false;
    let st = Arc::clone(&state);
    blocking(move || {
        let _awake = awake::Awake::hold();
        let total = req.items.len();
        let dir = PathBuf::from(&req.out_dir);
        let mut done = 0;
        for (i, item) in req.items.iter().enumerate() {
            if *st.cancel.lock().unwrap() {
                break;
            }
            let input = PathBuf::from(&item.path);
            let dest = grade_core::output::output_path(&input, &dir, &req.opts.rename, i + 1, &item.settings.look, req.format.extension());
            let ev = match grade_core::save_graded_with(&input, &dest, &item.settings, req.format, &req.opts, req.write_lut) {
                Ok(r) => {
                    done += 1;
                    Progress { index: i, total, file: item.path.clone(), ok: true, output: Some(r.output.to_string_lossy().into_owned()), error: None }
                }
                Err(e) => Progress { index: i, total, file: item.path.clone(), ok: false, output: None, error: Some(e.to_string()) },
            };
            let _ = app.emit("save-progress", ev);
        }
        Ok(done)
    })
    .await
}

/// Auto straighten: the angle that levels the strongest lines (None = no clear lines).
#[tauri::command]
async fn auto_level(state: St<'_>, path: String, settings: Settings) -> Result<Option<f32>, String> {
    let st = Arc::clone(&state);
    blocking(move || {
        let e = cached(&st, &path, settings.process, &settings.profile)?;
        let shown = e.lensed(&e.photo, &settings.lens);
        let shown = geometry::turn(&shown, settings.crop.rot90, settings.crop.flip_h);
        Ok(grade_core::lens::auto_level(&shown))
    })
    .await
}

/// Remove tool: a good place to copy from for a new spot at (x, y) with radius r (fractions
/// of the upright, corrected photo).
#[tauri::command]
async fn spot_source(state: St<'_>, path: String, settings: Settings, x: f32, y: f32, r: f32) -> Result<(f32, f32), String> {
    let st = Arc::clone(&state);
    blocking(move || {
        let e = cached(&st, &path, settings.process, &settings.profile)?;
        let shown = e.lensed(&e.photo, &settings.lens);
        let shown = grade_core::spots::apply_whole(&shown, &settings.spots);
        Ok(grade_core::spots::find_source(&shown, x, y, r))
    })
    .await
}

/// White balance eyedropper: click something that should be grey. `x`, `y` are fractions of
/// the photo as shown (after quarter turns / flip).
#[tauri::command]
async fn wb_pick(state: St<'_>, path: String, settings: Settings, x: f32, y: f32) -> Result<Option<(f32, f32)>, String> {
    let st = Arc::clone(&state);
    blocking(move || {
        let e = cached(&st, &path, settings.process, &settings.profile)?;
        let cr = settings.crop;
        let x = if cr.flip_h { 1.0 - x } else { x };
        let (ux, uy) = match cr.rot90.rem_euclid(4) {
            0 => (x, y),
            1 => (y, 1.0 - x),
            2 => (1.0 - x, 1.0 - y),
            _ => (1.0 - y, x),
        };
        Ok(grade_core::white_balance_at(&e.analysis, &settings, &e.photo, ux, uy))
    })
    .await
}

/// Match a reference photo's look: the slider values that give this photo its tonality and colour.
#[tauri::command]
async fn match_reference(state: St<'_>, path: String, settings: Settings, reference: String) -> Result<(grade_core::Adjust, f32), String> {
    let st = Arc::clone(&state);
    blocking(move || {
        let e = cached(&st, &path, settings.process, &settings.profile)?;
        let (r, _) = grade_core::decode::load_preview(std::path::Path::new(&reference), 800).map_err(|e| e.to_string())?;
        Ok(grade_core::matching::match_reference(&e.photo, &e.analysis, &settings, &r))
    })
    .await
}

/// A red see-through picture of where one mask is, the same size as the preview.
#[tauri::command]
async fn mask_overlay(state: St<'_>, path: String, settings: Settings, index: usize) -> Result<String, String> {
    let st = Arc::clone(&state);
    blocking(move || {
        let e = cached(&st, &path, settings.process, &settings.profile)?;
        let m = settings.masks.get(index).ok_or("no such mask")?;
        let seg = e.segments(std::slice::from_ref(m), &settings.lens)?;
        let shown = e.lensed(&e.photo, &settings.lens);
        let v = masks::values(&shown, m, seg.as_deref(), &masks::View::whole(&shown));
        let p = Photo { width: shown.width, height: shown.height, data: v.iter().map(|&a| [a, a, a]).collect(), from_raw: false };
        let p = geometry::turn(&p, settings.crop.rot90, settings.crop.flip_h);
        let img = image::RgbaImage::from_fn(p.width, p.height, |x, y| {
            let a = p.data[(y * p.width + x) as usize][0];
            image::Rgba([255, 45, 70, (a * 140.0) as u8])
        });
        png_url(&img)
    })
    .await
}

/// Focus mask (like Capture One): green where the photo is in sharp focus.
#[tauri::command]
async fn focus_mask(state: St<'_>, path: String, settings: Settings) -> Result<String, String> {
    let st = Arc::clone(&state);
    blocking(move || {
        let e = cached(&st, &path, settings.process, &settings.profile)?;
        let shown = e.lensed(&e.photo, &settings.lens);
        let v = grade_core::output::focus_mask(&shown);
        let p = Photo { width: shown.width, height: shown.height, data: v.iter().map(|&a| [a, a, a]).collect(), from_raw: false };
        let p = geometry::turn(&p, settings.crop.rot90, settings.crop.flip_h);
        let img = image::RgbaImage::from_fn(p.width, p.height, |x, y| {
            let a = p.data[(y * p.width + x) as usize][0];
            image::Rgba([70, 255, 90, (a * 210.0) as u8])
        });
        png_url(&img)
    })
    .await
}

fn catalog_file(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    use tauri::Manager;
    Ok(app.path().app_data_dir().map_err(|e| e.to_string())?.join("catalog.json"))
}

/// Your edits, ratings and snapshots, kept between launches (like a Lightroom catalog).
#[tauri::command]
fn catalog_load(app: tauri::AppHandle) -> Option<String> {
    std::fs::read_to_string(catalog_file(&app).ok()?).ok()
}

#[tauri::command]
fn catalog_save(app: tauri::AppHandle, json: String) -> Result<(), String> {
    let f = catalog_file(&app)?;
    if let Some(d) = f.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    // write then rename, so a crash never leaves half a catalog
    let tmp = f.with_extension("json.tmp");
    std::fs::write(&tmp, json).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &f).map_err(|e| e.to_string())
}

fn work_dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    use tauri::Manager;
    Ok(app.path().app_data_dir().map_err(|e| e.to_string())?.join("work"))
}

/// The video work in progress (timeline, captions, edits), read once when the app starts.
#[tauri::command]
fn work_load(app: tauri::AppHandle) -> HashMap<String, String> {
    if let Ok(d) = work_dir(&app) {
        project::mend(&d);
    }
    let Ok(rd) = work_dir(&app).and_then(|d| std::fs::read_dir(d).map_err(|e| e.to_string())) else { return HashMap::new() };
    rd.flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .filter_map(|p| Some((p.file_stem()?.to_string_lossy().into_owned(), std::fs::read_to_string(&p).ok()?)))
        .collect()
}

#[tauri::command]
async fn work_save(app: tauri::AppHandle, key: String, json: String) -> Result<(), String> {
    if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err("bad name".into());
    }
    let d = work_dir(&app)?;
    blocking(move || {
        std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
        // write then rename, so a crash never leaves half a file
        let tmp = d.join(format!("{key}.tmp"));
        std::fs::write(&tmp, json).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, d.join(format!("{key}.json"))).map_err(|e| e.to_string())
    })
    .await
}

/// Which of these files can't be reached now.
#[tauri::command]
async fn work_missing(paths: Vec<String>) -> Vec<String> {
    blocking(move || Ok(paths.into_iter().filter(|p| !Path::new(p).exists()).collect())).await.unwrap_or_default()
}

/// Let go of the decoded photos (the photo side isn't on screen); they are decoded again when needed.
#[tauri::command]
fn photos_rest(state: St<'_>) {
    state.cache.lock().unwrap().clear();
    state.order.lock().unwrap().clear();
    *state.full.lock().unwrap() = None;
}

#[derive(Serialize)]
struct RetouchModel {
    ready: bool,
    size_mb: u32,
}

#[tauri::command]
fn retouch_model() -> RetouchModel {
    RetouchModel { ready: retouch::model_ready(), size_mb: retouch::PARSER_MB }
}

/// Are the person / sky models here? (about 41 MB, downloaded once)
#[tauri::command]
fn mask_model() -> RetouchModel {
    RetouchModel { ready: masks::models_ready(), size_mb: 41 }
}

#[derive(Serialize, Clone)]
struct DlProgress {
    got: u64,
    total: u64,
}

fn download(app: &tauri::AppHandle, url: &str, dest: &Path, mb: u32, base: u64, all: u64) -> Result<(), String> {
    use std::io::{Read, Write};
    if dest.exists() {
        return Ok(());
    }
    let dir = dest.parent().unwrap().to_path_buf();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let resp = ureq::get(url).call().map_err(|e| format!("Couldn't download ({e}). Check your internet connection and try again."))?;
    let total: u64 = resp.header("Content-Length").and_then(|v| v.parse().ok()).unwrap_or(mb as u64 * 1_000_000);
    let part = dest.with_extension("part");
    let mut f = std::fs::File::create(&part).map_err(|e| e.to_string())?;
    let mut r = resp.into_reader();
    let mut buf = vec![0u8; 1 << 16];
    let (mut got, mut last) = (0u64, 0u64);
    loop {
        let n = r.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        f.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        got += n as u64;
        if got - last > 500_000 {
            last = got;
            let _ = app.emit("retouch-download", DlProgress { got: base + got, total: all });
        }
    }
    drop(f);
    if got < total * 9 / 10 {
        let _ = std::fs::remove_file(&part);
        return Err("The download was cut off. Try again.".into());
    }
    std::fs::rename(&part, dest).map_err(|e| e.to_string())?;
    let _ = app.emit("retouch-download", DlProgress { got: base + got, total: all });
    Ok(())
}

/// Download the face map model once (about 53 MB). Retouch works offline after that.
#[tauri::command]
async fn retouch_download(app: tauri::AppHandle) -> Result<(), String> {
    blocking(move || download(&app, retouch::PARSER_URL, &retouch::parser_path(), retouch::PARSER_MB, 0, retouch::PARSER_MB as u64 * 1_000_000)).await
}

/// Download the person + sky models once (about 41 MB). Masks work offline after that.
#[tauri::command]
async fn mask_download(app: tauri::AppHandle) -> Result<(), String> {
    blocking(move || {
        let d = retouch::model_dir();
        download(&app, masks::SUBJECT_URL, &d.join(masks::SUBJECT_FILE), 26, 0, 41_000_000)?;
        download(&app, masks::SKY_URL, &d.join(masks::SKY_FILE), 15, 26_000_000, 41_000_000)
    })
    .await
}

fn main() {
    let builder = tauri::Builder::default();
    // Windows starts the app again for every project that is double-clicked: hand it to the one running
    #[cfg(windows)]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, args, _| match args.into_iter().skip(1).find(|a| project::is_project(a)) {
        Some(p) => project::ask(app, p),
        None => {
            use tauri::Manager;
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.set_focus();
            }
        }
    }));
    builder
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            if let Ok(d) = app.path().app_data_dir() {
                let _ = std::fs::create_dir_all(&d);
                // parts of exports that were cut off and never taken up again
                std::thread::spawn(move || media_core::parts::kept_in(d.join("kept-exports.txt")));
            }
            use tauri::Manager;
            if let Ok(d) = app.path().app_data_dir() {
                retouch::set_model_dir(d.join("face-models"));
            }
            Ok(())
        })
        .manage(project::Asked(std::sync::Mutex::new(std::env::args().skip(1).find(|a| project::is_project(a)))))
        .manage(Arc::new(AppState::default()))
        .manage(Arc::new(video::VideoState::default()))
        .manage(Arc::new(jobs::Jobs::default()))
        .manage(Arc::new(trailer::TrailerState::default()))
        .manage(Arc::new(autocut::CutState::default()))
        .invoke_handler(tauri::generate_handler![
            match_reference,
            list_looks,
            collect_photos,
            thumbnail,
            preview,
            focus_mask,
            gpu_base,
            grade_lut,
            catalog_load,
            catalog_save,
            work_load,
            work_save,
            work_missing,
            media::media_sizes,
            media::media_find,
            media::media_find_stop,
            media::video_log_list,
            media::video_log_said,
            media::video_logs,
            media::disk_free,
            photos_rest,
            project::project_asked,
            project::project_home,
            project::project_read,
            project::project_write,
            project::project_aside,
            project::project_list,
            project::project_swap,
            look_thumbs,
            export_lut,
            save_photo,
            save_batch,
            cancel_batch,
            retouch_model,
            preview_region,
            open_in_photoshop,
            retouch_download,
            mask_model,
            mask_download,
            mask_overlay,
            prefetch,
            wb_pick,
            auto_level,
            spot_source,
            jobs::jobs_list,
            jobs::job_cancel,
            jobs::job_again,
            jobs::jobs_clear,
            jobs::job_sync_render,
            jobs::job_caption_video,
            jobs::job_edit_export,
            jobs::edit_find_pauses,
            jobs::edit_graded_frame,
            video::media_collect,
            video::media_cancel,
            video::sync_run,
            video::sync_render,
            video::sync_timeline,
            video::caption_models,
            video::caption_download,
            video::caption_transcribe,
            video::caption_templates,
            video::caption_cues,
            video::caption_save,
            trailer::preview_source,
            trailer::kinetic_layout,
            trailer::trailer_suggest,
            trailer::trailer_focus,
            trailer::trailer_draft,
            trailer::trailer_draft_cancel,
            trailer::job_trailer,
            autocut::cut_open_xml,
            autocut::cut_open_sync,
            autocut::cut_open_videos,
            autocut::cut_levels,
            video::cut_transcribe,
            video::sound_levels,
            autocut::cut_cancel,
            autocut::cut_plan,
            autocut::cut_describe,
            autocut::cut_draft,
            autocut::cut_graded_frame,
            autocut::cut_save_xml,
            autocut::job_premiere,
            autocut::job_caption_clear,
            autocut::project_media,
            autocut::clip_thumb,
            autocut::job_autocut,
            autocut::lower_layout,
            autocut::edit_find_bad
        ])
        .build(tauri::generate_context!())
        .expect("error while running JoshGrade")
        .run(|_app, _event| {
            // a project double-clicked in the Finder
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Opened { urls } = _event {
                if let Some(p) = urls.iter().filter_map(|u| u.to_file_path().ok()).map(|p| p.to_string_lossy().into_owned()).find(|p| project::is_project(p)) {
                    project::ask(_app, p);
                }
            }
        });
}
