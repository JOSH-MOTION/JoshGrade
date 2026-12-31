//! Auto cut: turns synced cameras into one edited video.
//!
//! 1. [`Scene`] — every clip on one shared clock, from JoshGrade's own sync or from an XML
//!    timeline (PluralEyes, Premiere, Resolve).
//! 2. [`analyze`] — watches each camera: black or covered lens, lost focus, whips and bumps,
//!    where the face is and how close the shot is; and listens for speech and pauses.
//! 3. [`plan`] — chooses the camera for every moment: never a bad one when there is a good one,
//!    mostly the main camera, changing at natural pauses, holding shots long enough to watch.
//! 4. [`render`] / [`cut_xml`] — the finished video, or a cut timeline to finish in an editor.
//!
//! Nothing is thrown away: removed parts are listed with the reason and can be put back.

use crate::tone;
use crate::fx::{self, Op};
use crate::deliver::Deliver;
use crate::edit::{filter_path, run_with_progress, voice_chain};
use crate::parts::{self, Encoder, Work};
use crate::ffmpeg::{self, MediaInfo, Tools};
use crate::lower::{self, Lower};
use crate::sync::SyncReport;
use crate::Error;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};

/// Seconds per decision step.
pub const SLOT: f64 = 0.5;

/// One file on the shared clock.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Source {
    pub path: String,
    pub info: MediaInfo,
    /// Camera number, or None for a sound recorder.
    pub camera: Option<usize>,
    /// Shared-clock time of the file's first moment, and file seconds per shared second (drift).
    pub start: f64,
    #[serde(default = "one")]
    pub rate: f64,
    /// The part of the shared clock this file may be used for.
    pub from: f64,
    pub to: f64,
}
fn one() -> f64 {
    1.0
}

impl Source {
    /// File time at shared time `t`.
    pub fn at(&self, t: f64) -> f64 {
        ((t - self.start) * self.rate).max(0.0)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Scene {
    pub sources: Vec<Source>,
    /// Camera names.
    pub cameras: Vec<String>,
    /// Stretches filmed together (see `parts`).
    pub sections: Vec<(f64, f64)>,
    /// Same order as `sections`: true = a clip that isn't synced with the other camera (extra
    /// footage; PluralEyes parks these one after another), kept apart from the synced ones.
    #[serde(default)]
    pub extra: Vec<bool>,
    /// Files the timeline mentions that aren't there.
    #[serde(default)]
    pub missing: Vec<String>,
}

/// Which camera a file came from: Canon-style names carry the camera's own four letters
/// (AT8A9275); otherwise the folder and the start of the name tell cameras apart.
fn camera_key(path: &str, info: &MediaInfo) -> String {
    let p = Path::new(path);
    let stem = p.file_stem().map(|s| s.to_string_lossy().to_uppercase()).unwrap_or_default();
    let prefix = stem.trim_end_matches(|c: char| c.is_ascii_digit());
    let generic = ["IMG_", "MVI_", "DSC_", "DJI_", "DSC0", "CLIP", "VIDEO", "GOPR", "TRIM"];
    if prefix.len() == 4 && !generic.contains(&prefix) && prefix.chars().all(|c| c.is_ascii_alphanumeric()) {
        return prefix.to_string();
    }
    let dir = p.parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
    format!("{dir}|{prefix}|{}x{}", info.width, info.height)
}

/// Stretches filmed together: clips that overlap, or one recording the camera split into files.
/// Sync programs put unrelated takes right next to each other, so touching isn't enough.
fn parts<'a>(sources: impl Iterator<Item = &'a Source>) -> Vec<(f64, f64)> {
    let mut v: Vec<(f64, f64, bool)> = Vec::new();
    for s in sources.filter(|s| s.camera.is_some()) {
        let split = s.info.duration > 1700.0;
        match v.last_mut() {
            Some(l) if s.from < l.1 - 0.045 || l.2 && s.from <= l.1 + 1.0 => {
                if s.to > l.1 {
                    (l.1, l.2) = (s.to, split);
                }
            }
            _ => v.push((s.from, s.to, split)),
        }
    }
    v.into_iter().filter(|s| s.1 - s.0 >= 1.0).map(|s| (s.0, s.1)).collect()
}

impl Scene {
    fn finish(mut self, keys: Vec<Option<String>>) -> Scene {
        // cameras in order of how long they rolled: the main one usually never stops
        let mut length: BTreeMap<&String, f64> = BTreeMap::new();
        for (s, k) in self.sources.iter().zip(&keys) {
            if let Some(k) = k {
                *length.entry(k).or_default() += s.to - s.from;
            }
        }
        let mut order: Vec<&String> = length.keys().copied().collect();
        order.sort_by(|a, b| length[b].total_cmp(&length[a]));
        for (s, k) in self.sources.iter_mut().zip(&keys) {
            s.camera = k.as_ref().and_then(|k| order.iter().position(|o| *o == k));
        }
        // the folder a camera's clips are in says more than its file names
        let mut names = Vec::new();
        for c in 0..order.len() {
            let first = self.sources.iter().find(|s| s.camera == Some(c)).map(|s| s.path.clone()).unwrap_or_default();
            let dir = Path::new(&first).parent().and_then(|d| d.file_name()).map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
            let shared = self.sources.iter().any(|s| s.camera.is_some_and(|x| x != c) && Path::new(&s.path).parent() == Path::new(&first).parent());
            let n = if dir.is_empty() || shared { format!("Camera {}", (b'A' + (c % 26) as u8) as char) } else { dir };
            names.push(if names.contains(&n) { format!("{n} ({})", c + 1) } else { n });
        }
        self.cameras = names;
        self.sources.sort_by(|a, b| a.from.total_cmp(&b.from));
        self.sections = parts(self.sources.iter());
        self.extra = vec![false; self.sections.len()];
        self
    }

    /// Clips that sit against their neighbours with no gap at all. A camera can't stop and start
    /// again that fast, so either it split one long recording, or the sync program found no match
    /// and simply parked them there.
    pub fn suspects(&self) -> Vec<usize> {
        let near = |a: f64, b: f64| (a - b).abs() < 0.045;
        (0..self.sources.len())
            .filter(|&i| {
                let s = &self.sources[i];
                let Some(cam) = s.camera else { return false };
                let mut peers = self.sources.iter().enumerate().filter(|(j, x)| *j != i && x.camera == Some(cam));
                // 29:59 and 4 GB files are the camera splitting a recording
                let split = s.info.duration > 1700.0;
                !split && peers.any(|(_, x)| near(x.to, s.from) || near(s.to, x.from)) && self.sources.iter().any(|x| x.camera != s.camera && x.from < s.to && s.from < x.to)
            })
            .collect()
    }

    /// Take clips off the shared clock and give each its own section after everything else.
    pub fn set_apart(&mut self, loose: &[usize]) {
        if loose.is_empty() {
            return;
        }
        let mut t = self.sources.iter().map(|s| s.to).fold(0.0, f64::max).ceil() + 10.0;
        let mut own = Vec::new();
        for &i in loose {
            let s = &mut self.sources[i];
            let d = t - s.from;
            s.start += d;
            s.from += d;
            s.to += d;
            if s.to - s.from >= 1.0 {
                own.push((s.from, s.to));
            }
            t = s.to.ceil() + 5.0;
        }
        self.sources.sort_by(|a, b| a.from.total_cmp(&b.from));
        let first = own.first().map(|o| o.0).unwrap_or(f64::MAX);
        let mut sec = parts(self.sources.iter().filter(|s| s.from < first));
        self.extra = vec![false; sec.len()];
        self.extra.resize(sec.len() + own.len(), true);
        sec.extend(own);
        self.sections = sec;
    }

    /// Check the clips an XML only parked, by ear, and set the unsynced ones apart.
    pub fn check_sync(&mut self, tools: &Tools, cancel: &AtomicBool, progress: &mut dyn FnMut(f64)) {
        let doubt = self.suspects();
        let mut loose = Vec::new();
        for (k, &i) in doubt.iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            progress(k as f64 / doubt.len() as f64);
            let a = &self.sources[i];
            // the longest overlap with another camera or the recorder
            let mut other: Vec<(f64, usize)> = self.sources.iter().enumerate().filter(|(_, x)| x.camera != a.camera && x.info.has_audio).map(|(j, x)| (x.to.min(a.to) - x.from.max(a.from), j)).filter(|x| x.0 > 0.3).collect();
            other.sort_by(|x, y| y.0.total_cmp(&x.0));
            if !other.iter().take(2).any(|(_, j)| same_moment(tools, a, &self.sources[*j]) == Some(true)) {
                loose.push(i);
            }
        }
        self.set_apart(&loose);
        progress(1.0);
    }

    /// From JoshGrade's own sync.
    pub fn from_report(r: &SyncReport) -> Scene {
        let (mut v, mut keys) = (Vec::new(), Vec::new());
        let pos = |p: &str| r.references.iter().position(|x| x.path == p).map(|i| r.positions.get(i).copied().unwrap_or(0.0));
        for x in r.references.iter().filter(|x| !x.info.has_video) {
            let s = pos(&x.path).unwrap_or(0.0);
            v.push(Source { path: x.path.clone(), info: x.info.clone(), camera: None, start: s, rate: 1.0, from: s, to: s + x.info.duration });
            keys.push(None);
        }
        for m in r.matches.iter().filter(|m| m.clip_info.has_video) {
            let Some(p) = m.reference.as_deref().and_then(pos) else { continue };
            let s = p + m.offset;
            let long = m.clip_info.duration * (1.0 + m.drift_ppm * 1e-6);
            v.push(Source { path: m.clip.clone(), info: m.clip_info.clone(), camera: Some(0), start: s, rate: 1.0 / (1.0 + m.drift_ppm * 1e-6), from: s, to: s + long });
            keys.push(Some(camera_key(&m.clip, &m.clip_info)));
        }
        Scene { sources: v, ..Default::default() }.finish(keys)
    }

    /// Plain videos, one after another: a one-camera edit.
    pub fn from_videos(infos: Vec<MediaInfo>) -> Scene {
        let (mut v, mut t) = (Vec::new(), 0.0);
        for info in infos {
            let to = t + info.duration;
            v.push(Source { path: info.path.clone(), camera: Some(0), start: t, rate: 1.0, from: t, to, info });
            t = to + 5.0;
        }
        let keys = v.iter().map(|_| Some("one".to_string())).collect();
        let mut s = Scene { sources: v, ..Default::default() }.finish(keys);
        s.cameras = vec!["Video".into()];
        s
    }

    /// From a synced timeline saved as XML (Final Cut Pro 7 XML: PluralEyes, Premiere, Resolve).
    /// `find` gives a file's details, or None if it isn't there.
    pub fn from_xml(xml: &str, find: &mut dyn FnMut(&str) -> Option<MediaInfo>) -> Result<Scene, Error> {
        let opt = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
        let doc = roxmltree::Document::parse_with_options(xml.trim_start_matches('\u{feff}'), opt).map_err(|e| Error::Other(format!("This XML can't be read: {e}")))?;
        let child = |n: roxmltree::Node, t: &str| n.children().find(|c| c.has_tag_name(t)).and_then(|c| c.text()).map(|s| s.trim().to_string());
        let fps = |n: roxmltree::Node| -> Option<f64> {
            let r = n.children().find(|c| c.has_tag_name("rate"))?;
            let tb: f64 = child(r, "timebase")?.parse().ok()?;
            Some(if child(r, "ntsc").is_some_and(|v| v.eq_ignore_ascii_case("true")) { tb * 1000.0 / 1001.0 } else { tb })
        };
        // the timeline with the most clips on it
        let seq = doc
            .descendants()
            .filter(|n| n.has_tag_name("sequence"))
            .max_by_key(|s| s.descendants().filter(|c| c.has_tag_name("clipitem")).count())
            .ok_or_else(|| Error::Other("There is no timeline in this XML. Export it as Final Cut Pro XML.".into()))?;
        let rate = fps(seq).unwrap_or(25.0);
        let mut files: BTreeMap<String, String> = BTreeMap::new();
        for f in doc.descendants().filter(|n| n.has_tag_name("file")) {
            if let (Some(id), Some(u)) = (f.attribute("id"), child(f, "pathurl")) {
                files.insert(id.to_string(), url_path(&u));
            }
        }
        let mut infos: BTreeMap<String, Option<MediaInfo>> = BTreeMap::new();
        let (mut v, mut keys, mut missing): (Vec<Source>, Vec<Option<String>>, Vec<String>) = Default::default();
        for kind in ["video", "audio"] {
            for t in seq.children().filter(|n| n.has_tag_name("media")).flat_map(|m| m.children()).filter(|n| n.has_tag_name(kind)).flat_map(|m| m.children()).filter(|n| n.has_tag_name("track")) {
                for c in t.children().filter(|n| n.has_tag_name("clipitem")) {
                    if child(c, "enabled").is_some_and(|e| e.eq_ignore_ascii_case("false")) {
                        continue;
                    }
                    let num = |k: &str| child(c, k).and_then(|x| x.parse::<f64>().ok());
                    let (Some(s), Some(e), Some(i)) = (num("start"), num("end"), num("in")) else { continue };
                    let Some(path) = c.children().find(|n| n.has_tag_name("file")).and_then(|f| f.attribute("id")).and_then(|id| files.get(id)).cloned() else { continue };
                    if s < 0.0 || e <= s {
                        continue;
                    }
                    let info = infos.entry(path.clone()).or_insert_with(|| find(&path)).clone();
                    let Some((path, info)) = info.map(|i| (if i.path.is_empty() { path.clone() } else { i.path.clone() }, i)) else {
                        if !missing.contains(&path) {
                            missing.push(path);
                        }
                        continue;
                    };
                    // a camera's own sound comes with its picture
                    if (kind == "video") != info.has_video {
                        continue;
                    }
                    let (from, to) = (s / rate, e / rate);
                    let start = from - i / fps(c).unwrap_or(rate);
                    // stereo recordings are listed once per channel
                    if v.iter().any(|x: &Source| x.path == path && (x.start - start).abs() < 0.05 && x.from < to && from < x.to) {
                        continue;
                    }
                    let to = to.min(start + info.duration);
                    if to - from < 0.1 {
                        continue;
                    }
                    keys.push((kind == "video").then(|| camera_key(&path, &info)));
                    v.push(Source { path, info, camera: None, start, rate: 1.0, from, to });
                }
            }
        }
        if v.iter().all(|s| !s.info.has_video) {
            return Err(Error::Other(if missing.is_empty() { "No video clips were found on this timeline.".into() } else { format!("None of the {} clips on this timeline were found. Connect the drive they are on and try again.", missing.len()) }));
        }
        Ok(Scene { sources: v, missing, ..Default::default() }.finish(keys))
    }

