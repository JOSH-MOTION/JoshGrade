//! Effects on a shot. The app describes every effect as a few simple steps ("ops") that the
//! preview can draw the same way (they follow the CSS filter definitions), so what is seen while
//! editing is what is exported.

use serde::{Deserialize, Serialize};
use std::fmt::Write as _;
use std::path::Path;

/// One step: `gray`[a] `sepia`[a] `sat`[s] `con`[c] `bri`[b] `hue`[degrees] `tint`[r,g,b,a] ·
/// `move`[scale at the start, scale at the end, x, y, degrees, shake] `flip` `fit` ·
/// `blur`[of the height] `sharp`[amount] `grain`[amount] `vig`[amount, inner edge] `bars`[ratio] ·
/// `fade`[in s, out s] · sound: `vol`[gain] `afade`[in s, out s] `phone` `echo`
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Op {
    pub k: String,
    #[serde(default)]
    pub v: Vec<f64>,
}

impl Op {
    pub(crate) fn n(&self, i: usize, or: f64) -> f64 {
        self.v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(or)
    }
}
pub fn find<'a>(ops: &'a [Op], k: &str) -> Option<&'a Op> {
    ops.iter().find(|o| o.k == k)
}

/// The change of colour of one pixel (0..1), as the CSS filter functions define it.
fn colour(ops: &[Op], mut c: [f64; 3]) -> [f64; 3] {
    let mat = |c: [f64; 3], m: [f64; 9]| [0, 3, 6].map(|r| (m[r] * c[0] + m[r + 1] * c[1] + m[r + 2] * c[2]).clamp(0.0, 1.0));
    for o in ops {
        c = match o.k.as_str() {
            "gray" => {
                let g = 1.0 - o.n(0, 1.0).clamp(0.0, 1.0);
                mat(c, [0.2126 + 0.7874 * g, 0.7152 - 0.7152 * g, 0.0722 - 0.0722 * g, 0.2126 - 0.2126 * g, 0.7152 + 0.2848 * g, 0.0722 - 0.0722 * g, 0.2126 - 0.2126 * g, 0.7152 - 0.7152 * g, 0.0722 + 0.9278 * g])
            }
            "sepia" => {
                let g = 1.0 - o.n(0, 1.0).clamp(0.0, 1.0);
                mat(c, [0.393 + 0.607 * g, 0.769 - 0.769 * g, 0.189 - 0.189 * g, 0.349 - 0.349 * g, 0.686 + 0.314 * g, 0.168 - 0.168 * g, 0.272 - 0.272 * g, 0.534 - 0.534 * g, 0.131 + 0.869 * g])
            }
            "sat" => {
                let s = o.n(0, 1.0).max(0.0);
                mat(c, [0.213 + 0.787 * s, 0.715 - 0.715 * s, 0.072 - 0.072 * s, 0.213 - 0.213 * s, 0.715 + 0.285 * s, 0.072 - 0.072 * s, 0.213 - 0.213 * s, 0.715 - 0.715 * s, 0.072 + 0.928 * s])
            }
            "hue" => {
                let (s, k) = o.n(0, 0.0).to_radians().sin_cos();
                mat(c, [
                    0.213 + k * 0.787 - s * 0.213, 0.715 - k * 0.715 - s * 0.715, 0.072 - k * 0.072 + s * 0.928,
                    0.213 - k * 0.213 + s * 0.143, 0.715 + k * 0.285 + s * 0.140, 0.072 - k * 0.072 - s * 0.283,
                    0.213 - k * 0.213 - s * 0.787, 0.715 - k * 0.715 + s * 0.715, 0.072 + k * 0.928 + s * 0.072,
                ])
            }
            "con" => c.map(|x| ((x - 0.5) * o.n(0, 1.0) + 0.5).clamp(0.0, 1.0)),
            "bri" => c.map(|x| (x * o.n(0, 1.0)).clamp(0.0, 1.0)),
            _ => c,
        };
    }
    // colours laid over the picture come after everything that changes the picture itself
    for o in ops.iter().filter(|o| o.k == "tint") {
        let a = o.n(3, 0.0).clamp(0.0, 1.0);
        c = [0, 1, 2].map(|i| c[i] * (1.0 - a) + o.n(i, 0.0).clamp(0.0, 1.0) * a);
    }
    c
}

