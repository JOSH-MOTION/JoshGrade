//! Log footage: C-Log, S-Log, V-Log and the others, turned into a normal picture (BT.709) with the
//! curves and colour spaces the camera makers publish. Checked number by number against the
//! `colour-science` library in the tests below.
use serde::Serialize;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
enum Curve {
    CLog,
    CLog2,
    CLog3,
    SLog2,
    SLog3,
    VLog,
    FLog,
    FLog2,
    NLog,
    DLog,
    Apple,
}
type Primaries = [[f64; 2]; 3];
const BT709: Primaries = [[0.64, 0.33], [0.30, 0.60], [0.15, 0.06]];
const BT2020: Primaries = [[0.708, 0.292], [0.170, 0.797], [0.131, 0.046]];
const CINEMA: Primaries = [[0.74, 0.27], [0.17, 1.14], [0.08, -0.10]];
const SGAMUT3: Primaries = [[0.73, 0.28], [0.14, 0.855], [0.10, -0.05]];
const SGAMUT3_CINE: Primaries = [[0.766, 0.275], [0.225, 0.800], [0.089, -0.087]];
const VGAMUT: Primaries = [[0.73, 0.28], [0.165, 0.84], [0.10, -0.03]];
const DGAMUT: Primaries = [[0.71, 0.31], [0.21, 0.88], [0.09, -0.08]];

/// One way of filming in log.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Log {
    pub id: &'static str,
    pub name: &'static str,
    pub maker: &'static str,
    curve: Curve,
    from: Primaries,
}
const fn log(id: &'static str, maker: &'static str, name: &'static str, curve: Curve, from: Primaries) -> Log {
    Log { id, name, maker, curve, from }
}
pub const ALL: &[Log] = &[
    log("clog3-cinema", "Canon", "C-Log3, Cinema Gamut", Curve::CLog3, CINEMA),
    log("clog3-2020", "Canon", "C-Log3, BT.2020", Curve::CLog3, BT2020),
    log("clog3-709", "Canon", "C-Log3, BT.709", Curve::CLog3, BT709),
    log("clog2-cinema", "Canon", "C-Log2, Cinema Gamut", Curve::CLog2, CINEMA),
    log("clog2-2020", "Canon", "C-Log2, BT.2020", Curve::CLog2, BT2020),
    log("clog2-709", "Canon", "C-Log2, BT.709", Curve::CLog2, BT709),
    log("clog-709", "Canon", "C-Log, BT.709", Curve::CLog, BT709),
    log("clog-2020", "Canon", "C-Log, BT.2020", Curve::CLog, BT2020),
    log("clog-cinema", "Canon", "C-Log, Cinema Gamut", Curve::CLog, CINEMA),
    log("slog3-cine", "Sony", "S-Log3, S-Gamut3.Cine", Curve::SLog3, SGAMUT3_CINE),
    log("slog3-sgamut3", "Sony", "S-Log3, S-Gamut3", Curve::SLog3, SGAMUT3),
    log("slog2", "Sony", "S-Log2, S-Gamut", Curve::SLog2, SGAMUT3), // S-Gamut has the same corners
    log("vlog", "Panasonic", "V-Log", Curve::VLog, VGAMUT),
    log("flog", "Fujifilm", "F-Log", Curve::FLog, BT2020),
    log("flog2", "Fujifilm", "F-Log2", Curve::FLog2, BT2020),
    log("nlog", "Nikon", "N-Log", Curve::NLog, BT2020),
    log("dlog", "DJI", "D-Log", Curve::DLog, DGAMUT),
    log("applelog", "iPhone", "Apple Log", Curve::Apple, BT2020),
];
pub fn by_id(id: &str) -> Option<Log> {
    ALL.iter().find(|l| l.id == id).copied()
}