    /// The file camera `cam` was recording at `t`.
    pub fn shot(&self, cam: usize, t: f64) -> Option<usize> {
        self.sources.iter().position(|s| s.camera == Some(cam) && t >= s.from - 1e-6 && t < s.to - 1e-6)
    }

    /// The best sound at `t`: the recorder, else the main camera's, else any camera's.
    pub fn sound(&self, main: usize, t: f64) -> Option<usize> {
        let has = |s: &Source| s.info.has_audio && t >= s.from - 1e-6 && t < s.to - 1e-6;
        self.sources
            .iter()
            .position(|s| s.camera.is_none() && has(s))
            .or_else(|| self.sources.iter().position(|s| s.camera == Some(main) && has(s)))
            .or_else(|| self.sources.iter().position(has))
    }

    /// Next moment after `t` when some file starts or stops.
    pub fn next_edge(&self, t: f64) -> f64 {
        self.sources.iter().flat_map(|s| [s.from, s.to]).filter(|e| *e > t + 1e-6).fold(f64::MAX, f64::min)
    }
}

/// Finds files an XML names by a path from another computer (F:/Shoot/cam/a.mp4) under the
/// folders the user has: tries the named path, then ever shorter ends of it under each folder
/// and its parents, and remembers what worked for the next file.
#[derive(Default)]
pub struct Relink {
    roots: Vec<PathBuf>,
    /// Folder in the XML -> folder here.
    known: BTreeMap<String, PathBuf>,
    index: Option<BTreeMap<String, Vec<PathBuf>>>,
}

impl Relink {
    pub fn new(folders: &[PathBuf]) -> Relink {
        let mut roots = Vec::new();
        for f in folders {
            for a in f.ancestors().take(3).filter(|a| a.parent().is_some()) {
                if !roots.contains(&a.to_path_buf()) {
                    roots.push(a.to_path_buf());
                }
            }
        }
        Relink { roots, ..Default::default() }
    }

    pub fn find(&mut self, named: &str) -> Option<PathBuf> {
        let named = named.replace('\\', "/");
        let (dir, name) = named.rsplit_once('/').unwrap_or(("", &named));
        if Path::new(&named).is_file() {
            return Some(PathBuf::from(&named));
        }
        if let Some(p) = self.known.get(dir).map(|d| d.join(name)).filter(|p| p.is_file()) {
            return Some(p);
        }
        let parts: Vec<&str> = named.split('/').filter(|p| !p.is_empty()).collect();
        for k in (1..=parts.len().min(5)).rev() {
            let tail: PathBuf = parts[parts.len() - k..].iter().collect();
            for r in &self.roots {
                let p = r.join(&tail);
                if p.is_file() {
                    self.known.insert(dir.to_string(), p.parent()?.to_path_buf());
                    return Some(p);
                }
            }
        }
        // last resort: anywhere below the chosen folder, if the name is unique there
        let top = self.roots.first()?.clone();
        let index = self.index.get_or_insert_with(|| {
            let mut m: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
            let mut todo = vec![(top, 0)];
            let mut seen = 0;
            while let Some((d, depth)) = todo.pop() {
                for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
                    seen += 1;
                    let Ok(t) = e.file_type() else { continue };
                    if t.is_dir() && depth < 4 && seen < 50_000 {
                        todo.push((e.path(), depth + 1));
                    } else if t.is_file() {
                        m.entry(e.file_name().to_string_lossy().to_uppercase()).or_default().push(e.path());
                    }
                }
            }
            m
        });
        let hits = index.get(&name.to_uppercase())?;
        if hits.len() != 1 {
            return None;
        }
        self.known.insert(dir.to_string(), hits[0].parent()?.to_path_buf());
        Some(hits[0].clone())
    }
}

fn url_path(u: &str) -> String {
    let u = u.strip_prefix("file://localhost").or_else(|| u.strip_prefix("file://")).unwrap_or(u);
    let b = u.as_bytes();
    let (mut out, mut i) = (Vec::with_capacity(b.len()), 0);
    while i < b.len() {
        let hex = (b[i] == b'%' && i + 2 < b.len()).then(|| std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok())).flatten();
        if let Some(v) = hex {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    let p = String::from_utf8_lossy(&out).into_owned();
    // "/C:/Shoot/a.mp4" on Windows
    if p.len() > 3 && p.as_bytes()[2] == b':' && p.starts_with('/') { p[1..].to_string() } else { p }
}

// ------------------------------------------------------------------ watching

/// What was seen in one file, two looks a second.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Watch {
    /// Trouble at each look: 0 fine, 1 black, 2 out of focus, 3 camera moving fast, 4 empty shot.
    pub bad: Vec<u8>,
    /// Biggest face at each look: middle (0..1 across) and height (0..1); height 0 = none.
    pub face: Vec<(f32, f32)>,
}

pub const WHY: [&str; 5] = ["", "Black or covered lens", "Out of focus", "Camera shaking, or someone in the way", "Empty shot, nothing happening"];

pub type Faces<'a> = &'a (dyn Fn(u32, u32, &[u8]) -> Vec<[f32; 4]> + Sync);

const LW: usize = 160;

fn small(rgb: &[u8], w: usize, h: usize) -> (Vec<f32>, usize) {
    let k = (w / LW).max(1);
    let lh = h / k;
    let mut o = vec![0f32; LW * lh];
    for y in 0..lh {
        for x in 0..LW {
            let mut s = 0u32;
            for yy in 0..k {
                for xx in 0..k {
                    let i = ((y * k + yy) * w + x * k + xx) * 3;
                    s += rgb[i] as u32 * 77 + rgb[i + 1] as u32 * 150 + rgb[i + 2] as u32 * 29;
                }
            }
            o[y * LW + x] = s as f32 / (256 * k * k) as f32;
        }
    }
    (o, lh)
}

/// Fine detail: average of the strongest tenth of the edges, so a plain wall behind the
/// speaker doesn't count as blur.
fn detail(rgb: &[u8], w: usize, h: usize) -> f32 {
    let y = |i: usize| rgb[i * 3 + 1] as f32;
    let mut e: Vec<f32> = Vec::with_capacity(w * h / 4);
    for yy in (1..h - 1).step_by(2) {
        for xx in (1..w - 1).step_by(2) {
            let i = yy * w + xx;
            e.push((4.0 * y(i) - y(i - 1) - y(i + 1) - y(i - w) - y(i + w)).abs());
        }
    }
    let n = e.len() / 10;
    if n == 0 {
        return 0.0;
    }
    e.select_nth_unstable_by(n, |a, b| b.total_cmp(a));
    e[..n].iter().sum::<f32>() / n as f32
}

/// Fine detail against coarse detail. A sharp picture has plenty of both; when the lens is out
/// of focus only the coarse part is left, whatever the light or the scene. 
fn crispness(fine: f32, coarse: &[f32], h: usize) -> f32 {
    let mut e: Vec<f32> = Vec::with_capacity(coarse.len());
    for y in 1..h - 1 {
        for x in 1..LW - 1 {
            let i = y * LW + x;
            e.push((4.0 * coarse[i] - coarse[i - 1] - coarse[i + 1] - coarse[i - LW] - coarse[i + LW]).abs());
        }
    }
    let n = e.len() / 10;
    e.select_nth_unstable_by(n, |a, b| b.total_cmp(a));
    fine / (e[..n].iter().sum::<f32>() / n as f32).max(4.0)
}

/// How far the background moved between two looks, as a fraction of the width: blocks around
/// the edge of the picture are followed, and most of them have to agree (so a preacher walking
/// or waving isn't taken for the camera moving). None = the view changed too much to follow.
fn camera_move(a: &[f32], b: &[f32], h: usize) -> Option<f32> {
    const B: usize = 24;
    const R: i32 = 22;
    let spots = [(24, 23), (70, 23), (112, 23), (24, h / 2 - 12), (112, h / 2 - 12), (24, h.saturating_sub(47)), (112, h.saturating_sub(47))];
    let (mut moves, mut lost) = (Vec::new(), 0);
    for (x0, y0) in spots {
        if y0 + B + R as usize >= h || y0 < R as usize {
            continue;
        }
        let px = |m: &[f32], x: i32, y: i32| m[y as usize * LW + x as usize];
        let mean = (0..B * B).map(|i| a[(y0 + i / B) * LW + x0 + i % B]).sum::<f32>() / (B * B) as f32;
        let rough = (0..B * B).map(|i| (a[(y0 + i / B) * LW + x0 + i % B] - mean).abs()).sum::<f32>() / (B * B) as f32;
        if rough < 4.0 {
            continue; // nothing to hold on to
        }
        let sad = |dx: i32, dy: i32| -> f32 {
            let mut s = 0.0;
            for y in (0..B as i32).step_by(2) {
                for x in (0..B as i32).step_by(2) {
                    s += (a[(y0 as i32 + y) as usize * LW + (x0 as i32 + x) as usize] - px(b, x0 as i32 + x + dx, y0 as i32 + y + dy)).abs();
                }
            }
            s / (B * B / 4) as f32
        };
        let stay = sad(0, 0);
        if stay < rough * 0.35 {
            moves.push((0i32, 0i32));
            continue;
        }
        let mut best = (stay, 0, 0);
        for dy in -R..=R {
            for dx in -R..=R {
                let v = sad(dx, dy);
                if v < best.0 {
                    best = (v, dx, dy);
                }
            }
        }
        if best.0 > rough * 0.65 { lost += 1 } else { moves.push((best.1, best.2)) }
    }
    if lost > moves.len() {
        return None;
    }
    if moves.len() < 2 {
        return Some(0.0);
    }
    let mut dx: Vec<i32> = moves.iter().map(|m| m.0).collect();
    let mut dy: Vec<i32> = moves.iter().map(|m| m.1).collect();
    dx.sort();
    dy.sort();
    let (mx, my) = (dx[dx.len() / 2], dy[dy.len() / 2]);
    let agree = moves.iter().filter(|m| (m.0 - mx).abs() <= 3 && (m.1 - my).abs() <= 3).count();
    Some(if agree * 2 > moves.len() { ((mx * mx + my * my) as f32).sqrt() / LW as f32 } else { 0.0 })
}