/// The colour part of the effects as a .cube file, if there is any.
pub fn cube(ops: &[Op]) -> Option<String> {
    if !ops.iter().any(|o| ["gray", "sepia", "sat", "hue", "con", "bri", "tint"].contains(&o.k.as_str())) {
        return None;
    }
    const N: usize = 33;
    let mut s = format!("LUT_3D_SIZE {N}\n");
    let f = |i: usize| i as f64 / (N - 1) as f64;
    for b in 0..N {
        for g in 0..N {
            for r in 0..N {
                let c = colour(ops, [f(r), f(g), f(b)]);
                let _ = writeln!(s, "{:.6} {:.6} {:.6}", c[0], c[1], c[2]);
            }
        }
    }
    Some(s)
}

/// Where the picture is looked at from: the corners of the frame, in the picture (see the CSS
/// transform `translate() rotate() scale()` about the middle, turned around).
struct View { s0: f64, s1: f64, x: f64, y: f64, rot: f64, shake: f64 }
impl View {
    fn corners(&self, w: f64, h: f64, p: f64, sway: [f64; 3]) -> [(f64, f64); 4] {
        let s = (self.s0 + (self.s1 - self.s0) * p).max(0.02);
        let (sin, cos) = (self.rot + sway[2]).to_radians().sin_cos();
        [(-0.5, -0.5), (0.5, -0.5), (-0.5, 0.5), (0.5, 0.5)].map(|(i, j)| {
            let (a, b) = (i * w - (self.x + sway[0]) * w, j * h - (self.y + sway[1]) * h);
            (w / 2.0 + (a * cos + b * sin) / s, h / 2.0 + (b * cos - a * sin) / s)
        })
    }
}

/// The shot starts `from` frames in and is `of` frames long; `work` is where helper files go.
pub struct At { pub from: usize, pub of: usize, pub fps: f64 }