impl Curve {
    /// Sony, Panasonic, Fujifilm, Nikon and DJI say which code number a brightness gets, whatever
    /// the file says about its range. Canon and Apple say it as a part of the range.
    fn by_code(self) -> bool {
        !matches!(self, Curve::CLog | Curve::CLog2 | Curve::CLog3 | Curve::Apple)
    }
    /// The light that was filmed: 0.18 = a grey card, 1.0 = a perfect white. `y` is the code as a
    /// part of 1023, with black at 64 for the ones that are said as a part of the range.
    fn light(self, y: f64) -> f64 {
        let ten = |x: f64| 10f64.powf(x);
        let legal = |y: f64| (y * 1023.0 - 64.0) / 876.0;
        match self {
            Curve::CLog => {
                let (d, c) = (0.125_122_48, 0.453_101_79);
                0.9 * if y < d { -(ten((d - y) / c) - 1.0) / 10.1596 } else { (ten((y - d) / c) - 1.0) / 10.1596 }
            }
            Curve::CLog2 => {
                let (d, c) = (0.092_864_125, 0.241_360_77);
                0.9 * if y < d { -(ten((d - y) / c) - 1.0) / 87.099_375_46 } else { (ten((y - d) / c) - 1.0) / 87.099_375_46 }
            }
            Curve::CLog3 => {
                0.9 * if y < 0.097_465_473 {
                    -(ten((0.127_839_01 - y) / 0.367_268_45) - 1.0) / 14.983_25
                } else if y <= 0.152_778_91 {
                    (y - 0.125_122_19) / 1.975_479_8
                } else {
                    (ten((y - 0.122_405_37) / 0.367_268_45) - 1.0) / 14.983_25
                }
            }
            Curve::SLog2 => {
                let x = legal(y);
                0.9 * 219.0 / 155.0 * if x >= 0.030_001_222_851_889_303 { ten((x - 0.616_596 - 0.03) / 0.432_699) - 0.037_584 } else { (x - 0.030_001_222_851_889_303) / 5.0 }
            }
            Curve::SLog3 => {
                if y >= 171.210_294_6 / 1023.0 {
                    ten((y * 1023.0 - 420.0) / 261.5) * 0.19 - 0.01
                } else {
                    (y * 1023.0 - 95.0) * 0.011_25 / (171.210_294_6 - 95.0)
                }
            }
            Curve::VLog => if y < 0.181 { (y - 0.125) / 5.6 } else { ten((y - 0.598_206) / 0.241_514) - 0.008_73 },
            Curve::FLog => if y < 0.100_537_775_223_865 { (y - 0.092_864) / 8.735_631 } else { ten((y - 0.790_453) / 0.344_676) / 0.555_556 - 0.009_468 / 0.555_556 },
            Curve::FLog2 => if y < 0.100_686_685_370_811 { (y - 0.092_864) / 8.799_461 } else { ten((y - 0.384_316) / 0.245_281) / 5.555_556 - 0.064_829 / 5.555_556 },
            Curve::NLog => if y < 452.0 / 1023.0 { (y / (650.0 / 1023.0)).powi(3) - 0.0075 } else { ((y - 619.0 / 1023.0) / (150.0 / 1023.0)).exp() },
            Curve::DLog => if y <= 0.14 { (y - 0.0929) / 6.025 } else { (ten(3.896_16 * y - 2.277_52) - 0.0108) / 0.9892 },
            Curve::Apple => {
                let p = legal(y);
                let (r0, rt) = (-0.056_410_88, 0.01);
                if p >= 47.287_112_36 * (rt - r0) * (rt - r0) { 2f64.powf((p - 0.693_369_45) / 0.085_504_79) - 0.009_640_52 } else if p >= 0.0 { (p / 47.287_112_36).sqrt() + r0 } else { r0 }
            }
        }
    }
}

