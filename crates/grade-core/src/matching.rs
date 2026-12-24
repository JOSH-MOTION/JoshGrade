//! Match a reference photo: find ordinary slider values (exposure, contrast, highlights,
//! shadows, whites, blacks, temperature, tint, vibrance, saturation and the colour mixer's
//! saturation bands) that give this photo the reference's tonality and colour.
//!
//! Nothing is copied pixel by pixel and no hidden filter is added: the result is a set of
//! slider positions the photographer can see and change. The search compares perceptual
//! (OKLab) statistics — brightness spread, overall colour balance, colourfulness, and how
//! colourful each hue family is — and prefers small slider moves (a strong pull toward 0), so
//! a photo is only changed as much as needed. Skin keeps its protection from the engine.

use crate::adjust::Adjust;
use crate::color::{oklab, ok_band_weights};
use crate::{grade_with, Analysis, Photo, Settings};

const SIZE: u32 = 160;

#[derive(Clone, Debug)]
struct Stats {
    lp: [f32; 7],
    a: f32,
    b: f32,
    c50: f32,
    c90: f32,
    band: [f32; 8],
    band_w: [f32; 8],
}

fn pct(v: &mut [f32], q: f32) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    let k = ((v.len() - 1) as f32 * q) as usize;
    *v.select_nth_unstable_by(k, |a, b| a.partial_cmp(b).unwrap()).1
}

fn stats(p: &Photo) -> Stats {
    let mut ls = Vec::with_capacity(p.data.len());
    let mut cs = Vec::with_capacity(p.data.len());
    let (mut sa, mut sb, mut n) = (0.0f64, 0.0f64, 0.0f64);
    let mut band = [0.0f32; 8];
    let mut band_w = [0.0f32; 8];
    for px in &p.data {
        let o = oklab(*px);
        let c = (o[1] * o[1] + o[2] * o[2]).sqrt();
        ls.push(o[0]);
        cs.push(c);
        // overall balance from the mid-bright, not very colourful pixels (walls, clothes,
        // skies) so a red dress does not count as "the photo is red"
        if o[0] > 0.3 && o[0] < 0.95 && c < 0.06 {
            sa += o[1] as f64;
            sb += o[2] as f64;
            n += 1.0;
        }
        if c > 0.03 {
            let h = o[2].atan2(o[1]).to_degrees().rem_euclid(360.0);
            let w = ok_band_weights(h);
            for i in 0..8 {
                band[i] += w[i] * c;
                band_w[i] += w[i];
            }
        }
    }
    let lp = [0.02, 0.1, 0.25, 0.5, 0.75, 0.9, 0.98].map(|q| pct(&mut ls, q));
    let total = p.data.len().max(1) as f32;
    for i in 0..8 {
        band[i] = if band_w[i] > 0.0 { band[i] / band_w[i] } else { 0.0 };
        band_w[i] /= total;
    }
    Stats {
        lp,
        a: if n > 0.0 { (sa / n) as f32 } else { 0.0 },
        b: if n > 0.0 { (sb / n) as f32 } else { 0.0 },
        c50: pct(&mut cs, 0.5),
        c90: pct(&mut cs, 0.9),
        band,
        band_w,
    }
}

fn distance(s: &Stats, t: &Stats) -> f32 {
    let mut d = 0.0;
    for i in 0..7 {
        d += ((s.lp[i] - t.lp[i]) * 100.0).powi(2);
    }
    d += 3.0 * (((s.a - t.a) * 400.0).powi(2) + ((s.b - t.b) * 400.0).powi(2));
    d += 2.0 * (((s.c50 - t.c50) * 300.0).powi(2) + ((s.c90 - t.c90) * 300.0).powi(2));
    for i in 0..8 {
        // only hue families both photos actually contain
        let w = (s.band_w[i].min(t.band_w[i]) * 20.0).min(1.0);
        if w > 0.0 && t.band[i] > 0.0 {
            d += w * ((s.band[i] / t.band[i]).ln() * 30.0).powi(2);
        }
    }
    d
}

