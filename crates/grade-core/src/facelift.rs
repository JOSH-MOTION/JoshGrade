//! Face-aware local exposure (process version 2).
//!
//! When a face is darker than it should be (a backlit bride, a groom in shade), Auto no longer
//! raises the exposure of the whole photo — that would blow the white dress and the sky. Instead
//! it keeps the exposure the scene needs and brightens the people locally, like an editor with a
//! soft radial filter over each face:
//!
//! * the area is a large, very soft oval around each face that runs down over the neck and
//!   shoulders, so there is no visible edge or halo;
//! * the lift is done in linear light (like exposure), so skin keeps its colour — it just gets
//!   brighter, it does not go grey or orange;
//! * anything already bright inside the area (the dress, a veil, a window behind the head) is
//!   left alone, pixel by pixel, so whites keep their texture;
//! * the amount is what the face still needs after the photo's own exposure: raise the Exposure
//!   slider and the local lift shrinks by the same amount, lower it and the face is still kept.

use crate::color::{luma, to_display, to_linear};
use crate::masks::View;
use crate::{Analysis, Photo, Settings};
use std::borrow::Cow;

/// How many stops the faces still need on top of the photo's exposure (0 = none).
pub fn needed_ev(analysis: &Analysis, settings: &Settings) -> f32 {
    if !settings.auto || settings.process < 2 || analysis.stats.faces.is_empty() {
        return 0.0;
    }
    let Some(need) = analysis.stats.face_need_ev else { return 0.0 };
    let look = crate::looks::find_look(&settings.look).map(|l| l.params.ev).unwrap_or(0.0);
    let have = analysis.params.exposure_ev + look + settings.adjust.ev();
    (need - have).clamp(0.0, 1.5)
}

fn smooth(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How much of the lift a pixel gets, from its position (in whole-photo 0..1 coordinates).
fn area(faces: &[[f32; 4]], aspect: f32, u: f32, v: f32) -> f32 {
    let mut w = 0.0f32;
    for f in faces {
        let (cx, cy) = (f[0] + f[2] * 0.5, f[1] + f[3] * 0.5);
        // in units of face height, with x corrected for the photo's shape
        let fh = f[3].max(1e-4);
        let dx = (u - cx) * aspect / (fh * 1.25);
        let dy = (v - cy) / fh;
        // taller below the chin (neck, shoulders), shorter above the hair
        let dy = if dy > 0.0 { dy / 2.4 } else { dy / 1.25 };
        let d = (dx * dx + dy * dy).sqrt();
        w = w.max(1.0 - smooth(0.45, 1.0, d));
    }
    w
}

/// Brighten the faces locally (see the module notes). `view` says where `photo` sits in the
/// whole picture (a zoomed piece, a preview, or the full-size export).
pub fn apply<'a>(photo: &'a Photo, analysis: &Analysis, settings: &Settings, view: &View) -> Cow<'a, Photo> {
    let ev = needed_ev(analysis, settings);
    if ev < 0.05 {
        return Cow::Borrowed(photo);
    }
    let faces = &analysis.stats.faces;
    let protect_from = analysis.stats.face_bright.unwrap_or(0.4) + 0.12;
    let aspect = view.full_w / view.full_h.max(1.0);
    let mut out = photo.clone();
    let w = photo.width as usize;
    use rayon::prelude::*;
    out.data.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        let v = (view.y0 + y as f32 * view.step) / view.full_h;
        for (x, px) in row.iter_mut().enumerate() {
            let u = (view.x0 + x as f32 * view.step) / view.full_w;
            let a = area(faces, aspect, u, v);
            if a <= 0.0 {
                continue;
            }
            // leave the brights alone: dress, veil, sky, a window behind the head
            let keep = 1.0 - smooth(protect_from, protect_from + 0.25, luma(*px));
            let k = a * keep;
            if k <= 0.0 {
                continue;
            }
            let g = 2f32.powf(ev * k);
            *px = px.map(|c| to_display(to_linear(c) * g).min(1.0));
        }
    });
    Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lifts_the_face_not_the_dress() {
        // dark face in the middle, white dress below it, grey background
        let (w, h) = (120u32, 160u32);
        let face = [0.4, 0.35, 0.2, 0.15];
        let mut data = vec![[0.5f32, 0.5, 0.5]; (w * h) as usize];
        for y in 0..h {
            for x in 0..w {
                let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
                let i = (y * w + x) as usize;
                if u > 0.4 && u < 0.6 && v > 0.35 && v < 0.5 {
                    data[i] = [0.22, 0.14, 0.10]; // deep brown skin
                } else if v > 0.55 && u > 0.3 && u < 0.7 {
                    data[i] = [0.9, 0.9, 0.88]; // white dress
                }
            }
        }
        let photo = Photo { width: w, height: h, data, from_raw: true };
        let mut a = crate::analyze(&photo);
        a.stats.faces = vec![face];
        a.stats.face_need_ev = Some(a.params.exposure_ev + 0.8);
        a.stats.face_bright = Some(0.25);
        let s = Settings::default();
        let out = apply(&photo, &a, &s, &View::whole(&photo));
        let at = |p: &Photo, u: f32, v: f32| p.data[((v * h as f32) as u32 * w + (u * w as f32) as u32) as usize];
        let (f0, f1) = (at(&photo, 0.5, 0.42), at(&out, 0.5, 0.42));
        assert!(luma(f1) > luma(f0) * 1.3, "face brighter: {f0:?} -> {f1:?}");
        // skin keeps its colour: same channel ratios in linear light
        let r = |c: [f32; 3]| to_linear(c[0]) / to_linear(c[2]);
        assert!((r(f1) / r(f0) - 1.0).abs() < 0.02, "skin colour kept");
        let (d0, d1) = (at(&photo, 0.5, 0.7), at(&out, 0.5, 0.7));
        assert!((luma(d1) - luma(d0)).abs() < 0.01, "dress untouched: {d0:?} -> {d1:?}");
        // far corner untouched
        assert_eq!(at(&photo, 0.02, 0.02), at(&out, 0.02, 0.02));
        // version 1 edits: nothing changes
        let old = Settings { process: 1, ..Default::default() };
        assert!(matches!(apply(&photo, &a, &old, &View::whole(&photo)), Cow::Borrowed(_)));
    }
}