type M = [[f64; 3]; 3];
fn times(m: &M, v: [f64; 3]) -> [f64; 3] {
    [0, 1, 2].map(|i| m[i][0] * v[0] + m[i][1] * v[1] + m[i][2] * v[2])
}
fn inverse(m: &M) -> M {
    let c = |a: usize, b: usize, d: usize, e: usize| m[a][b] * m[d][e] - m[a][e] * m[d][b];
    let det = m[0][0] * c(1, 1, 2, 2) - m[0][1] * c(1, 0, 2, 2) + m[0][2] * c(1, 0, 2, 1);
    [
        [c(1, 1, 2, 2) / det, -c(0, 1, 2, 2) / det, c(0, 1, 1, 2) / det],
        [-c(1, 0, 2, 2) / det, c(0, 0, 2, 2) / det, -c(0, 0, 1, 2) / det],
        [c(1, 0, 2, 1) / det, -c(0, 0, 2, 1) / det, c(0, 0, 1, 1) / det],
    ]
}
/// RGB of these corners to XYZ, white at D65.
fn to_xyz(p: &Primaries) -> M {
    let col = |c: [f64; 2]| [c[0] / c[1], 1.0, (1.0 - c[0] - c[1]) / c[1]];
    let (r, g, b, w) = (col(p[0]), col(p[1]), col(p[2]), col([0.3127, 0.3290]));
    let m: M = [0, 1, 2].map(|i| [r[i], g[i], b[i]]);
    let s = times(&inverse(&m), w);
    m.map(|row| [row[0] * s[0], row[1] * s[1], row[2] * s[2]])
}
fn matrix(from: &Primaries, to: &Primaries) -> M {
    let (a, b) = (to_xyz(from), inverse(&to_xyz(to)));
    let c = [0, 1, 2].map(|j| times(&b, [a[0][j], a[1][j], a[2][j]]));
    [0, 1, 2].map(|i| [c[0][i], c[1][i], c[2][i]])
}

impl Log {
    /// Ready to turn many colours.
    pub fn ready(self, full: bool) -> Ready {
        // Canon and Apple files that use every number stop at the top of the range
        let peak = self.curve.light(if full && !self.curve.by_code() { 940.0 / 1023.0 } else { 1.0 });
        Ready { log: self, full, m: matrix(&self.from, &BT709), peak: peak.max(1.5).powf(1.2) }
    }
}
pub struct Ready {
    log: Log,
    /// The file says that it uses all the numbers from 0 to 1023.
    full: bool,
    m: M,
    peak: f64,
}
impl Ready {
    /// A picture point read as numbers alone (0 = 0, 1 = 1023) to one for the screen.
    pub fn show(&self, c: [f32; 3]) -> [f32; 3] {
        let mut c = c.map(f64::from);
        if !self.full {
            // read as if it used all numbers, its colour came out a little too strong
            let y = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
            c = c.map(|v| y + (v - y) * 876.0 / 896.0);
        } else if !self.log.curve.by_code() {
            c = c.map(|v| (v * 876.0 + 64.0) / 1023.0);
        }
        let l = times(&self.m, c.map(|v| self.log.curve.light(v)));
        // a scene is shown with a little more contrast than it had, as HLG and TV do
        let y = (0.2126 * l[0] + 0.7152 * l[1] + 0.0722 * l[2]).max(0.0);
        let mut l = l.map(|v| v * y.max(1e-6).powf(0.2));
        // colours the screen doesn't have come in towards grey, and keep their hue
        let (y, low) = (y.powf(1.2), l[0].min(l[1]).min(l[2]));
        if low < 0.0 {
            let k = if y > 0.0 { y / (y - low) } else { 0.0 };
            l = l.map(|v| y + (v - y) * k);
        }
        // white stays below the top, and what is brighter is folded in smoothly
        let top = l[0].max(l[1]).max(l[2]);
        let (knee, peak) = (0.55, self.peak);
        let to = if top <= knee {
            top
        } else {
            let (u, m) = ((top - knee) / (1.0 - knee), (peak - knee) / (1.0 - knee));
            (knee + (1.0 - knee) * u * (1.0 + u / (m * m)) / (1.0 + u)).min(1.0)
        };
        let k = if top > 1e-9 { to / top } else { 1.0 };
        l.map(|v| ((v * k).clamp(0.0, 1.0)).powf(1.0 / 2.4) as f32)
    }

    /// The number that means no light at all.
    fn floor(&self) -> f64 {
        let (mut a, mut b) = (0.0f64, 0.5f64);
        for _ in 0..50 {
            let m = (a + b) / 2.0;
            let y = if self.full && !self.log.curve.by_code() { (m * 876.0 + 64.0) / 1023.0 } else { m };
            if self.log.curve.light(y) < 0.0 { a = m } else { b = m }
        }
        (a * 1023.0).floor()
    }
    /// Before the table: its first step begins at black, where the eye sees every small error.
    pub fn stretch(&self) -> String {
        let f = self.floor();
        let e = format!("clip((val-{f})*1023/{},0,1023)", 1023.0 - f);
        format!("lutrgb=r='{e}':g='{e}':b='{e}'")
    }