/// Filters for the picture, to follow `[input]`; ends with `[output];`.
#[allow(clippy::too_many_arguments)]
pub fn graph(ops: &[Op], (w, h): (u32, u32), at: &At, work: &Path, tag: &str, input: &str, output: &str) -> std::io::Result<String> {
    let (wf, hf) = (w as f64, h as f64);
    let mut f: Vec<String> = Vec::new();
    if find(ops, "flip").is_some() {
        f.push("hflip".into());
    }
    if let Some(m) = find(ops, "move") {
        let v = View { s0: m.n(0, 1.0), s1: m.n(1, m.n(0, 1.0)), x: m.n(2, 0.0), y: m.n(3, 0.0), rot: m.n(4, 0.0), shake: m.n(5, 0.0).max(0.0) };
        // black beyond the edges, where the frame looks past the picture
        let past = [0.0, 0.5, 1.0].iter().any(|p| [-1.0, 1.0].iter().any(|k| v.corners(wf, hf, *p, [k * v.shake, k * v.shake, k * v.shake * 20.0]).iter().any(|c| c.0 < -0.6 || c.1 < -0.6 || c.0 > wf + 0.6 || c.1 > hf + 0.6)));
        let m = if past { 8.0 } else { 0.0 };
        if past {
            f.push(format!("pad={}:{}:{m}:{m}:black", w + 16, h + 16));
        }
        let n = format!("(in-1+{})", at.from);
        let p = format!("min(1,{n}/{})", at.of.max(1));
        let t = format!("({n}/{:.6})", at.fps);
        let s = format!("max(0.02,{:.6}+({:.8})*{p})", v.s0, v.s1 - v.s0);
        let (sx, sy, sr) = if v.shake > 0.0 { sway_expr(v.shake, &t) } else { ("0".into(), "0".into(), "0".into()) };
        let r = format!("(({:.6}+{sr})*PI/180)", v.rot);
        let mut q = String::from("perspective=sense=source:eval=frame:interpolation=cubic");
        for (i, (a, b)) in [(-0.5, -0.5), (0.5, -0.5), (-0.5, 0.5), (0.5, 0.5)].iter().enumerate() {
            let a = format!("({:.4}-({sx})*{wf})", a * wf - v.x * wf);
            let b = format!("({:.4}-({sy})*{hf})", b * hf - v.y * hf);
            let _ = write!(q, ":x{i}='{:.1}+({a}*cos({r})+{b}*sin({r}))/{s}':y{i}='{:.1}+({b}*cos({r})-{a}*sin({r}))/{s}'", wf / 2.0 + m, hf / 2.0 + m);
        }
        f.push(q);
        if past {
            f.push(format!("scale={w}:{h}:flags=bicubic,setsar=1"));
        }
    }
    if let Some(c) = cube(ops) {
        let name = format!("fx{tag}.cube");
        std::fs::write(work.join(&name), c)?;
        f.push(crate::tone::lut(&name));
    }
    if let Some(o) = find(ops, "blur").filter(|o| o.n(0, 0.0) > 0.0) {
        f.push(format!("gblur=sigma={:.3}:steps=2", o.n(0, 0.0) * hf));
    }
    if let Some(o) = find(ops, "sharp") {
        f.push(format!("unsharp=5:5:{:.3}:5:5:0", o.n(0, 0.8).clamp(0.0, 3.0)));
    }
    if let Some(o) = find(ops, "grain") {
        f.push(format!("noise=c0s={}:c0f=t", (o.n(0, 0.4) * 40.0).round().clamp(1.0, 60.0)));
    }
    let mut out = String::new();
    let mut from = input.to_string();
    if let Some(o) = find(ops, "vig") {
        // the same soft dark ring as the preview, drawn once
        let name = format!("vig{tag}.png");
        vignette(&work.join(&name), w, h, o.n(0, 0.6), o.n(1, 0.45))?;
        let _ = write!(out, "[{from}]{}null[{output}v];movie={name},format=rgba,scale=out_color_matrix=bt709:out_range=tv,format=yuva420p,{}[{output}w];[{output}v][{output}w]overlay=eof_action=repeat,format=yuv420p[{output}x];", f.drain(..).map(|x| x + ",").collect::<String>(), crate::tone::TAG);
        from = format!("{output}x");
    }
    if let Some(o) = find(ops, "bars") {
        let bar = ((hf - wf / o.n(0, 2.39).max(0.5)) / 2.0).round();
        if bar >= 1.0 {
            f.push(format!("drawbox=0:0:iw:{bar}:black:fill,drawbox=0:ih-{bar}:iw:{bar}:black:fill"));
        } else if bar < 0.0 {
            // a tall frame made narrower would be all bars: leave it
        }
    }
    if let Some(o) = find(ops, "fade") {
        let (i, u, len) = (o.n(0, 0.0), o.n(1, 0.0), at.of as f64 / at.fps);
        if i > 0.0 || u > 0.0 {
            f.push(format!("setpts=PTS+{:.6}/TB", at.from as f64 / at.fps));
            if i > 0.0 {
                f.push(format!("fade=t=in:st=0:d={i:.4}"));
            }
            if u > 0.0 {
                f.push(format!("fade=t=out:st={:.4}:d={u:.4}", (len - u).max(0.0)));
            }
            f.push("setpts=PTS-STARTPTS".into());
        }
    }
    if f.is_empty() {
        f.push("null".into());
    }
    let _ = write!(out, "[{from}]{}[{output}];", f.join(","));
    Ok(out)
}

fn sway_expr(a: f64, t: &str) -> (String, String, String) {
    (
        format!("{a:.6}*(sin(5.1*{t})+0.6*sin(11.3*{t}+1))/1.6"),
        format!("{a:.6}*(sin(6.7*{t}+2)+0.6*sin(9.1*{t}))/1.6"),
        format!("{:.6}*sin(4.3*{t}+0.5)", a * 20.0),
    )
}

