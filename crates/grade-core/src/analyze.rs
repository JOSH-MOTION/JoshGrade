//! "The rules": measure the photo and decide the corrections a careful editor would make.
//!
//! Every decision is based on standard editing practice:
//! * neutral things (whites, greys) should have no colour cast -> white balance
//! * the middle of the tonal range should sit around mid-grey -> exposure
//! * a photo should use the full range: a real black and a clean white -> levels
//! * deep shadows should keep detail, highlights shouldn't clip -> shadows / highlights
//! * flat photos need contrast, harsh ones need softening -> contrast
//! * muted colour needs vibrance, garish colour needs calming, skin is protected -> saturation

use crate::color::*;
use crate::Photo;
use serde::Serialize;

#[derive(Debug, Clone, Copy, Serialize)]
pub struct AutoParams {
    /// Linear white-balance multipliers (R, G, B).
    pub wb_gains: [f32; 3],
    /// Exposure change in stops.
    pub exposure_ev: f32,
    /// Input level mapped to black / white.
    pub black: f32,
    pub white: f32,
    /// Shadow lift amount (0..0.35).
    pub shadows: f32,
    /// Contrast change (-0.25..0.35).
    pub contrast: f32,
    /// Highlight shoulder start; lower = stronger highlight recovery.
    pub highlight_knee: f32,
    /// Vibrance change.
    pub vibrance: f32,
    /// Per colour band (Red..Magenta): saturation multiplier (1 = unchanged)
    /// and brightness change, used to calm colours that are too strong.
    pub hsl_sat: [f32; 8],
    pub hsl_lum: [f32; 8],
    /// Global saturation change (learned grade; 0 = none).
    pub saturation: f32,
}

