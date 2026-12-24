//! Process version 2: JoshGrade's own RAW develop stage (after demosaicing).
//!
//! What it does differently from the general-purpose developer underneath (rawler):
//!  - **Nothing is clipped.** White balance and the camera colour matrix are applied in floating
//!    point; values above white (highlight headroom) and outside sRGB (very saturated colours)
//!    are kept, then brought into range at the end with a soft highlight shoulder and a
//!    hue-preserving gamut compression, instead of being cut (which shifts hues and flattens
//!    highlights).
//!  - **Highlight reconstruction** in camera space: where the sensor clipped one or two
//!    channels, the missing value is rebuilt from the colour of nearby unclipped pixels. Where all
//!    three clipped there is no colour left to recover: those pixels become clean neutral white,
//!    and `Develop::clipped_pct` reports how much of the frame that is.
//!  - **Two-illuminant colour:** when the camera has colour matrices for both daylight (D65) and
//!    tungsten (A), the matrix is blended for the light the photo was taken in (as Adobe DNG
//!    processing does), instead of always using daylight.

use rayon::prelude::*;

/// Result of developing: linear sRGB primaries, already in 0..1 (shoulder and gamut done).
pub struct Develop {
    pub width: usize,
    pub height: usize,
    pub lin: Vec<f32>,
    /// Share of the frame (%) where all three channels clipped on the sensor (unrecoverable).
    pub clipped_pct: f32,
    /// Share of the frame (%) where one or two channels clipped and were rebuilt.
    pub rebuilt_pct: f32,
}

const SRGB_TO_XYZ: [[f32; 3]; 3] = [[0.4124564, 0.3575761, 0.1804375], [0.2126729, 0.7151522, 0.0721750], [0.0193339, 0.1191920, 0.9503041]];

