//! PluralEyes-style automatic sync of cameras and separately recorded sound.
//!
//! Every recording (recorder files and camera clips) is listened to once and kept as a small
//! 8 kHz copy plus two fingerprints:
//!   - a loudness pattern (100 per second): *when* things get loud, robust to mic colour;
//!   - spectral-peak landmarks (Shazam-style): robust to distance, reverb and noise, and good
//!     for short overlaps.
//! Then, like PluralEyes, every pair of recordings that could have heard the same moment is
//! compared: both fingerprints propose a few positions, and each is checked on the raw
//! waveforms in several windows across the overlap (GCC-PHAT, sub-millisecond). A real match
//! locks in most windows at one position (a straight line when the clocks drift); a song that
//! was played twice only locks where the song is.
//! The verified links build one timeline, strongest first. A link is refused when it would
//! put one camera in two places at once, or when it disagrees with a camera's own clock
//! (clips of one camera keep the gaps their recording times say). Positions are then refined
//! with all the links together, and clock drift per device is measured from long overlaps.
//! Clips that still have no match are searched for again near where their camera's clock
//! puts them, and finally (if their camera's clock is known) placed by that clock and marked.

use crate::ffmpeg::{self, MediaInfo, Tools};
use crate::Error;
use rustfft::{num_complex::Complex32, FftPlanner};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

const FEAT_SR: u32 = 8000;
const HOP: usize = 80; // 10 ms
const WIN: usize = 160; // 20 ms
pub const FEAT_RATE: f64 = FEAT_SR as f64 / HOP as f64; // 100 frames / second

/// Loudness fingerprint of one recording.
#[derive(Debug, Clone)]
pub struct Fingerprint {
    pub path: PathBuf,
    pub info: MediaInfo,
    /// Normalised features, FEAT_RATE per second.
    pub feat: Vec<f32>,
    /// Raw log-energy per frame (for choosing where to refine).
    pub energy: Vec<f32>,
    /// Spectral-peak landmarks (hash, frame), sorted by hash — see `landmarks`.
    pub marks: Vec<(u32, u32)>,
    /// The sound itself at FEAT_SR (mono, 16-bit), for checking matches on the waveform.
    pub pcm: Vec<i16>,
}

pub fn fingerprint(tools: &Tools, path: &Path, cancel: &AtomicBool) -> Result<Fingerprint, Error> {
    let info = ffmpeg::probe(tools, path)?;
    if !info.has_audio {
        return Err(Error::Other(format!("{} has no sound to sync with", ffmpeg::file_name(path))));
    }
    // One-pole high-pass (~150 Hz) removes wind / handling rumble that differs between mics.
    let a = (-2.0 * std::f32::consts::PI * 150.0 / FEAT_SR as f32).exp();
    let (mut px, mut py) = (0f32, 0f32);
    let mut buf: Vec<f32> = Vec::with_capacity(WIN * 4);
    let mut energy: Vec<f32> = Vec::with_capacity((info.duration * FEAT_RATE) as usize + 16);
    let mut aborted = false;
    let mut lm = crate::landmarks::Builder::new();
    let mut pcm: Vec<i16> = Vec::with_capacity((info.duration * FEAT_SR as f64) as usize + 1024);
    ffmpeg::stream_audio(tools, path, FEAT_SR, None, None, |chunk| {
        if aborted || cancel.load(Ordering::Relaxed) {
            aborted = true;
            return;
        }
        lm.push(chunk);
        pcm.extend(chunk.iter().map(|v| (v.clamp(-1.0, 1.0) * 32767.0) as i16));
        for &x in chunk {
            let y = a * (py + x - px);
            px = x;
            py = y;
            buf.push(y);
            if buf.len() >= WIN {
                let e = buf[..WIN].iter().map(|v| v * v).sum::<f32>() / WIN as f32;
                energy.push((e + 1e-9).ln());
                buf.drain(..HOP);
            }
        }
    })?;
    if aborted {
        return Err(Error::Cancelled);
    }
    if energy.len() < 50 {
        return Err(Error::Other(format!("{} is too short to sync (needs at least half a second of sound)", ffmpeg::file_name(path))));
    }
    Ok(Fingerprint { path: path.to_path_buf(), info, feat: features(&energy), energy, marks: lm.finish(), pcm })
}

/// Local-contrast log energy (what's louder than the last half second), blended with onsets,
/// then normalised. Silence floors are clamped so background hiss doesn't create false matches.
fn features(energy: &[f32]) -> Vec<f32> {
    let n = energy.len();
    let mut sorted: Vec<f32> = energy.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let floor = sorted[n / 10] + 1.0; // a bit above the quietest 10% = room tone
    let e: Vec<f32> = energy.iter().map(|v| v.max(floor)).collect();
    // moving average over ±25 frames via prefix sums
    let mut pre = vec![0f64; n + 1];
    for i in 0..n {
        pre[i + 1] = pre[i] + e[i] as f64;
    }
    let mut f: Vec<f32> = (0..n)
        .map(|i| {
            let a = i.saturating_sub(25);
            let b = (i + 26).min(n);
            let mean = ((pre[b] - pre[a]) / (b - a) as f64) as f32;
            let local = (e[i] - mean).clamp(-4.0, 4.0);
            let onset = if i > 0 { (e[i] - e[i - 1]).max(0.0).min(4.0) } else { 0.0 };
            local + 0.7 * onset
        })
        .collect();
    let mean = f.iter().sum::<f32>() / n as f32;
    let var = f.iter().map(|v| (v - mean) * (v - mean)).sum::<f32>() / n as f32;
    let sd = var.sqrt().max(1e-6);
    for v in f.iter_mut() {
        *v = (*v - mean) / sd;
    }
    f
}

#[derive(Debug, Clone, Serialize)]
pub struct Coarse {
    /// Recorder frame where the clip starts (may be negative).
    pub lag: i64,
    pub score: f32,
    pub second: f32,
    pub overlap_frames: usize,
}

/// Slide `clip` along `reference` and find the best normalised correlation.
pub fn coarse_match(reference: &[f32], clip: &[f32]) -> Option<Coarse> {
    coarse_match_ov(reference, clip, None)
}