    /// The same as a table for the video engine.
    pub fn cube(&self) -> std::io::Result<PathBuf> {
        const N: usize = 65;
        let path = std::env::temp_dir().join(format!("joshgrade-{}-{}-2.cube", self.log.id, if self.full { "full" } else { "tv" }));
        if path.exists() {
            return Ok(path);
        }
        use std::fmt::Write as _;
        let mut s = format!("LUT_3D_SIZE {N}\n");
        let f = self.floor() / 1023.0;
        let v = |i: usize| (f + (1.0 - f) * i as f64 / (N - 1) as f64) as f32;
        for b in 0..N {
            for g in 0..N {
                for r in 0..N {
                    let c = self.show([v(r), v(g), v(b)]);
                    let _ = writeln!(s, "{:.6} {:.6} {:.6}", c[0], c[1], c[2]);
                }
            }
        }
        // whole or not at all: another export may be reading it
        static N_: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let tmp = path.with_extension(format!("{}-{}.tmp", std::process::id(), N_.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        std::fs::write(&tmp, s)?;
        std::fs::rename(&tmp, &path).or_else(|e| if path.exists() { Ok(()) } else { Err(e) })?;
        Ok(path)
    }
}

// ------------------------------------------------------------------ what the camera wrote down

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Told {
    /// One of `ALL`, or None: the camera says that this isn't log.
    pub log: Option<&'static str>,
}

/// What the camera itself wrote in the file about log. None = it doesn't say.
pub fn told(path: &Path) -> Option<Told> {
    let mut f = std::fs::File::open(path).ok()?;
    sony(&mut f, path).or_else(|| canon(&mut f))
}

struct Bx {
    kind: [u8; 4],
    at: u64,
    len: u64,
}
/// The boxes an MP4 or MOV is made of, between two places.
fn boxes(f: &mut std::fs::File, mut at: u64, end: u64) -> Vec<Bx> {
    let mut v = Vec::new();
    while at + 8 <= end && v.len() < 4000 {
        let mut h = [0u8; 16];
        if f.seek(SeekFrom::Start(at)).is_err() || f.read_exact(&mut h[..8]).is_err() {
            break;
        }
        let mut n = u32::from_be_bytes([h[0], h[1], h[2], h[3]]) as u64;
        let mut head = 8;
        if n == 1 {
            if f.read_exact(&mut h[8..]).is_err() {
                break;
            }
            n = u64::from_be_bytes(h[8..].try_into().unwrap());
            head = 16;
        } else if n == 0 {
            n = end - at;
        }
        if n < head || at + n > end {
            break;
        }
        v.push(Bx { kind: [h[4], h[5], h[6], h[7]], at: at + head, len: n - head });
        at += n;
    }
    v
}
fn bytes(f: &mut std::fs::File, b: &Bx, most: u64) -> Vec<u8> {
    let mut v = vec![0; b.len.min(most) as usize];
    if f.seek(SeekFrom::Start(b.at)).is_err() || f.read_exact(&mut v).is_err() {
        v.clear();
    }
    v
}

/// Sony writes a small XML into the file, and beside it on the card (C0001M01.XML).
fn sony(f: &mut std::fs::File, path: &Path) -> Option<Told> {
    let end = f.metadata().ok()?.len();
    let mut texts: Vec<Vec<u8>> = Vec::new();
    for b in boxes(f, 0, end).iter().filter(|b| matches!(&b.kind, b"meta" | b"uuid")) {
        texts.push(bytes(f, b, 2 << 20));
    }
    let stem = path.file_stem()?.to_string_lossy().into_owned();
    for n in [format!("{stem}M01.XML"), format!("{stem}M01.xml")] {
        let p = path.with_file_name(n);
        if std::fs::metadata(&p).is_ok_and(|m| m.len() < 4 << 20) {
            texts.extend(std::fs::read(p));
        }
    }
    texts.iter().find_map(|t| sony_xml(&String::from_utf8_lossy(t)))
}
fn sony_xml(t: &str) -> Option<Told> {
    let item = |name: &str| {
        let i = t.find(&format!("\"{name}\""))?;
        // the value stands in the same tag, before or after the name
        let tag = &t[t[..i].rfind('<')?..i + t[i..].find('>')?];
        let v = &tag[tag.find("value=\"")? + 7..];
        Some(v[..v.find('"')?].to_lowercase())
    };
    let (gamma, gamut) = (item("CaptureGammaEquation")?, item("CaptureColorPrimaries").unwrap_or_default());
    let log = if gamma.contains("log3") {
        Some(if gamut.contains("cine") || gamma.contains("cine") || gamut.is_empty() { "slog3-cine" } else { "slog3-sgamut3" })
    } else if gamma.contains("log2") {
        Some("slog2")
    } else {
        None
    };
    Some(Told { log })
}

/// Canon writes it in the camera's own notes: tag 0x4026, the 9th number is the colour space and
/// the 11th the log.
fn canon(f: &mut std::fs::File) -> Option<Told> {
    const ID: [u8; 16] = [0x85, 0xc0, 0xb6, 0x87, 0x82, 0x0f, 0x11, 0xe0, 0x81, 0x11, 0xf4, 0xce, 0x46, 0x2b, 0x6a, 0x48];
    let end = f.metadata().ok()?.len();
    let moov = boxes(f, 0, end).into_iter().find(|b| &b.kind == b"moov")?;
    for u in boxes(f, moov.at, moov.at + moov.len).into_iter().filter(|b| &b.kind == b"uuid" && b.len > 16) {
        if bytes(f, &Bx { kind: u.kind, at: u.at, len: 16 }, 16) != ID {
            continue;
        }
        for b in boxes(f, u.at + 16, u.at + u.len) {
            let r = match &b.kind {
                // a small photo with everything a photo of this camera carries
                b"CNTH" => boxes(f, b.at, b.at + b.len).iter().find(|c| &c.kind == b"CNDA").and_then(|c| {
                    let j = bytes(f, c, 4 << 20);
                    let i = j.windows(6).position(|w| w == b"Exif\0\0")? + 6;
                    let t = Tiff::new(&j[i..])?;
                    let exif = t.find(t.first()?, 0x8769)?.2 as usize;
                    let note = t.find(exif, 0x927c)?.2 as usize;
                    canon_log(&t, note)
                }),
                b"CMT3" => {
                    let j = bytes(f, &b, 4 << 20);
                    Tiff::new(&j).and_then(|t| canon_log(&t, t.first()?))
                }
                _ => None,
            };
            if r.is_some() {
                return r;
            }
        }
    }
    None
}
fn canon_log(t: &Tiff, notes: usize) -> Option<Told> {
    let (_, n, at) = t.find(notes, 0x4026)?;
    let size = t.u32(at as usize)?;
    // the first number says how long it is: if not, this isn't what it seems
    if size as u64 > n as u64 * 4 || size < 48 {
        return None;
    }
    let (space, log) = (t.u32(at as usize + 36)?, t.u32(at as usize + 44)?);
    let log = match (log, space) {
        (0, _) => None,
        (1, 1) => Some("clog-2020"),
        (1, 2) => Some("clog-cinema"),
        (1, _) => Some("clog-709"),
        (2, 1) => Some("clog2-2020"),
        (2, 0) => Some("clog2-709"),
        (2, _) => Some("clog2-cinema"),
        (3, 1) => Some("clog3-2020"),
        (3, 0) => Some("clog3-709"),
        (3, _) => Some("clog3-cinema"),
        _ => return None,
    };
    Some(Told { log })
}
struct Tiff<'a> {
    b: &'a [u8],
    big: bool,
}
impl<'a> Tiff<'a> {
    fn new(b: &'a [u8]) -> Option<Tiff<'a>> {
        let big = match b.get(..4)? {
            [b'I', b'I', 42, 0] => false,
            [b'M', b'M', 0, 42] => true,
            _ => return None,
        };
        Some(Tiff { b, big })
    }
    fn u16(&self, at: usize) -> Option<u16> {
        let v = self.b.get(at..at + 2)?.try_into().ok()?;
        Some(if self.big { u16::from_be_bytes(v) } else { u16::from_le_bytes(v) })
    }
    fn u32(&self, at: usize) -> Option<u32> {
        let v = self.b.get(at..at + 4)?.try_into().ok()?;
        Some(if self.big { u32::from_be_bytes(v) } else { u32::from_le_bytes(v) })
    }
    fn first(&self) -> Option<usize> {
        Some(self.u32(4)? as usize)
    }
    /// Kind, count and value (or where the value is) of a tag.
    fn find(&self, dir: usize, tag: u16) -> Option<(u16, u32, u32)> {
        let n = self.u16(dir)? as usize;
        (0..n.min(500)).map(|i| dir + 2 + i * 12).find(|e| self.u16(*e) == Some(tag)).and_then(|e| Some((self.u16(e + 2)?, self.u32(e + 4)?, self.u32(e + 8)?)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// From colour-science 0.4.7: light at these codes, and what the linear colour (0.18, 0.30,
    /// 0.10) of each camera's space is in BT.709.
    const CODES: [f64; 12] = [0.05, 0.09, 0.12, 0.15, 0.2, 0.34, 0.41, 0.5, 0.6, 0.75, 0.9, 1.0];
    #[rustfmt::skip]
    const REFERENCE: &[(&str, [f64; 12], [f64; 3])] = &[
        ("clog3-cinema", [-0.037786535, -0.01608201, -0.0023335956, 0.01133397, 0.037636724, 0.17495249, 0.30443524, 0.5807774, 1.1395235, 3.0121623, 7.8081121, 14.668301], [0.0941568, 0.3828348, 0.0140798]),
        ("clog2-cinema", [-0.0052202218, -0.00028623006, 0.0030531398, 0.0074887693, 0.018382066, 0.098849904, 0.20256764, 0.49208221, 1.2939755, 5.4454444, 22.810577, 59.234502], [0.0941568, 0.3828348, 0.0140798]),
        ("clog-2020", [-0.041180139, -0.017310322, -0.002336313, 0.011938081, 0.041018701, 0.17541306, 0.28819859, 0.5066978, 0.90093513, 2.0321009, 4.4563525, 7.4663184], [0.1153111, 0.3166159, 0.0784322]),
        ("slog3-cine", [-0.0064730428, -0.00043252031, 0.0040978716, 0.0086282634, 0.018513087, 0.090630738, 0.17904878, 0.41526339, 1.0367973, 4.032681, 15.60264, 38.420934], [0.1221281, 0.3693069, 0.0572611]),
        ("slog3-sgamut3", [-0.0064730428, -0.00043252031, 0.0040978716, 0.0086282634, 0.018513087, 0.090630738, 0.17904878, 0.41526339, 1.0367973, 4.032681, 15.60264, 38.420934], [0.0913995, 0.3560554, 0.0682195]),
        ("slog2", [-0.011360634, 0.00052220208, 0.010423959, 0.022355019, 0.047917347, 0.18066272, 0.30516584, 0.56968864, 1.1017179, 2.871965, 7.3683948, 13.758274], [0.0913995, 0.3560554, 0.0682195]),
        ("vlog", [-0.013392857, -0.00625, -0.00089285714, 0.0044642857, 0.013719644, 0.07655762, 0.15750569, 0.3833489, 1.008521, 4.2424564, 17.757372, 46.085528], [0.1053859, 0.3475839, 0.0670900]),
        ("flog", [-0.0049068007, -0.00032785268, 0.003379853, 0.0079116971, 0.017807823, 0.071751681, 0.12469135, 0.2415335, 0.48728849, 1.356705, 3.7249093, 7.2813249], [0.1153111, 0.3166159, 0.0784322]),
        ("flog2", [-0.0048712075, -0.00032547448, 0.0033853248, 0.0082823153, 0.020233238, 0.10707106, 0.21740965, 0.52155654, 1.351679, 5.5621166, 22.775678, 58.250874], [0.1153111, 0.3166159, 0.0784322]),
        ("nlog", [-0.0070126995, -0.0046580636, -0.00076355809, 0.0056571131, 0.023687231, 0.14572287, 0.26118189, 0.48837747, 0.96592734, 2.6867528, 7.4732751, 14.780863], [0.1153111, 0.3166159, 0.0784322]),
        ("dlog", [-0.007120332, -0.0004813278, 0.0044979253, 0.0095757638, 0.021176385, 0.10177336, 0.20024687, 0.46253402, 1.1502416, 4.4488873, 17.118393, 41.999393], [0.1179886, 0.3589635, 0.0480874]),
        ("applelog", [-0.05641088, -0.030379466, -0.01874766, -0.0099415167, 0.0018489496, 0.040429057, 0.087493792, 0.21807867, 0.57722783, 2.4183796, 10.035682, 25.878744], [0.1153111, 0.3166159, 0.0784322]),
    ];

    #[test]
    fn curves_and_colour_spaces_are_the_makers_own() {
        for (id, light, colour) in REFERENCE {
            let l = by_id(id).unwrap();
            for (y, want) in CODES.iter().zip(light) {
                let got = l.curve.light(*y);
                assert!((got - want).abs() < 1e-4 * want.abs().max(0.05), "{id} at {y}: {got}, should be {want}");
            }
            let got = times(&matrix(&l.from, &BT709), [0.18, 0.30, 0.10]);
            assert!(got.iter().zip(colour).all(|(a, b)| (a - b).abs() < 2e-4), "{id}: {got:?}, should be {colour:?}");
        }
        let curves: std::collections::HashSet<_> = ALL.iter().map(|l| l.curve).collect();
        assert!(curves.iter().all(|c| REFERENCE.iter().any(|r| by_id(r.0).unwrap().curve == *c)), "every curve is checked");
    }

    #[test]
    fn a_grey_card_is_grey_and_white_is_white() {
        for l in ALL {
            for full in [true, false] {
                let r = l.ready(full);
                // the code of a grey card, a sheet of paper, and black in this log
                let code = |want: f64| {
                    let (mut a, mut b) = (0.0f64, 1.0f64);
                    for _ in 0..60 {
                        let m = (a + b) / 2.0;
                        let y = if full && !l.curve.by_code() { (m * 876.0 + 64.0) / 1023.0 } else { m };
                        if l.curve.light(y) < want { a = m } else { b = m }
                    }
                    a as f32
                };
                let at = |x: f64| r.show([code(x); 3]);
                let (grey, paper, black, sun) = (at(0.18), at(0.9), at(0.0), at(8.0f64.min(l.curve.light(0.9))));
                assert!((0.40..0.45).contains(&grey[1]), "{} grey {grey:?}", l.id);
                assert!((0.86..0.91).contains(&paper[1]), "{} paper {paper:?}", l.id);
                assert!(black[1] < 0.03 && sun[1] > paper[1] + 0.04 && sun[1] <= 1.0, "{} black {black:?} sun {sun:?}", l.id);
                assert!([grey, paper, sun].iter().all(|c| (c[0] - c[1]).abs() < 0.004 && (c[2] - c[1]).abs() < 0.004), "{} neutral {grey:?} {paper:?}", l.id);
                let ramp: Vec<f32> = (0..=400).map(|i| r.show([i as f32 / 400.0; 3])[1]).collect();
                assert!(ramp.windows(2).all(|w| w[1] >= w[0] - 1e-6), "{} never goes back down", l.id);
            }
        }
    }

    /// The camera's notes, as an EOS R and an R5 store them (checked against real EOS R files and
    /// ExifTool): a photo's EXIF inside the video, or the notes on their own.
    #[test]
    fn what_a_canon_says() {
        let bx = |k: &[u8], v: &[u8]| [&((v.len() + 8) as u32).to_be_bytes()[..], k, v].concat();
        // one folder of notes with a single entry, its value standing at `at`
        let dir = |tag: u16, kind: u16, n: u32, at: u32| [&1u16.to_le_bytes()[..], &tag.to_le_bytes(), &kind.to_le_bytes(), &n.to_le_bytes(), &at.to_le_bytes(), &0u32.to_le_bytes()].concat();
        let notes = |space: u32, log: u32| -> Vec<u8> {
            let mut v = [0x7fff_ffffu32; 12];
            (v[0], v[9], v[11]) = (48, space, log);
            v.iter().flat_map(|x| x.to_le_bytes()).collect()
        };
        let d = std::env::temp_dir().join(format!("jg-canon-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let id = [0x85, 0xc0, 0xb6, 0x87, 0x82, 0x0f, 0x11, 0xe0, 0x81, 0x11, 0xf4, 0xce, 0x46, 0x2b, 0x6a, 0x48];
        for (space, log, want) in [(0, 0, None), (2, 3, Some("clog3-cinema")), (1, 1, Some("clog-2020")), (0, 1, Some("clog-709")), (2, 2, Some("clog2-cinema")), (1, 3, Some("clog3-2020"))] {
            let head = b"II*\0\x08\0\0\0";
            let photo = [&head[..], &dir(0x8769, 4, 1, 26), &dir(0x927c, 7, 66, 44), &dir(0x4026, 4, 12, 62), &notes(space, log)].concat();
            let alone = [&head[..], &dir(0x4026, 4, 12, 26), &notes(space, log)].concat();
            let old = bx(b"CNTH", &bx(b"CNDA", &[b"\xff\xd8\xff\xe1\0\0Exif\0\0", &photo[..]].concat()));
            for inner in [old, bx(b"CMT3", &alone)] {
                let uuid = bx(b"uuid", &[&id[..], &bx(b"CNCV", b"CanonHEVC001"), &inner].concat());
                // the index at the end of the file, as after a long recording
                std::fs::write(d.join("a.mp4"), [bx(b"ftyp", b"mp42"), bx(b"mdat", &[0; 900]), bx(b"moov", &[bx(b"mvhd", &[0; 100]), uuid].concat())].concat()).unwrap();
                assert_eq!(told(&d.join("a.mp4")), Some(Told { log: want }), "space {space}, log {log}");
            }
        }
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn what_a_sony_says() {
        let x = |g: &str, p: &str| sony_xml(&format!("<Group><Item name=\"CaptureGammaEquation\" value=\"{g}\"/><Item value=\"{p}\" name=\"CaptureColorPrimaries\"/></Group>"));
        assert_eq!(x("s-log3-cine", "s-gamut3-cine").unwrap().log, Some("slog3-cine"));
        assert_eq!(x("s-log3", "s-gamut3").unwrap().log, Some("slog3-sgamut3"));
        assert_eq!(x("s-log2", "s-gamut").unwrap().log, Some("slog2"));
        assert_eq!(x("rec709", "rec709").unwrap().log, None);
        assert_eq!(sony_xml("<Item name=\"Other\" value=\"s-log3\"/>"), None);
        // in the file itself, after the picture
        let d = std::env::temp_dir().join(format!("jg-sony-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let b = |k: &[u8], v: &[u8]| [&((v.len() + 8) as u32).to_be_bytes()[..], k, v].concat();
        let xml = b"\0\0\0\0<Item name=\"CaptureGammaEquation\" value=\"s-log3-cine\"/><Item name=\"CaptureColorPrimaries\" value=\"s-gamut3-cine\"/>";
        std::fs::write(d.join("C0001.MP4"), [b(b"ftyp", b"XAVC"), b(b"mdat", &[0; 5000]), b(b"moov", &[0; 40]), b(b"meta", xml)].concat()).unwrap();
        assert_eq!(told(&d.join("C0001.MP4")).unwrap().log, Some("slog3-cine"));
        // or only beside it
        std::fs::write(d.join("C0002.MP4"), [b(b"ftyp", b"XAVC"), b(b"mdat", &[0; 50])].concat()).unwrap();
        assert_eq!(told(&d.join("C0002.MP4")), None);
        std::fs::write(d.join("C0002M01.XML"), "<Item name=\"CaptureGammaEquation\" value=\"rec709\"/>").unwrap();
        assert_eq!(told(&d.join("C0002.MP4")).unwrap().log, None);
        std::fs::write(d.join("x.mp4"), "nothing").unwrap();
        assert_eq!(told(&d.join("x.mp4")), None);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
