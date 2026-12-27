//! Making two cameras look alike: the same face, seen by both at the same moment, says how one
//! camera's colour and brightness differ from the other's. Backgrounds can't tell (each camera
//! sees a different one), and correcting each camera by itself keeps their difference.

use crate::color::{to_display, to_linear};
use crate::{Grade, Photo};
use std::fmt::Write as _;

/// Skin tone of the biggest face, in linear light: the middle tones of the cheeks and nose, so
/// shine, beard, brows and background don't count. None = no face big enough to trust.
pub fn face_tone(photo: &Photo, faces: &[[f32; 4]]) -> Option<[f32; 3]> {
    let f = faces.iter().max_by(|a, b| a[3].total_cmp(&b[3])).filter(|f| f[3] > 0.08)?;
    let (w, h) = (photo.width as f32, photo.height as f32);
    let (x0, x1) = ((f[0] + f[2] * 0.22) * w, (f[0] + f[2] * 0.78) * w);
    let (y0, y1) = ((f[1] + f[3] * 0.42) * h, (f[1] + f[3] * 0.68) * h);
    let mut px: Vec<[f32; 3]> = Vec::new();
    for y in y0.max(0.0) as u32..(y1.max(0.0) as u32).min(photo.height) {
        for x in x0.max(0.0) as u32..(x1.max(0.0) as u32).min(photo.width) {
            px.push(photo.data[(y * photo.width + x) as usize].map(to_linear));
        }
    }
    if px.len() < 60 {
        return None;
    }
    let y = |p: &[f32; 3]| 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2];
    px.sort_by(|a, b| y(a).total_cmp(&y(b)));
    let mid = &px[px.len() * 3 / 10..px.len() * 7 / 10];
    let m = [0, 1, 2].map(|c| mid.iter().map(|p| p[c]).sum::<f32>() / mid.len() as f32);
    // too dark or blown out to measure
    (m.iter().all(|v| *v > 0.002) && m.iter().all(|v| *v < 0.93)).then_some(m)
}

/// Channel gains (linear light) that bring the other camera to the main one, from pairs of
/// (main, other) skin tones. Colour is matched fully; brightness mostly, because the light
/// falls differently on a face seen from the side.
pub fn gains(pairs: &[([f32; 3], [f32; 3])]) -> Option<[f32; 3]> {
    if pairs.is_empty() {
        return None;
    }
    let med = |mut v: Vec<f32>| {
        v.sort_by(f32::total_cmp);
        v[v.len() / 2]
    };
    let g = [0, 1, 2].map(|c| med(pairs.iter().map(|(a, b)| (a[c] / b[c]).log2()).collect()));
    let light = 0.2126 * g[0] + 0.7152 * g[1] + 0.0722 * g[2];
    // two people in the two pictures, or a coloured light on one side: leave the cameras alone
    if light.abs() > 2.0 || g.iter().any(|v| (v - light).abs() > 0.9) {
        return None;
    }
    Some(g.map(|v| 2f32.powf(v - light + light * 0.8)))
}

/// A .cube that first brings the other camera to the main one, then grades it like the main one.
pub fn matched_cube(grade: &Grade, gain: [f32; 3], size: usize) -> String {
    let d = (size - 1) as f32;
    let mut s = format!("TITLE \"JoshGrade camera match\"\nLUT_3D_SIZE {size}\nDOMAIN_MIN 0.0 0.0 0.0\nDOMAIN_MAX 1.0 1.0 1.0\n");
    // rolls off instead of clipping when the match makes a camera brighter
    let soft = |v: f32| if v <= 0.8 { v } else { 0.8 + 0.2 * (1.0 - (-(v - 0.8) / 0.2).exp()) };
    let up = gain.iter().any(|g| *g > 1.0);
    for b in 0..size {
        for g in 0..size {
            for r in 0..size {
                let p = [r, g, b].map(|v| to_linear(v as f32 / d));
                let q = [0, 1, 2].map(|c| { let v = p[c] * gain[c]; to_display(if up { soft(v) } else { v }) });
                let o = grade.apply_px(q);
                let _ = writeln!(s, "{:.6} {:.6} {:.6}", o[0], o[1], o[2]);
            }
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_tinted_camera_comes_back() {
        let skin = [0.22f32, 0.12, 0.075];
        let tint = [1.25f32, 1.0, 0.7];
        let img = |k: [f32; 3]| Photo { width: 100, height: 100, data: (0..10_000).map(|i| { let n = 0.9 + 0.2 * ((i * 7919 % 101) as f32 / 101.0); [0, 1, 2].map(|c| to_display(skin[c] * k[c] * n)) }).collect(), from_raw: false };
        let face = [[0.3, 0.2, 0.4, 0.6]];
        let (a, b) = (face_tone(&img([1.0; 3]), &face).unwrap(), face_tone(&img(tint), &face).unwrap());
        let g = gains(&[(a, b)]).unwrap();
        // red against green, blue against green: as in the main camera
        for c in [0, 2] {
            assert!((g[c] / g[1] * tint[c] - 1.0).abs() < 0.03, "{g:?}");
        }
        // different people must not turn one camera orange
        assert!(gains(&[([0.5, 0.2, 0.05], [0.1, 0.2, 0.3])]).is_none());
        assert!(gains(&[]).is_none() && face_tone(&img([1.0; 3]), &[]).is_none());
    }
}