/// `radial-gradient(farthest-corner, transparent inner, black(amount) 100%)` on an ellipse.
fn vignette(path: &Path, w: u32, h: u32, amount: f64, inner: f64) -> std::io::Result<()> {
    let mut px = image::RgbaImage::new(w, h);
    let (cx, cy) = (w as f64 / 2.0, h as f64 / 2.0);
    for (x, y, p) in px.enumerate_pixels_mut() {
        // farthest corner of an ellipse with the shape of the frame: radii are √2 × half the sides
        let (a, b) = ((x as f64 + 0.5 - cx) / cx, (y as f64 + 0.5 - cy) / cy);
        let r = ((a * a + b * b) / 2.0).sqrt();
        let k = ((r - inner) / (1.0 - inner).max(0.01)).clamp(0.0, 1.0) * amount.clamp(0.0, 1.0);
        *p = image::Rgba([0, 0, 0, (k * 255.0).round() as u8]);
    }
    px.save(path).map_err(std::io::Error::other)
}

/// What happens to the sound of a shot before it is levelled.
pub fn sound(ops: &[Op]) -> String {
    let mut s = String::new();
    if find(ops, "phone").is_some() {
        s.push_str("highpass=f=400,highpass=f=400,lowpass=f=3000,lowpass=f=3000,volume=2,");
    }
    if let Some(o) = find(ops, "echo") {
        let a = o.n(0, 0.5).clamp(0.05, 0.9);
        let _ = write!(s, "aecho=0.9:0.8:70|140|230:{:.3}|{:.3}|{:.3},", a * 0.7, a * 0.45, a * 0.25);
    }
    s
}

/// Many parts of a sum or a product as one expression that is not deep: newer ffmpegs refuse a
/// long row of them (about a hundred).
fn joined(parts: &[String], sign: char) -> String {
    match parts {
        [] => if sign == '*' { "1" } else { "0" }.into(),
        [one] => one.clone(),
        _ => {
            let (a, b) = parts.split_at(parts.len() / 2);
            format!("({}{sign}{})", joined(a, sign), joined(b, sign))
        }
    }
}

/// Keeps sound that was made louder from breaking up.
const CEILING: &str = "alimiter=limit=0.89:level=0:latency=1";

/// Volume and fades of the shots, over the finished (levelled) sound. None = nothing to do.
pub fn volume(shots: &[(f64, f64, &[Op])]) -> Option<String> {
    let loud: Vec<(f64, f64, f64)> = shots.iter().map(|(a, len, ops)| (*a, *len, find(ops, "vol").map_or(1.0, |o| o.n(0, 1.0)))).collect();
    let mut e: Vec<String> = Vec::new();
    for (a, len, ops) in shots {
        let b = a + len;
        if let Some(o) = find(ops, "afade") {
            let (i, u) = (o.n(0, 0.0).min(*len), o.n(1, 0.0).min(*len));
            if i > 0.0 {
                e.push(format!("(1-gte(t,{a:.4})*lt(t,{:.4})*(1-(t-{a:.4})/{i:.4}))", a + i));
            }
            if u > 0.0 {
                e.push(format!("(1-gte(t,{:.4})*lt(t,{b:.4})*((t-{:.4})/{u:.4}))", b - u, b - u));
            }
        }
    }
    let fades = (!e.is_empty()).then(|| format!("asetnsamples=n=480:p=0,volume=eval=frame:volume='{}'", joined(&e, '*')));
    match (volumes(&loud), fades) {
        (Some(v), Some(f)) => Some(format!("{f},{v}")),
        (None, Some(f)) => Some(format!("{f},{CEILING}")),
        (v, None) => v,
    }
}