/// As `coarse_match`; `min_overlap_s` allows matches where only that much overlaps
/// (two cameras that ran at the same time for a while). Default: half the clip, at least 5 s.
pub fn coarse_match_ov(reference: &[f32], clip: &[f32], min_overlap_s: Option<f64>) -> Option<Coarse> {
    let (n, m) = (reference.len(), clip.len());
    if n == 0 || m == 0 {
        return None;
    }
    let min_ov = match min_overlap_s {
        Some(s) => m.min(n).min((s * FEAT_RATE) as usize).max(50),
        None => m.min(((m as f64 * 0.5) as usize).max(500)).max(50),
    };
    let size = (n + m).next_power_of_two();
    let mut planner = FftPlanner::<f32>::new();
    let fwd = planner.plan_fft_forward(size);
    let inv = planner.plan_fft_inverse(size);
    let mut r: Vec<Complex32> = (0..size).map(|i| Complex32::new(if i < n { reference[i] } else { 0.0 }, 0.0)).collect();
    let mut c: Vec<Complex32> = (0..size).map(|i| Complex32::new(if i < m { clip[i] } else { 0.0 }, 0.0)).collect();
    fwd.process(&mut r);
    fwd.process(&mut c);
    for i in 0..size {
        r[i] = r[i] * c[i].conj();
    }
    inv.process(&mut r);
    let scale = 1.0 / size as f32;

    let mut pr = vec![0f64; n + 1];
    for i in 0..n {
        pr[i + 1] = pr[i] + (reference[i] * reference[i]) as f64;
    }
    let mut pc = vec![0f64; m + 1];
    for i in 0..m {
        pc[i + 1] = pc[i] + (clip[i] * clip[i]) as f64;
    }

    let lo = -(m as i64 - min_ov as i64);
    let hi = n as i64 - min_ov as i64;
    let mut scores: Vec<(i64, f32, usize)> = Vec::with_capacity((hi - lo + 1).max(0) as usize);
    for k in lo..=hi {
        let a = (-k).max(0) as usize;
        let b = (m as i64).min(n as i64 - k) as usize;
        if b <= a || b - a < min_ov {
            continue;
        }
        let idx = if k >= 0 { k as usize } else { (size as i64 + k) as usize };
        let dot = r[idx].re * scale;
        let ec = pc[b] - pc[a];
        let er = pr[(k + b as i64) as usize] - pr[(k + a as i64) as usize];
        let norm = (ec * er).sqrt() as f32;
        if norm > 0.0 {
            // Small penalty for short overlaps so a lucky 5 s blip can't beat a full-length match.
            let ov = (b - a) as f32 / m as f32;
            scores.push((k, dot / norm * (0.85 + 0.15 * ov), b - a));
        }
    }
    let &(lag, score, overlap_frames) = scores.iter().max_by(|a, b| a.1.partial_cmp(&b.1).unwrap())?;
    let second = scores
        .iter()
        .filter(|s| (s.0 - lag).abs() > 50)
        .map(|s| s.1)
        .fold(f32::MIN, f32::max)
        .max(0.0);
    Some(Coarse { lag, score, second, overlap_frames })
}

/// Generalised cross-correlation with partial phase transform (PHAT-β, β = 0.7): where
/// `needle` sits inside `hay`, as a correlation value for each shift 0..=max_lag, scaled so its
/// average size is 1 (a clear match peaks far above that; unrelated sound stays near 3–5).
/// Partial whitening keeps the sharp peak of plain PHAT but holds up better in reverberant
/// rooms; only the speech band counts (rumble and hiss differ between mics).
fn phat_curve(hay: &[f32], needle: &[f32], max_lag: usize, sr: u32) -> Option<Vec<f32>> {
    if hay.len() <= needle.len() || needle.is_empty() {
        return None;
    }
    let size = (hay.len() + needle.len()).next_power_of_two();
    let (fwd, inv) = plans(size);
    let mut h: Vec<Complex32> = (0..size).map(|i| Complex32::new(*hay.get(i).unwrap_or(&0.0), 0.0)).collect();
    let mut nd: Vec<Complex32> = (0..size).map(|i| Complex32::new(*needle.get(i).unwrap_or(&0.0), 0.0)).collect();
    fwd.process(&mut h);
    fwd.process(&mut nd);
    let bin_hz = sr as f32 / size as f32;
    for i in 0..size {
        let f = (if i <= size / 2 { i } else { size - i }) as f32 * bin_hz;
        let x = h[i] * nd[i].conj();
        let mag = x.norm();
        h[i] = if (150.0..=(sr as f32 * 0.4).min(6000.0)).contains(&f) && mag > 1e-12 { x / mag.powf(0.7) } else { Complex32::new(0.0, 0.0) };
    }
    inv.process(&mut h);
    let lim = max_lag.min(hay.len() - needle.len()).min(size - 1);
    let mut c: Vec<f32> = h[..=lim].iter().map(|v| v.re).collect();
    let avg = c.iter().map(|v| v.abs()).sum::<f32>() / c.len() as f32;
    if avg <= 0.0 {
        return None;
    }
    for v in c.iter_mut() {
        *v /= avg;
    }
    Some(c)
}