/// Look through one file (or its light copy, `play`) between `a` and `b` seconds.
pub fn watch(tools: &Tools, play: &Path, info: &MediaInfo, a: f64, b: f64, faces: Faces, cancel: &AtomicBool, progress: &mut dyn FnMut(f64)) -> Result<Watch, Error> {
    let n = ((info.duration / SLOT).ceil() as usize).max(1);
    let mut w = Watch { bad: vec![0; n], face: vec![(0.5, 0.0); n] };
    let (fw, fh) = (640usize, (640.0 * info.height.max(16) as f64 / info.width.max(16) as f64 / 2.0).round() as usize * 2);
    let first = (a.max(0.0) / SLOT).floor() as usize;
    let last = ((b.min(info.duration) / SLOT).ceil() as usize).min(n);
    let mut sharp = vec![0f32; n];
    let mut moved: Vec<Option<f32>> = vec![Some(0.0); n];
    let mut busy = vec![f32::MAX; n];
    let mut crisp = vec![1f32; n];
    // key frames only: many times faster, and cameras write one or two a second
    for keys_only in [true, false] {
        let mut cmd = tools.ffmpeg_cmd();
        if keys_only {
            cmd.args(["-skip_frame", "nokey"]);
        }
        cmd.args(["-ss", &format!("{:.3}", first as f64 * SLOT), "-t", &format!("{:.3}", (last - first).max(1) as f64 * SLOT)]).arg("-i").arg(play);
        cmd.args(["-an", "-sn", "-dn", "-vf", &format!("fps={}:start_time=0,{}", 1.0 / SLOT, tone::of(tools, play).rgb(&format!("{fw}:{fh}:flags=area"))?), "-f", "rawvideo", "-"]);
        let mut child = cmd.stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
        let mut out = child.stdout.take().unwrap();
        let mut buf = vec![0u8; fw * fh * 3];
        let mut prev: Option<(Vec<f32>, usize)> = None;
        let (mut k, mut same, mut fresh) = (first, 0usize, 0usize);
        let mut last_face = (0.5f32, 0.0f32);
        while k < last && out.read_exact(&mut buf).is_ok() {
            if cancel.load(Ordering::Relaxed) {
                let _ = child.kill();
                let _ = child.wait();
                return Err(Error::Cancelled);
            }
            let (g, lh) = small(&buf, fw, fh);
            let gap = prev.as_ref().map(|p| k - p.1).unwrap_or(1);
            let repeat = prev.as_ref().is_some_and(|p| p.0.iter().zip(&g).all(|(x, y)| (x - y).abs() < 0.02));
            if repeat {
                // the same key frame again: nothing new was seen
                same += 1;
                sharp[k] = sharp[k - 1];
                busy[k] = busy[k - 1];
                crisp[k] = crisp[k - 1];
                w.bad[k] = if w.bad[k - 1] == 1 { 1 } else { 0 };
                w.face[k] = last_face;
            } else {
                fresh += 1;
                let mean = g.iter().sum::<f32>() / g.len() as f32;
                let bright = g.iter().filter(|v| **v > 40.0).count();
                if mean < 14.0 && bright < g.len() / 100 {
                    w.bad[k] = 1;
                }
                sharp[k] = detail(&buf, fw, fh);
                crisp[k] = crispness(sharp[k], &g, lh);
                if let Some(p) = &prev {
                    // anything moving: how much the most changed twentieth of the picture changed
                    let mut d: Vec<f32> = p.0.iter().zip(&g).map(|(x, y)| (x - y).abs()).collect();
                    let i = d.len() * 19 / 20;
                    d.select_nth_unstable_by(i, f32::total_cmp);
                    busy[k] = d[i];
                    // looks more than a second apart can't be followed
                    moved[k] = if gap > 2 { Some(0.0) } else { camera_move(&p.0, &g, lh).map(|m| m / gap as f32) };
                }
                if (k - first) % 4 == 0 || last_face.1 == 0.0 && (k - first) % 2 == 0 {
                    last_face = faces(fw as u32, fh as u32, &buf).into_iter().max_by(|x, y| x[3].total_cmp(&y[3])).map(|f| (f[0] + f[2] / 2.0, f[3])).unwrap_or((0.5, 0.0));
                }
                w.face[k] = last_face;
                prev = Some((g, k));
            }
            k += 1;
            if k % 20 == 0 {
                progress((k - first) as f64 / (last - first).max(1) as f64);
            }
        }
        let _ = child.kill();
        let _ = child.wait();
        // the last look can fall just past the final frame
        while k > first && k < last {
            sharp[k] = sharp[k - 1];
            crisp[k] = crisp[k - 1];
            busy[k] = busy[k - 1];
            w.bad[k] = w.bad[k - 1];
            w.face[k] = w.face[k - 1];
            k += 1;
        }
        // few key frames (screen recordings, edited files): look again properly
        if !keys_only || fresh * 3 >= same || last - first < 6 {
            break;
        }
        w.bad.iter_mut().for_each(|b| *b = 0);
        moved.iter_mut().for_each(|m| *m = Some(0.0));
    }
    // out of focus = far less detail than this camera usually shows around that time
    for k in first..last {
        let (i, j) = (k.saturating_sub(90).max(first), (k + 90).min(last));
        let mut v: Vec<f32> = (i..j).filter(|x| w.bad[*x] != 1).map(|x| sharp[x]).collect();
        if v.is_empty() {
            continue;
        }
        v.sort_by(f32::total_cmp);
        // in a short clip the sharp part may be the smaller part
        let usual = if v.len() < 16 { v[v.len() * 4 / 5] } else { v[v.len() / 2] };
        if w.bad[k] == 0 && (sharp[k] < usual * 0.42 || crisp[k] < 0.28) {
            w.bad[k] = 2;
        }
    }
    // a gimbal or handheld camera moves all the time; only much more than its usual is trouble
    let mut m: Vec<f32> = (first..last).filter_map(|k| moved[k]).collect();
    m.sort_by(f32::total_cmp);
    let usual = m.get(m.len() * 3 / 4).copied().unwrap_or(0.0);
    let limit = (usual * 3.0).max(0.11);
    for k in first..last {
        if w.bad[k] == 0 && moved[k].map(|v| v > limit).unwrap_or(usual < 0.03) {
            w.bad[k] = 3;
            // the look before is usually already moving
            if k > first && w.bad[k - 1] == 0 {
                w.bad[k - 1] = 3;
            }
        }
    }
    // the person has left and the camera is still rolling on an empty set
    if w.face.iter().any(|f| f.1 > 0.0) {
        let still = |k: usize| w.face[k].1 == 0.0 && busy[k] < 20.0;
        let mut k = first;
        while k < last {
            let i = k;
            while k < last && still(k) {
                k += 1;
            }
            // long enough not to be a held detail shot
            if (k - i) as f64 * SLOT >= 5.0 {
                w.bad[i..k].iter_mut().filter(|b| **b == 0).for_each(|b| *b = 4);
            }
            k = k.max(i + 1);
        }
    }
    if std::env::var_os("JOSHGRADE_DEBUG").is_some() {
        for k in first..last {
            eprintln!("{:6.1} sharp {:6.1} crisp {:.2} moved {:?} busy {:.1} face {:?} -> {}", k as f64 * SLOT, sharp[k], crisp[k], moved[k], busy[k], w.face[k], w.bad[k]);
        }
    }
    progress(1.0);
    Ok(w)
}

// ------------------------------------------------------------------ deciding

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct PlanOptions {
    /// "calm", "normal" or "fast".
    pub pace: String,
    /// Take out stretches where no camera has a usable picture (and nobody is speaking).
    pub remove_bad: bool,
    /// Take out silences longer than this many seconds (0 = keep them).
    pub silence: f64,
    /// The main camera; None = worked out from the shots.
    pub main: Option<usize>,
    /// Cameras not to use.
    pub off: Vec<usize>,
    /// Sections to use (index into Scene::sections); empty = every synced one.
    pub sections: Vec<usize>,
}
impl Default for PlanOptions {
    fn default() -> Self {
        PlanOptions { pace: "normal".into(), remove_bad: true, silence: 2.5, main: None, off: vec![], sections: vec![] }
    }
}

/// One shot in the finished video.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Cut {
    pub start: f64,
    pub end: f64,
    pub camera: usize,
    /// Where the face is, left to right, for a tall crop.
    #[serde(default)]
    pub focus: Option<f32>,
    /// Something to look at: the picture has trouble here but was kept.
    #[serde(default)]
    pub note: Option<String>,
    /// The effects as the app keeps them; the engine only hands them back.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fx: Vec<serde_json::Value>,
    /// The same effects as steps to draw (see `fx`), filled in for an export.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ops: Vec<Op>,
    /// How this shot comes in over the one before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub into: Option<Enter>,
}