/// The volume of each stretch (from, length, volume) of a sound. None = nothing to do.
pub fn volumes(loud: &[(f64, f64, f64)]) -> Option<String> {
    // neighbours that are as loud as each other are one stretch: a long video has hundreds of shots
    let mut v: Vec<(f64, f64, f64)> = Vec::new();
    for (a, len, g) in loud {
        let g = if g.is_finite() { g.clamp(0.0, 4.0) } else { 1.0 };
        match v.last_mut() {
            Some(l) if (l.2 - g).abs() < 1e-3 => l.1 = a + len,
            _ => v.push((*a, a + len, g)),
        }
    }
    if v.iter().all(|x| (x.2 - 1.0).abs() < 1e-3) {
        return None;
    }
    if v.len() == 1 {
        return Some(format!("volume={:.4},{CEILING}", v[0].2));
    }
    // (sums, not products: every stretch adds what it differs from 1)
    let e: Vec<String> = v.iter().filter(|x| (x.2 - 1.0).abs() >= 1e-3).map(|(a, b, g)| format!("gte(t,{a:.4})*lt(t,{b:.4})*({:.4})", g - 1.0)).collect();
    Some(format!("asetnsamples=n=480:p=0,volume=eval=frame:volume='1+{}',{CEILING}", joined(&e, '+')))
}

/// The ffmpeg name of a transition the app offers.
pub fn transition(kind: &str) -> &'static str {
    match kind {
        "black" => "fadeblack",
        "white" => "fadewhite",
        "slideleft" => "slideleft",
        "slideright" => "slideright",
        "slideup" => "slideup",
        "wipeleft" => "wipeleft",
        "wiperight" => "wiperight",
        "circle" => "circleopen",
        "zoom" => "zoomin",
        _ => "fade",
    }
}

pub fn is_picture(p: &str) -> bool {
    matches!(Path::new(p).extension().and_then(|e| e.to_str()).map(|e| e.to_lowercase()).as_deref(), Some("jpg" | "jpeg" | "png" | "webp" | "bmp" | "tif" | "tiff"))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn op(k: &str, v: &[f64]) -> Op {
        Op { k: k.into(), v: v.to_vec() }
    }
    #[test]
    fn colours_follow_the_css_definitions() {
        // values from the filter effects spec: grayscale(1) of pure red is 0.2126 of white
        let g = colour(&[op("gray", &[1.0])], [1.0, 0.0, 0.0]);
        assert!(g.iter().all(|x| (x - 0.2126).abs() < 1e-9));
        assert_eq!(colour(&[op("sat", &[1.0]), op("hue", &[0.0]), op("con", &[1.0])], [0.2, 0.4, 0.6]).map(|x| (x * 1e6).round()), [200000.0, 400000.0, 600000.0]);
        // laid over last, whatever the order
        let a = colour(&[op("tint", &[1.0, 0.0, 0.0, 0.5]), op("bri", &[0.0])], [1.0; 3]);
        assert_eq!(a, [0.5, 0.0, 0.0]);
        assert!(cube(&[op("vig", &[0.5])]).is_none());
        assert_eq!(cube(&[op("bri", &[1.2])]).unwrap().lines().count(), 33 * 33 * 33 + 1);
    }
    #[test]
    fn a_still_frame_looks_at_the_whole_picture() {
        let v = View { s0: 1.0, s1: 1.0, x: 0.0, y: 0.0, rot: 0.0, shake: 0.0 };
        assert_eq!(v.corners(1920.0, 1080.0, 0.3, [0.0; 3]), [(0.0, 0.0), (1920.0, 0.0), (0.0, 1080.0), (1920.0, 1080.0)]);
        // twice as large shows the middle half
        let v = View { s0: 2.0, s1: 2.0, x: 0.0, y: 0.0, rot: 0.0, shake: 0.0 };
        assert_eq!(v.corners(1920.0, 1080.0, 0.3, [0.0; 3])[0], (480.0, 270.0));
        // moved right by a tenth: the left edge looks past the picture
        let v = View { s0: 1.0, s1: 1.0, x: 0.1, y: 0.0, rot: 0.0, shake: 0.0 };
        assert_eq!(v.corners(1920.0, 1080.0, 0.0, [0.0; 3])[0], (-192.0, 0.0));
    }
}