/// Peak of a correlation curve with sub-sample position, and its height vs. the average.
fn curve_peak(c: &[f32]) -> (f64, f32) {
    let (mut best, mut bv) = (0usize, f32::MIN);
    for (i, &v) in c.iter().enumerate() {
        if v > bv {
            bv = v;
            best = i;
        }
    }
    let avg = c.iter().map(|v| v.abs()).sum::<f32>() / c.len().max(1) as f32;
    let y0 = if best > 0 { c[best - 1] } else { bv };
    let y2 = if best + 1 < c.len() { c[best + 1] } else { bv };
    let denom = y0 - 2.0 * bv + y2;
    let frac = if denom.abs() > 1e-9 { 0.5 * (y0 - y2) / denom } else { 0.0 };
    (best as f64 + frac.clamp(-0.5, 0.5) as f64, if avg > 0.0 { bv / avg } else { 0.0 })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Match {
    pub clip: String,
    /// The recording this clip was matched to (None = no reliable match).
    pub reference: Option<String>,
    /// Where the clip starts on the recording's timeline, in seconds (may be negative).
    pub offset: f64,
    /// Camera clock vs. recorder clock, parts per million (+ = recorder runs slow).
    pub drift_ppm: f64,
    /// 0..1 match strength.
    pub score: f32,
    /// "high", "medium", "low" or "none".
    pub confidence: String,
    /// Seconds of the clip that overlap the recording.
    pub overlap: f64,
    pub clip_info: MediaInfo,
    /// Loudness envelope of the clip, 10 per second, 0..1 (for drawing).
    pub envelope: Vec<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Reference {
    pub path: String,
    pub info: MediaInfo,
    pub envelope: Vec<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncReport {
    pub references: Vec<Reference>,
    pub matches: Vec<Match>,
    /// Where each reference sits on the one shared timeline (seconds), same order as `references`.
    #[serde(default)]
    pub positions: Vec<f64>,
}

/// 10 Hz 0..1 loudness envelope for drawing waveforms.
pub fn envelope(energy: &[f32]) -> Vec<f32> {
    let mut v: Vec<f32> = energy.chunks(10).map(|c| c.iter().cloned().fold(f32::MIN, f32::max)).collect();
    let mut s = v.clone();
    s.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let lo = s[s.len() / 20];
    let hi = s[s.len() - 1 - s.len() / 200].max(lo + 1.0);
    for x in v.iter_mut() {
        *x = ((*x - lo) / (hi - lo)).clamp(0.0, 1.0);
    }
    v
}

#[derive(Debug, Clone, Serialize)]
pub struct Progress {
    pub step: String,
    pub done: usize,
    pub total: usize,
}

/// Which camera a clip probably came from: same picture size, frame rate, sound format and
/// file-name prefix (A001, A002… / C0001…). Used to stop one camera being in two places at once.
fn camera_key(fp: &Fingerprint) -> String {
    let name = ffmpeg::file_name(&fp.path);
    let prefix: String = name.chars().take_while(|c| !c.is_ascii_digit()).collect();
    let dir = fp.path.parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
    format!("{dir}|{prefix}|{}x{}|{:.2}|{}", fp.info.width, fp.info.height, fp.info.fps(), fp.info.sample_rate)
}


thread_local! {
    static PLANNER: std::cell::RefCell<FftPlanner<f32>> = std::cell::RefCell::new(FftPlanner::new());
}

fn plans(size: usize) -> (std::sync::Arc<dyn rustfft::Fft<f32>>, std::sync::Arc<dyn rustfft::Fft<f32>>) {
    PLANNER.with(|p| {
        let mut p = p.borrow_mut();
        (p.plan_fft_forward(size), p.plan_fft_inverse(size))
    })
}

/// The best few positions of `clip` along `reference` by loudness pattern (each at least 1 s
/// from the others), best first. `min_ov` = frames that must overlap.
fn coarse_peaks(reference: &[f32], clip: &[f32], min_ov: usize, k: usize) -> Vec<Coarse> {
    let (n, m) = (reference.len(), clip.len());
    if n == 0 || m == 0 || min_ov > n.min(m) {
        return Vec::new();
    }
    let size = (n + m).next_power_of_two();
    let (fwd, inv) = plans(size);
    let mut r: Vec<Complex32> = (0..size).map(|i| Complex32::new(if i < n { reference[i] } else { 0.0 }, 0.0)).collect();
    let mut c: Vec<Complex32> = (0..size).map(|i| Complex32::new(if i < m { clip[i] } else { 0.0 }, 0.0)).collect();
    fwd.process(&mut r);
    fwd.process(&mut c);
    for i in 0..size {
        r[i] = r[i] * c[i].conj();
    }
    inv.process(&mut r);
    let scale = 1.0 / size as f32;
    let mut pr = vec![0f64; n + 1];
    for i in 0..n {
        pr[i + 1] = pr[i] + (reference[i] * reference[i]) as f64;
    }
    let mut pc = vec![0f64; m + 1];
    for i in 0..m {
        pc[i + 1] = pc[i] + (clip[i] * clip[i]) as f64;
    }
    let lo = -(m as i64 - min_ov as i64);
    let hi = n as i64 - min_ov as i64;
    let mut scores: Vec<(i64, f32, usize)> = Vec::with_capacity((hi - lo + 1).max(0) as usize);
    for lag in lo..=hi {
        let a = (-lag).max(0) as usize;
        let b = (m as i64).min(n as i64 - lag) as usize;
        if b <= a || b - a < min_ov {
            continue;
        }
        let idx = if lag >= 0 { lag as usize } else { (size as i64 + lag) as usize };
        let dot = r[idx].re * scale;
        let ec = pc[b] - pc[a];
        let er = pr[(lag + b as i64) as usize] - pr[(lag + a as i64) as usize];
        let norm = (ec * er).sqrt() as f32;
        if norm > 0.0 {
            // short overlaps score a little lower, so a lucky blip can't beat a long match
            let ov = ((b - a) as f32 / 3000.0).min(1.0);
            scores.push((lag, dot / norm * (0.85 + 0.15 * ov), b - a));
        }
    }
    pick_peaks(scores, k)
}

fn pick_peaks(mut scores: Vec<(i64, f32, usize)>, k: usize) -> Vec<Coarse> {
    if scores.is_empty() {
        return Vec::new();
    }
    scores.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
    let mut out: Vec<Coarse> = Vec::new();
    for &(lag, score, ov) in &scores {
        if out.len() >= k {
            break;
        }
        if out.iter().all(|c| (c.lag - lag).abs() > FEAT_RATE as i64) {
            out.push(Coarse { lag, score, second: 0.0, overlap_frames: ov });
        }
    }
    let best = out[0].lag;
    let second = scores.iter().find(|s| (s.0 - best).abs() > 50).map(|s| s.1).unwrap_or(0.0).max(0.0);
    out[0].second = second;
    out
}

/// Loudness-pattern match of `clip` against `reference` only for lags in [lo, hi] frames.
fn coarse_near(reference: &[f32], clip: &[f32], lo: i64, hi: i64, min_ov: usize, k: usize) -> Vec<Coarse> {
    let (n, m) = (reference.len() as i64, clip.len() as i64);
    let mut scores = Vec::new();
    for lag in lo..=hi {
        let a = (-lag).max(0);
        let b = m.min(n - lag);
        if b <= a || ((b - a) as usize) < min_ov {
            continue;
        }
        let (mut dot, mut ec, mut er) = (0f64, 0f64, 0f64);
        for i in a..b {
            let x = clip[i as usize] as f64;
            let y = reference[(i + lag) as usize] as f64;
            dot += x * y;
            ec += x * x;
            er += y * y;
        }
        if ec > 0.0 && er > 0.0 {
            scores.push((lag, (dot / (ec * er).sqrt()) as f32, (b - a) as usize));
        }
    }
    pick_peaks(scores, k)
}

/// A piece of a recording's sound (zeros outside it), as floats.
fn pcm_at(fp: &Fingerprint, t: f64, len: f64) -> Vec<f32> {
    let sr = FEAT_SR as f64;
    let i0 = (t * sr).round() as i64;
    let n = (len * sr).round() as usize;
    (0..n as i64)
        .map(|k| {
            let i = i0 + k;
            if i >= 0 && (i as usize) < fp.pcm.len() { fp.pcm[i as usize] as f32 / 32768.0 } else { 0.0 }
        })
        .collect()
}

/// Something is going on in this window (speech, music, claps), not just room tone.
fn active(fp: &Fingerprint, floor: f32, t: f64, len: f64) -> bool {
    let a = (t * FEAT_RATE).max(0.0) as usize;
    let b = (((t + len) * FEAT_RATE) as usize).min(fp.energy.len());
    if b <= a {
        return false;
    }
    let mut v: Vec<f32> = fp.energy[a..b].to_vec();
    v.sort_by(|x, y| x.partial_cmp(y).unwrap());
    v[v.len() * 9 / 10] > floor + 2.5
}

fn energy_floor(fp: &Fingerprint) -> f32 {
    let mut s: Vec<f32> = fp.energy.iter().step_by(7).copied().collect();
    if s.is_empty() {
        return 0.0;
    }
    s.sort_by(|a, b| a.partial_cmp(b).unwrap());
    s[s.len() / 10]
}

/// A verified link: `b` starts at `offset` seconds in `a`'s time.
#[derive(Debug, Clone)]
struct Link {
    a: usize,
    b: usize,
    offset: f64,
    /// d(offset)/d(b's time): b's clock against a's.
    slope: f64,
    /// Windows that lock at this position / windows checked.
    good: usize,
    checked: usize,
    /// Average waveform lock of the good windows.
    sharp: f32,
    overlap: f64,
    /// Backed up by other faint links between the same two cameras that their clocks agree with.
    boost: bool,
}

impl Link {
    fn frac(&self) -> f32 {
        self.good as f32 / self.checked.max(1) as f32
    }
    /// How sure: windows that agree, how clearly, and how few disagree.
    fn strength(&self) -> f32 {
        self.good as f32 * self.sharp.min(60.0) / 20.0 * (0.5 + self.frac())
    }
    /// Enough to join two recordings on its own.
    /// (Measured on simulated shoots with ground truth: unrelated sound never reaches 7 once
    /// two windows have to agree; real matches across a room mostly sit at 7–15.)
    fn solid(&self) -> bool {
        self.boost || self.good >= 2 && self.frac() >= 0.4 && self.sharp >= 7.0
    }
    /// Only one short window to go on (a few seconds of overlap): needs a very clear lock.
    fn single(&self) -> bool {
        self.good == 1 && self.checked == 1 && self.sharp >= 12.0
    }
    fn confidence(&self) -> &'static str {
        if self.good >= 3 && self.frac() >= 0.6 && self.sharp >= 8.0 {
            "high"
        } else if self.solid() {
            "medium"
        } else {
            "low"
        }
    }
}

/// Check "b starts at `lag` s in a" on the raw waveforms, in several windows across the
/// overlap. `margin` = how far (s) around `lag` to look. The windows' correlation curves are
/// added up (allowing for a little clock drift), so a real match grows clearer with every
/// window while chance peaks cancel out; each window also votes on its own.
fn verify(fa: &Fingerprint, fb: &Fingerprint, floors: (f32, f32), a: usize, b: usize, lag: f64, margin: f64) -> Option<Link> {
    let sr = FEAT_SR as f64;
    let (da, db) = (fa.pcm.len() as f64 / sr, fb.pcm.len() as f64 / sr);
    let ov0 = (-lag).max(0.0);
    let ov1 = db.min(da - lag);
    let span = ov1 - ov0;
    if span < 2.0 {
        return None;
    }
    let w = (span / 5.0).clamp(2.0, 6.0).min(span);
    let nwin = ((span / w) as usize).clamp(1, 10);
    let mut starts: Vec<f64> = (0..nwin).map(|k| ov0 + (span - w) * (k as f64 + 0.5) / nwin as f64).collect();
    // windows where both recordings have something going on say the most
    let act: Vec<f64> = starts.iter().copied().filter(|&t| active(fb, floors.1, t, w) && active(fa, floors.0, t + lag, w)).collect();
    if act.len() >= 2 {
        starts = act;
    }
    let max_lag = (2.0 * margin * sr) as usize;
    let mut curves: Vec<(f64, Vec<f32>)> = Vec::new();
    for (k, &t) in starts.iter().enumerate() {
        let needle = pcm_at(fb, t, w);
        let hay = pcm_at(fa, t + lag - margin, w + 2.0 * margin);
        if let Some(c) = phat_curve(&hay, &needle, max_lag, FEAT_SR) {
            curves.push((t, c));
        }
        // give up early on a position that locks nowhere
        if k == 2 || (k == 1 && starts.len() == 2) {
            let strongest = curves.iter().map(|(_, c)| curve_peak(c).1).fold(0f32, f32::max);
            if strongest < 5.5 {
                return None;
            }
        }
    }
    if curves.is_empty() {
        return None;
    }
    // add the curves up, trying a few clock-drift rates when the windows are spread out
    let spread = curves.last().unwrap().0 - curves[0].0;
    let rates: Vec<f64> = if spread > 40.0 { (-12..=12).map(|k| k as f64 * 5e-6).collect() } else { vec![0.0] };
    let tmid = (curves[0].0 + curves.last().unwrap().0) / 2.0;
    let len = curves[0].1.len();
    let mut best: (f32, f64, Vec<f32>) = (f32::MIN, 0.0, Vec::new());
    for &rate in &rates {
        let mut acc = vec![0f32; len];
        for (t, c) in &curves {
            let sh = ((t - tmid) * rate * sr).round() as i64; // this window's peak moves by this much
            for i in 0..len {
                let j = i as i64 + sh;
                if j >= 0 && (j as usize) < c.len() {
                    acc[i] += c[j as usize];
                }
            }
        }
        let (_, s) = curve_peak(&acc);
        if s > best.0 {
            best = (s, rate, acc);
        }
    }
    let (sharp, slope, acc) = best;
    let (pk, _) = curve_peak(&acc);
    // offset at the middle window time, then back to b's t=0
    let off_mid = lag - margin + pk / sr;
    let offset = off_mid - slope * tmid;
    // windows that agree on their own (within a frame; reflections can move a single window's
    // peak by a few milliseconds)
    let mut good = 0usize;
    for (t, c) in &curves {
        let (p, s) = curve_peak(c);
        let expect = pk + (t - tmid) * slope * sr;
        if s >= 5.5 && (p - expect).abs() <= 0.025 * sr {
            good += 1;
        }
    }
    if good == 0 {
        return None;
    }
    Some(Link { a, b, offset, slope, good, checked: curves.len(), sharp, overlap: span, boost: false })
}

/// Which device made a recording (its clock is shared by all its files).
fn device_key(fp: &Fingerprint, is_ref: bool) -> String {
    if is_ref {
        let name = ffmpeg::file_name(&fp.path);
        let prefix: String = name.chars().take_while(|c| !c.is_ascii_digit()).collect();
        let dir = fp.path.parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
        format!("rec|{dir}|{prefix}|{}", fp.info.sample_rate)
    } else {
        camera_key(fp)
    }
}

/// A recording's number in its device's sequence (C0007, IMG_4012, ZOOM0003, GoPro GX020123 =
/// file 0123 part 2): one device's files are recorded in that order.
fn seq_num(p: &Path) -> Option<(u64, u64)> {
    let stem = p.file_stem()?.to_str()?;
    let b = stem.as_bytes();
    // GoPro: G + letter + 2-digit chapter + 4-digit file number
    if b.len() == 8 && b[0] == b'G' && b[1].is_ascii_alphabetic() && b[2..].iter().all(|c| c.is_ascii_digit()) {
        let chapter: u64 = stem[2..4].parse().ok()?;
        let file: u64 = stem[4..8].parse().ok()?;
        return Some((file, chapter));
    }
    // the last run of digits
    let end = b.iter().rposition(|c| c.is_ascii_digit())? + 1;
    let start = b[..end].iter().rposition(|c| !c.is_ascii_digit()).map(|i| i + 1).unwrap_or(0);
    if end - start < 2 {
        return None;
    }
    Some((stem[start..end].parse().ok()?, 0))
}

/// Recordings joined into timelines, strongest link first.
struct Graph {
    seq: Vec<Option<(u64, u64)>>,
    comp: Vec<usize>,
    pos: Vec<f64>,
    dev: Vec<String>,
    dur: Vec<f64>,
    epoch: Vec<Option<f64>>,
    video: Vec<bool>,
    is_ref: Vec<bool>,
    /// links used (or confirmed) inside timelines, for the final refinement
    used: Vec<Link>,
    /// how each recording was attached: the link's confidence
    how: Vec<Option<&'static str>>,
}

#[derive(PartialEq, Debug)]
enum Clock {
    Agree,
    Conflict,
    Unknown,
}

impl Graph {
    fn members(&self, c: usize) -> Vec<usize> {
        (0..self.comp.len()).filter(|&i| self.comp[i] == c).collect()
    }

    /// A device's clock inside one timeline: (recording time - timeline position) for each
    /// of its files with a known time; None when its files disagree (clock not trustworthy).
    fn clock_of(&self, c: usize, dev: &str, shift: f64) -> Option<(f64, f64)> {
        let mut st: Vec<f64> = Vec::new();
        let mut en: Vec<f64> = Vec::new();
        for i in self.members(c) {
            if self.dev[i] == dev {
                if let Some(e) = self.epoch[i] {
                    st.push(e - (self.pos[i] + shift));
                    en.push(e - (self.pos[i] + shift) - self.dur[i]);
                }
            }
        }
        if st.is_empty() {
            return None;
        }
        let med = |v: &mut Vec<f64>| {
            v.sort_by(|a, b| a.partial_cmp(b).unwrap());
            v[v.len() / 2]
        };
        let rng = |v: &Vec<f64>| v.iter().cloned().fold(f64::MIN, f64::max) - v.iter().cloned().fold(f64::MAX, f64::min);
        let (rs, re) = (rng(&st), rng(&en));
        // cameras stamp either when they start or when they stop recording
        if rs <= 3.0 {
            Some((med(&mut st), 0.0))
        } else if re <= 3.0 {
            Some((med(&mut en), 1.0))
        } else {
            None
        }
    }

    /// Would joining timeline `cb` (moved by `shift`) to `ca` agree with the devices' clocks?
    fn clock_check(&self, ca: usize, cb: usize, shift: f64) -> Clock {
        let mut verdict = Clock::Unknown;
        let devs: std::collections::BTreeSet<String> = self.members(cb).into_iter().map(|i| self.dev[i].clone()).collect();
        for d in devs {
            let (Some(x), Some(y)) = (self.clock_of(ca, &d, 0.0), self.clock_of(cb, &d, shift)) else { continue };
            if x.1 != y.1 {
                // one side reads start times, the other end times: check both ways
                continue;
            }
            if (x.0 - y.0).abs() <= 3.0 {
                verdict = Clock::Agree;
            } else {
                return Clock::Conflict;
            }
        }
        verdict
    }

    /// One device can't record two things at once.
    fn clash(&self, ca: usize, cb: usize, shift: f64) -> bool {
        let ma = self.members(ca);
        for i in self.members(cb) {
            if !(self.video[i] || self.is_ref[i]) {
                continue;
            }
            let (s0, e0) = (self.pos[i] + shift, self.pos[i] + shift + self.dur[i]);
            for &j in &ma {
                if self.dev[i] == self.dev[j] && s0 < self.pos[j] + self.dur[j] - 0.5 && self.pos[j] < e0 - 0.5 {
                    return true;
                }
            }
        }
        false
    }

    /// One device's files keep the order of their numbers (a camera records C0003 before
    /// C0004). Catches a song played twice when the files carry no recording times.
    fn out_of_order(&self, ca: usize, cb: usize, shift: f64) -> bool {
        let ma = self.members(ca);
        for i in self.members(cb) {
            let Some(si) = self.seq[i] else { continue };
            let pi = self.pos[i] + shift;
            for &j in &ma {
                if self.dev[i] != self.dev[j] {
                    continue;
                }
                let Some(sj) = self.seq[j] else { continue };
                if si != sj && (pi - self.pos[j]).abs() > 1.0 && ((si < sj) != (pi < self.pos[j])) {
                    return true;
                }
            }
        }
        false
    }

    /// Try to use a link. Returns true when it joined two timelines.
    fn offer(&mut self, l: &Link, weak_ok: bool) -> bool {
        let (ca, cb) = (self.comp[l.a], self.comp[l.b]);
        if ca == cb {
            if (self.pos[l.b] - self.pos[l.a] - l.offset).abs() <= 0.03 {
                self.used.push(l.clone());
            }
            return false;
        }
        let shift = self.pos[l.a] + l.offset - self.pos[l.b]; // move b's timeline by this
        if self.clash(ca, cb, shift) || self.out_of_order(ca, cb, shift) {
            return false;
        }
        match self.clock_check(ca, cb, shift) {
            Clock::Conflict => return false,
            Clock::Agree => {}
            Clock::Unknown => {
                if !(l.solid() || (weak_ok && l.single())) {
                    return false;
                }
            }
        }
        if !(l.solid() || l.single() || weak_ok) {
            return false;
        }
        for i in 0..self.comp.len() {
            if self.comp[i] == cb {
                self.comp[i] = ca;
                self.pos[i] += shift;
            }
        }
        let conf = l.confidence();
        for x in [l.a, l.b] {
            if self.how[x].is_none() {
                self.how[x] = Some(conf);
            }
        }
        self.used.push(l.clone());
        true
    }

    /// Refine every position with all the links of its timeline at once (weighted least
    /// squares), so small errors don't add up along a chain of clips.
    fn refine(&mut self) {
        for _ in 0..300 {
            let mut acc: Vec<(f64, f64)> = vec![(0.0, 0.0); self.comp.len()];
            for l in &self.used {
                if self.comp[l.a] != self.comp[l.b] {
                    continue;
                }
                let w = (l.good as f64) * (l.sharp.min(60.0) as f64);
                // b's estimate from a, and a's from b
                acc[l.b].0 += w * (self.pos[l.a] + l.offset);
                acc[l.b].1 += w;
                acc[l.a].0 += w * (self.pos[l.b] - l.offset);
                acc[l.a].1 += w;
            }
            let mut moved = 0f64;
            for i in 0..self.comp.len() {
                if acc[i].1 > 0.0 {
                    let np = acc[i].0 / acc[i].1;
                    moved = moved.max((np - self.pos[i]).abs());
                    self.pos[i] = 0.5 * self.pos[i] + 0.5 * np;
                }
            }
            if moved < 1e-6 {
                break;
            }
        }
        // keep each timeline anchored where it was (the average move is arbitrary)
    }
}

/// Sync every clip against the reference recordings (or, with none, the cameras with each
/// other).
pub fn sync(tools: &Tools, clips: &[PathBuf], references: &[PathBuf], cancel: &AtomicBool, progress: &mut dyn FnMut(Progress)) -> Result<SyncReport, Error> {
    let abs = |p: &PathBuf| std::fs::canonicalize(p).unwrap_or_else(|_| p.clone());
    let clips: Vec<PathBuf> = clips.iter().map(abs).collect();
    let references: Vec<PathBuf> = references.iter().map(abs).collect();
    let nr = references.len();
    let all: Vec<PathBuf> = references.iter().chain(clips.iter()).cloned().collect();
    let n = all.len();
    let total = n + 4;
    let cancelled = || cancel.load(Ordering::Relaxed);

    // 1. Listen to everything (two at a time: ffmpeg does the decoding).
    let mut prints: Vec<Option<Result<Fingerprint, Error>>> = (0..n).map(|_| None).collect();
    {
        let next = std::sync::atomic::AtomicUsize::new(0);
        let done = std::sync::atomic::AtomicUsize::new(0);
        let slots: Vec<std::sync::Mutex<Option<Result<Fingerprint, Error>>>> = (0..n).map(|_| std::sync::Mutex::new(None)).collect();
        let workers = std::thread::available_parallelism().map(|p| p.get()).unwrap_or(2).clamp(2, 4);
        std::thread::scope(|s| {
            for _ in 0..workers {
                s.spawn(|| loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    if i >= n || cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    let r = fingerprint(tools, &all[i], cancel);
                    *slots[i].lock().unwrap() = Some(r);
                    done.fetch_add(1, Ordering::SeqCst);
                });
            }
            loop {
                let d = done.load(Ordering::SeqCst);
                let k = next.load(Ordering::SeqCst).min(n.saturating_sub(1));
                progress(Progress { step: format!("Listening to {}", ffmpeg::file_name(&all[k])), done: d, total });
                if d >= n || cancel.load(Ordering::Relaxed) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(150));
            }
        });
        for (i, s) in slots.into_iter().enumerate() {
            prints[i] = s.into_inner().unwrap();
        }
    }
    if cancelled() {
        return Err(Error::Cancelled);
    }
    // a recorder file that can't be read is an error; a clip that can't is just left out
    for i in 0..nr {
        if let Some(Err(e)) = &prints[i] {
            return Err(Error::Other(e.to_string()));
        }
    }
    let fps: Vec<Option<&Fingerprint>> = prints.iter().map(|p| p.as_ref().and_then(|r| r.as_ref().ok())).collect();
    let ok: Vec<usize> = (0..n).filter(|&i| fps[i].is_some()).collect();
    let floors: Vec<f32> = (0..n).map(|i| fps[i].map(energy_floor).unwrap_or(0.0)).collect();
    let is_ref: Vec<bool> = (0..n).map(|i| i < nr).collect();
    let dev: Vec<String> = (0..n).map(|i| fps[i].map(|f| device_key(f, is_ref[i])).unwrap_or_else(|| format!("?{i}"))).collect();

    // 2. Every pair that could have heard the same moment: candidate positions from both
    //    fingerprints, each checked on the waveforms.
    let mut pairs: Vec<(usize, usize)> = Vec::new();
    for (x, &a) in ok.iter().enumerate() {
        for &b in &ok[x + 1..] {
            if is_ref[a] && is_ref[b] {
                continue; // recorder files are joined through the cameras, or by their clock
            }
            pairs.push((a, b));
        }
    }
    let min_ov_s = 5.0;
    let check_pair = |a: usize, b: usize| -> Vec<Link> {
        let (fa, fb) = (fps[a].unwrap(), fps[b].unwrap());
        let min_ov = ((min_ov_s * FEAT_RATE) as usize).min(fa.feat.len().min(fb.feat.len()) * 9 / 10).max(150);
        let mut lags: Vec<f64> = Vec::new();
        for c in coarse_peaks(&fa.feat, &fb.feat, min_ov, 3) {
            if c.score >= 0.12 {
                lags.push(c.lag as f64 / FEAT_RATE);
            }
        }
        for h in crate::landmarks::top_lags(&fa.marks, &fb.marks, 3) {
            if h.count >= 5 {
                let o = h.offset_secs();
                if lags.iter().all(|l| (l - o).abs() > 0.08) {
                    lags.push(o);
                }
            }
        }
        lags.iter().filter_map(|&lag| verify(fa, fb, (floors[a], floors[b]), a, b, lag, 0.12)).collect()
    };
    let mut links: Vec<Link> = Vec::new();
    {
        use rayon::prelude::*;
        let chunk = 24;
        for (ci, ch) in pairs.chunks(chunk).enumerate() {
            if cancelled() {
                return Err(Error::Cancelled);
            }
            progress(Progress { step: format!("Comparing recordings ({} of {} pairs)", (ci * chunk).min(pairs.len()), pairs.len()), done: n, total });
            let found: Vec<Link> = ch.par_iter().flat_map_iter(|&(a, b)| check_pair(a, b)).collect();
            links.extend(found);
        }
    }
    if let Some(f) = std::env::var_os("JOSHGRADE_LINKS") {
        let rows: Vec<serde_json::Value> = links
            .iter()
            .map(|l| serde_json::json!({"a": all[l.a].to_string_lossy(), "b": all[l.b].to_string_lossy(), "offset": l.offset, "slope": l.slope, "good": l.good, "checked": l.checked, "sharp": l.sharp, "overlap": l.overlap}))
            .collect();
        let _ = std::fs::write(f, serde_json::to_string(&rows).unwrap_or_default());
    }
    if std::env::var_os("JOSHGRADE_DEBUG").is_some() {
        for l in &links {
            eprintln!("  [link] {} <- {} off {:+.3} good {}/{} sharp {:.1} ov {:.0}s slope {:+.1}ppm", ffmpeg::file_name(&all[l.a]), ffmpeg::file_name(&all[l.b]), l.offset, l.good, l.checked, l.sharp, l.overlap, l.slope * 1e6);
        }
    }

    // Clips that look like one camera (same folder, name, format) but clearly overlap in time,
    // where their clocks agree (or say nothing), came from two devices (two phones in one
    // folder): treat each as its own device.
    let mut dev = dev;
    {
        let mut shared: std::collections::HashSet<String> = Default::default();
        for l in &links {
            if dev[l.a] != dev[l.b] || !(l.good >= 3 && l.frac() >= 0.6) {
                continue;
            }
            let clocks_ok = match (fps[l.a].and_then(|f| f.info.start_epoch), fps[l.b].and_then(|f| f.info.start_epoch)) {
                (Some(x), Some(y)) => ((y - x) - l.offset).abs() <= 3.0,
                _ => true,
            };
            if clocks_ok {
                shared.insert(dev[l.a].clone());
            }
        }
        for i in 0..n {
            if shared.contains(&dev[i]) {
                dev[i] = format!("{}#{i}", dev[i]);
            }
        }
        // a link between two clips of one camera is impossible: drop it
        links.retain(|l| dev[l.a] != dev[l.b]);
    }

    // Faint links (an echoey room, a far camera) back each other up when the two cameras'
    // clocks agree: each says "camera B's clock is X s ahead of camera A's", and chance matches
    // would say random things. Three or more faint links that agree are trusted.
    {
        let mut groups: std::collections::HashMap<(String, String), Vec<(f64, usize)>> = Default::default();
        for (k, l) in links.iter().enumerate() {
            if l.solid() || l.good < 2 || l.sharp < 5.0 {
                continue;
            }
            let (Some(ea), Some(eb)) = (fps[l.a].and_then(|f| f.info.start_epoch), fps[l.b].and_then(|f| f.info.start_epoch)) else { continue };
            groups.entry((dev[l.a].clone(), dev[l.b].clone())).or_default().push(((eb - ea) - l.offset, k));
        }
        let mut boost: Vec<usize> = Vec::new();
        for (_, v) in groups {
            for &(x, _) in &v {
                let near: Vec<usize> = v.iter().filter(|(y, _)| (y - x).abs() <= 2.0).map(|&(_, k)| k).collect();
                // different clips, not one pair seen twice
                let mut clips: Vec<usize> = near.iter().flat_map(|&k| [links[k].a, links[k].b]).collect();
                clips.sort();
                clips.dedup();
                if near.len() >= 3 && clips.len() >= 4 {
                    boost.extend(near);
                }
            }
        }
        boost.sort();
        boost.dedup();
        for k in boost {
            // look wider around a faint link: the real lock may be a little way off
            let l = links[k].clone();
            if let Some(mut w) = verify(fps[l.a].unwrap(), fps[l.b].unwrap(), (floors[l.a], floors[l.b]), l.a, l.b, l.offset, 0.6) {
                if w.good >= 2 && w.sharp >= 5.0 {
                    w.boost = true;
                    links[k] = w;
                }
            }
        }
    }

    // 3. Build the timelines, strongest link first.
    let mut g = Graph {
        seq: all.iter().map(|p| seq_num(p)).collect(),
        comp: (0..n).collect(),
        pos: vec![0.0; n],
        dev: dev.clone(),
        dur: (0..n).map(|i| fps[i].map(|f| f.info.duration).unwrap_or(0.0)).collect(),
        epoch: (0..n).map(|i| fps[i].and_then(|f| f.info.start_epoch)).collect(),
        video: (0..n).map(|i| fps[i].map(|f| f.info.has_video).unwrap_or(false)).collect(),
        is_ref: is_ref.clone(),
        used: Vec::new(),
        how: vec![None; n],
    };
    progress(Progress { step: "Lining everything up".into(), done: n + 1, total });
    links.sort_by(|x, y| y.strength().partial_cmp(&x.strength()).unwrap());
    // solid links first (several passes: a link refused by the clock may fit once more is known)
    for _ in 0..3 {
        let mut any = false;
        for l in links.iter().filter(|l| l.solid()) {
            any |= g.offer(l, false);
        }
        if !any {
            break;
        }
    }
    // then single-window links (very short overlaps), only where nothing contradicts them
    for l in links.iter().filter(|l| !l.solid() && l.single()) {
        g.offer(l, true);
    }

    // 4. Timelines against each other: a whole group of cameras is a longer, clearer
    //    recording than any one clip. Compare each timeline's combined loudness pattern with
    //    every recording outside it and verify through the members that overlap.
    progress(Progress { step: "Searching harder".into(), done: n + 2, total });
    for _round in 0..2 {
        let mut joined = false;
        let comps: Vec<usize> = {
            let mut c: Vec<usize> = ok.iter().map(|&i| g.comp[i]).collect();
            c.sort();
            c.dedup();
            c
        };
        for &c in &comps {
            if cancelled() {
                return Err(Error::Cancelled);
            }
            let mem = g.members(c);
            if mem.len() < 2 {
                continue;
            }
            let t0 = mem.iter().map(|&i| g.pos[i]).fold(f64::MAX, f64::min);
            let t1 = mem.iter().map(|&i| g.pos[i] + g.dur[i]).fold(f64::MIN, f64::max);
            let len = ((t1 - t0) * FEAT_RATE) as usize + 1;
            let mut track = vec![0f32; len];
            let mut cnt = vec![0u16; len];
            for &i in &mem {
                let f = fps[i].unwrap();
                let s = ((g.pos[i] - t0) * FEAT_RATE).round() as i64;
                for (k, v) in f.feat.iter().enumerate() {
                    let j = s + k as i64;
                    if j >= 0 && (j as usize) < len {
                        track[j as usize] += v;
                        cnt[j as usize] += 1;
                    }
                }
            }
            for k in 0..len {
                if cnt[k] > 1 {
                    track[k] /= cnt[k] as f32;
                }
            }
            for &u in &ok {
                if g.comp[u] == c {
                    continue;
                }
                let fu = fps[u].unwrap();
                let min_ov = ((min_ov_s * FEAT_RATE) as usize).min(fu.feat.len() * 9 / 10).max(150);
                for cand in coarse_peaks(&track, &fu.feat, min_ov, 3) {
                    if cand.score < 0.1 || g.comp[u] == c {
                        continue;
                    }
                    let tl = t0 + cand.lag as f64 / FEAT_RATE; // u's start on c's timeline
                    // verify against each member that overlaps u there
                    let mut ls: Vec<Link> = Vec::new();
                    for &v in &mem {
                        if dev[v] == dev[u] || (is_ref[v] && is_ref[u]) {
                            continue;
                        }
                        let lag = tl - g.pos[v];
                        if lag + g.dur[u] < 2.0 || lag > g.dur[v] - 2.0 {
                            continue;
                        }
                        if let Some(l) = verify(fps[v].unwrap(), fu, (floors[v], floors[u]), v, u, lag, 0.15) {
                            ls.push(l);
                        }
                    }
                    ls.sort_by(|x, y| y.strength().partial_cmp(&x.strength()).unwrap());
                    // members must agree with each other about where u goes
                    let Some(best) = ls.first().cloned() else { continue };
                    let at = g.pos[best.a] + best.offset;
                    let agree: Vec<&Link> = ls.iter().filter(|l| (g.pos[l.a] + l.offset - at).abs() <= 0.03).collect();
                    let good: usize = agree.iter().map(|l| l.good).sum();
                    let checked: usize = ls.iter().map(|l| l.checked).sum();
                    let sharp = agree.iter().map(|l| l.sharp * l.good as f32).sum::<f32>() / good.max(1) as f32;
                    let merged = Link { a: best.a, b: u, offset: best.offset, slope: best.slope, good, checked, sharp, overlap: agree.iter().map(|l| l.overlap).sum(), boost: false };
                    if merged.solid() && g.offer(&merged, false) {
                        for l in agree.iter().skip(1) {
                            g.used.push((*l).clone());
                        }
                        joined = true;
                    }
                }
            }
        }
        if !joined {
            break;
        }
    }

    // 5. Clips still on their own: look again near where their camera's clock puts them, then
    //    (if the clock is trustworthy) place them by it.
    progress(Progress { step: "Checking camera clocks".into(), done: n + 3, total });
    let mut by_clock: Vec<bool> = vec![false; n];
    for &u in &ok {
        if cancelled() {
            return Err(Error::Cancelled);
        }
        if g.members(g.comp[u]).len() > 1 || is_ref[u] {
            continue;
        }
        let Some(eu) = g.epoch[u] else { continue };
        // timelines holding other clips of this camera, with a trustworthy clock
        let mut options: Vec<(usize, f64)> = Vec::new(); // (timeline, predicted position)
        let comps: std::collections::BTreeSet<usize> = ok.iter().map(|&i| g.comp[i]).filter(|&c| c != g.comp[u]).collect();
        for c in comps {
            // only timelines that sound has built (a lone clip is no timeline to join)
            let mem = g.members(c);
            if mem.len() < 2 && !mem.iter().any(|&i| is_ref[i]) {
                continue;
            }
            if let Some((clk, conv)) = g.clock_of(c, &dev[u], 0.0) {
                let p = eu - clk - conv * g.dur[u];
                let mem = g.members(c);
                let t0 = mem.iter().map(|&i| g.pos[i]).fold(f64::MAX, f64::min);
                let t1 = mem.iter().map(|&i| g.pos[i] + g.dur[i]).fold(f64::MIN, f64::max);
                if p > t0 - 1800.0 && p < t1 + 1800.0 {
                    options.push((c, p));
                }
            }
        }
        let fu = fps[u].unwrap();
        let mut placed = false;
        for &(c, p) in &options {
            // a narrow search around the clock position
            let mut ls: Vec<Link> = Vec::new();
            for v in g.members(c) {
                if dev[v] == dev[u] {
                    continue;
                }
                let lag0 = p - g.pos[v];
                if lag0 + g.dur[u] < 2.0 || lag0 > g.dur[v] - 2.0 {
                    continue;
                }
                let fv = fps[v].unwrap();
                let l0 = ((lag0 - 15.0) * FEAT_RATE) as i64;
                let l1 = ((lag0 + 15.0) * FEAT_RATE) as i64;
                let min_ov = 150usize.min(fu.feat.len() * 9 / 10);
                for cand in coarse_near(&fv.feat, &fu.feat, l0, l1, min_ov, 3) {
                    if let Some(l) = verify(fv, fu, (floors[v], floors[u]), v, u, cand.lag as f64 / FEAT_RATE, 0.12) {
                        ls.push(l);
                    }
                }
            }
            ls.sort_by(|x, y| y.strength().partial_cmp(&x.strength()).unwrap());
            if let Some(l) = ls.first() {
                // near the clock, a clear lock in fewer windows is enough
                if (l.good >= 2 && l.sharp >= 6.0) || (l.good >= 1 && l.sharp >= 8.0) {
                    let pos_u = g.pos[l.a] + l.offset;
                    if (pos_u - p).abs() <= 16.0 && !g.clash(c, g.comp[u], pos_u - g.pos[u]) && g.offer(l, true) {
                        placed = true;
                        break;
                    }
                }
            }
        }
        if !placed {
            if let Some(&(c, p)) = options.first() {
                let shift = p - g.pos[u];
                if !g.clash(c, g.comp[u], shift) && !g.out_of_order(c, g.comp[u], shift) {
                    let cu = g.comp[u];
                    for i in 0..n {
                        if g.comp[i] == cu {
                            g.comp[i] = c;
                            g.pos[i] += shift;
                        }
                    }
                    by_clock[u] = true;
                    g.how[u] = Some("clock");
                }
            }
        }
    }
    if std::env::var_os("JOSHGRADE_DEBUG").is_some() {
        for l in &g.used {
            eprintln!("  [used] {} <- {} off {:+.3} good {}/{} sharp {:.1} boost {}", ffmpeg::file_name(&all[l.a]), ffmpeg::file_name(&all[l.b]), l.offset, l.good, l.checked, l.sharp, l.boost);
        }
    }
    g.refine();

    // 6. Clock drift per device from the long links (b's clock against a's).
    let devs: Vec<String> = {
        let mut d: Vec<String> = ok.iter().map(|&i| dev[i].clone()).collect();
        d.sort();
        d.dedup();
        d
    };
    let di = |k: &str| devs.iter().position(|d| d == k).unwrap();
    let mut rate = vec![0f64; devs.len()];
    let mut fixed = vec![false; devs.len()];
    for i in 0..nr {
        if fps[i].is_some() {
            fixed[di(&dev[i])] = true;
        }
    }
    {
        let long: Vec<&Link> = g.used.iter().filter(|l| l.slope != 0.0 && l.good >= 2).collect();
        for _ in 0..200 {
            let mut acc = vec![(0f64, 0f64); devs.len()];
            for l in &long {
                let (da, db) = (di(&dev[l.a]), di(&dev[l.b]));
                if da == db {
                    continue;
                }
                let w = l.overlap;
                acc[db].0 += w * (rate[da] + l.slope);
                acc[db].1 += w;
                acc[da].0 += w * (rate[db] - l.slope);
                acc[da].1 += w;
            }
            for k in 0..devs.len() {
                if acc[k].1 > 0.0 && !fixed[k] {
                    rate[k] = 0.5 * rate[k] + 0.5 * acc[k].0 / acc[k].1;
                }
            }
        }
    }

    // 7. Report: each timeline hangs on its recorder files (or, without one, its longest clip).
    let mut refs_out: Vec<usize> = (0..nr).filter(|&i| fps[i].is_some()).collect();
    let mut placed: Vec<Option<Match>> = vec![None; n];
    let mk = |fp: &Fingerprint, reference: Option<&Path>, offset: f64, drift: f64, score: f32, confidence: &str, overlap: f64| Match {
        clip: fp.path.to_string_lossy().into_owned(),
        reference: reference.map(|r| r.to_string_lossy().into_owned()),
        offset,
        drift_ppm: drift * 1e6,
        score,
        confidence: confidence.to_string(),
        overlap,
        envelope: envelope(&fp.energy),
        clip_info: fp.info.clone(),
    };
    let comps: std::collections::BTreeSet<usize> = ok.iter().map(|&i| g.comp[i]).collect();
    for c in comps {
        let mem = g.members(c);
        let recs: Vec<usize> = mem.iter().copied().filter(|&i| is_ref[i]).collect();
        let anchor: Vec<usize> = if !recs.is_empty() {
            recs
        } else if mem.len() >= 2 {
            // the anchor must be lined up by sound, never a clip placed by its camera's clock
            let root = *mem.iter().filter(|&&i| !by_clock[i]).max_by(|&&x, &&y| g.dur[x].partial_cmp(&g.dur[y]).unwrap()).unwrap_or(&mem[0]);
            refs_out.push(root);
            vec![root]
        } else {
            continue;
        };
        for &i in &mem {
            if is_ref[i] {
                continue;
            }
            // the anchor this clip overlaps most (or the nearest one)
            let r = *anchor
                .iter()
                .max_by(|&&x, &&y| {
                    let ov = |a: usize| (g.pos[i] + g.dur[i]).min(g.pos[a] + g.dur[a]) - g.pos[i].max(g.pos[a]);
                    ov(x).partial_cmp(&ov(y)).unwrap()
                })
                .unwrap();
            let fi = fps[i].unwrap();
            let drift = rate[di(&dev[i])] - rate[di(&dev[r])];
            let conf = if i == r { "high" } else { g.how[i].unwrap_or("low") };
            let score = if i == r { 1.0 } else if by_clock[i] { 0.0 } else {
                // how strongly this clip is tied in
                let s = g.used.iter().filter(|l| l.a == i || l.b == i).map(|l| l.sharp).fold(0f32, f32::max);
                (s / 40.0).min(1.0)
            };
            let ov = ((g.pos[i] + g.dur[i]).min(g.pos[r] + g.dur[r]) - g.pos[i].max(g.pos[r])).max(0.0);
            placed[i] = Some(mk(fi, Some(&fps[r].unwrap().path), g.pos[i] - g.pos[r], drift, score, conf, ov));
        }
    }

    // where each anchor sits on the one shared timeline: timelines in order, by the clocks of
    // the devices they share where known
    let mut matches = Vec::new();
    for i in nr..n {
        match (&placed[i], &prints[i]) {
            (Some(m), _) => matches.push(m.clone()),
            (None, Some(Ok(fp))) => matches.push(mk(fp, None, 0.0, 0.0, 0.0, "none", 0.0)),
            _ => matches.push(Match {
                clip: all[i].to_string_lossy().into_owned(),
                reference: None,
                offset: 0.0,
                drift_ppm: 0.0,
                score: 0.0,
                confidence: "none".into(),
                overlap: 0.0,
                clip_info: ffmpeg::probe(tools, &all[i]).unwrap_or_default(),
                envelope: vec![],
            }),
        }
    }
    let references: Vec<Reference> = refs_out.iter().map(|&i| {
        let r = fps[i].unwrap();
        Reference { path: r.path.to_string_lossy().into_owned(), info: r.info.clone(), envelope: envelope(&r.energy) }
    }).collect();
    let positions = layout(&g, &refs_out, &references, &matches);
    progress(Progress { step: "Done".into(), done: total, total });
    Ok(SyncReport { references, matches, positions })
}

