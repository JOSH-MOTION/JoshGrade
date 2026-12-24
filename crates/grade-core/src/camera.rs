//! "Camera look" for RAW files.
//!
//! A RAW file developed with no styling looks flat, dark and grey next to the camera's own
//! JPEG — the camera applies a tone curve and its colour style (Canon Picture Style, Nikon
//! Picture Control, Sony Creative Look…). Every RAW file carries that JPEG inside it, so we
//! measure the camera's rendering from it and apply the same curve and colour to the RAW
//! data. The result looks like the camera's picture but keeps the RAW's highlight and
//! shadow detail. Without a usable preview, a standard camera-like curve is used.

use crate::color::luma;
use image::DynamicImage;
use rayon::prelude::*;

const N: usize = 128;
/// Curve input range (display-encoded; RAW values above 1 are highlight headroom).
const XMAX: f32 = 1.6;

/// JoshGrade Standard's fixed base curve (N+1 points on 0..XMAX).
const STANDARD_CURVE: [f32; N + 1] = [0.0000, 0.0302, 0.0385, 0.0476, 0.0581, 0.0698, 0.0830, 0.0981, 0.1151, 0.1329, 0.1516, 0.1713, 0.1922, 0.2140, 0.2370, 0.2605, 0.2839, 0.3077, 0.3321, 0.3567, 0.3817, 0.4068, 0.4316, 0.4567, 0.4816, 0.5057, 0.5296, 0.5529, 0.5754, 0.5969, 0.6177, 0.6383, 0.6585, 0.6784, 0.6973, 0.7149, 0.7314, 0.7471, 0.7615, 0.7753, 0.7886, 0.8006, 0.8120, 0.8229, 0.8334, 0.8436, 0.8533, 0.8620, 0.8701, 0.8779, 0.8858, 0.8933, 0.9004, 0.9070, 0.9129, 0.9185, 0.9240, 0.9292, 0.9342, 0.9389, 0.9432, 0.9472, 0.9508, 0.9542, 0.9573, 0.9600, 0.9626, 0.9650, 0.9672, 0.9691, 0.9709, 0.9724, 0.9738, 0.9748, 0.9757, 0.9763, 0.9770, 0.9777, 0.9784, 0.9791, 0.9797, 0.9803, 0.9808, 0.9812, 0.9817, 0.9821, 0.9826, 0.9830, 0.9835, 0.9839, 0.9843, 0.9847, 0.9851, 0.9855, 0.9860, 0.9864, 0.9868, 0.9872, 0.9876, 0.9880, 0.9884, 0.9888, 0.9893, 0.9897, 0.9901, 0.9905, 0.9909, 0.9913, 0.9917, 0.9922, 0.9926, 0.9930, 0.9934, 0.9938, 0.9942, 0.9946, 0.9950, 0.9955, 0.9959, 0.9963, 0.9967, 0.9971, 0.9975, 0.9979, 0.9982, 0.9985, 0.9988, 0.9990, 1.0000];

#[derive(Debug, Clone)]
pub struct CameraLook {
    /// Output brightness for N+1 evenly spaced input brightnesses on 0..XMAX.
    curve: Vec<f32>,
    /// Colour matrix applied after the curve.
    m: [[f32; 3]; 3],
    /// Local brightening the camera did on top of its curve (Canon Auto Lighting Optimizer,
    /// Nikon Active D-Lighting, lens shading correction): a smooth gain on the curve's input,
    /// GW×GH cells over the frame. Empty = none.
    gain: Vec<f32>,
    /// The camera's colour character by hue (like the hue/saturation table in an Adobe DCP
    /// profile): for HB hues × CB colourfulness levels, a hue turn (degrees) and a chroma
    /// scale, in OKLCh. This is what makes skin, sky and foliage come out the camera's way;
    /// a 3×3 matrix alone can't. Empty = none.
    hsm: Vec<[f32; 2]>,
    /// Roll bright colours toward white channel by channel (JoshGrade Standard), instead of
    /// scaling them and clipping — keeps hue in the highlights and avoids peach/cyan blotches.
    soft_highlights: bool,
}

const GW: usize = 16;
const HB: usize = 36;
const CB: usize = 4;
/// chroma bin centres (OKLab chroma)
const CC: [f32; CB] = [0.03, 0.07, 0.12, 0.19];
const GH: usize = 12;

