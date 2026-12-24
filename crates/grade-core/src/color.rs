//! Small colour-math helpers. All "display" values are sRGB-encoded (gamma) in 0..1,
//! "linear" values are scene-linear sRGB primaries.

pub type Rgb = [f32; 3];

/// Rec.709 / sRGB luma weights.
pub const LUMA: Rgb = [0.2126, 0.7152, 0.0722];

#[inline]
pub fn to_linear(v: f32) -> f32 {
    if v <= 0.040_45 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// Linear -> sRGB encoding. Works for values above 1.0 too (extended range),
/// which lets the tone curve roll bright values off smoothly instead of clipping.
#[inline]
pub fn to_display(v: f32) -> f32 {
    if v <= 0.003_130_8 {
        v.max(0.0) * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

#[inline]
pub fn luma(c: Rgb) -> f32 {
    c[0] * LUMA[0] + c[1] * LUMA[1] + c[2] * LUMA[2]
}

#[inline]
pub fn max3(c: Rgb) -> f32 {
    c[0].max(c[1]).max(c[2])
}

#[inline]
pub fn min3(c: Rgb) -> f32 {
    c[0].min(c[1]).min(c[2])
}

/// HSV-style saturation in 0..1.
#[inline]
pub fn saturation(c: Rgb) -> f32 {
    let m = max3(c);
    if m <= 1e-5 {
        0.0
    } else {
        ((m - min3(c)) / m).clamp(0.0, 1.0)
    }
}

/// Hue in degrees 0..360 (0 = red). Returns 0 for greys.
#[inline]
pub fn hue(c: Rgb) -> f32 {
    let (r, g, b) = (c[0], c[1], c[2]);
    let mx = max3(c);
    let mn = min3(c);
    let d = mx - mn;
    if d <= 1e-6 {
        return 0.0;
    }
    let h = if mx == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if mx == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    h * 60.0
}

/// Smooth 0..1 weight for being inside a hue band [lo, hi] (degrees, may wrap) with soft edges.
#[inline]
pub fn hue_band(h: f32, lo: f32, hi: f32, soft: f32) -> f32 {
    // distance outside the band, handling wrap-around
    let inside = if lo <= hi { h >= lo && h <= hi } else { h >= lo || h <= hi };
    if inside {
        return 1.0;
    }
    let dist = |a: f32, b: f32| {
        let d = (a - b).abs() % 360.0;
        d.min(360.0 - d)
    };
    let d = dist(h, lo).min(dist(h, hi));
    (1.0 - d / soft).clamp(0.0, 1.0)
}

/// How much a pixel looks like skin (0..1). Skin sits in a narrow orange-red hue band
/// with moderate saturation, across all skin tones (they differ mostly in brightness).
#[inline]
pub fn skin_weight(c: Rgb) -> f32 {
    let v = max3(c);
    if v < 0.12 || !(c[0] >= c[1] && c[1] >= c[2] * 0.9) {
        return 0.0;
    }
    let s = saturation(c);
    let h = hue(c);
    let hw = hue_band(h, 8.0, 40.0, 12.0);
    let sw = if s < 0.12 {
        0.0
    } else if s < 0.2 {
        (s - 0.12) / 0.08
    } else if s <= 0.62 {
        1.0
    } else {
        (1.0 - (s - 0.62) / 0.15).max(0.0)
    };
    hw * sw
}

/// A fully-saturated colour of the given hue with its luma removed: adding it to a pixel
/// tints the pixel without changing its brightness.
pub fn tint_vector(hue_deg: f32) -> Rgb {
    let h = (hue_deg.rem_euclid(360.0)) / 60.0;
    let x = 1.0 - ((h % 2.0) - 1.0).abs();
    let c = match h as i32 {
        0 => [1.0, x, 0.0],
        1 => [x, 1.0, 0.0],
        2 => [0.0, 1.0, x],
        3 => [0.0, x, 1.0],
        4 => [x, 0.0, 1.0],
        _ => [1.0, 0.0, x],
    };
    let y = luma(c);
    [c[0] - y, c[1] - y, c[2] - y]
}

/// RGB (0..1) -> HSV with hue in degrees 0..360.
#[inline]
pub fn rgb_to_hsv(c: Rgb) -> [f32; 3] {
    let v = max3(c);
    [hue(c), saturation(c), v]
}

/// HSV (hue degrees) -> RGB.
#[inline]
pub fn hsv_to_rgb(h: f32, s: f32, v: f32) -> Rgb {
    let h = h.rem_euclid(360.0) / 60.0;
    let i = h.floor();
    let f = h - i;
    let p = v * (1.0 - s);
    let q = v * (1.0 - s * f);
    let t = v * (1.0 - s * (1.0 - f));
    match i as i32 {
        0 => [v, t, p],
        1 => [q, v, p],
        2 => [p, v, t],
        3 => [p, q, v],
        4 => [t, p, v],
        _ => [v, p, q],
    }
}

/// The eight colour bands used for the colour mixer and the colour wheel,
/// with their centre hues in degrees (same split as Lightroom's HSL panel).
pub const BAND_NAMES: [&str; 8] = ["Red", "Orange", "Yellow", "Green", "Aqua", "Blue", "Purple", "Magenta"];
pub const BAND_HUES: [f32; 8] = [0.0, 30.0, 60.0, 120.0, 180.0, 220.0, 270.0, 320.0];

/// How much a hue belongs to each band. Weights always sum to 1 and blend smoothly
/// between neighbouring bands, so adjustments never create hard edges.
#[inline]
pub fn band_weights(h: f32) -> [f32; 8] {
    let h = h.rem_euclid(360.0);
    let mut w = [0.0f32; 8];
    for i in 0..8 {
        let a = BAND_HUES[i];
        let b = if i == 7 { 360.0 } else { BAND_HUES[i + 1] };
        if h >= a && h < b {
            let t = (h - a) / (b - a);
            w[i] = 1.0 - t;
            w[(i + 1) % 8] = t;
            break;
        }
    }
    w
}

/// OKLab (Björn Ottosson) from display-encoded sRGB. Perceptual: equal steps look equal, and hue
/// stays constant along lines toward grey (unlike HSV), so it is used for colour-by-hue work.
pub fn oklab(c: Rgb) -> [f32; 3] {
    let [r, g, b] = c.map(to_linear);
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).max(0.0).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).max(0.0).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).max(0.0).cbrt();
    [
        0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
        1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
        0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
    ]
}