/// A transition: it takes the first `len` seconds of the shot.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Enter {
    pub kind: String,
    pub len: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Removed {
    pub start: f64,
    pub end: f64,
    pub why: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Plan {
    pub cuts: Vec<Cut>,
    pub removed: Vec<Removed>,
    pub main: usize,
}

/// Loudness of the chosen sound along the shared clock (10 a second), for the kept sections.
pub fn listen(tools: &Tools, scene: &Scene, main: usize, sections: &[(f64, f64)], cancel: &AtomicBool) -> Vec<(f64, Vec<f32>)> {
    let mut out = Vec::new();
    for &(a, b) in sections {
        let mut v = vec![0f32; ((b - a) * 10.0).ceil() as usize + 1];
        let mut t = a;
        while t < b - 0.05 {
            if cancel.load(Ordering::Relaxed) {
                return out;
            }
            let e = scene.next_edge(t).min(b);
            if let Some(i) = scene.sound(main, t + 0.001) {
                let s = &scene.sources[i];
                let i0 = ((t - a) * 10.0).round() as usize;
                let (mut sum, mut n, mut k) = (0f64, 0usize, i0);
                let _ = ffmpeg::stream_audio(tools, Path::new(&s.path), 8000, Some(s.at(t)), Some((e - t) * s.rate), |c| {
                    for x in c {
                        sum += (*x as f64).powi(2);
                        n += 1;
                        if n == 800 {
                            if let Some(o) = v.get_mut(k) {
                                *o = (sum / 800.0).sqrt() as f32;
                            }
                            k += 1;
                            sum = 0.0;
                            n = 0;
                        }
                    }
                });
            }
            t = e;
        }
        out.push((a, v));
    }
    out
}

struct Pace {
    min: f64,
    main_max: f64,
    other_max: f64,
}

/// Choose the shots. `watched` = what was seen in each source (same order as scene.sources).
pub fn plan(scene: &Scene, watched: &BTreeMap<usize, Watch>, sound: &[(f64, Vec<f32>)], o: &PlanOptions) -> Plan {
    let nc = scene.cameras.len();
    let pace = match o.pace.as_str() {
        "calm" => Pace { min: 6.0, main_max: 34.0, other_max: 14.0 },
        "fast" => Pace { min: 2.5, main_max: 8.0, other_max: 4.5 },
        _ => Pace { min: 4.0, main_max: 17.0, other_max: 8.0 },
    };
    let sections: Vec<(f64, f64)> = scene.sections.iter().enumerate().filter(|(i, _)| if o.sections.is_empty() { !scene.extra.get(*i).copied().unwrap_or(false) || scene.extra.iter().all(|e| *e) } else { o.sections.contains(i) }).map(|x| *x.1).collect();
    // what a camera shows at a moment: (trouble, face x, face height); None = not rolling
    let see = |c: usize, t: f64| -> Option<(u8, f32, f32)> {
        if o.off.contains(&c) {
            return None;
        }
        let i = scene.shot(c, t)?;
        let k = (scene.sources[i].at(t) / SLOT) as usize;
        Some(watched.get(&i).and_then(|w| Some((*w.bad.get(k)?, w.face.get(k)?.0, w.face.get(k)?.1))).unwrap_or((0, 0.5, 0.0)))
    };
    // the main camera: rolls the most and holds a steady view of a person
    let main = o.main.filter(|m| *m < nc && !o.off.contains(m)).unwrap_or_else(|| {
        let mut sc = vec![0f32; nc];
        for &(a, b) in &sections {
            let mut t = a + SLOT / 2.0;
            while t < b {
                for (c, s) in sc.iter_mut().enumerate() {
                    if let Some((bad, _, face)) = see(c, t) {
                        *s += if bad > 0 { 0.2 } else { 1.0 + if (0.10..0.7).contains(&face) { 0.35 } else { 0.0 } };
                    }
                }
                t += SLOT;
            }
        }
        (0..nc).max_by(|a, b| sc[*a].total_cmp(&sc[*b]).then(b.cmp(a))).unwrap_or(0)
    });

    // how loud speech and the room are here
    let mut all: Vec<f32> = sound.iter().flat_map(|s| s.1.iter().copied()).filter(|v| *v > 1e-5).collect();
    all.sort_by(f32::total_cmp);
    let q = |f: f32| all.get((all.len() as f32 * f) as usize).copied().unwrap_or(0.0);
    let (room, voice) = (q(0.08), q(0.85));
    let quiet = if voice > room * 2.5 { (room * voice).sqrt().min(voice * 0.22).max(room * 1.3) } else { 0.0 };
    let level = |t: f64| -> f32 {
        sound.iter().rev().find(|s| t >= s.0).and_then(|s| s.1.get(((t - s.0) * 10.0) as usize)).copied().unwrap_or(0.0)
    };
    let silent = |t: f64| level(t) < quiet;

    let mut out = Plan { main, ..Default::default() };
    for &(a, b) in &sections {
        let n = ((b - a) / SLOT).ceil() as usize;
        let mid = |k: usize| (a + (k as f64 + 0.5) * SLOT).min(b - 0.01);
        let seen: Vec<Vec<Option<(u8, f32, f32)>>> = (0..n).map(|k| (0..nc).map(|c| see(c, mid(k))).collect()).collect();
        let talk: Vec<bool> = (0..n).map(|k| (0..5).any(|j| !silent(a + (k as f64 + j as f64 / 5.0) * SLOT))).collect();
        // ---- what goes out
        let mut drop: Vec<Option<&'static str>> = vec![None; n];
        for k in 0..n {
            if seen[k].iter().all(|s| s.is_none()) {
                drop[k] = Some("No camera rolling");
            }
        }
        let runs = |f: &dyn Fn(usize) -> bool| -> Vec<(usize, usize)> {
            let (mut v, mut s) = (Vec::new(), None);
            for k in 0..=n {
                match (k < n && f(k), s) {
                    (true, None) => s = Some(k),
                    (false, Some(x)) => {
                        v.push((x, k));
                        s = None;
                    }
                    _ => {}
                }
            }
            v
        };
        // only where people are mostly talking: a quiet shot of the rings is not dead air
        if o.silence > 0.0 && talk.iter().filter(|t| **t).count() * 2 > n {
            for (i, j) in runs(&|k| !talk[k]) {
                if (j - i) as f64 * SLOT >= o.silence {
                    // leave a breath on each side of the words
                    let (x, y) = (if i == 0 { 0 } else { i + 1 }, if j == n { n } else { j.saturating_sub(1) });
                    for d in drop.iter_mut().take(y).skip(x) {
                        d.get_or_insert("Long silence");
                    }
                }
            }
        }
        if o.remove_bad {
            for (i, j) in runs(&|k| seen[k].iter().flatten().next().is_some() && seen[k].iter().flatten().all(|s| s.0 > 0)) {
                let words = (i..j).filter(|k| talk[*k]).count();
                let black = (i..j).all(|k| seen[k].iter().flatten().all(|s| s.0 == 1));
                // speech is worth more than a steady picture, except when it is only a camera
                // being started, stopped or carried
                let edge = i == 0 || j == n || drop[i.saturating_sub(1)].is_some() || drop[j.min(n - 1)].is_some();
                if words * 3 <= (j - i) || black && words * 2 <= (j - i) || edge && (j - i) as f64 * SLOT <= 4.0 {
                    let kind = seen[(i + j) / 2].iter().flatten().map(|s| s.0).max().unwrap_or(0) as usize;
                    for d in drop.iter_mut().take(j).skip(i) {
                        d.get_or_insert(WHY[kind.clamp(1, 4)]);
                    }
                }
            }
        }
        // scraps left between two removed parts aren't worth a shot
        for (i, j) in runs(&|k| drop[k].is_none()) {
            if ((j - i) as f64) * SLOT < 1.5 && !(i == 0 && j == n) {
                let why = if i > 0 { drop[i - 1] } else { drop[j.min(n - 1)] };
                drop[i..j].iter_mut().for_each(|d| *d = why);
            }
        }
        for (i, j) in runs(&|k| drop[k].is_some()) {
            let mut x = i;
            while x < j {
                let mut y = x;
                while y < j && drop[y] == drop[x] {
                    y += 1;
                }
                out.removed.push(Removed { start: a + x as f64 * SLOT, end: (a + y as f64 * SLOT).min(b), why: drop[x].unwrap().into() });
                x = y;
            }
        }
        // ---- which camera (best sequence of shots over the kept moments)
        let kept: Vec<usize> = (0..n).filter(|k| drop[*k].is_none()).collect();
        let m = kept.len();
        if m == 0 {
            continue;
        }
        let joint: Vec<bool> = (0..m).map(|i| i > 0 && kept[i] != kept[i - 1] + 1).collect();
        const NO: f32 = -1e6;
        let value = |c: usize, k: usize| -> f32 {
            match seen[k][c] {
                None => NO,
                Some((bad, _, face)) => {
                    let mut v = if c == main { 0.10 } else { 0.0 };
                    if bad > 0 {
                        v -= 3.0;
                    }
                    if face > 0.06 {
                        v += 0.05;
                    }
                    v
                }
            }
        };
        // running totals, so a whole shot is valued at once
        let mut sum = vec![vec![0f64; m + 1]; nc];
        let mut jumps = vec![0usize; m + 1];
        for i in 0..m {
            for (c, s) in sum.iter_mut().enumerate() {
                s[i + 1] = s[i] + value(c, kept[i]) as f64;
            }
            jumps[i + 1] = jumps[i] + joint[i] as usize;
        }
        // a pause is a natural place to change; the middle of a word isn't
        let calm: Vec<f32> = (0..m).map(|i| {
            let t = a + kept[i] as f64 * SLOT;
            let l = (0..3).map(|j| level(t + (j as f64 - 1.0) * 0.1)).fold(f32::MAX, f32::min);
            if joint[i] { 1.2 } else if voice > 0.0 { (1.0 - l / (voice * 0.8).max(1e-6)).clamp(0.0, 1.0) } else { 0.3 }
        }).collect();
        let longest = ((90.0 / SLOT) as usize).min(m);
        let mut best = vec![vec![(f64::MIN, usize::MAX, usize::MAX); nc]; m + 1]; // (score, from, previous camera)
        for j in 1..=m {
            for c in 0..nc {
                let mut b0 = (f64::MIN, usize::MAX, usize::MAX);
                for l in 1..=longest.min(j) {
                    let i = j - l;
                    let v = sum[c][j] - sum[c][i];
                    if v < -1e5 {
                        break; // this camera wasn't rolling
                    }
                    let len = l as f64 * SLOT;
                    let cap = if c == main { pace.main_max } else { pace.other_max };
                    let mut s = v - (jumps[j] - jumps[(i + 1).min(j)]) as f64 * 1.6;
                    if len < pace.min {
                        // very short shots only to escape a bad picture or a camera stopping
                        s -= (pace.min - len) / pace.min * 4.0 + 1.0;
                    }
                    if len > cap {
                        s -= ((len - cap) / cap).powf(1.4) * 5.0;
                    }
                    if i == 0 {
                        let s = s + if c == main { 0.6 } else { 0.0 };
                        if s > b0.0 {
                            b0 = (s, 0, usize::MAX);
                        }
                    } else {
                        for (p, bp) in best[i].iter().enumerate() {
                            if bp.0 == f64::MIN {
                                continue;
                            }
                            // staying on one camera is only a new shot if there is no other choice
                            let change = if p == c { -2.4 } else { calm[i] as f64 * 1.6 - 1.3 };
                            if bp.0 + s + change > b0.0 {
                                b0 = (bp.0 + s + change, i, p);
                            }
                        }
                    }
                }
                best[j][c] = b0;
            }
        }
        let mut shots: Vec<(usize, usize, usize)> = Vec::new();
        let mut c = (0..nc).max_by(|x, y| best[m][*x].0.total_cmp(&best[m][*y].0)).unwrap();
        let mut j = m;
        while j > 0 {
            let (_, i, p) = best[j][c];
            if i == usize::MAX {
                break;
            }
            shots.push((i, j, c));
            j = i;
            if p != usize::MAX {
                c = p;
            }
        }
        shots.reverse();
        // a shot that runs over a removed part becomes two cuts of the same camera
        let time = |k: usize| a + k as f64 * SLOT;
        let first_cut = out.cuts.len();
        for (i, j, c) in shots {
            let mut x = i;
            while x < j {
                let mut y = x + 1;
                while y < j && !joint[y] {
                    y += 1;
                }
                out.cuts.push(Cut { start: time(kept[x]), end: time(kept[y - 1] + 1).min(b), camera: c, focus: None, note: None, fx: vec![], ops: vec![], into: None });
                x = y;
            }
        }
        // slide each change of camera to the quietest moment close by
        for x in first_cut + 1..out.cuts.len() {
            let (l, r) = (out.cuts[x - 1].clone(), out.cuts[x].clone());
            if (l.end - r.start).abs() > 1e-6 {
                continue;
            }
            let ok = |t: f64| t > l.start + 1.0 && t < r.end - 1.0 && scene.shot(l.camera, t - 0.02).is_some() && scene.shot(r.camera, t).is_some()
                // never slide a cut into a bad stretch
                && !(t > r.start && see(l.camera, t - 0.02).is_some_and(|s| s.0 > 0)) && !(t < r.start && see(r.camera, t).is_some_and(|s| s.0 > 0));
            let t = (-6..=6).map(|d| r.start + d as f64 * 0.1).filter(|t| ok(*t)).min_by(|p, q| (level(*p) + (p - r.start).abs() as f32 * voice * 0.15).total_cmp(&(level(*q) + (q - r.start).abs() as f32 * voice * 0.15)));
            if let Some(t) = t {
                out.cuts[x - 1].end = t;
                out.cuts[x].start = t;
            }
        }
    }
    describe(scene, watched, &mut out.cuts);
    out
}

/// Fill in each cut's face position and any trouble in it (also after the user changes a camera).
pub fn describe(scene: &Scene, watched: &BTreeMap<usize, Watch>, cuts: &mut [Cut]) {
    for c in cuts {
        let (mut xs, mut bad, mut n) = (Vec::new(), [0usize; 5], 0usize);
        let mut t = c.start + 0.05;
        while t < c.end {
            if let Some(i) = scene.shot(c.camera, t) {
                if let Some(w) = watched.get(&i) {
                    let k = (scene.sources[i].at(t) / SLOT) as usize;
                    n += 1;
                    bad[w.bad.get(k).copied().unwrap_or(0).min(4) as usize] += 1;
                    if let Some(f) = w.face.get(k).filter(|f| f.1 > 0.0) {
                        xs.push(f.0);
                    }
                }
            }
            t += SLOT;
        }
        xs.sort_by(f32::total_cmp);
        c.focus = xs.get(xs.len() / 2).copied();
        let worst = (1..5).max_by_key(|k| bad[*k]).unwrap();
        c.note = (bad[worst] >= 2 && bad[worst] * 4 >= n).then(|| WHY[worst].to_string());
    }
}

/// The unusable parts of a single clip, for the Edit tab: (start, end, why). Speech is kept.
pub fn bad_parts(w: &Watch, loud: &[f32], duration: f64) -> Vec<Removed> {
    let mut v: Vec<f32> = loud.iter().copied().filter(|x| *x > 1e-5).collect();
    v.sort_by(f32::total_cmp);
    let q = |f: f32| v.get((v.len() as f32 * f) as usize).copied().unwrap_or(0.0);
    let (room, voice) = (q(0.08), q(0.85));
    let quiet = if voice > room * 2.5 { (room * voice).sqrt() } else { f32::MAX };
    let mut out = Vec::new();
    let mut k = 0;
    while k < w.bad.len() {
        if w.bad[k] == 0 {
            k += 1;
            continue;
        }
        let i = k;
        let mut kinds = [0usize; 5];
        while k < w.bad.len() && w.bad[k] > 0 {
            kinds[w.bad[k].min(4) as usize] += 1;
            k += 1;
        }
        let (a, b) = (i as f64 * SLOT, (k as f64 * SLOT).min(duration));
        let part = &loud[((a * 10.0) as usize).min(loud.len())..((b * 10.0) as usize).min(loud.len())];
        let talk = part.iter().filter(|x| **x > quiet).count() * 3 > part.len();
        let edge = a < 0.6 || b > duration - 0.6;
        if b - a >= 0.5 && (!talk || edge && b - a <= 4.0) {
            let worst = (1..5).max_by_key(|x| kinds[*x]).unwrap();
            out.push(Removed { start: a, end: b, why: WHY[worst].into() });
        }
    }
    out
}

/// Up to `n` moments (file times: main camera's file, this file) when a camera and the main one
/// both see a face well, to compare their colour. The main camera's file is the first value.
pub fn shared_faces(scene: &Scene, watched: &BTreeMap<usize, Watch>, main: usize, file: usize, n: usize) -> Option<(usize, Vec<(f64, f64)>)> {
    let s = &scene.sources[file];
    let overlap = |m: &Source| m.to.min(s.to) - m.from.max(s.from);
    let (i, m) = scene.sources.iter().enumerate().filter(|(_, m)| m.camera == Some(main) && overlap(m) > 0.5).max_by(|a, b| overlap(a.1).total_cmp(&overlap(b.1)))?;
    let good = |i: usize, t: f64| {
        let w = watched.get(&i)?;
        let k = (scene.sources[i].at(t) / SLOT) as usize;
        (*w.bad.get(k)? == 0 && w.face.get(k)?.1 > 0.08).then_some(())
    };
    let (mut t, end) = (m.from.max(s.from) + 0.25, m.to.min(s.to) - 0.1);
    let mut all = Vec::new();
    while t < end {
        if good(i, t).is_some() && good(file, t).is_some() {
            all.push((m.at(t), s.at(t)));
        }
        t += SLOT;
    }
    if all.is_empty() {
        return None;
    }
    let k = all.len().min(n);
    Some((i, (0..k).map(|j| all[(2 * j + 1) * all.len() / (2 * k)]).collect()))
}

// ------------------------------------------------------------------ rendering

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct RenderSpec {
    pub cuts: Vec<Cut>,
    pub main: usize,
    pub tall: bool,
    /// Clean the voice (always levelled for online).
    pub voice: bool,
    pub lowers: Vec<Lower>,
    /// Captions, in the finished video's time.
    pub captions: Option<Captions>,
    /// A .cube file for each cut (same order), or empty.
    pub luts: Vec<Option<String>>,
    /// Pictures shown over the shots (track V2), in the finished video's time.
    pub overs: Vec<Over>,
    /// Music and other sound under the video.
    pub tracks: Vec<Track>,
    /// Volume of the whole sound track (A1) and the whole music track (A2). None = as they are.
    pub levels: Option<(f64, f64)>,
    pub draft: bool,
    /// What to save it as. None = an H.264 video like the main camera's.
    pub deliver: Option<Deliver>,
    /// Exactly this size, whatever the shape. None = wide or tall, from the main camera.
    pub frame: Option<(u32, u32)>,
}

/// A clip or a photo that covers the shots for a while; the sound goes on under it.
#[derive(Debug, Clone, Deserialize)]
pub struct Over {
    pub path: String,
    pub info: MediaInfo,
    /// Where it begins in its own file.
    #[serde(default)]
    pub from: f64,
    pub start: f64,
    pub len: f64,
    #[serde(default)]
    pub ops: Vec<Op>,
    #[serde(default)]
    pub lut: Option<String>,
    /// Loudness of its own sound (0 = silent).
    #[serde(default)]
    pub vol: f64,
}

/// A piece of music, or any sound of its own.
#[derive(Debug, Clone, Deserialize)]
pub struct Track {
    pub path: String,
    pub info: MediaInfo,
    #[serde(default)]
    pub from: f64,
    pub start: f64,
    pub len: f64,
    pub vol: f64,
    #[serde(default)]
    pub fade_in: f64,
    #[serde(default)]
    pub fade_out: f64,
    /// Goes down by itself while someone speaks.
    #[serde(default)]
    pub duck: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Captions {
    pub cues: Vec<crate::captions::Cue>,
    pub template: String,
    pub scale: f32,
    pub position: String,
}

pub fn size(scene: &Scene, spec: &RenderSpec) -> (u32, u32) {
    if let Some(f) = spec.frame {
        return f;
    }
    let big = scene.sources.iter().filter(|s| s.camera == Some(spec.main) && !fx::is_picture(&s.path)).map(|s| s.info.width.max(s.info.height)).max().unwrap_or(1920);
    let asked = spec.deliver.as_ref().map(|d| d.short).filter(|s| *s > 0 && !spec.draft).map(|s| s.clamp(144, 4320) / 2 * 2);
    if let Some(s) = asked {
        let l = (s as f64 * 16.0 / 9.0 / 2.0).round() as u32 * 2;
        return if spec.tall { (s, l) } else { (l, s) };
    }
    let (l, s) = if spec.draft { (960, 540) } else if big >= 3840 { (3840, 2160) } else if big >= 1900 { (1920, 1080) } else { (1280, 720) };
    if spec.tall { (s.min(1080), l.min(1920)) } else { (l, s) }
}

/// Pieces of sound for the finished video: (source or silence, shared start, length), in order.
fn sound_pieces(scene: &Scene, spec: &RenderSpec, n_frames: &[usize], fps: f64) -> Vec<(Option<usize>, f64, f64, String)> {
    let mut v: Vec<(Option<usize>, f64, f64, String)> = Vec::new();
    for (c, n) in spec.cuts.iter().zip(n_frames) {
        let af = fx::sound(&c.ops);
        let (mut t, end) = (c.start, c.start + *n as f64 / fps);
        while t < end - 1e-6 {
            let e = scene.next_edge(t).min(end);
            let s = scene.sound(spec.main, t + 1e-4);
            match v.last_mut() {
                // runs straight on from the last piece: one piece, no seam under a camera change
                Some(l) if l.0 == s && l.3 == af && (l.1 + l.2 - t).abs() < 0.6 / fps => l.2 += e - t,
                _ => v.push((s, t, e - t, af.clone())),
            }
            t = e;
        }
    }
    v
}

/// Cuts moved to whole frames, so picture and sound are cut at exactly the same moment.
fn snap(cuts: &[Cut], fps: f64) -> Vec<Cut> {
    let q = |t: f64| (t * fps).round() / fps;
    cuts.iter().map(|c| Cut { start: q(c.start), end: q(c.end).max(q(c.start) + 1.0 / fps), ..c.clone() }).collect()
}

/// Frames each cut gets, so rounding never adds up over a long video.
fn frames(cuts: &[Cut], fps: f64) -> Vec<usize> {
    let (mut t, mut done) = (0.0, 0usize);
    cuts.iter()
        .map(|c| {
            t += c.end - c.start;
            let f = (t * fps).round() as usize;
            let n = f.saturating_sub(done).max(1);
            done += n;
            n
        })
        .collect()
}

/// Everything that says how the finished video looks, as text. Two exports with the same text can
/// use each other's parts.
fn identity(scene: &Scene, spec: &RenderSpec) -> String {
    use std::fmt::Write as _;
    // notes are only for the eye; colour tables have another name every time
    let plain = RenderSpec { cuts: spec.cuts.iter().map(|c| Cut { note: None, fx: vec![], ..c.clone() }).collect(), luts: vec![], overs: spec.overs.iter().map(|o| Over { lut: None, ..o.clone() }).collect(), ..spec.clone() };
    let mut s = format!("{plain:?}");
    let mut tables: BTreeMap<&str, u64> = BTreeMap::new();
    for l in spec.luts.iter().map(|l| l.as_deref()).chain(spec.overs.iter().map(|o| o.lut.as_deref())) {
        let n = l.map(|l| *tables.entry(l).or_insert_with(|| {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            std::fs::read(l).unwrap_or_default().hash(&mut h);
            h.finish()
        }));
        let _ = write!(s, " {n:?}");
    }
    for p in scene.sources.iter().map(|x| x.path.as_str()).chain(spec.overs.iter().map(|o| o.path.as_str())).chain(spec.tracks.iter().map(|t| t.path.as_str())) {
        let m = std::fs::metadata(p).ok();
        let _ = write!(s, " {p} {:?} {:?}", m.as_ref().map(|m| m.len()), m.and_then(|m| m.modified().ok()));
    }
    for x in &scene.sources {
        let _ = write!(s, " {:?} {} {} {} {}", x.camera, x.start, x.rate, x.from, x.to);
    }
    s
}

pub fn render(tools: &Tools, scene: &Scene, spec: &RenderSpec, fonts: Option<&Path>, out: &Path, cancel: &AtomicBool, progress: &mut dyn FnMut(f32)) -> Result<PathBuf, Error> {
    if spec.cuts.is_empty() {
        return Err(Error::Other("There is nothing to export: every part was removed.".into()));
    }
    let (w, h) = size(scene, spec);
    // same choice as the timeline for Premiere, so both have the same frames
    let info = &lead(scene, spec.main).ok_or_else(|| Error::Other("No camera clips.".into()))?.info;
    // slow-motion files don't set the speed of the whole video
    let ok = info.fps() > 1.0 && info.fps() < 61.0;
    let (fps, fps_s) = if spec.draft { (25.0, "25".to_string()) } else if let Some(s) = spec.deliver.as_ref().and_then(Deliver::speed) { s } else if ok { (info.fps(), format!("{}/{}", info.fps_num, info.fps_den)) } else { (25.0, "25".into()) };
    let spec = &RenderSpec { cuts: snap(&spec.cuts, fps), ..spec.clone() };
    let nf = frames(&spec.cuts, fps);
    let total = nf.iter().sum::<usize>() as f64 / fps;

    let parent = out.parent().filter(|p| !p.as_os_str().is_empty()).map(Path::to_path_buf).unwrap_or(std::env::current_dir()?);
    let d = spec.deliver.clone().unwrap_or(Deliver { kbps: if spec.draft { 128 } else { 256 }, ..Default::default() });
    let mut enc = if spec.draft {
        Encoder::with(tools, ["-c:v", "libx264", "-preset", "ultrafast", "-crf", "26", "-pix_fmt", "yuv420p"].map(String::from).to_vec())
    } else if d.sound_only() {
        Encoder::with(tools, vec![])
    } else {
        Encoder::new(tools, &d, (w, h), fps)
    };
    let mut work = Work::open(&parent, &format!("{} {fps_s} {w}x{h}", identity(scene, spec)))?;
    let r = pieces(tools, scene, spec, &d, &mut enc, fonts, out, cancel, progress, &work, (w, h), (fps, &fps_s), &nf, total);
    r.map(|_| out.to_path_buf()).map_err(|e| {
        let _ = std::fs::remove_file(out);
        // worth keeping if there is a finished part in it; a quick preview isn't
        let some = !spec.draft && matches!(e, Error::Other(_) | Error::Io(_)) && std::fs::read_dir(&work.dir).is_ok_and(|r| r.flatten().any(|f| f.file_name().to_string_lossy().starts_with('v') && !f.file_name().to_string_lossy().contains(".half")));
        if some {
            work.keep();
        }
        let e = if let Error::Io(e) = e { Error::Other(e.to_string()) } else { e };
        parts::explain(e, out, &scene.sources.iter().map(|s| s.path.as_str()).chain(spec.overs.iter().map(|o| o.path.as_str())).chain(spec.tracks.iter().map(|t| t.path.as_str())).collect::<Vec<_>>(), some)
    })
}

/// One picture source for a piece of the video, with everything that is done to it.
struct Shown<'a> {
    path: &'a str, // empty = black
    at: f64,
    rate: f64,
    end: f64,
    focus: f32,
    ops: &'a [Op],
    lut: Option<&'a str>,
}

fn shown<'a>(scene: &'a Scene, i: usize, t: f64, c: &'a Cut, lut: Option<&'a str>) -> Shown<'a> {
    let s = &scene.sources[i];
    Shown { path: if s.info.has_video { &s.path } else { "" }, at: s.at(t), rate: s.rate, end: s.info.duration, focus: c.focus.unwrap_or(0.5), ops: &c.ops, lut }
}