impl CameraLook {
    /// A typical camera rendering (gentle S-curve, a little more colour).
    pub fn standard() -> Self {
        let curve = (0..=N)
            .map(|i| {
                let x = i as f32 / N as f32 * XMAX;
                if x <= 1.0 {
                    // lift mids slightly, S-shape, soft shoulder
                    let y = x + 0.30 * x * (1.0 - x) * (1.0 - 0.6 * x);
                    let y = y + 0.18 * (y - y * y) * (y - 0.5) * 4.0 * 0.5;
                    y.clamp(0.0, 1.0) * 0.97
                } else {
                    0.97 + 0.03 * ((x - 1.0) / (XMAX - 1.0)).min(1.0)
                }
            })
            .collect();
        let s = 1.18; // saturation
        let (a, b) = ((1.0 + 2.0 * s) / 3.0, (1.0 - s) / 3.0);
        CameraLook { curve, m: [[a, b, b], [b, a, b], [b, b, a]], gain: Vec::new(), hsm: Vec::new(), soft_highlights: false }
    }

    /// The fitted curve, matrix and hue/chroma table as JSON (for building fixed profiles).
    pub fn dump(&self) -> String {
        format!("{{\"curve\":{:?},\"m\":{:?},\"hsm\":{:?}}}", self.curve, self.m, self.hsm)
    }

    /// JoshGrade Standard: one fixed rendering for every photo and every camera. Colour comes
    /// only from the camera maker's colour matrices (colorimetric, see raw2) — nothing is
    /// learned from the in-camera JPEG, so there is no Picture Style, no Auto Lighting
    /// Optimizer and no per-photo variation. The tone curve is a smooth, fixed base curve
    /// (typical camera brightness for RAW data), with a light, even lift in colourfulness.
    pub fn joshgrade_standard() -> Self {
        let curve: Vec<f32> = STANDARD_CURVE.to_vec();
        let s = 1.08;
        let (a, b) = ((1.0 + 2.0 * s) / 3.0, (1.0 - s) / 3.0);
        CameraLook { curve, m: [[a, b, b], [b, a, b], [b, b, a]], gain: Vec::new(), hsm: Vec::new(), soft_highlights: true }
    }

    fn curve_at(&self, x: f32) -> f32 {
        let f = (x.max(0.0) / XMAX * N as f32).min(N as f32);
        let i = (f as usize).min(N - 1);
        let t = f - i as f32;
        self.curve[i] * (1.0 - t) + self.curve[i + 1] * t
    }

    #[inline]
    fn map(&self, p: [f32; 3]) -> [f32; 3] {
        self.map_g(p, 1.0)
    }

    /// `g` scales the brightness going into the curve (the local gain).
    #[inline]
    fn map_g(&self, p: [f32; 3], g: f32) -> [f32; 3] {
        let y = luma(p).max(0.0);
        let k = if y > 1e-5 { self.curve_at(y * g) / y } else { g };
        let mut q = p.map(|v| v.max(0.0) * k);
        if self.soft_highlights {
            // from the upper mids up, blend into a per-channel curve: brights converge on
            // white smoothly with their hue kept, nothing clips on one channel first
            let yo = y * k;
            let t = ((yo - 0.55) / 0.4).clamp(0.0, 1.0);
            let t = t * t * (3.0 - 2.0 * t);
            if t > 0.0 {
                let pc = p.map(|v| self.curve_at(v.max(0.0) * g));
                // keep the same brightness as the ratio-preserving result
                let ypc = luma(pc).max(1e-5);
                let pc = pc.map(|v| v * (yo / ypc).min(1.0 / pc.iter().cloned().fold(1e-5, f32::max)));
                q = [0, 1, 2].map(|i| q[i] * (1.0 - t) + pc[i] * t);
            }
        }
        let m = &self.m;
        [0, 1, 2].map(|r| (m[r][0] * q[0] + m[r][1] * q[1] + m[r][2] * q[2]).clamp(0.0, 1.0))
    }