/// Display-encoded sRGB from OKLab (out-of-range values are not clipped).
pub fn from_oklab(o: [f32; 3]) -> Rgb {
    let l = o[0] + 0.3963377774 * o[1] + 0.2158037573 * o[2];
    let m = o[0] - 0.1055613458 * o[1] - 0.0638541728 * o[2];
    let s = o[0] - 0.0894841775 * o[1] - 1.2914855480 * o[2];
    let (l, m, s) = (l * l * l, m * m * m, s * s * s);
    [
        4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
        -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
        -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s,
    ]
    .map(|v| to_display(v.max(0.0)))
}

/// Centre hues (OKLCh degrees) of the eight mixer bands: Red, Orange, Yellow, Green, Aqua,
/// Blue, Purple, Magenta — placed where those colours actually sit in a perceptual wheel.
pub const OK_BAND_HUES: [f32; 8] = [25.0, 60.0, 100.0, 140.0, 195.0, 255.0, 295.0, 335.0];

/// Band weights for an OKLCh hue; neighbours blend smoothly and the weights sum to 1.
pub fn ok_band_weights(h: f32) -> [f32; 8] {
    let h = h.rem_euclid(360.0);
    let mut w = [0.0f32; 8];
    for i in 0..8 {
        let a = OK_BAND_HUES[i];
        let mut b = OK_BAND_HUES[(i + 1) % 8];
        if b <= a {
            b += 360.0;
        }
        let hh = if h < a { h + 360.0 } else { h };
        if hh >= a && hh < b {
            let t = (hh - a) / (b - a);
            let t = t * t * (3.0 - 2.0 * t);
            w[i] = 1.0 - t;
            w[(i + 1) % 8] = t;
            break;
        }
    }
    w
}

/// Display sRGB for an OKLCh colour; if it falls outside sRGB, colourfulness is reduced (same
/// hue, same lightness) until it fits, instead of clipping channels and shifting the hue.
pub fn oklch_in_gamut(l: f32, c: f32, h_rad: f32) -> Rgb {
    let (ca, sa) = (h_rad.cos(), h_rad.sin());
    let l = l.clamp(0.0, 1.0);
    let at = |k: f32| oklab_to_linear([l, k * ca, k * sa]);
    let ok = |p: [f32; 3]| p.iter().all(|v| *v >= -1e-4 && *v <= 1.0 + 1e-4);
    let p = at(c);
    if ok(p) {
        return p.map(|v| to_display(v.clamp(0.0, 1.0)));
    }
    let (mut lo, mut hi) = (0.0f32, c);
    for _ in 0..12 {
        let m = 0.5 * (lo + hi);
        if ok(at(m)) {
            lo = m;
        } else {
            hi = m;
        }
    }
    at(lo).map(|v| to_display(v.clamp(0.0, 1.0)))
}

/// Linear sRGB (not clipped) from OKLab.
pub fn oklab_to_linear(o: [f32; 3]) -> [f32; 3] {
    let l = o[0] + 0.3963377774 * o[1] + 0.2158037573 * o[2];
    let m = o[0] - 0.1055613458 * o[1] - 0.0638541728 * o[2];
    let s = o[0] - 0.0894841775 * o[1] - 1.2914855480 * o[2];
    let (l, m, s) = (l * l * l, m * m * m, s * s * s);
    [
        4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
        -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
        -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s,
    ]
}