impl<'a> Shown<'a> {
    fn black(focus: Option<f32>, ops: &'a [Op]) -> Shown<'a> {
        Shown { path: "", at: 0.0, rate: 1.0, end: 0.0, focus: focus.unwrap_or(0.5), ops, lut: None }
    }
    /// Adds the input to the command and gives its filters, ending in `[out];`.
    #[allow(clippy::too_many_arguments)]
    fn graph(&self, tools: &Tools, cmd: &mut std::process::Command, inputs: &mut usize, (w, h): (u32, u32), fps: f64, fps_s: &str, secs: f64, at: &fx::At, work: &Path, tag: &str, out: &str) -> Result<String, Error> {
        let i = *inputs;
        *inputs += 1;
        let photo = fx::is_picture(self.path);
        let fit = fx::find(self.ops, "fit").is_some();
        let x = self.focus;
        // into one colour form, whatever the camera, phone or picture says
        let size = |tools: &Tools| {
            let c = tone::of(tools, Path::new(self.path));
            if fit {
                c.bring(&format!("{w}:{h}:force_original_aspect_ratio=decrease:flags=bicubic"), &format!("pad={w}:{h}:(ow-iw)/2:(oh-ih)/2:black,setsar=1,"))
            } else {
                c.bring(&format!("{w}:{h}:force_original_aspect_ratio=increase:flags=bicubic"), &format!("crop={w}:{h}:'max(0,min(iw-ow,iw*{x:.4}-ow/2))':(ih-oh)/2,setsar=1,"))
            }
        };
        let mut f = if self.path.is_empty() {
            cmd.args(["-f", "lavfi", "-t", &format!("{:.4}", secs + 0.5), "-i", &format!("color=c=black:s={w}x{h}:r={fps_s}")]);
            format!("format=yuv420p,setsar=1,{}", tone::TAG)
        } else if photo {
            // the picture is made the right size once, then repeated
            cmd.arg("-i").arg(std::path::absolute(self.path)?);
            format!("{},loop=-1:1:0,setpts=N/({fps_s})/TB,fps={fps_s},trim=duration={:.4}", size(tools)?, secs + 0.5)
        } else {
            // past the end of a file its last picture is held
            let from = if self.end > 0.3 { self.at.min(self.end - 0.2) } else { self.at };
            // a hair early, so that rounding never skips the picture that begins just here: where
            // two parts of one shot meet, every picture comes once
            let from = (from - 0.1 * self.rate / fps).max(0.0);
            cmd.args(["-ss", &format!("{from:.6}"), "-t", &format!("{:.4}", (secs + 0.5) * self.rate)]).arg("-i").arg(std::path::absolute(self.path)?);
            format!("setpts=(PTS-STARTPTS)/{:.9},fps={fps_s},{},tpad=stop_mode=clone:stop_duration={:.3}", self.rate, size(tools)?, secs + 2.0)
        };
        if let Some(l) = self.lut {
            f.push(',');
            f.push_str(&tone::lut(l));
        }
        let mut g = format!("[{i}:v:0]{f}[{out}a];");
        g.push_str(&fx::graph(self.ops, (w, h), at, work, tag, &format!("{out}a"), out)?);
        Ok(g)
    }
}

#[allow(clippy::too_many_arguments)]
fn pieces(tools: &Tools, scene: &Scene, spec: &RenderSpec, d: &Deliver, enc: &mut Encoder, fonts: Option<&Path>, out: &Path, cancel: &AtomicBool, progress: &mut dyn FnMut(f32), kept: &Work, (w, h): (u32, u32), (fps, fps_s): (f64, &str), nf: &[usize], total: f64) -> Result<(), Error> {
    let work = &kept.dir;
    let fd = match fonts {
        Some(p) => p.to_path_buf(),
        None => {
            crate::kinetic::write_fonts(work)?;
            work.to_path_buf()
        }
    };
    let (picture, sound) = (!d.sound_only(), d.has_sound());
    // the picture is most of the work, unless there is none
    let share = match (picture, sound) { (true, true) => 0.93, (true, false) => 0.99, _ => 0.0 };
    let kind = if d.prores() { "mov" } else { "mp4" };
    // one caption file for the whole video: each shot is drawn at its real time, so a caption
    // carries on through a change of camera instead of starting again
    let caps = spec.captions.as_ref().filter(|c| !c.cues.is_empty()).and_then(|c| Some((c, crate::templates::template(&c.template)?)));
    if let Some((c, tpl)) = caps {
        std::fs::write(work.join("captions.ass"), tone::drawn(&crate::templates::to_ass(&c.cues, tpl, &crate::templates::RenderOpts { width: w, height: h, scale: if c.scale > 0.0 { c.scale } else { 1.0 }, position: c.position.clone() })))?;
    }
    // ---- picture, one shot at a time: steady memory however long the video is
    let mut list = String::new();
    let mut done = 0usize;
    let all: usize = nf.iter().sum();
    let q = |t: f64| (t.max(0.0) * fps).round() as usize;
    let overs: Vec<(usize, usize, &Over)> = spec.overs.iter().map(|o| (q(o.start), q(o.start + o.len), o)).filter(|o| o.1 > o.0).collect();
    let starts: Vec<usize> = nf.iter().scan(0, |a, n| { let s = *a; *a += n; Some(s) }).collect();
    for (k, (c, n)) in spec.cuts.iter().zip(nf).enumerate().filter(|_| picture) {
        // frames the transition takes at the beginning of this shot
        let trans = c.into.as_ref().map(|t| q(t.len).min(*n)).unwrap_or(0);
        // a shot can run over two files of the same camera (cameras split long recordings)
        let (mut t, mut left, mut part) = (c.start, *n, 0);
        while left > 0 {
            let f0 = n - left;
            let here = scene.shot(c.camera, t + 0.25 / fps).or_else(|| scene.shot(c.camera, t + 1.0 / fps));
            let room = here.map(|i| ((scene.sources[i].to - t) * fps).round().max(1.0) as usize).unwrap_or(left);
            // a gap of a few frames between two files is held on the last picture
            let mut take = if left.saturating_sub(room) < 6 { left } else { room.min(left) };
            // a new piece where something laid over begins or ends, and where the transition is over
            let over = overs.iter().rev().find(|o| o.0 <= done && o.1 > done);
            for e in overs.iter().flat_map(|o| [o.0, o.1]).chain([starts[k] + trans]) {
                if e > done && e < done + take {
                    take = e - done;
                }
            }
            // long shots in short parts: if something goes wrong only one of them is made again
            take = take.min((parts::LONGEST * fps).round().max(1.0) as usize);
            let name = format!("v{k}_{part}.{kind}");
            if kept.has(&name) {
                // made before this export was cut off
                progress((done + take) as f32 / all as f32 * share);
                list.push_str(&format!("file '{name}'\n"));
                (done, left, t, part) = (done + take, left - take, t + take as f64 / fps, part + 1);
                continue;
            }
            let mut cmd = tools.ffmpeg_cmd();
            cmd.arg("-y");
            let secs = take as f64 / fps;
            let mut g = String::new();
            let mut inputs = 0;
            if let Some((a, b, o)) = over {
                let off = (done - a) as f64 / fps;
                let s = Shown { path: &o.path, at: o.from + off, rate: 1.0, end: o.info.duration, focus: 0.5, ops: &o.ops, lut: o.lut.as_deref() };
                g.push_str(&s.graph(tools, &mut cmd, &mut inputs, (w, h), fps, fps_s, secs, &fx::At { from: done - a, of: b - a, fps }, work, &format!("{k}_{part}"), "pic")?);
            } else {
                let lut = spec.luts.get(k).and_then(|l| l.as_deref());
                // inside a transition the whole of it is made, and this piece taken out of it
                let inside = f0 < trans;
                let (t0, from, secs) = if inside { (c.start, 0, (trans.max(f0 + take)) as f64 / fps) } else { (t, f0, secs) };
                let here = if inside { scene.shot(c.camera, t0 + 0.25 / fps).or(here) } else { here };
                let s = here.map(|i| shown(scene, i, t0, c, lut)).unwrap_or(Shown::black(c.focus, &c.ops));
                g.push_str(&s.graph(tools, &mut cmd, &mut inputs, (w, h), fps, fps_s, secs, &fx::At { from, of: *n, fps }, work, &format!("{k}_{part}"), "now")?);
                if inside {
                    let kind = fx::transition(&c.into.as_ref().unwrap().kind);
                    // the shot before runs on underneath; before the first one there is black
                    let p = k.checked_sub(1).map(|k| &spec.cuts[k]);
                    let was = p.and_then(|p| Some(shown(scene, scene.shot(p.camera, p.end - 0.5 / fps)?, p.end, p, spec.luts.get(k - 1).and_then(|l| l.as_deref())))).unwrap_or(Shown::black(None, &[]));
                    let of = if k > 0 { nf[k - 1] } else { 1 };
                    g.push_str(&was.graph(tools, &mut cmd, &mut inputs, (w, h), fps, fps_s, trans as f64 / fps, &fx::At { from: of, of, fps }, work, &format!("{k}_{part}p"), "was")?);
                    g.push_str(&format!("[was]trim=end_frame={trans},settb=AVTB,fps={fps_s}[wa];[now]settb=AVTB,fps={fps_s}[no];[wa][no]xfade=transition={kind}:duration={:.6}:offset=0,trim=start_frame={f0},setpts=PTS-STARTPTS,fps={fps_s},format=yuv420p[pic];", trans as f64 / fps));
                } else {
                    g.push_str("[now]null[pic];");
                }
            }
            let mut vf = Vec::new();
            let at = done as f64 / fps;
            if spec.lowers.iter().any(|l| l.start < at + secs && l.start + l.len + 1.0 > at) {
                let a = format!("l{k}_{part}.ass");
                std::fs::write(work.join(&a), tone::drawn(&(crate::kinetic::to_ass(&[], w, h) + &lower::to_ass_events(&spec.lowers, w, h, at))))?;
                vf.push(format!("ass={a}:fontsdir='{}'", filter_path(&fd.to_string_lossy())));
            }
            if caps.is_some_and(|c| c.0.cues.iter().any(|c| c.start < at + secs && c.end > at)) {
                // frames are counted in whole steps here (one tick = one frame), so nothing is rounded
                vf.push(format!("fps={fps_s},setpts=PTS-STARTPTS+{done},ass=captions.ass:fontsdir='{}',setpts=PTS-STARTPTS,fps={fps_s}", filter_path(&fd.to_string_lossy())));
            }
            vf.push(format!("format=yuv420p,{}", tone::TAG));
            g.push_str(&format!("[pic]{}[out]", vf.join(",")));
            cmd.current_dir(work).args(["-filter_complex", &g, "-map", "[out]", "-an", "-sn", "-dn", "-frames:v", &take.to_string()]);
            // every piece encoded the same way, so they join without re-encoding
            let half = format!("{name}.half.{kind}");
            let tail: Vec<String> = ["-bf", "0", "-video_track_timescale", "90000"].into_iter().chain(tone::LABEL).chain([half.as_str()]).map(String::from).collect();
            let base = done as f32 / all as f32;
            enc.run(&cmd, &tail, take as f64 / fps, cancel, &mut |p| progress((base + p * take as f32 / all as f32) * share))?;
            // only a finished part has its real name
            std::fs::rename(work.join(&half), work.join(&name))?;
            kept.encoder(enc.args())?;
            list.push_str(&format!("file '{name}'\n"));
            done += take;
            left -= take;
            t += take as f64 / fps;
            part += 1;
        }
    }
    std::fs::write(work.join("v.txt"), list)?;
    // ---- sound
    let snd = if sound { sound_pieces(scene, spec, nf, fps) } else { vec![] };
    let mut clean: BTreeMap<usize, String> = BTreeMap::new();
    if spec.voice {
        for (s, t, d) in snd.iter().filter_map(|p| p.0.map(|s| (s, p.1, p.2))) {
            clean.entry(s).or_insert_with(|| voice_chain(tools, Path::new(&scene.sources[s].path), &[(scene.sources[s].at(t), d.min(40.0))]) + ",");
        }
    }
    let mut alist = String::new();
    for (k, (s, t, d, own)) in snd.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        let samples = (d * 48000.0).round() as u64;
        let mut cmd = tools.ffmpeg_cmd();
        cmd.arg("-y");
        let fade = (d / 4.0).min(0.012);
        let af = match s {
            Some(i) => {
                let s = &scene.sources[*i];
                cmd.args(["-ss", &format!("{:.5}", s.at(*t)), "-t", &format!("{:.4}", d * s.rate + 0.2)]).arg("-i").arg(&s.path);
                let drift = if (s.rate - 1.0).abs() > 1e-7 { format!("asetrate={:.3},aresample=48000,", 48000.0 * s.rate) } else { String::new() };
                format!("aresample=48000,aformat=sample_fmts=fltp:channel_layouts=stereo,{drift}{}{own}apad,atrim=end_sample={samples},afade=t=in:d={fade:.4},afade=t=out:st={:.4}:d={fade:.4}", clean.get(i).map(String::as_str).unwrap_or(""), d - fade)
            }
            None => {
                cmd.args(["-f", "lavfi", "-i", "anullsrc=r=48000:cl=stereo"]);
                format!("atrim=end_sample={samples}")
            }
        };
        cmd.current_dir(work).args(["-vn", "-sn", "-dn", "-map", "0:a:0", "-af", &af, "-ar", "48000", "-ac", "2", "-c:a", "pcm_s16le"]).arg(format!("a{k}.wav"));
        parts::again(cancel, || ffmpeg::run(ffmpeg::same(&cmd), "Preparing the sound"))?;
        alist.push_str(&format!("file 'a{k}.wav'\n"));
        progress(share + (0.97 - share) * if picture { 1.0 } else { 0.6 } * (k + 1) as f32 / snd.len() as f32);
    }
    std::fs::write(work.join("a.txt"), alist)?;
    // ---- join
    // it gets its name when it is finished: if the app is closed now, no broken video is left
    let done = format!("done.{}", d.ext());
    let mut cmd = tools.ffmpeg_cmd();
    cmd.current_dir(work).arg("-y");
    if picture {
        cmd.args(["-f", "concat", "-safe", "0", "-i", "v.txt"]);
    }
    if sound {
        cmd.args(["-f", "concat", "-safe", "0", "-i", "a.txt"]);
    }
    let first = picture as usize; // the sound's place among the inputs
    if sound {
        // the shots' own volume and fades come after levelling, or levelling would undo them
        let shots: Vec<(f64, f64, &[Op])> = spec.cuts.iter().zip(nf).zip(&starts).map(|((c, n), s)| (*s as f64 / fps, *n as f64 / fps, &c.ops[..])).collect();
        let (one, two) = spec.levels.unwrap_or((1.0, 1.0));
        let mut main = d.loudness(total);
        for v in [fx::volume(&shots), fx::volumes(&[(0.0, total, one)])].into_iter().flatten() {
            main.push(',');
            main.push_str(&v);
        }
        // music sits a little under the voice, whatever the voice is levelled to
        let even = |secs| d.level.map(|l| crate::deliver::even(&format!("I={:.1}:TP=-2:LRA=11", l - 4.0), secs) + ",aresample=48000,").unwrap_or_default();
        let more: Vec<Track> = spec.tracks.iter().map(|t| Track { vol: t.vol * two, ..t.clone() }).filter(|t| t.vol > 0.0).chain(spec.overs.iter().filter(|o| o.vol > 0.0 && o.info.has_audio).map(|o| Track { path: o.path.clone(), info: o.info.clone(), from: o.from, start: o.start, len: o.len, vol: o.vol, fade_in: 0.05, fade_out: 0.05, duck: false })).filter(|t| t.start < total - 0.05).collect();
        if more.is_empty() {
            cmd.args(["-map", &format!("{first}:a:0"), "-af", &main]);
        } else {
            let ducks = more.iter().filter(|t| t.duck).count();
            let mut g = format!("[{first}:a]{main},aformat=sample_fmts=fltp:channel_layouts=stereo,asplit={}[v0]{};", ducks + 1, (0..ducks).map(|i| format!("[key{i}]")).collect::<String>());
            let mut mix = String::from("[v0]");
            let mut duck = 0;
            for (i, t) in more.iter().enumerate() {
                let len = t.len.min(total - t.start).min((t.info.duration - t.from).max(0.05));
                cmd.args(["-ss", &format!("{:.4}", t.from), "-t", &format!("{:.4}", len + 0.2)]).arg("-i").arg(std::path::absolute(&t.path)?);
                let mut f = format!("[{}:a:0]aresample=48000,aformat=sample_fmts=fltp:channel_layouts=stereo,apad=whole_dur={len:.4},{}atrim=duration={len:.4},volume={:.4}", i + first + 1, even(len), t.vol.clamp(0.0, 4.0));
                if t.fade_in > 0.0 {
                    f.push_str(&format!(",afade=t=in:d={:.3}", t.fade_in.min(len)));
                }
                if t.fade_out > 0.0 {
                    f.push_str(&format!(",afade=t=out:st={:.3}:d={:.3}", (len - t.fade_out).max(0.0), t.fade_out.min(len)));
                }
                let late = (t.start.max(0.0) * 1000.0).round() as u64;
                f.push_str(&format!(",adelay={late}|{late},apad,atrim=duration={total:.4}"));
                if t.duck {
                    f.push_str(&format!("[m{i}];[m{i}][key{duck}]sidechaincompress=threshold=0.03:ratio=5:attack=40:release=700"));
                    duck += 1;
                }
                g.push_str(&format!("{f}[t{i}];"));
                mix.push_str(&format!("[t{i}]"));
            }
            g.push_str(&format!("{mix}amix=inputs={}:duration=first:normalize=0,alimiter=limit=0.89:level=0:latency=1[aout]", more.len() + 1));
            cmd.args(["-filter_complex", &g, "-map", "[aout]"]);
        }
        cmd.args(d.sound_args());
    }
    if picture {
        cmd.args(["-map", "0:v:0"]);
        if kept.mixed() {
            // the chip gave up on the way: parts of two encoders only play well as one encoding
            cmd.args(enc.args()).args(tone::LABEL);
        } else {
            cmd.args(["-c:v", "copy"]);
            if d.hevc() {
                cmd.args(["-tag:v", "hvc1"]);
            }
        }
    }
    cmd.args(["-t", &format!("{total:.4}")]);
    if matches!(d.ext(), "mp4" | "mov" | "m4a") {
        cmd.args(["-movflags", "+faststart"]);
    }
    cmd.arg(&done);
    let from = if picture { share + (0.97 - share).max(0.0) * sound as u8 as f32 } else { 0.6 };
    parts::again(cancel, || run_with_progress(ffmpeg::same(&cmd), total, cancel, &mut |p| progress(from + (1.0 - from) * p)))?;
    Ok(std::fs::rename(work.join(&done), out)?)
}