fn mul3(a: &[[f32; 3]; 3], b: &[[f32; 3]; 3]) -> [[f32; 3]; 3] {
    let mut o = [[0f32; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            o[i][j] = (0..3).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    o
}

fn inv3(m: &[[f32; 3]; 3]) -> Option<[[f32; 3]; 3]> {
    let [[a, b, c], [d, e, f], [g, h, i]] = *m;
    let det = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
    if det.abs() < 1e-12 {
        return None;
    }
    let k = 1.0 / det;
    Some([
        [(e * i - f * h) * k, (c * h - b * i) * k, (b * f - c * e) * k],
        [(f * g - d * i) * k, (a * i - c * g) * k, (c * d - a * f) * k],
        [(d * h - e * g) * k, (b * g - a * h) * k, (a * e - b * d) * k],
    ])
}

fn mat(v: &[f32]) -> Option<[[f32; 3]; 3]> {
    if v.len() < 9 {
        return None;
    }
    Some([[v[0], v[1], v[2]], [v[3], v[4], v[5]], [v[6], v[7], v[8]]])
}

/// McCamy's approximation: correlated colour temperature from CIE xy.
fn cct(xyz: [f32; 3]) -> f32 {
    let s = xyz[0] + xyz[1] + xyz[2];
    if s <= 0.0 {
        return 5500.0;
    }
    let (x, y) = (xyz[0] / s, xyz[1] / s);
    let n = (x - 0.3320) / (0.1858 - y);
    (449.0 * n.powi(3) + 3525.0 * n.powi(2) + 6823.3 * n + 5520.33).clamp(2000.0, 12000.0)
}

/// Camera RGB (white-balanced) to linear sRGB, for the light of this photo.
pub fn camera_to_srgb(raw: &rawler::RawImage) -> Option<[[f32; 3]; 3]> {
    use rawler::imgop::xyz::Illuminant;
    let d65 = raw.color_matrix.get(&Illuminant::D65).and_then(|m| mat(m));
    let a = raw.color_matrix.get(&Illuminant::A).and_then(|m| mat(m));
    let any = || raw.color_matrix.values().next().and_then(|m| mat(m));
    let xyz2cam = match (d65, a) {
        (Some(d), Some(t)) => {
            // find the scene's colour temperature from the as-shot white balance, then blend
            // the two matrices in inverse temperature (mired), as DNG processing does
            let wb = raw.wb_coeffs;
            if wb[0].is_nan() || wb[1] <= 0.0 {
                d
            } else {
                let neutral = [1.0 / wb[0], 1.0 / wb[1], 1.0 / wb[2]];
                let mut m = d;
                for _ in 0..6 {
                    let xyz = inv3(&m).map(|inv| [0, 1, 2].map(|r| (0..3).map(|c| inv[r][c] * neutral[c]).sum::<f32>()))?;
                    let k = cct(xyz);
                    let f = ((1.0 / k - 1.0 / 6504.0) / (1.0 / 2856.0 - 1.0 / 6504.0)).clamp(0.0, 1.0);
                    for i in 0..3 {
                        for j in 0..3 {
                            m[i][j] = d[i][j] * (1.0 - f) + t[i][j] * f;
                        }
                    }
                }
                m
            }
        }
        (Some(d), None) => d,
        (None, Some(t)) => t,
        _ => any()?,
    };
    // sRGB -> camera, rows scaled so white stays white (white balance does the rest)
    let mut rgb2cam = mul3(&xyz2cam, &SRGB_TO_XYZ);
    for row in rgb2cam.iter_mut() {
        let s: f32 = row.iter().sum();
        if s.abs() > 1e-9 {
            for v in row.iter_mut() {
                *v /= s;
            }
        }
    }
    inv3(&rgb2cam)
}

/// Develop demosaiced camera RGB (scaled so the sensor's white level is 1.0) into linear sRGB.
pub fn develop(cam: Vec<f32>, w: usize, h: usize, raw: &rawler::RawImage) -> Option<Develop> {
    let m = camera_to_srgb(raw)?;
    let wb = if raw.wb_coeffs[0].is_nan() { [1.0, 1.0, 1.0] } else { [raw.wb_coeffs[0], raw.wb_coeffs[1], raw.wb_coeffs[2]] };
    let g = wb[1].max(1e-6);
    let wb = [wb[0] / g, 1.0, wb[2] / g];
    let mut cam = cam;
    let (clipped_pct, rebuilt_pct) = reconstruct_highlights(&mut cam, w, h, wb);
    // white balance + colour matrix, no clipping
    let mut lin: Vec<f32> = cam
        .par_chunks(3)
        .flat_map_iter(|c| {
            let (r, gg, b) = (c[0] * wb[0], c[1], c[2] * wb[2]);
            [0, 1, 2].map(|i| m[i][0] * r + m[i][1] * gg + m[i][2] * b)
        })
        .collect();
    lin.par_chunks_mut(3).for_each(|p| finish_pixel(p));
    Some(Develop { width: w, height: h, lin, clipped_pct, rebuilt_pct })
}

/// Bring one linear pixel into range: hue-preserving gamut compression (no negative channels)
/// and a soft highlight shoulder with a gentle path to white (instead of a hard clip).
#[inline]
pub fn finish_pixel(p: &mut [f32]) {
    let y = 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2];
    if y <= 0.0 {
        p.copy_from_slice(&[0.0, 0.0, 0.0]);
        return;
    }
    // out of gamut (a channel below zero): move toward grey of the same brightness just
    // enough, so hue and brightness are kept and only the excess saturation goes
    let mn = p[0].min(p[1]).min(p[2]);
    if mn < 0.0 {
        let k = y / (y - mn);
        for v in p.iter_mut() {
            *v = y + (*v - y) * k;
        }
    }
    // highlights: above a knee, compress the brightest channel smoothly toward 1, and let very
    // bright colours fade toward white the way film and Lightroom do
    let mx = p[0].max(p[1]).max(p[2]);
    const KNEE: f32 = 0.85;
    if mx > KNEE {
        let over = mx - KNEE;
        let room = 1.0 - KNEE;
        let target = KNEE + room * (1.0 - (-over / room).exp());
        let white = ((mx - 1.0) / 1.5).clamp(0.0, 1.0); // 0 at white level, 1 at 2.5× over
        let white = white * white * (3.0 - 2.0 * white) * 0.7;
        for v in p.iter_mut() {
            let c = *v + (mx - *v) * white;
            *v = c * target / mx;
        }
    }
}

/// Rebuild clipped channels from the colour of nearby unclipped pixels (camera space, before
/// white balance). Returns (% fully clipped, % rebuilt).
fn reconstruct_highlights(cam: &mut [f32], w: usize, h: usize, wb: [f32; 3]) -> (f32, f32) {
    let n = w * h;
    // each channel's real saturation point: the plateau at its maximum (some sensors clip
    // below the stated white level)
    let mut clip = [1.0f32; 3];
    for c in 0..3 {
        let mx = cam.par_chunks(3).map(|p| p[c]).reduce(|| 0.0, f32::max);
        let near = cam.par_chunks(3).filter(|p| p[c] >= mx * 0.998).count();
        // after scaling, the sensor's white level is 1.0 (demosaicing can overshoot it a little
        // next to clipped areas); a plateau below 1.0 means the sensor saturates earlier
        clip[c] = if near as f32 > n as f32 * 0.0005 && mx < 0.97 { mx * 0.995 } else if mx >= 0.97 { 0.97 } else { 2.0 };
        if std::env::var_os("JOSHGRADE_DEBUG").is_some() {
            eprintln!("  channel {c}: max {mx:.4}, {:.3}% at max, clip at {:.4}", near as f32 / n as f32 * 100.0, clip[c]);
        }
    }
    let flags: Vec<u8> = cam.par_chunks(3).map(|p| (0..3).fold(0u8, |f, c| if p[c] >= clip[c] { f | (1 << c) } else { f })).collect();
    let any = flags.par_iter().filter(|&&f| f != 0).count();
    if any == 0 {
        return (0.0, 0.0);
    }
    let all = flags.par_iter().filter(|&&f| f == 7).count();
    // local colour of unclipped pixels: channel / green-ish brightness ratios, averaged on a
    // coarse grid (fast, and colour changes slowly)
    let cell = ((w.max(h) / 160).max(4)) as usize;
    let (gw, gh) = (w.div_ceil(cell), h.div_ceil(cell));
    let mut acc = vec![[0f64; 4]; gw * gh]; // r/s, g/s, b/s, count  (s = r+g+b, white balanced)
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if flags[i] != 0 {
                continue;
            }
            let p = &cam[i * 3..i * 3 + 3];
            let q = [p[0] * wb[0], p[1] * wb[1], p[2] * wb[2]];
            let s = q[0] + q[1] + q[2];
            // only fairly bright pixels describe the colour of highlights well
            if s < 0.3 {
                continue;
            }
            let a = &mut acc[(y / cell) * gw + x / cell];
            a[0] += (q[0] / s) as f64;
            a[1] += (q[1] / s) as f64;
            a[2] += (q[2] / s) as f64;
            a[3] += 1.0;
        }
    }
    // spread known colour into cells without any (inside large clipped areas)
    let mut known: Vec<Option<[f32; 3]>> = acc.iter().map(|a| if a[3] >= 3.0 { Some([(a[0] / a[3]) as f32, (a[1] / a[3]) as f32, (a[2] / a[3]) as f32]) } else { None }).collect();
    for _ in 0..(gw.max(gh)) {
        if known.iter().all(|k| k.is_some()) {
            break;
        }
        let prev = known.clone();
        for cy in 0..gh {
            for cx in 0..gw {
                if prev[cy * gw + cx].is_some() {
                    continue;
                }
                let mut s = [0f32; 3];
                let mut c = 0.0;
                for (dx, dy) in [(-1i64, 0i64), (1, 0), (0, -1), (0, 1)] {
                    let (nx, ny) = (cx as i64 + dx, cy as i64 + dy);
                    if nx >= 0 && ny >= 0 && (nx as usize) < gw && (ny as usize) < gh {
                        if let Some(v) = prev[ny as usize * gw + nx as usize] {
                            for k in 0..3 {
                                s[k] += v[k];
                            }
                            c += 1.0;
                        }
                    }
                }
                if c > 0.0 {
                    known[cy * gw + cx] = Some(s.map(|v| v / c));
                }
            }
        }
    }
    let neutral = [1.0 / 3.0; 3];
    let col: Vec<[f32; 3]> = known.into_iter().map(|k| k.unwrap_or(neutral)).collect();
    cam.par_chunks_mut(3).enumerate().for_each(|(i, p)| {
        let f = flags[i];
        if f == 0 {
            return;
        }
        let (x, y) = (i % w, i / w);
        let q = [p[0] * wb[0], p[1] * wb[1], p[2] * wb[2]];
        if f == 7 {
            // nothing left to recover: clean white at the brightest level seen
            let m = q[0].max(q[1]).max(q[2]);
            for c in 0..3 {
                p[c] = m / wb[c];
            }
            return;
        }
        // smooth (bilinear) local colour
        let fx = (x as f32 + 0.5) / cell as f32 - 0.5;
        let fy = (y as f32 + 0.5) / cell as f32 - 0.5;
        let (x0, y0) = (fx.floor().clamp(0.0, (gw - 1) as f32) as usize, fy.floor().clamp(0.0, (gh - 1) as f32) as usize);
        let (x1, y1) = ((x0 + 1).min(gw - 1), (y0 + 1).min(gh - 1));
        let (tx, ty) = ((fx - x0 as f32).clamp(0.0, 1.0), (fy - y0 as f32).clamp(0.0, 1.0));
        let lc = |k: usize| {
            (col[y0 * gw + x0][k] * (1.0 - tx) + col[y0 * gw + x1][k] * tx) * (1.0 - ty) + (col[y1 * gw + x0][k] * (1.0 - tx) + col[y1 * gw + x1][k] * tx) * ty
        };
        let ratio = [lc(0), lc(1), lc(2)];
        // scale from the unclipped channels: their sum against the colour's share of them
        let (mut known_sum, mut ratio_sum) = (0.0, 0.0);
        for c in 0..3 {
            if f & (1 << c) == 0 {
                known_sum += q[c];
                ratio_sum += ratio[c];
            }
        }
        if ratio_sum <= 1e-6 {
            return;
        }
        let total = known_sum / ratio_sum;
        for c in 0..3 {
            if f & (1 << c) != 0 {
                // never darker than what the sensor recorded
                let est = (total * ratio[c]).max(q[c]);
                p[c] = est / wb[c];
            }
        }
    });
    let _ = h;
    (all as f32 / n as f32 * 100.0, (any - all) as f32 / n as f32 * 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shoulder_keeps_hue_and_never_exceeds_one() {
        let mut p = [2.0f32, 1.0, 0.5];
        finish_pixel(&mut p);
        assert!(p.iter().all(|v| (0.0..=1.0001).contains(v)), "{p:?}");
        assert!(p[0] > p[1] && p[1] > p[2], "order kept {p:?}");
        let mut q = [0.5f32, 0.4, 0.3];
        finish_pixel(&mut q);
        assert_eq!(q, [0.5, 0.4, 0.3], "mid tones untouched");
        let mut g = [-0.1f32, 0.5, 0.2];
        finish_pixel(&mut g);
        assert!(g.iter().all(|v| *v >= -1e-6), "{g:?}");
        assert!(g[1] > g[2] && g[2] > g[0] - 1e-6, "{g:?}");
    }
}
