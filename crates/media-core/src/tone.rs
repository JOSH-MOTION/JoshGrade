//! One colour language inside every export: BT.709, video range, SDR.
//!
//! Cameras, phones, photos and logos all say their colours differently, and ffmpeg guesses when it
//! isn't told (and guesses differently from version to version). A step through RGB and back could
//! move skin and greens a little, and pieces of one video could carry different labels. So every
//! source is brought to the same form first, every trip through RGB names its matrix, and the
//! result is labelled.
use crate::ffmpeg::{self, Tools};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const TAG: &str = "setparams=range=tv:color_primaries=bt709:color_trc=bt709:colorspace=bt709";
/// From the common form to RGB.
pub const TO_RGB: &str = "scale=in_color_matrix=bt709:in_range=tv:flags=bicubic+accurate_rnd+full_chroma_int,format=gbrp";
/// From RGB back to the common form.
pub const TO_YUV: &str = "scale=in_range=pc:out_color_matrix=bt709:out_range=tv:flags=bicubic+accurate_rnd+full_chroma_int,format=yuv420p,setparams=range=tv:color_primaries=bt709:color_trc=bt709:colorspace=bt709";
/// For the encoder.
pub const LABEL: [&str; 8] = ["-color_range", "tv", "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709"];

/// A .cube on a picture in the common form.
pub fn lut(cube: &str) -> String {
    format!("{TO_RGB},lut3d=file='{}':interp=tetrahedral,{TO_YUV}", crate::edit::filter_path(cube))
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Hdr {
    /// iPhones, Sony and most cameras' HDR.
    Hlg,
    /// HDR10, Samsung.
    Pq,
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Colour {
    /// The YUV matrix, when it isn't BT.709.
    matrix: Option<&'static str>,
    full: bool,
    rgb: bool,
    hdr: Option<Hdr>,
}

/// How a file says its colours. Remembered while the app runs.
pub fn of(tools: &Tools, path: &Path) -> Colour {
    type Seen = Mutex<Option<HashMap<(PathBuf, Option<std::time::SystemTime>), Colour>>>;
    static SEEN: Seen = Mutex::new(None);
    let key = (path.to_path_buf(), std::fs::metadata(path).and_then(|m| m.modified()).ok());
    if let Some(c) = SEEN.lock().unwrap().as_ref().and_then(|m| m.get(&key)) {
        return *c;
    }
    let out = ffmpeg::command(&tools.ffprobe)
        .args(["-v", "error", "-select_streams", "v:0", "-show_entries", "stream=pix_fmt,height,width,color_range,color_space,color_transfer", "-of", "default=nw=1"])
        .arg(path)
        .output();
    let Ok(out) = out else { return Colour::default() };
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let get = |k: &str| text.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix('=')).unwrap_or("").to_string();
    let c = read(&get("pix_fmt"), &get("color_range"), &get("color_space"), &get("color_transfer"), get("width").parse().unwrap_or(0), get("height").parse().unwrap_or(0));
    SEEN.lock().unwrap().get_or_insert_with(HashMap::new).insert(key, c);
    c
}

fn read(pix: &str, range: &str, space: &str, transfer: &str, w: u32, h: u32) -> Colour {
    let rgb = ["rgb", "bgr", "gbr", "pal8", "argb", "abgr", "mono"].iter().any(|p| pix.starts_with(p));
    let matrix = match space {
        "bt709" | "gbr" => None,
        "bt470bg" | "smpte170m" | "fcc" => Some("bt601"),
        "smpte240m" => Some("smpte240m"),
        "bt2020nc" | "bt2020c" => Some("bt2020"),
        // nothing said: players take small pictures as SD and the rest as HD
        _ if pix.starts_with("yuvj") || w.max(h) < 1000 && w.min(h) < 650 => Some("bt601"),
        _ => None,
    };
    let hdr = match transfer {
        "arib-std-b67" => Some(Hdr::Hlg),
        "smpte2084" => Some(Hdr::Pq),
        _ => None,
    };
    Colour { matrix: if rgb { None } else { matrix }, full: range == "pc" || pix.starts_with("yuvj"), rgb, hdr: hdr.filter(|_| !rgb) }
}

impl Colour {
    /// What a `scale` needs to read this file rightly, when its result is RGB.
    pub fn read(&self) -> String {
        if self.rgb {
            return String::new();
        }
        format!(":in_color_matrix={}:in_range={}", self.matrix.unwrap_or("bt709"), if self.full { "pc" } else { "tv" })
    }

    /// Scale (its options) and `rest` (filters ending in a comma, or nothing), into the common
    /// form. HDR is brought to SDR, unless a grade made from the picture as it is follows.
    pub fn bring(&self, scale: &str, rest: &str, graded: bool) -> std::io::Result<String> {
        if let Some(h) = self.hdr.filter(|_| !graded) {
            let cube = hdr_cube(h)?;
            return Ok(format!("scale={scale}{},format=gbrp10le,{rest}lut3d=file='{}':interp=tetrahedral,{TO_YUV}", self.read(), crate::edit::filter_path(&cube.to_string_lossy())));
        }
        let mut s = format!("scale={scale}");
        if self.rgb {
            s.push_str(":out_color_matrix=bt709:out_range=tv");
        } else {
            if let Some(m) = self.matrix {
                let _ = write!(s, ":in_color_matrix={m}:out_color_matrix=bt709");
            }
            if self.full {
                s.push_str(":in_range=pc:out_range=tv");
            }
        }
        Ok(format!("{s},format=yuv420p,{rest}{TAG}"))
    }
}

/// HDR signal (BT.2020) to an SDR one (BT.709): white of paper stays near white, and what is
/// brighter is folded in smoothly instead of being cut off.
pub fn hdr_to_sdr(kind: Hdr, c: [f32; 3]) -> [f32; 3] {
    let nits: [f32; 3] = match kind {
        Hdr::Hlg => {
            let e = c.map(|v| if v <= 0.5 { v * v / 3.0 } else { (((v - 0.559_910_7) / 0.178_832_77).exp() + 0.284_668_92) / 12.0 });
            let y = 0.2627 * e[0] + 0.6780 * e[1] + 0.0593 * e[2];
            e.map(|v| 1000.0 * y.max(1e-6).powf(0.2) * v)
        }
        Hdr::Pq => c.map(|v| {
            let p = v.max(0.0).powf(1.0 / 78.843_75);
            10_000.0 * ((p - 0.835_937_5).max(0.0) / (18.851_563 - 18.6875 * p)).powf(1.0 / 0.159_301_76)
        }),
    };
    let l = nits.map(|v| v / 203.0);
    let r = [1.6605 * l[0] - 0.5876 * l[1] - 0.0728 * l[2], -0.1246 * l[0] + 1.1329 * l[1] - 0.0083 * l[2], -0.0182 * l[0] - 0.1006 * l[1] + 1.1187 * l[2]].map(|v| v.max(0.0));
    let top = r[0].max(r[1]).max(r[2]);
    let (knee, peak) = (0.55f32, 1000.0 / 203.0);
    let to = if top <= knee {
        top
    } else {
        let (u, m) = ((top - knee) / (1.0 - knee), (peak - knee) / (1.0 - knee));
        (knee + (1.0 - knee) * u * (1.0 + u / (m * m)) / (1.0 + u)).min(1.0)
    };
    let k = if top > 1e-6 { to / top } else { 1.0 };
    r.map(|v| (v * k).clamp(0.0, 1.0).powf(1.0 / 2.4))
}

fn hdr_cube(kind: Hdr) -> std::io::Result<PathBuf> {
    const N: usize = 33;
    let path = std::env::temp_dir().join(if kind == Hdr::Hlg { "joshgrade-hlg-1.cube" } else { "joshgrade-pq-1.cube" });
    if path.exists() {
        return Ok(path);
    }
    let mut s = format!("LUT_3D_SIZE {N}\n");
    let v = |i: usize| i as f32 / (N - 1) as f32;
    for b in 0..N {
        for g in 0..N {
            for r in 0..N {
                let [x, y, z] = hdr_to_sdr(kind, [v(r), v(g), v(b)]);
                let _ = writeln!(s, "{x:.5} {y:.5} {z:.5}");
            }
        }
    }
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&tmp, s)?;
    std::fs::rename(&tmp, &path)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_files_say() {
        assert_eq!(read("yuv420p", "tv", "bt709", "bt709", 1920, 1080), Colour::default());
        assert_eq!(read("yuv420p", "", "", "", 1080, 1920), Colour::default());
        assert_eq!(read("yuv420p", "", "", "", 720, 576).matrix, Some("bt601"));
        assert_eq!(read("yuvj420p", "pc", "bt470bg", "", 6000, 4000), Colour { matrix: Some("bt601"), full: true, ..Default::default() });
        assert!(read("rgb24", "pc", "gbr", "", 900, 900).rgb);
        assert_eq!(read("yuv420p10le", "tv", "bt2020nc", "arib-std-b67", 1920, 1080), Colour { matrix: Some("bt2020"), hdr: Some(Hdr::Hlg), ..Default::default() });
        // an ordinary clip that needs nothing is only labelled
        assert_eq!(Colour::default().bring("640:360", "", false).unwrap(), format!("scale=640:360,format=yuv420p,{TAG}"));
    }

    #[test]
    fn hdr_folds_in_smoothly() {
        for k in [Hdr::Hlg, Hdr::Pq] {
            let g: Vec<f32> = (0..=100).map(|i| hdr_to_sdr(k, [i as f32 / 100.0; 3])[1]).collect();
            assert!(g.windows(2).all(|w| w[1] >= w[0] - 1e-5) && g[0] < 0.01);
        }
        let white = hdr_to_sdr(Hdr::Hlg, [0.75; 3]);
        assert!((0.85..0.95).contains(&white[1]) && white.iter().all(|v| (v - white[1]).abs() < 0.01), "{white:?}");
        let grey = hdr_to_sdr(Hdr::Hlg, [0.38; 3])[1];
        assert!((0.38..0.48).contains(&grey), "{grey}");
        assert!(hdr_to_sdr(Hdr::Hlg, [1.0; 3])[1] > 0.99);
    }
}