/// The clip that decides the size and speed of the finished timeline.
fn lead(scene: &Scene, main: usize) -> Option<&Source> {
    let ok = |s: &&Source| s.camera.is_some() && !fx::is_picture(&s.path);
    scene.sources.iter().filter(ok).find(|s| s.camera == Some(main) && s.info.fps() > 1.0 && s.info.fps() < 61.0).or(scene.sources.iter().find(ok))
}

/// The cut as a timeline for Premiere Pro or DaVinci Resolve: shots on V1, sound on A1.
pub fn cut_xml(scene: &Scene, cuts: &[Cut], main: usize) -> String {
    timeline_xml(scene, &RenderSpec { cuts: cuts.to_vec(), main, ..Default::default() }, "JoshGrade Auto cut", &[])
}

/// The whole timeline: shots on V1, what is laid over them on V2, then the see-through files
/// (names, captions) on the tracks above; sound on A1, music from A2.
pub fn timeline_xml(scene: &Scene, spec: &RenderSpec, title: &str, clear: &[MediaInfo]) -> String {
    let Some(lead) = lead(scene, spec.main) else { return String::new() };
    let fps = if lead.info.fps() > 1.0 { lead.info.fps() } else { 25.0 };
    let cuts = &snap(&spec.cuts, fps)[..];
    let nf = frames(cuts, fps);
    let spec = &RenderSpec { cuts: cuts.to_vec(), ..spec.clone() };
    let mut video = Vec::new();
    let mut at = 0usize;
    for (c, n) in cuts.iter().zip(&nf) {
        let (mut t, mut left) = (c.start, *n);
        while left > 0 {
            let here = scene.shot(c.camera, t + 0.25 / fps);
            let room = here.map(|i| ((scene.sources[i].to - t) * fps).round().max(1.0) as usize).unwrap_or(left).min(left);
            if let Some(i) = here {
                video.push((i, at, room, scene.sources[i].at(t), 1.0));
            }
            at += room;
            left -= room;
            t += room as f64 / fps;
        }
    }
    let mut audio = Vec::new();
    let (one, two) = spec.levels.unwrap_or((1.0, 1.0));
    // where the volume changes the sound is cut, so each part keeps its own
    let mut loud: Vec<(usize, f64)> = Vec::new(); // (end in frames, volume)
    let mut end = 0;
    for (c, n) in cuts.iter().zip(&nf) {
        end += n;
        let g = fx::find(&c.ops, "vol").map_or(1.0, |o| o.n(0, 1.0)) * one;
        match loud.last_mut() {
            Some(l) if (l.1 - g).abs() < 1e-3 => l.0 = end,
            _ => loud.push((end, g)),
        }
    }
    let mut t = 0.0;
    for (s, a, d, _) in sound_pieces(scene, spec, &nf, fps) {
        let (x, y) = ((t * fps).round() as usize, ((t + d) * fps).round() as usize);
        if let Some(i) = s {
            let mut from = x;
            for (end, g) in loud.iter().filter(|l| l.0 > x) {
                let to = y.min(*end);
                if to > from {
                    audio.push((i, from, to - from, scene.sources[i].at(a + (from - x) as f64 / fps), *g));
                }
                from = from.max(to);
            }
        }
        t += d;
    }
    let mut infos: Vec<&MediaInfo> = scene.sources.iter().map(|s| &s.info).collect();
    let (mut v, mut a) = (vec![video], vec![audio]);
    let q = |t: f64| (t.max(0.0) * fps).round() as usize;
    // things that overlap need a track of their own
    let lay = |tracks: &mut Vec<Vec<crate::export::Shot>>, base: usize, x: crate::export::Shot| {
        match tracks[base..].iter_mut().find(|t| t.iter().all(|y| y.1 + y.2 <= x.1 || y.1 >= x.1 + x.2)) {
            Some(t) => t.push(x),
            None => tracks.push(vec![x]),
        }
    };
    for o in spec.overs.iter().filter(|o| q(o.start) < at) {
        infos.push(&o.info);
        let n = q(o.start + o.len).min(at) - q(o.start);
        lay(&mut v, 1, (infos.len() - 1, q(o.start), n.max(1), o.from, 1.0));
        if o.vol > 0.0 && o.info.has_audio {
            lay(&mut a, 1, (infos.len() - 1, q(o.start), n.max(1), o.from, o.vol));
        }
    }
    for t in spec.tracks.iter().filter(|t| q(t.start) < at) {
        infos.push(&t.info);
        lay(&mut a, 1, (infos.len() - 1, q(t.start), (q(t.start + t.len).min(at) - q(t.start)).max(1), t.from, t.vol * two));
    }
    let mut over = vec![];
    for c in clear {
        infos.push(c);
        over.push(infos.len() - 1);
        v.push(vec![(infos.len() - 1, 0, at, 0.0, 1.0)]);
    }
    for t in v.iter_mut().chain(a.iter_mut()) {
        t.sort_by_key(|x| x.1);
    }
    let mut size = lead.info.clone();
    // the timeline is as big as the video JoshGrade itself would export
    (size.width, size.height) = self::size(scene, spec);
    crate::export::shots_xml(title, &infos, &size, &v, &a, at, &over)
}