/// What a slider move costs (keeps the answer close to the starting point).
fn effort(a: &Adjust) -> f32 {
    let g = [a.exposure, a.contrast, a.highlights, a.shadows, a.whites, a.blacks, a.temp, a.tint, a.vibrance, a.saturation];
    g.iter().map(|v| (v / 100.0).powi(2)).sum::<f32>() * 25.0 + a.sat.iter().map(|v| (v / 100.0).powi(2)).sum::<f32>() * 15.0
}

fn field(a: &mut Adjust, k: usize) -> &mut f32 {
    match k {
        0 => &mut a.exposure,
        1 => &mut a.contrast,
        2 => &mut a.highlights,
        3 => &mut a.shadows,
        4 => &mut a.whites,
        5 => &mut a.blacks,
        6 => &mut a.temp,
        7 => &mut a.tint,
        8 => &mut a.vibrance,
        9 => &mut a.saturation,
        k => &mut a.sat[k - 10],
    }
}

/// Slider values that make `photo` look like `reference`, starting from `settings` (its Auto,
/// look and other edits are kept; only the sliders listed above change). Also returns how close
/// the match got (0 = identical statistics, 1 = no closer than before).
pub fn match_reference(photo: &Photo, analysis: &Analysis, settings: &Settings, reference: &Photo) -> (Adjust, f32) {
    let small = crate::output::resize_long(photo, SIZE);
    let target = stats(&crate::output::resize_long(reference, SIZE));
    let mut s = settings.clone();
    let evals = std::cell::Cell::new(0usize);
    let score = |s: &Settings| -> f32 {
        evals.set(evals.get() + 1);
        let Ok(g) = grade_with(analysis, s) else { return f32::MAX };
        distance(&stats(&g.apply_exact(&small)), &target) + effort(&s.adjust)
    };
    let start = score(&s);
    let mut best = start;
    let limits = |k: usize| -> (f32, f32) {
        match k {
            0 => (-60.0, 60.0),    // ±1.2 stops
            6 | 7 => (-60.0, 60.0), // no wild colour casts
            9 => (-50.0, 40.0),
            _ => (-80.0, 80.0),
        }
    };
    let n = 18;
    for step in [24.0f32, 12.0, 6.0, 3.0] {
        let mut improved = true;
        let mut rounds = 0;
        while improved && rounds < 4 {
            improved = false;
            rounds += 1;
            for k in 0..n {
                let (lo, hi) = limits(k);
                for dir in [1.0f32, -1.0] {
                    let mut t = s.clone();
                    let v = field(&mut t.adjust, k);
                    let nv = (*v + dir * step).clamp(lo, hi);
                    if (nv - *v).abs() < 1e-3 {
                        continue;
                    }
                    *v = nv;
                    let sc = score(&t);
                    if sc < best - 1e-3 {
                        best = sc;
                        s = t;
                        improved = true;
                        break;
                    }
                }
            }
        }
    }
    if std::env::var("JOSHGRADE_DEBUG").is_ok() {
        eprintln!("match: {} renders", evals.get());
    }
    let mut out = s.adjust;
    // whole numbers, like a person would set them
    for k in 0..n {
        let v = field(&mut out, k);
        *v = v.round();
    }
    (out, if start > 0.0 { best / start } else { 0.0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp(gain: [f32; 3]) -> Photo {
        let (w, h) = (64u32, 48u32);
        let data = (0..w * h)
            .map(|i| {
                let (x, y) = ((i % w) as f32 / w as f32, (i / w) as f32 / h as f32);
                let base = [0.2 + 0.6 * x, 0.25 + 0.5 * y, 0.3 + 0.4 * (1.0 - x)];
                [0, 1, 2].map(|k| (base[k] * gain[k]).clamp(0.0, 1.0))
            })
            .collect();
        Photo { width: w, height: h, data, from_raw: false }
    }

    #[test]
    fn finds_a_brighter_warmer_reference() {
        let photo = ramp([1.0, 1.0, 1.0]);
        let reference = ramp([1.25, 1.12, 0.95]);
        let a = crate::analyze(&photo);
        let s = Settings { auto: false, look: "normal".into(), ..Default::default() };
        let (adj, ratio) = match_reference(&photo, &a, &s, &reference);
        assert!(ratio < 0.5, "should get much closer: {ratio}");
        assert!(adj.exposure > 0.0, "brighter: {adj:?}");
        assert!(adj.temp > 0.0, "warmer: {adj:?}");
    }
}