    /// Hue/chroma character, at one point of the table (bilinear, hue wraps around).
    fn hsm_at(&self, hue_deg: f32, c: f32) -> [f32; 2] {
        let hf = (hue_deg.rem_euclid(360.0)) / (360.0 / HB as f32) - 0.5;
        let h0 = hf.floor().rem_euclid(HB as f32) as usize;
        let h1 = (h0 + 1) % HB;
        let th = hf - hf.floor();
        let mut ci = 0;
        while ci + 1 < CB - 1 && c > CC[ci + 1] {
            ci += 1;
        }
        let tc = ((c - CC[ci]) / (CC[ci + 1] - CC[ci])).clamp(0.0, 1.0);
        let g = |h: usize, k: usize| self.hsm[h * CB + k];
        let mut o = [0f32; 2];
        for i in 0..2 {
            let a = g(h0, ci)[i] * (1.0 - th) + g(h1, ci)[i] * th;
            let b = g(h0, ci + 1)[i] * (1.0 - th) + g(h1, ci + 1)[i] * th;
            o[i] = a * (1.0 - tc) + b * tc;
        }
        o
    }

    #[inline]
    fn character(&self, q: [f32; 3]) -> [f32; 3] {
        if self.hsm.is_empty() {
            return q;
        }
        let lab = crate::color::oklab(q);
        let c = (lab[1] * lab[1] + lab[2] * lab[2]).sqrt();
        if c < 0.005 {
            return q;
        }
        let hue = lab[2].atan2(lab[1]).to_degrees();
        let [dh, sc] = self.hsm_at(hue, c);
        // fade in from grey so neutrals stay neutral
        let fade = ((c - 0.005) / 0.02).clamp(0.0, 1.0);
        let (dh, sc) = (dh * fade, 1.0 + (sc - 1.0) * fade);
        let nh = (hue + dh).to_radians();
        let nc = c * sc;
        crate::color::oklch_in_gamut(lab[0], nc, nh)
    }

    /// Apply to an interleaved RGB display-encoded buffer (w×h), in place.
    pub fn apply(&self, flat: &mut [f32], w: usize, h: usize) {
        if self.gain.is_empty() || w == 0 || h == 0 {
            flat.par_chunks_mut(3).for_each(|c| {
                let o = self.character(self.map([c[0], c[1], c[2]]));
                c.copy_from_slice(&o);
            });
            return;
        }
        flat.par_chunks_mut(w * 3).enumerate().for_each(|(y, row)| {
            let fy = (y as f32 + 0.5) / h as f32;
            for (x, c) in row.chunks_mut(3).enumerate() {
                let g = self.gain_at((x as f32 + 0.5) / w as f32, fy);
                let o = self.character(self.map_g([c[0], c[1], c[2]], g));
                c.copy_from_slice(&o);
            }
        });
    }

    /// Smooth (bilinear) gain at a point given as fractions of the frame.
    fn gain_at(&self, fx: f32, fy: f32) -> f32 {
        let gx = (fx * GW as f32 - 0.5).clamp(0.0, (GW - 1) as f32);
        let gy = (fy * GH as f32 - 0.5).clamp(0.0, (GH - 1) as f32);
        let (x0, y0) = (gx as usize, gy as usize);
        let (x1, y1) = ((x0 + 1).min(GW - 1), (y0 + 1).min(GH - 1));
        let (tx, ty) = (gx - x0 as f32, gy - y0 as f32);
        let g = |x: usize, y: usize| self.gain[y * GW + x];
        (g(x0, y0) * (1.0 - tx) + g(x1, y0) * tx) * (1.0 - ty) + (g(x0, y1) * (1.0 - tx) + g(x1, y1) * tx) * ty
    }
}

/// Area-average an interleaved RGB buffer down to `sw`×`sh`.
fn shrink(flat: &[f32], w: usize, h: usize, sw: usize, sh: usize) -> Vec<[f32; 3]> {
    (0..sw * sh)
        .into_par_iter()
        .map(|i| {
            let (x, y) = (i % sw, i / sw);
            let (x0, x1) = (x * w / sw, ((x + 1) * w / sw).max(x * w / sw + 1));
            let (y0, y1) = (y * h / sh, ((y + 1) * h / sh).max(y * h / sh + 1));
            let mut a = [0f32; 3];
            let step = ((x1 - x0) / 4).max(1);
            let mut n = 0.0;
            for yy in (y0..y1).step_by(step) {
                for xx in (x0..x1).step_by(step) {
                    let j = (yy * w + xx) * 3;
                    for c in 0..3 {
                        a[c] += flat[j + c];
                    }
                    n += 1.0;
                }
            }
            a.map(|v| v / n)
        })
        .collect()
}