/// Captions or names alone on a see-through background, to lay over the video in Premiere Pro,
/// DaVinci Resolve, Final Cut or CapCut. ProRes 4444 with every picture stored once, or the
/// plainest file there is, a PNG for every frame (`png`), for programs that show the first one
/// on black.
#[allow(clippy::too_many_arguments)]
pub fn clear_video(tools: &Tools, ass: &str, (w, h): (u32, u32), fps_s: &str, frames: usize, png: bool, fonts: Option<&Path>, out: &Path, cancel: &AtomicBool, progress: &mut dyn FnMut(f32)) -> Result<PathBuf, Error> {
    let parent = out.parent().filter(|p| !p.as_os_str().is_empty()).map(Path::to_path_buf).unwrap_or(std::env::current_dir()?);
    let work = parent.join(format!(".joshgrade-text-{}-{}", std::process::id(), out.file_stem().and_then(|s| s.to_str()).unwrap_or("x")));
    std::fs::create_dir_all(&work)?;
    let fd = match fonts {
        Some(p) => p.to_path_buf(),
        None => {
            crate::kinetic::write_fonts(&work)?;
            work.clone()
        }
    };
    std::fs::write(work.join("t.ass"), ass)?;
    let mut cmd = tools.ffmpeg_cmd();
    // drawn once on black and once on white: the difference is exactly how see-through each point
    // is (the filter's own transparency is wrong for half-transparent boxes)
    let ass = format!("format=gbrp,ass=t.ass:fontsdir='{}'", filter_path(&fd.to_string_lossy()));
    let (num, den) = fps_s.split_once('/').and_then(|(a, b)| Some((a.parse::<u32>().ok()?, b.parse::<u32>().ok()?))).unwrap_or((fps_s.parse::<f64>().unwrap_or(25.0).round() as u32, 1));
    let (num, den) = (num.max(1), den.max(1));
    let src = |c: &str| format!("color=c={c}:s={w}x{h}:r={num}/{den},trim=end_frame={frames}");
    // a picture that stays the same is made and stored once
    let once = if png { "" } else { "mpdecimate=hi=0:lo=0:frac=0," };
    let vf = format!(
        "{},{ass},{once}split[b][b2];{},{ass}[w];[b2][w]blend=all_mode=difference:shortest=1,negate,extractplanes=g[a];[b]format=gbrap[c];[c][a]alphamerge,format=gbrap,unpremultiply=inplace=1,format={}[out]",
        src("black"), src("white"), if png { "rgba" } else { "yuva444p10le" }
    );
    let scale = if num < 1000 { num * 1000 } else { num };
    cmd.current_dir(&work).args(["-y", "-filter_complex", &vf, "-map", "[out]", "-video_track_timescale", &scale.to_string()]);
    if png {
        cmd.args(["-c:v", "png", "-pred", "up", "-compression_level", "4"]);
    } else {
        cmd.args(["-fps_mode", "vfr", "-c:v", "prores_ks", "-profile:v", "4444", "-alpha_bits", "16", "-qscale:v", "9", "-vendor", "apl0", "-pix_fmt", "yuva444p10le", "-color_primaries", "bt709", "-color_trc", "bt709", "-colorspace", "bt709"]);
    }
    cmd.arg(if out.is_absolute() { out.to_path_buf() } else { std::env::current_dir()?.join(out) });
    let r = run_with_progress(cmd, frames as f64 * den as f64 / num as f64, cancel, progress);
    let r = r.and_then(|x| if png { Ok(x) } else { crate::hold::steady(out, frames, scale / num * den).map(|_| x).map_err(Error::from) });
    let _ = std::fs::remove_dir_all(&work);
    if r.is_err() {
        let _ = std::fs::remove_file(out);
    }
    r.map(|_| out.to_path_buf())
}

/// A folder to open in Premiere Pro or DaVinci Resolve: the timeline (.xml) with every clip in its
/// place, the captions and names as see-through videos already on top, and the captions as .srt.
#[allow(clippy::too_many_arguments)]
pub fn premiere(tools: &Tools, scene: &Scene, spec: &RenderSpec, png: bool, fonts: Option<&Path>, dir: &Path, name: &str, cancel: &AtomicBool, progress: &mut dyn FnMut(f32, &str)) -> Result<Vec<PathBuf>, Error> {
    if spec.cuts.is_empty() {
        return Err(Error::Other("There is nothing on the timeline.".into()));
    }
    std::fs::create_dir_all(dir)?;
    let l = lead(scene, spec.main).ok_or_else(|| Error::Other("No camera clips.".into()))?;
    let ok = l.info.fps() > 1.0 && l.info.fps() < 61.0;
    let (fps, fps_s) = if ok { (l.info.fps(), format!("{}/{}", l.info.fps_num, l.info.fps_den)) } else { (25.0, "25/1".into()) };
    let total: usize = frames(&snap(&spec.cuts, fps), fps).iter().sum();
    let (w, h) = size(scene, spec);
    let mut texts: Vec<(&str, String)> = Vec::new();
    if spec.lowers.iter().any(|l| !l.name.trim().is_empty()) {
        texts.push(("names", crate::kinetic::to_ass(&[], w, h) + &lower::to_ass_events(&spec.lowers, w, h, 0.0)));
    }
    let mut made = Vec::new();
    if let Some(c) = spec.captions.as_ref().filter(|c| !c.cues.is_empty()) {
        if let Some(t) = crate::templates::template(&c.template) {
            texts.push(("captions", crate::templates::to_ass(&c.cues, t, &crate::templates::RenderOpts { width: w, height: h, scale: if c.scale > 0.0 { c.scale } else { 1.0 }, position: c.position.clone() })));
        }
        let srt = dir.join(format!("{name} captions.srt"));
        std::fs::write(&srt, crate::captions::to_srt(&c.cues))?;
        made.push(srt);
    }
    let n = texts.len().max(1) as f32;
    let mut clear = Vec::new();
    for (i, (what, ass)) in texts.iter().enumerate() {
        let out = dir.join(format!("{name} {what}.mov"));
        clear_video(tools, ass, (w, h), &fps_s, total, png, fonts, &out, cancel, &mut |p| progress((i as f32 + p) / n * 0.98, if *what == "names" { "Making the names…" } else { "Making the captions…" }))?;
        clear.push(ffmpeg::probe(tools, &out)?);
        made.push(out);
    }
    let xml = dir.join(format!("{name}.xml"));
    std::fs::write(&xml, timeline_xml(scene, spec, name, &clear))?;
    made.insert(0, xml);
    progress(1.0, "Done");
    Ok(made)
}