impl AutoParams {
    pub fn identity() -> Self {
        AutoParams {
            wb_gains: [1.0; 3], exposure_ev: 0.0, black: 0.0, white: 1.0, shadows: 0.0,
            contrast: 0.0, highlight_knee: 0.92, vibrance: 0.0, hsl_sat: [1.0; 8], hsl_lum: [0.0; 8], saturation: 0.0,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Analysis {
    pub params: AutoParams,
    /// Plain-English explanation of every correction, shown in the app.
    pub notes: Vec<String>,
    pub stats: Stats,
}

#[derive(Debug, Clone, Serialize)]
pub struct Stats {
    pub median_brightness: f32,
    pub clipped_highlights_pct: f32,
    pub skin_pct: f32,
    pub mean_saturation: f32,
    /// Exposure (EV) the faces need at least, when there are faces.
    #[serde(skip)]
    pub face_ev_floor: Option<f32>,
    /// Where the faces are (x, y, w, h as fractions of the photo).
    #[serde(skip)]
    pub faces: Vec<[f32; 4]>,
    /// Exposure (EV) the faces want; anything the photo's exposure doesn't give them is added
    /// locally (process version 2, see facelift).
    #[serde(skip)]
    pub face_need_ev: Option<f32>,
    /// Brightness of the brightest parts of the faces (display 0..1).
    #[serde(skip)]
    pub face_bright: Option<f32>,
}

/// A 0..range histogram for fast percentiles.
struct Hist {
    bins: Vec<u32>,
    range: f32,
    n: u64,
}
impl Hist {
    fn new(range: f32) -> Self {
        Hist { bins: vec![0; 4096], range, n: 0 }
    }
    fn add(&mut self, v: f32) {
        let i = ((v / self.range) * 4095.0).clamp(0.0, 4095.0) as usize;
        self.bins[i] += 1;
        self.n += 1;
    }
    fn pct(&self, p: f32) -> f32 {
        if self.n == 0 {
            return 0.0;
        }
        let target = (p * self.n as f32) as u64;
        let mut acc = 0u64;
        for (i, c) in self.bins.iter().enumerate() {
            acc += *c as u64;
            if acc > target {
                return (i as f32 + 0.5) / 4095.0 * self.range;
            }
        }
        self.range
    }
}

/// Up to ~`max` evenly spread pixels, enough for stable statistics.
fn sample(photo: &Photo, max: usize) -> Vec<Rgb> {
    let step = (photo.data.len() / max).max(1);
    photo.data.iter().step_by(step).copied().collect()
}

/// The full analysis: the editing rules, refined by the grade learned from professional
/// retouchers (when the learned model is available).
pub fn analyze(photo: &Photo) -> Analysis {
    let mut a = analyze_learned(photo);
    self_check(photo, &mut a);
    a
}

/// Auto looks at its own result, like an editor would, and fixes what it overdid: blown
/// highlights, colour that is too strong, orange skin. (The same checks the app's report shows.)
fn self_check(photo: &Photo, a: &mut Analysis) {
    let small = crate::output::resize_long(photo, 500);
    let look = crate::looks::find_look("natural").map(|l| l.params).unwrap_or_else(|| crate::looks::all_looks()[0].params);
    let before = crate::report::measure(&small);
    let floor = a.stats.face_ev_floor.unwrap_or(f32::MIN);
    let mut fixed: Vec<&str> = Vec::new();
    // The camera's colour is the reference (it is matched to the camera's own picture): Auto
    // fixes light, it doesn't recolour. White balance may move only a little unless the camera
    // clearly got it wrong; no extra push on pinks and reds (white dresses, skin).
    let cast_before = before.warmth.map(|w| w.abs() > 12.0).unwrap_or(false) || before.green.map(|g| g.abs() > 8.0).unwrap_or(false);
    // a cast so strong that almost nothing in the photo still looks grey (tungsten on a
    // daylight setting, sodium street light): the neutral finder above sees no greys at all,
    // so trust Auto's own white balance when it wants a big correction
    let gg0 = a.params.wb_gains;
    let big = (gg0[0] / gg0[2].max(1e-6)).ln().abs() > 0.3 || (gg0[1] / ((gg0[0] + gg0[2]) * 0.5).max(1e-6)).ln().abs() > 0.2;
    let cast_before = cast_before || (crate::process::current() >= 2 && big);
    if crate::process::current() >= 2 && big {
        a.params.wb_gains = strong_cast_balance(&small, a.params.wb_gains);
    }
    if std::env::var_os("JOSHGRADE_DEBUG").is_some() {
        eprintln!("  wb: gains {:?} warmth {:?} green {:?} cast {}", gg0, before.warmth, before.green, cast_before);
    }
    if !cast_before {
        let g = a.params.wb_gains;
        let gg = g[1].max(1e-6);
        let (r, b) = ((g[0] / gg).clamp(0.98, 1.02), (g[2] / gg).clamp(0.98, 1.02));
        a.params.wb_gains = [r, 1.0, b];
    }
    a.params.vibrance = a.params.vibrance.min(0.12);
    a.params.saturation = a.params.saturation.min(0.04);
    for k in [0usize, 7] {
        a.params.hsl_sat[k] = a.params.hsl_sat[k].min(1.0);
    }
    for _ in 0..(if crate::process::current() >= 2 { 10 } else { 6 }) {
        let g = crate::grade::Grade::with_adjust(&a.params, &look, &crate::adjust::Adjust::default(), 1.0);
        let m = crate::report::measure(&g.apply_exact(&small));
        let mut changed = false;
        // highlights blown by the grade (not ones the camera had already lost)
        if m.blown > 1.0 && m.blown > before.blown + 0.5 {
            a.params.highlight_knee = (a.params.highlight_knee - 0.08).max(0.55);
            // faces first, but not at any price: past a little lift, keep the sky and the
            // white dress instead (faces may end up a touch darker)
            let lowest = if m.blown > before.blown + 2.0 { floor - 0.35 } else { floor + 0.1 };
            if a.params.exposure_ev > lowest && a.params.exposure_ev > -1.0 {
                a.params.exposure_ev -= 0.15;
            }
            a.params.white = a.params.white.min(1.0);
            if !fixed.contains(&"h") {
                fixed.push("h");
            }
            changed = true;
        }
        // highlight texture (white dress lace, clouds, the backdrop's folds): lifting a dark face
        // must not flatten everything bright. Compare fine detail in the bright parts.
        let hd = if crate::process::current() >= 2 { highlight_texture_ratio(&small, &g.apply_exact(&small)) } else { 1.0 };
        if std::env::var("JOSHGRADE_DEBUG").is_ok() {
            eprintln!("self-check: hl texture {hd:.2} knee {:.2} ev {:.2} white {:.2} contrast {:.2} shadows {:.2} blown {:.2}", a.params.highlight_knee, a.params.exposure_ev, a.params.white, a.params.contrast, a.params.shadows, m.blown);
        }
        if hd < 0.85 && (a.params.white < 0.97 || a.params.contrast > 0.05 || a.params.highlight_knee > 0.56) {
            // in order: stop stretching the brights past white, ease the contrast S-curve
            // (it flattens the top end), then start the highlight roll-off lower
            if a.params.white < 0.97 {
                a.params.white = (a.params.white + 0.05).min(1.0);
            } else if a.params.contrast > 0.05 {
                a.params.contrast *= 0.7;
            } else {
                a.params.highlight_knee = (a.params.highlight_knee - 0.07).max(0.55);
            }
            if !fixed.contains(&"h") {
                fixed.push("h");
            }
            changed = true;
        } else if hd < 0.7 && a.params.exposure_ev > floor - 0.2 && a.params.exposure_ev > -1.0 {
            a.params.exposure_ev -= 0.1;
            if !fixed.contains(&"h") {
                fixed.push("h");
            }
            changed = true;
        }
        // white balance: whites must stay white. If the grade tinted the things that should be
        // neutral more than the camera did, move back toward the camera's own white balance
        // (not after a strong-cast correction: there the camera's colours were the problem)
        if let (false, Some(aw), Some(ag), Some(bw), Some(bg)) = (crate::process::current() >= 2 && big, m.warmth, m.green, before.warmth, before.green) {
            let tint_after = (aw.abs() - 6.0).max(0.0) + (ag.abs() - 5.0).max(0.0);
            let tint_before = (bw.abs() - 6.0).max(0.0) + (bg.abs() - 5.0).max(0.0);
            // and no warmer / cooler / pinker than the camera saw it by more than a little
            let drift = (aw - bw).abs() > 5.0 || (ag - bg).abs() > 4.0;
            if tint_after > tint_before + 1.0 || drift {
                for k in 0..3 {
                    a.params.wb_gains[k] = 1.0 + (a.params.wb_gains[k] - 1.0) * 0.5;
                }
                if !fixed.contains(&"w") {
                    fixed.push("w");
                }
                changed = true;
            }
        }
        // colour pushed too far
        // (the camera's own colour is the reference: a little richer is fine, much more isn't)
        if (m.colour > 45.0 && m.colour > before.colour + 4.0) || m.colour > before.colour * 1.15 + 2.0 {
            a.params.vibrance *= 0.7;
            a.params.saturation = a.params.saturation * 0.7 - 0.03;
            if !fixed.contains(&"c") {
                fixed.push("c");
            }
            changed = true;
        }
        // skin turned orange / red
        if let (Some(sk), Some(sb)) = (m.skin, before.skin) {
            if sk > 58.0 && sk > sb {
                a.params.hsl_sat[0] *= 0.9; // red
                a.params.hsl_sat[1] *= 0.88; // orange
                if !fixed.contains(&"s") {
                    fixed.push("s");
                }
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    for f in fixed {
        a.notes.push(
            match f {
                "h" => "Checked the result: brought back highlights it had blown out",
                "c" => "Checked the result: calmed colour that was too strong",
                "w" => "Checked the result: kept whites white (closer to the camera's white balance)",
                _ => "Checked the result: took the orange out of skin",
            }
            .into(),
        );
    }
}

fn analyze_learned(photo: &Photo) -> Analysis {
    let rules = analyze_rules(photo);
    let Some(model) = crate::learn::model() else { return rules };
    let c = model.predict(&crate::learn::features(photo, &rules.params));
    let c = crate::learn::anchor_brightness(c, photo, &rules.params);
    let (mut params, sat) = c.to_auto(&rules.params);
    params.saturation = sat;
    // the learned grade doesn't know where the faces are: never let it darken them
    let mut face_note = None;
    if let Some(floor) = rules.stats.face_ev_floor {
        if params.exposure_ev < floor {
            params.exposure_ev = floor.min(1.0);
            face_note = Some("Exposure set for the faces, not the background".to_string());
        }
    }
    // Keep the rules' colour-band notes (they still apply); describe the rest from the result.
    let mut notes: Vec<String> = rules
        .notes
        .iter()
        .filter(|n| n.contains("so strong") || n.contains("clipping") || n.contains("Skin"))
        .cloned()
        .collect();
    let mut head = crate::learn::describe(&c);
    if let Some(n) = face_note {
        head.retain(|h| !h.contains("exposure"));
        head.insert(0, n);
    }
    head.append(&mut notes);
    Analysis { params, notes: head, stats: rules.stats }
}

/// The rule-based analysis on its own (also the starting point for the learned grade).
pub fn analyze_rules(photo: &Photo) -> Analysis {
    let px = sample(photo, 300_000);
    let n = px.len().max(1) as f32;
    let mut notes = Vec::new();

    let clipped = px.iter().filter(|p| max3(**p) >= 0.995).count() as f32 / n;
    let skin = px.iter().map(|p| skin_weight(*p)).sum::<f32>() / n;

    // ---------------------------------------------------------------- white balance
    // Rule: things that should be neutral (white walls, grey clothes, clouds) must be neutral.
    // Collect near-neutral pixels (weighted by how grey they are); fall back to a
    // "shades of grey" estimate of the whole scene when the photo has few neutrals.
    let mut neutral = [0f64; 3];
    let mut neutral_w = 0f64;
    let mut neutral_count = 0usize;
    let mut sog = [0f64; 3];
    let mut sog_n = 0f64;
    for p in &px {
        let m = max3(*p);
        if !(0.03..=0.985).contains(&m) {
            continue;
        }
        let lin = [to_linear(p[0]) as f64, to_linear(p[1]) as f64, to_linear(p[2]) as f64];
        for c in 0..3 {
            sog[c] += lin[c].powi(6);
        }
        sog_n += 1.0;
        let s = saturation(*p);
        if s < 0.3 && m > 0.1 && skin_weight(*p) < 0.3 {
            // brighter neutrals (white walls, clouds, shirts) are the most trustworthy
            let w = ((1.0 - s / 0.3) * (0.3 + m)) as f64;
            for c in 0..3 {
                neutral[c] += lin[c] * w;
            }
            neutral_w += w;
            neutral_count += 1;
        }
    }
    let sog_est = if sog_n > 0.0 {
        [0, 1, 2].map(|c| (sog[c] / sog_n).powf(1.0 / 6.0) as f32)
    } else {
        [1.0; 3]
    };
    let neutral_frac = neutral_count as f32 / n;
    let (est, confidence) = if neutral_w > 0.0 && neutral_frac > 0.03 {
        let e = neutral.map(|v| (v / neutral_w) as f32);
        (e, (neutral_frac * 5.0).clamp(0.55, 1.0))
    } else if neutral_w > 0.0 {
        let e = neutral.map(|v| (v / neutral_w) as f32);
        ([0, 1, 2].map(|c| 0.5 * e[c] + 0.5 * sog_est[c]), 0.4)
    } else {
        (sog_est, 0.3)
    };
    // Cross-check against the whole-scene estimate. If they disagree on whether the
    // light is warm or cool, the "neutrals" were probably coloured objects (e.g. a sky
    // turned grey by a strong yellow cast) – so correct only gently.
    let confidence = {
        let a = (est[0] / est[2].max(1e-6)).ln();
        let b = (sog_est[0] / sog_est[2].max(1e-6)).ln();
        if a * b < 0.0 && a.abs() > 0.05 && b.abs() > 0.05 {
            confidence * 0.3
        } else {
            confidence
        }
    };
    let mut gains = [1.0f32; 3];
    if est.iter().all(|v| *v > 1e-4) {
        let raw = [est[1] / est[0], 1.0, est[1] / est[2]];
        // keep overall brightness unchanged by the white balance itself
        let before = luma(est);
        let after = luma([est[0] * raw[0], est[1], est[2] * raw[2]]);
        let k = before / after.max(1e-6);
        // Don't fully neutralise: a little of the original light's mood is usually wanted.
        let max_gain = 1.25 + 0.45 * confidence;
        gains = raw.map(|g| (1.0 + (g * k - 1.0) * confidence * 0.9).clamp(1.0 / max_gain, max_gain));
        let rb = est[0] / est[2];
        let g_vs_rb = est[1] / ((est[0] + est[2]) * 0.5);
        if confidence > 0.35 {
            if rb > 1.08 {
                notes.push("Removed a warm / yellow colour cast".into());
            } else if rb < 0.92 {
                notes.push("Removed a cool / blue colour cast".into());
            }
            if g_vs_rb > 1.06 {
                notes.push("Removed a green tint".into());
            } else if g_vs_rb < 0.94 {
                notes.push("Removed a magenta tint".into());
            }
        }
    }

    // ---------------------------------------------------------------- exposure
    // Rule: the middle of the photo's tones should land near mid-grey.
    let lin_luma = |p: &Rgb, ev_gain: f32| -> f32 {
        let l = [to_linear(p[0]) * gains[0], to_linear(p[1]) * gains[1], to_linear(p[2]) * gains[2]];
        luma(l) * ev_gain
    };
    let mut h = Hist::new(1.5);
    for p in &px {
        h.add(to_display(lin_luma(p, 1.0)));
    }
    let median = h.pct(0.5).max(0.01);
    let p95 = h.pct(0.95).max(0.01);
    let target = 0.43;
    let mut ev = (to_linear(target) / to_linear(median)).log2() * 0.85;
    // Rule: don't brighten a photo whose bright parts are already bright – it's a
    // low-key / dark-background scene (stage, night, sports crowd), not underexposed.
    if ev > 0.0 {
        let ev_hl = (to_linear(0.9) / to_linear(p95)).log2();
        ev = ev.min((ev_hl + 0.25).max(0.0));
    }
    // Likewise don't darken a high-key scene whose shadows are already dark.
    // (Unless a lot of the photo is blown out – then it really is overexposed.)
    if ev < 0.0 && clipped < 0.05 {
        let p10 = h.pct(0.10).max(0.005);
        let ev_sh = (to_linear(0.06) / to_linear(p10)).log2();
        ev = ev.max((ev_sh - 0.25).min(0.0));
    }
    // Rule: people come first (like Lightroom's face-aware Auto). Never darken faces to
    // save a bright window or white dress behind them, and lift faces that the camera
    // left in shadow against a bright background. Faces come from the face finder (colour
    // alone mistakes wood, gold and sand for skin, and misses dark skin).
    let mut face_ev_floor: Option<f32> = None;
    let mut face_need_ev: Option<f32> = None;
    let mut face_bright: Option<f32> = None;
    let faces = crate::retouch::face_boxes(photo);
    {
        let mut hs = Hist::new(1.5);
        let mut cnt = 0usize;
        let (w, h) = (photo.width as usize, photo.height as usize);
        for f in &faces {
            // the middle of the face: cheeks, forehead, nose (not hair or background)
            let (cx, cy) = ((f[0] + f[2] * 0.5) * w as f32, (f[1] + f[3] * 0.55) * h as f32);
            let (rx, ry) = (f[2] * w as f32 * 0.3, f[3] * h as f32 * 0.3);
            for y in ((cy - ry).max(0.0) as usize)..((cy + ry) as usize).min(h) {
                for x in ((cx - rx).max(0.0) as usize)..((cx + rx) as usize).min(w) {
                    let (dx, dy) = ((x as f32 - cx) / rx, (y as f32 - cy) / ry);
                    if dx * dx + dy * dy <= 1.0 {
                        hs.add(to_display(lin_luma(&photo.data[y * w + x], 1.0)));
                        cnt += 1;
                    }
                }
            }
        }
        if std::env::var_os("JOSHGRADE_DEBUG").is_some() {
            eprintln!("  faces {}, face brightness {:.3}, ev before {:.2}", faces.len(), if cnt > 0 { hs.pct(0.5) } else { 0.0 }, ev);
        }
        if cnt > 50 {
            let face = hs.pct(0.5).max(0.01);
            // dark skin is meant to look rich, not grey: aim lower than for pale skin
            let keep = face.min(0.45);
            let ev_keep = (to_linear(keep) / to_linear(face)).log2(); // <= 0
            if ev < ev_keep {
                ev = ev_keep;
                notes.push("Kept faces bright (exposure set for the people, not the background)".into());
            }
            let mut floor = ev_keep;
            face_bright = Some(hs.pct(0.9));
            if face < 0.28 {
                let lift = ((to_linear(0.32) / to_linear(face)).log2() * 0.7).min(1.0);
                if crate::process::current() >= 2 {
                    // a local lift can't blow the dress, so faces deep in shadow may get more
                    let lift = ((to_linear(0.32) / to_linear(face)).log2() * 0.8).min(1.5);
                    // light the faces locally; the scene keeps the exposure it needs
                    if lift > ev + 0.05 {
                        face_need_ev = Some(lift);
                        notes.push("Brightened the faces locally — the dress and background keep their exposure".into());
                    }
                } else {
                    floor = floor.max(lift);
                    if lift > ev {
                        ev = lift;
                        notes.push("Brightened faces in shadow".into());
                    }
                }
            }
            face_ev_floor = Some(floor);
        }
    }
    let mut ev = ev.clamp(-1.6, 2.0);
    if ev.abs() < 0.1 {
        ev = 0.0;
    }
    if ev <= -0.15 {
        notes.push(format!("Photo was too bright – brought exposure down {:.1} stops", -ev));
    } else if ev >= 0.15 {
        notes.push(format!("Photo was too dark – raised exposure {:.1} stops", ev));
    }
    let ev_gain = 2f32.powf(ev);

    // ---------------------------------------------------------------- levels
    // Rule: use the full tonal range – a true black and a clean white.
    let mut hmin = Hist::new(2.0);
    let mut hmax = Hist::new(2.0);
    for p in &px {
        let d = [0, 1, 2].map(|c| to_display(to_linear(p[c]) * gains[c] * ev_gain));
        hmin.add(min3(d));
        hmax.add(max3(d));
    }
    let p_low = hmin.pct(0.005);
    let p_high = hmax.pct(0.995);
    let black = if p_low > 0.03 { ((p_low - 0.012) * 0.95).min(0.22) } else { 0.0 };
    let white = if p_high < 0.93 { (1.0 - (0.98 - p_high) * 0.9).max(0.7) } else { 1.0 };
    if black > 0.02 {
        notes.push("Photo looked hazy / washed out – set a true black point".into());
    }
    if white < 0.97 {
        notes.push("Brightest areas looked dull grey – brightened whites".into());
    }

    // ---------------------------------------------------------------- tone stats after levels
    let lev = |x: f32| ((x - black) / (white - black)).max(0.0);
    let mut hl = Hist::new(2.0);
    let mut sum = 0f64;
    let mut sum2 = 0f64;
    let mut over = 0usize;
    let mut sat_sum = 0f32;
    let mut sat_n = 0f32;
    for p in &px {
        let d = [0, 1, 2].map(|c| lev(to_display(to_linear(p[c]) * gains[c] * ev_gain)));
        let y = to_display(luma(d.map(to_linear)));
        hl.add(y);
        sum += y as f64;
        sum2 += (y * y) as f64;
        if max3(d) > 0.97 {
            over += 1;
        }
        let v = max3(d);
        if (0.12..0.95).contains(&v) {
            sat_sum += saturation(d);
            sat_n += 1.0;
        }
    }
    let mean = (sum / n as f64) as f32;
    let sd = ((sum2 / n as f64) as f32 - mean * mean).max(0.0).sqrt();
    let p5 = hl.pct(0.05);
    let p25 = hl.pct(0.25);

    // Shadows – Rule: keep detail in the darks unless the photo is meant to be dark.
    let mut shadows = 0.0;
    if p5 < 0.04 {
        shadows += ((0.06 - p5) * 3.0).clamp(0.0, 0.2);
    }
    if p25 < 0.18 {
        shadows += ((0.18 - p25) * 1.2).clamp(0.0, 0.2);
    }
    // A photo we just "de-hazed" shouldn't get its shadows lifted straight back up.
    let shadows = if black > 0.02 { shadows * 0.25 } else { shadows }.min(0.35);
    if shadows > 0.05 {
        notes.push("Opened up deep shadows to reveal detail".into());
    }

    // Contrast – Rule: aim for healthy separation between darks and lights.
    // Only soften genuinely harsh photos; most photos benefit from contrast, not less.
    let contrast = if sd > 0.27 { -((sd - 0.27) * 1.5).min(0.12) } else { ((0.21 - sd) * 2.2).clamp(0.0, 0.35) };
    let contrast = if contrast.abs() < 0.03 { 0.0 } else { contrast };
    if contrast > 0.03 {
        notes.push("Added contrast – the photo was flat".into());
    } else if contrast < -0.03 {
        notes.push("Softened harsh contrast".into());
    }

    // Highlights – Rule: bright areas should roll off smoothly, not clip.
    let over_frac = over as f32 / n;
    let highlight_knee = if over_frac > 0.04 {
        0.68
    } else if over_frac > 0.01 {
        0.78
    } else {
        0.88
    };
    if highlight_knee < 0.8 {
        notes.push("Recovered bright highlights (skies, windows, white clothing)".into());
    }

    // Colour – Rule: lift muted colour, calm garish colour, never push skin.
    let mean_sat = if sat_n > 0.0 { sat_sum / sat_n } else { 0.0 };
    // Only lift genuinely dull photos and calm genuinely garish ones; normal colour is left alone.
    let vibrance = if mean_sat < 0.24 {
        ((0.24 - mean_sat) * 1.8).min(0.35)
    } else if mean_sat > 0.62 {
        -((mean_sat - 0.62) * 1.2).min(0.3)
    } else {
        0.0
    };
    let vibrance = if vibrance.abs() < 0.03 { 0.0 } else { vibrance };
    if vibrance > 0.03 {
        notes.push("Boosted dull colours".into());
    } else if vibrance < -0.03 {
        notes.push("Calmed over-saturated colours".into());
    }
    if skin > 0.04 {
        notes.push("Skin tones detected – protected them from colour shifts".into());
    }
    if clipped > 0.02 {
        notes.push(format!(
            "Note: {:.0}% of the original is pure white (blown out) – that detail can't be recovered",
            clipped * 100.0
        ));
    }
    let mut params = AutoParams {
        wb_gains: gains, exposure_ev: ev, black, white, shadows, contrast, highlight_knee, vibrance,
        hsl_sat: [1.0; 8], hsl_lum: [0.0; 8], saturation: 0.0,
    };

    // ---------------------------------------------------------------- per-colour balance
    // Rule: no single colour should be so intense it looks artificial or loses detail.
    // Measure each colour band *after* the corrections above, and calm the ones that are
    // over the limit (e.g. a red dress that glows, an orange face, a neon-green lawn).
    {
        let natural = crate::looks::LookParams { roll: 1.0, ..Default::default() };
        let g = crate::grade::Grade::new(&params, &natural, 1.0);
        let corrected: Vec<Rgb> = px.iter().map(|p| g.apply_px(*p)).collect();
        let bands = crate::scopes::band_stats(&corrected);
        let mut fixed = Vec::new();
        for (i, b) in bands.iter().enumerate() {
            if b.share < 0.03 {
                continue;
            }
            let mut f = 1.0f32;
            if b.saturated > crate::scopes::SATURATED_LIMIT {
                // Pull back until the clipped part regains texture.
                f = (1.0 - (b.saturated - crate::scopes::SATURATED_LIMIT) / 100.0 * 1.3).clamp(0.7, 0.97);
            }
            if b.clipped > 15.0 {
                f *= 0.95;
                params.hsl_lum[i] = -((b.clipped - 15.0) / 200.0).clamp(0.0, 0.08) - 0.02;
            }
            if f < 0.99 || params.hsl_lum[i] < 0.0 {
                params.hsl_sat[i] = f;
                fixed.push((b.name, ((1.0 - f) * 100.0).round()));
            }
        }

        // Rule: skin should never look sunburnt or orange.
        let (mut skin_s, mut skin_w) = (0f32, 0f32);
        for c in &corrected {
            let w = skin_weight(*c);
            if w > 0.3 {
                skin_s += saturation(*c) * w;
                skin_w += w;
            }
        }
        let skin_frac = skin_w / corrected.len().max(1) as f32;
        if skin_frac > 0.02 {
            let mean = skin_s / skin_w;
            if mean > 0.585 {
                let f = (0.56 / mean).clamp(0.78, 1.0);
                params.hsl_sat[0] = params.hsl_sat[0].min(1.0 - (1.0 - f) * 0.6);
                params.hsl_sat[1] = params.hsl_sat[1].min(f);
                notes.push(format!("Skin looked too red / orange – softened it {:.0}%", (1.0 - f) * 100.0));
            }
        }

        for (name, pct) in fixed {
            if pct >= 1.0 {
                notes.push(format!("{name}s were so strong they lost detail – toned them down {pct:.0}%"));
            } else {
                notes.push(format!("{name}s were clipping – recovered detail"));
            }
        }
    }

    if notes.is_empty() {
        notes.push("Photo was already well balanced – only gentle refinements".into());
    }

    Analysis {
        params,
        notes,
        stats: Stats {
            median_brightness: median,
            clipped_highlights_pct: clipped * 100.0,
            skin_pct: skin * 100.0,
            mean_saturation: mean_sat,
            face_ev_floor,
            faces: if face_ev_floor.is_some() { faces } else { Vec::new() },
            face_need_ev,
            face_bright,
        },
    }
}

/// How much of the fine texture in the bright parts of the photo survives the grade
/// (1.0 = all of it). Bright = brightest fifth of the original, excluding pixels the camera had
/// already clipped (nothing can be brought back there).
fn highlight_texture_ratio(orig: &Photo, graded: &Photo) -> f32 {
    let (w, h) = (orig.width as usize, orig.height as usize);
    if w < 3 || h < 3 || graded.width != orig.width || graded.height != orig.height {
        return 1.0;
    }
    let lo: Vec<f32> = orig.data.iter().map(|p| crate::color::luma(*p)).collect();
    let lg: Vec<f32> = graded.data.iter().map(|p| crate::color::luma(*p)).collect();
    let (mut a, mut b, mut n) = (0.0f64, 0.0f64, 0usize);
    for yy in 0..h - 1 {
        for xx in 0..w - 1 {
            let i = yy * w + xx;
            // bright but not already clipped by the camera
            if lo[i] < 0.82 || crate::color::max3(orig.data[i]) > 0.975 {
                continue;
            }
            a += ((lo[i + 1] - lo[i]).abs() + (lo[i + w] - lo[i]).abs()) as f64;
            b += ((lg[i + 1] - lg[i]).abs() + (lg[i + w] - lg[i]).abs()) as f64;
            n += 1;
        }
    }
    if n < 200 || a < 1e-3 {
        1.0
    } else {
        (b / a) as f32
    }
}

/// White balance for a strong colour cast: look for the things that should be grey (walls,
/// white clothes, paper, grey sky) *after* removing the cast found so far, and repeat until
/// they are grey. A one-shot grey search can't do this — under tungsten light nothing in the
/// picture looks grey to begin with. Skin-like colours and very dark/bright pixels are ignored.
fn strong_cast_balance(p: &Photo, start: [f32; 3]) -> [f32; 3] {
    let lin: Vec<[f32; 3]> = p.data.iter().step_by(3).map(|c| c.map(to_linear)).collect();
    // 1. coarse: which correction makes the most of the photo look grey?
    let coarse: Vec<[f32; 3]> = lin.iter().step_by(4).copied().filter(|c| (0.02..0.9).contains(&c[0].max(c[1]).max(c[2]))).collect();
    let greys = |g: [f32; 3]| -> f64 {
        coarse
            .iter()
            .map(|c| {
                let q = [c[0] * g[0], c[1] * g[1], c[2] * g[2]];
                let mx = q[0].max(q[1]).max(q[2]);
                let s = (mx - q[0].min(q[1]).min(q[2])) / mx.max(1e-6);
                if s < 0.12 { (1.0 - s / 0.12) as f64 } else { 0.0 }
            })
            .sum()
    };
    let mut best = (greys(start), start);
    for ti in -24..=24 {
        for ui in -5..=5 {
            let (t, u) = (ti as f32 * 0.05, ui as f32 * 0.05);
            let g = [t.exp(), u.exp(), (-t).exp()];
            let v = greys(g);
            if v > best.0 {
                best = (v, g);
            }
        }
    }
    // 2. fine: make what is now near-grey exactly grey
    let mut g = best.1;
    for _ in 0..8 {
        let (mut r, mut gg, mut b, mut w) = (0f64, 0f64, 0f64, 0f64);
        for c in &lin {
            let q = [c[0] * g[0], c[1] * g[1], c[2] * g[2]];
            let mx = q[0].max(q[1]).max(q[2]);
            let mn = q[0].min(q[1]).min(q[2]);
            if !(0.02..0.9).contains(&mx) {
                continue;
            }
            let s = (mx - mn) / mx;
            if s > 0.35 {
                continue;
            }
            let d = q.map(to_display);
            if crate::color::skin_weight(d) > 0.3 {
                continue;
            }
            let wt = (1.0 - s / 0.35) as f64;
            r += q[0] as f64 * wt;
            gg += q[1] as f64 * wt;
            b += q[2] as f64 * wt;
            w += wt;
        }
        if w < 50.0 {
            break;
        }
        let (r, gg, b) = (r / w, gg / w, b / w);
        let m = (r + gg + b) / 3.0;
        let k = [(m / r) as f32, (m / gg) as f32, (m / b) as f32];
        g = [g[0] * k[0], g[1] * k[1], g[2] * k[2]];
        if k.iter().all(|v| (v - 1.0).abs() < 0.005) {
            break;
        }
    }
    // keep green at 1 and the correction within what light sources really do
    let n = g[1].max(1e-6);
    let g = [(g[0] / n).clamp(0.3, 3.0), 1.0, (g[2] / n).clamp(0.3, 3.0)];
    if std::env::var_os("JOSHGRADE_DEBUG").is_some() {
        eprintln!("  strong cast: gains {:?} -> {:?}", start, g);
    }
    g
}