fn solve3(a: [[f64; 3]; 3], b: [f64; 3]) -> Option<[f64; 3]> {
    let det = |m: [[f64; 3]; 3]| m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0]) + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    let d = det(a);
    if d.abs() < 1e-12 {
        return None;
    }
    let mut out = [0.0; 3];
    for k in 0..3 {
        let mut m = a;
        for r in 0..3 {
            m[r][k] = b[r];
        }
        out[k] = det(m) / d;
    }
    Some(out)
}

/// Measure the camera's rendering from its JPEG. `flat` = the RAW developed to display
/// values (interleaved RGB, w×h, same orientation as the sensor).
pub fn fit(flat: &[f32], w: usize, h: usize, preview: &DynamicImage) -> Option<CameraLook> {
    let (pw, ph) = (preview.width() as usize, preview.height() as usize);
    // Same framing? (allow small crop differences)
    if pw < 64 || ((pw as f32 / ph as f32) / (w as f32 / h as f32) - 1.0).abs() > 0.03 {
        return None;
    }
    let sw = 360.min(pw);
    let sh = (sw as f32 * h as f32 / w as f32).round() as usize;
    let raw = shrink(flat, w, h, sw, sh);
    let pv = preview.resize_exact(sw as u32, sh as u32, image::imageops::FilterType::Triangle).to_rgb32f();
    let jpg: Vec<[f32; 3]> = pv.pixels().map(|p| [p.0[0], p.0[1], p.0[2]]).collect();

    // 1. brightness curve: median camera brightness for each RAW brightness
    let mut bins: Vec<Vec<f32>> = vec![vec![]; N + 1];
    for (r, j) in raw.iter().zip(&jpg) {
        let (yr, yj) = (luma(*r), luma(*j));
        // clipped in the JPEG: says nothing about the curve
        if yr <= 0.0 || j.iter().cloned().fold(0.0, f32::max) >= 0.985 {
            continue;
        }
        let i = ((yr / XMAX) * N as f32).round().clamp(0.0, N as f32) as usize;
        bins[i].push(yj);
    }
    let mut pts: Vec<(usize, f32)> = vec![(0, 0.0)];
    for (i, b) in bins.iter_mut().enumerate().skip(1) {
        if b.len() >= 6 {
            let k = b.len() / 2;
            let med = *b.select_nth_unstable_by(k, |a, c| a.partial_cmp(c).unwrap()).1;
            pts.push((i, med));
        }
    }
    if pts.len() < 12 {
        return None;
    }
    // monotone
    for k in 1..pts.len() {
        if pts[k].1 < pts[k - 1].1 {
            pts[k].1 = pts[k - 1].1;
        }
    }
    // beyond the brightest measured point, roll smoothly up to white (keeps RAW highlight detail)
    let (li, ly) = *pts.last().unwrap();
    if li < N {
        pts.push((N, 1.0f32.max(ly)));
    }
    let mut curve = vec![0f32; N + 1];
    for win in pts.windows(2) {
        let ((i0, y0), (i1, y1)) = (win[0], win[1]);
        for i in i0..=i1 {
            let t = if i1 > i0 { (i - i0) as f32 / (i1 - i0) as f32 } else { 0.0 };
            curve[i] = y0 + (y1 - y0) * t;
        }
    }
    // light smoothing
    let c2 = curve.clone();
    for i in 1..N {
        curve[i] = (c2[i - 1] + 2.0 * c2[i] + c2[i + 1]) / 4.0;
    }
    let mut look = CameraLook { curve, m: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], gain: Vec::new(), hsm: Vec::new(), soft_highlights: false };

    // 2. colour: least-squares 3×3 matrix from curve-mapped RAW to the camera's colours
    let mut ata = [[0f64; 3]; 3];
    let mut atb = [[0f64; 3]; 3];
    let mut used = 0;
    for (r, j) in raw.iter().zip(&jpg) {
        let mx = j.iter().cloned().fold(0.0, f32::max);
        if mx >= 0.97 || mx <= 0.03 {
            continue;
        }
        let q = look.map(*r);
        for a in 0..3 {
            for b in 0..3 {
                ata[a][b] += (q[a] * q[b]) as f64;
                atb[a][b] += (q[a] * j[b]) as f64;
            }
        }
        used += 1;
    }
    if used < 500 {
        return None;
    }
    let mut m = [[0f32; 3]; 3];
    for out_c in 0..3 {
        let col = solve3(ata, [atb[0][out_c], atb[1][out_c], atb[2][out_c]])?;
        for k in 0..3 {
            m[out_c][k] = col[k] as f32;
        }
    }
    look.m = m;

    // 3. local brightening: in each cell, the input gain that makes our brightness match the
    //    camera's (median over the cell's unclipped pixels)
    let err_of = |look: &CameraLook| -> f32 {
        let mut err = 0.0;
        for (i, (r, j)) in raw.iter().zip(&jpg).enumerate() {
            let g = if look.gain.is_empty() { 1.0 } else { look.gain_at(((i % sw) as f32 + 0.5) / sw as f32, ((i / sw) as f32 + 0.5) / sh as f32) };
            let q = look.map_g(*r, g);
            err += (0..3).map(|c| (q[c] - j[c]).abs()).sum::<f32>() / 3.0;
        }
        err / raw.len() as f32
    };
    let base_err = err_of(&look);
    if base_err > 0.06 {
        return None;
    }
    let mut grid = vec![f32::NAN; GW * GH];
    for cy in 0..GH {
        for cx in 0..GW {
            let mut pix: Vec<(f32, f32)> = Vec::new(); // (our luma at gain 1 input, camera luma)
            let (x0, x1) = (cx * sw / GW, (cx + 1) * sw / GW);
            let (y0, y1) = (cy * sh / GH, (cy + 1) * sh / GH);
            for y in y0..y1 {
                for x in x0..x1 {
                    let (r, j) = (raw[y * sw + x], jpg[y * sw + x]);
                    let mx = j.iter().cloned().fold(0.0, f32::max);
                    if mx < 0.97 && mx > 0.04 && luma(r) > 0.01 {
                        pix.push((luma(r), luma(j)));
                    }
                }
            }
            if pix.len() < 20 {
                continue;
            }
            let target = {
                let mut v: Vec<f32> = pix.iter().map(|p| p.1).collect();
                let k = v.len() / 2;
                *v.select_nth_unstable_by(k, |a, b| a.partial_cmp(b).unwrap()).1
            };
            // bisect the gain (in stops) so the cell's median output matches
            let med_out = |g: f32| -> f32 {
                let mut v: Vec<f32> = pix.iter().map(|p| look.curve_at(p.0 * g)).collect();
                let k = v.len() / 2;
                *v.select_nth_unstable_by(k, |a, b| a.partial_cmp(b).unwrap()).1
            };
            let (mut lo, mut hi) = (-1.0f32, 1.0f32);
            for _ in 0..18 {
                let mid = (lo + hi) / 2.0;
                if med_out(2f32.powf(mid)) < target {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            grid[cy * GW + cx] = (lo + hi) / 2.0; // stops
        }
    }
    // fill cells with no data from their neighbours, then smooth (the camera's gain is smooth)
    for _ in 0..GW + GH {
        let g2 = grid.clone();
        for i in 0..GW * GH {
            if g2[i].is_nan() {
                let (x, y) = ((i % GW) as i64, (i / GW) as i64);
                let mut acc = (0.0, 0.0);
                for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                    let (nx, ny) = (x + dx, y + dy);
                    if nx >= 0 && ny >= 0 && nx < GW as i64 && ny < GH as i64 {
                        let v = g2[(ny as usize) * GW + nx as usize];
                        if !v.is_nan() {
                            acc.0 += v;
                            acc.1 += 1.0;
                        }
                    }
                }
                if acc.1 > 0.0 {
                    grid[i] = acc.0 / acc.1;
                }
            }
        }
    }
    if grid.iter().any(|v| v.is_nan()) {
        return Some(look);
    }
    for _ in 0..2 {
        let g2 = grid.clone();
        for i in 0..GW * GH {
            let (x, y) = (i % GW, i / GW);
            let mut acc = (2.0 * g2[i], 2.0);
            for (dx, dy) in [(-1i64, 0i64), (1, 0), (0, -1), (0, 1)] {
                let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                if nx >= 0 && ny >= 0 && nx < GW as i64 && ny < GH as i64 {
                    acc.0 += g2[ny as usize * GW + nx as usize];
                    acc.1 += 1.0;
                }
            }
            grid[i] = acc.0 / acc.1;
        }
    }
    // the curve already holds the camera's average brightness: keep only the local part
    let mean = grid.iter().sum::<f32>() / grid.len() as f32;
    let with_gain = CameraLook { gain: grid.iter().map(|s| 2f32.powf((s - mean).clamp(-0.8, 0.8))).collect(), ..look.clone() };
    // keep it only if it really brings us closer to the camera
    let best = if err_of(&with_gain) < base_err * 0.97 { with_gain } else { look };
    if crate::process::current() < 2 {
        return Some(best);
    }
    Some(fit_character(best, &raw, &jpg, sw, sh))
}