// ------------------------------------------------------------------ checking an XML's sync

/// Do two files really hear the same thing where the timeline says they overlap? Compares the
/// loudness pattern of up to 40 s of the overlap. Some(false) = no; None = can't tell (no sound,
/// or almost silent).
pub fn same_moment(tools: &Tools, a: &Source, b: &Source) -> Option<bool> {
    let (from, to) = (a.from.max(b.from), a.to.min(b.to));
    if !a.info.has_audio || !b.info.has_audio || to - from < 1.5 {
        return None;
    }
    let len = (to - from).min(40.0);
    let t = (from + to - len) / 2.0;
    let curve = |s: &Source| -> Option<Vec<f32>> {
        let mut e = Vec::new();
        let (mut lo, mut prev) = (0f32, 0f32);
        let (mut sum, mut n) = (0f32, 0);
        ffmpeg::stream_audio(tools, Path::new(&s.path), 8000, Some(s.at(t)), Some(len * s.rate), |c| {
            for x in c {
                // rumble below ~150 Hz differs between microphones
                lo = 0.889 * (lo + x - prev);
                prev = *x;
                sum += lo * lo;
                n += 1;
                if n == 80 {
                    e.push((sum / 80.0 + 1e-9).ln());
                    sum = 0.0;
                    n = 0;
                }
            }
        })
        .ok()?;
        // louder or quieter than the half second around it
        let k = e.len();
        if k < 120 {
            return None;
        }
        let f: Vec<f32> = (0..k).map(|i| { let r = &e[i.saturating_sub(25)..(i + 26).min(k)]; (e[i] - r.iter().sum::<f32>() / r.len() as f32).clamp(-3.0, 3.0) }).collect();
        let sd = (f.iter().map(|v| v * v).sum::<f32>() / k as f32).sqrt();
        (sd > 0.05).then(|| f.into_iter().map(|v| v / sd).collect())
    };
    let (x, y) = (curve(a)?, curve(b)?);
    let n = x.len().min(y.len()) as i32;
    let reach = 120.min(n / 2);
    let c: Vec<f32> = (-reach..=reach)
        .map(|d| {
            let (i0, i1) = (0.max(-d), n.min(n - d));
            (i0..i1).map(|i| x[i as usize] * y[(i + d) as usize]).sum::<f32>() / ((i1 - i0) as f32)
        })
        .collect();
    let near = |i: usize| (i as i32 - reach).abs() <= 12;
    let hit = c.iter().enumerate().filter(|x| near(x.0)).map(|x| *x.1).fold(f32::MIN, f32::max);
    let far: Vec<f32> = c.iter().enumerate().filter(|x| (x.0 as i32 - reach).abs() > 25).map(|x| *x.1).collect();
    let sd = (far.iter().map(|v| v * v).sum::<f32>() / far.len().max(1) as f32).sqrt().max(1e-6);
    let top = far.iter().copied().fold(f32::MIN, f32::max);
    if std::env::var_os("JOSHGRADE_DEBUG").is_some() {
        eprintln!("same_moment {} {}: hit {hit:.3} noise {sd:.3} next {top:.3}", ffmpeg::file_name(Path::new(&a.path)), ffmpeg::file_name(Path::new(&b.path)));
    }
    Some(hit > 0.12 && hit > sd * 5.0 && hit > top * 1.25)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(path: &str, d: f64, video: bool) -> MediaInfo {
        serde_json::from_value(serde_json::json!({"path": path, "duration": d, "has_video": video, "has_audio": true, "width": if video {1920} else {0}, "height": if video {1080} else {0},
            "fps_num": if video {25} else {0}, "fps_den": 1, "audio_channels": 2, "sample_rate": 48000, "timecode": null}))
        .unwrap()
    }
    fn src(path: &str, camera: Option<usize>, start: f64, d: f64) -> Source {
        Source { path: path.into(), info: info(path, d, camera.is_some()), camera, start, rate: 1.0, from: start, to: start + d }
    }
    /// Two cameras for a minute (B starts at 3 s) with speech throughout except 28-34 s.
    fn two() -> (Scene, BTreeMap<usize, Watch>, Vec<(f64, Vec<f32>)>) {
        let s = Scene { sources: vec![src("/a/A001.MP4", Some(0), 0.0, 60.0), src("/b/B001.MP4", Some(1), 3.0, 57.0)], cameras: vec!["a".into(), "b".into()], sections: vec![(0.0, 60.0)], extra: vec![false], missing: vec![] };
        let w = |d: f64| Watch { bad: vec![0; (d / SLOT) as usize], face: vec![(0.4, 0.3); (d / SLOT) as usize] };
        let snd = (0..601).map(|i| if (280..340).contains(&i) { 0.001 } else if i % 13 == 0 { 0.004 } else { 0.1 }).collect();
        (s, [(0, w(60.0)), (1, w(57.0))].into(), vec![(0.0, snd)])
    }

    #[test]
    fn plan_covers_the_talk_and_avoids_bad_pictures() {
        let (s, mut w, snd) = two();
        for k in 40..50 {
            w.get_mut(&0).unwrap().bad[k] = 2; // A out of focus 20-25 s
        }
        for k in 74..80 {
            w.get_mut(&1).unwrap().bad[k] = 1; // B black 40-43 s on the shared clock
        }
        for pace in ["calm", "normal", "fast"] {
            let p = plan(&s, &w, &snd, &PlanOptions { pace: pace.into(), ..Default::default() });
            assert_eq!(p.main, 0);
            let mut t = 0.0;
            for c in &p.cuts {
                assert!((c.start - t).abs() < 1e-6 || p.removed.iter().any(|r| (r.start - t).abs() < 0.01 && (r.end - c.start).abs() < 0.01), "{pace}: hole at {t}..{}", c.start);
                assert!(s.shot(c.camera, c.start + 0.01).is_some() && s.shot(c.camera, c.end - 0.01).is_some());
                assert!(c.end - c.start > 1.0, "{pace}: {c:?}");
                if c.camera == 0 {
                    assert!(c.end <= 20.01 || c.start >= 24.99, "{pace}: shows the blurred part: {c:?}");
                } else {
                    assert!(c.end <= 40.01 || c.start >= 42.99, "{pace}: shows the black part: {c:?}");
                }
                t = c.end;
            }
            assert!((t - 60.0).abs() < 0.01);
            assert!(p.cuts.iter().any(|c| c.camera == 1));
            assert_eq!(p.removed.len(), 1, "{:?}", p.removed);
            let r = &p.removed[0];
            assert!(r.start > 27.9 && r.end < 34.1 && r.end - r.start > 3.0, "only the silence goes: {r:?}");
        }
        let n = |pace: &str| plan(&s, &w, &snd, &PlanOptions { pace: pace.into(), ..Default::default() }).cuts.len();
        assert!(n("calm") < n("normal") && n("normal") < n("fast"));
        // one camera only: nothing to switch to, and speech over a bad picture is kept, with a note
        let p = plan(&s, &w, &snd, &PlanOptions { off: vec![1], silence: 0.0, ..Default::default() });
        assert!(p.cuts.iter().all(|c| c.camera == 0) && p.removed.is_empty());
    }

    #[test]
    fn xml_timeline_round_trip() {
        let (s, w, snd) = two();
        let p = plan(&s, &w, &snd, &PlanOptions::default());
        let x = cut_xml(&s, &p.cuts, p.main);
        let r = Scene::from_xml(&x, &mut |f| s.sources.iter().find(|q| q.path == f).map(|q| q.info.clone())).unwrap();
        assert!(r.missing.is_empty());
        // each shot shows the same shared moment as planned
        let mut at = 0.0;
        for c in &p.cuts {
            let shot = r.sources.iter().find(|q| (q.from - at).abs() < 0.05).unwrap_or_else(|| panic!("no shot at {at}"));
            let o = &s.sources[s.shot(c.camera, c.start + 0.05).unwrap()];
            assert_eq!(shot.path, o.path);
            assert!((shot.at(shot.from) - o.at(c.start)).abs() < 0.045);
            at += c.end - c.start;
        }
    }

    #[test]
    fn parked_clips_are_not_taken_for_synced() {
        // B002-B004 touch each other with no gap: only a sync program does that
        let mut s = Scene { sources: vec![src("/a/A001.MP4", Some(0), 0.0, 100.0), src("/b/B001.MP4", Some(1), 5.0, 20.0), src("/b/B002.MP4", Some(1), 40.0, 10.0), src("/b/B003.MP4", Some(1), 50.0, 10.0), src("/b/B004.MP4", Some(1), 60.0, 10.0)], cameras: vec!["a".into(), "b".into()], sections: vec![(0.0, 100.0)], extra: vec![false], missing: vec![] };
        assert_eq!(s.suspects(), [2, 3, 4]);
        s.set_apart(&[2, 4]);
        assert_eq!(s.sections.len(), 3);
        assert_eq!(s.extra, [false, true, true]);
        assert!(s.sections[1].0 >= 100.0 && s.shot(1, 45.0).is_none() && s.shot(1, 55.0).is_some());
        for (x, y) in s.sections[1..].iter().zip(["/b/B002.MP4", "/b/B004.MP4"]) {
            let i = s.shot(1, x.0 + 1.0).unwrap();
            assert_eq!(s.sources[i].path, y);
            assert!((s.sources[i].at(x.0)).abs() < 1e-6);
        }
        // and unless asked for, they stay out of the cut
        let p = plan(&s, &Default::default(), &[], &PlanOptions::default());
        assert!(p.cuts.iter().all(|c| c.end <= 100.0) && !p.cuts.is_empty());
    }

    #[test]
    fn files_are_found_under_another_drive() {
        let d = std::env::temp_dir().join(format!("jg-relink-{}", std::process::id()));
        std::fs::create_dir_all(d.join("my wedding/main cam")).unwrap();
        std::fs::create_dir_all(d.join("my wedding/gimbal")).unwrap();
        for f in ["main cam/A1.MP4", "gimbal/A1.MP4", "gimbal/B2.MP4"] {
            std::fs::write(d.join("my wedding").join(f), b"x").unwrap();
        }
        assert_eq!(url_path("file://localhost/F:/my%20wedding/main%20cam/A1.MP4"), "F:/my wedding/main cam/A1.MP4");
        for folder in [d.join("my wedding"), d.clone(), d.join("my wedding/gimbal")] {
            let mut r = Relink::new(&[folder]);
            assert_eq!(r.find("F:/my wedding/main cam/A1.MP4").unwrap(), d.join("my wedding/main cam/A1.MP4"));
            assert_eq!(r.find("F:\\my wedding\\gimbal\\A1.MP4").unwrap(), d.join("my wedding/gimbal/A1.MP4"));
            assert!(r.find("F:/my wedding/gimbal/C3.MP4").is_none());
        }
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn voice_cleanup_keeps_time() {
        let t = Tools::locate().unwrap();
        let d = std::env::temp_dir().join(format!("jg-delay-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        for sr in [44100, 48000] {
            let (a, b) = (d.join("a.wav"), d.join("b.wav"));
            let mut c = t.ffmpeg_cmd();
            c.args(["-y", "-f", "lavfi", "-i", &format!("aevalsrc='0.4*sin(6283*t)*gt(sin(t*7+t*t),0.3)+0.002*random(0)':d=6:s={sr}")]).arg(&a);
            assert!(c.status().unwrap().success());
            let mut c = t.ffmpeg_cmd();
            c.arg("-y").arg("-i").arg(&a).args(["-af", &voice_chain(&t, &a, &[(0.0, 6.0)])]).arg(&b);
            assert!(c.status().unwrap().success());
            let env = |p: &Path| {
                let mut v = Vec::new();
                ffmpeg::stream_audio(&t, p, 16000, None, None, |c| v.extend_from_slice(c)).unwrap();
                v.chunks(16).map(|c| c.iter().map(|x| x * x).sum::<f32>().sqrt()).collect::<Vec<_>>()
            };
            let (x, y) = (env(&a), env(&b));
            assert!((x.len() as i32 - y.len() as i32).abs() < 4, "{} {}", x.len(), y.len());
            let score = |k: i32| (100..5800).map(|i| x[i as usize] * y[(i + k) as usize]).sum::<f32>();
            let best = (-60..=60).max_by(|p, q| score(*p).total_cmp(&score(*q))).unwrap();
            assert!(best.abs() <= 6, "voice is {best} ms late at {sr} Hz");
        }
        std::fs::remove_dir_all(&d).unwrap();
    }
}