/// Timeline position of each reference: references in one timeline keep their synced
/// distances; separate timelines are put in order by a shared device clock where there is
/// one, otherwise one after another.
fn layout(g: &Graph, refs: &[usize], references: &[Reference], matches: &[Match]) -> Vec<f64> {
    // timelines that hold a reference
    let mut tl: Vec<usize> = refs.iter().map(|&r| g.comp[r]).collect();
    tl.sort();
    tl.dedup();
    if tl.is_empty() {
        return vec![0.0; refs.len()];
    }
    // place timelines: first the one with the earliest clock, others relative to it by any
    // device clock they share; leftovers by the old file-time rule, after the others
    let mut off: std::collections::HashMap<usize, f64> = Default::default();
    let start = |c: usize| -> f64 { g.members(c).iter().map(|&i| g.pos[i]).fold(f64::MAX, f64::min) };
    let end = |c: usize, o: f64| -> f64 { g.members(c).iter().map(|&i| g.pos[i] + g.dur[i] + o).fold(f64::MIN, f64::max) };
    off.insert(tl[0], -start(tl[0]));
    let mut changed = true;
    while changed {
        changed = false;
        for &c in &tl {
            if off.contains_key(&c) {
                continue;
            }
            let known: Vec<(usize, f64)> = off.iter().map(|(&k, &v)| (k, v)).collect();
            'k: for (k, ok_) in known {
                let devs: std::collections::BTreeSet<String> = g.members(c).into_iter().map(|i| g.dev[i].clone()).collect();
                for d in devs {
                    if let (Some(x), Some(y)) = (g.clock_of(k, &d, ok_), g.clock_of(c, &d, 0.0)) {
                        if x.1 == y.1 {
                            // same device clock: position in c + o = position in k timeline
                            let o = y.0 - x.0;
                            off.insert(c, o);
                            changed = true;
                            break 'k;
                        }
                    }
                }
            }
        }
    }
    // the rest go after everything placed so far
    let mut tail = tl.iter().filter(|c| off.contains_key(c)).map(|&c| end(c, off[&c])).fold(f64::MIN, f64::max);
    for &c in &tl {
        if !off.contains_key(&c) {
            let o = tail + 10.0 - start(c);
            off.insert(c, o);
            tail = end(c, o);
        }
    }
    let mut pos: Vec<f64> = refs.iter().map(|&r| g.pos[r] + off[&g.comp[r]]).collect();
    // include clips that start before their reference when shifting to 0
    let mut lo = f64::MAX;
    for (k, r) in references.iter().enumerate() {
        lo = lo.min(pos[k]);
        for m in matches.iter().filter(|m| m.reference.as_deref() == Some(r.path.as_str())) {
            lo = lo.min(pos[k] + m.offset);
        }
    }
    if lo.is_finite() {
        for p in pos.iter_mut() {
            *p -= lo;
        }
    }
    pos
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn file_numbers() {
        let n = |s: &str| seq_num(Path::new(s));
        assert_eq!(n("A001C0007.MP4"), Some((7, 0)));
        assert_eq!(n("IMG_4012.MOV"), Some((4012, 0)));
        assert_eq!(n("ZOOM0003.WAV"), Some((3, 0)));
        assert_eq!(n("GX020123.MP4"), Some((123, 2)));
        assert!(n("GX010124.MP4") > n("GX020123.MP4"));
        assert_eq!(n("interview.mov"), None);
    }
}