/// 4. The camera's colour character by hue: compare our colours with the camera's in OKLCh,
///    hue by hue (skin, sky, foliage…), and keep the median hue turn and chroma change.
fn fit_character(look: CameraLook, raw: &[[f32; 3]], jpg: &[[f32; 3]], sw: usize, sh: usize) -> CameraLook {
    let mut bins: Vec<Vec<(f32, f32)>> = vec![Vec::new(); HB * CB];
    for (i, (r, j)) in raw.iter().zip(jpg).enumerate() {
        let mx = j.iter().cloned().fold(0.0, f32::max);
        if mx >= 0.97 || mx <= 0.06 {
            continue;
        }
        let g = if look.gain.is_empty() { 1.0 } else { look.gain_at(((i % sw) as f32 + 0.5) / sw as f32, ((i / sw) as f32 + 0.5) / sh as f32) };
        let q = look.map_g(*r, g);
        let (a, b) = (crate::color::oklab(q), crate::color::oklab(*j));
        let (cq, cj) = ((a[1] * a[1] + a[2] * a[2]).sqrt(), (b[1] * b[1] + b[2] * b[2]).sqrt());
        if cq < 0.015 || cj < 0.01 {
            continue;
        }
        let (hq, hj) = (a[2].atan2(a[1]).to_degrees(), b[2].atan2(b[1]).to_degrees());
        let dh = (hj - hq + 540.0).rem_euclid(360.0) - 180.0;
        let hb = ((hq.rem_euclid(360.0)) / (360.0 / HB as f32)) as usize % HB;
        let mut cb = 0;
        while cb + 1 < CB && cq > (CC[cb] + CC[cb + 1]) / 2.0 {
            cb += 1;
        }
        bins[hb * CB + cb].push((dh, cj / cq));
    }
    let _ = sh;
    let med = |v: &mut Vec<f32>| {
        let k = v.len() / 2;
        *v.select_nth_unstable_by(k, |a, b| a.partial_cmp(b).unwrap()).1
    };
    let mut table: Vec<Option<[f32; 2]>> = bins
        .into_iter()
        .map(|b| {
            if b.len() < 25 {
                return None;
            }
            let mut dh: Vec<f32> = b.iter().map(|p| p.0).collect();
            let mut sc: Vec<f32> = b.iter().map(|p| p.1).collect();
            Some([med(&mut dh).clamp(-15.0, 15.0), med(&mut sc).clamp(0.7, 1.4)])
        })
        .collect();
    if table.iter().filter(|t| t.is_some()).count() < 6 {
        return look;
    }
    // hues the photo doesn't contain: no change (a neighbour's value would be a guess)
    for t in table.iter_mut() {
        if t.is_none() {
            *t = Some([0.0, 1.0]);
        }
    }
    let mut hsm: Vec<[f32; 2]> = table.into_iter().map(|t| t.unwrap()).collect();
    // smooth around the hue circle, so neighbouring hues move together (no banding)
    for _ in 0..2 {
        let prev = hsm.clone();
        for h in 0..HB {
            for c in 0..CB {
                let (l, r) = (prev[((h + HB - 1) % HB) * CB + c], prev[((h + 1) % HB) * CB + c]);
                let m = prev[h * CB + c];
                hsm[h * CB + c] = [(l[0] + 2.0 * m[0] + r[0]) / 4.0, (l[1] + 2.0 * m[1] + r[1]) / 4.0];
            }
        }
    }
    CameraLook { hsm, ..look }
}
