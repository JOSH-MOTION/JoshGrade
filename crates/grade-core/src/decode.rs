//! Loading JPEG/PNG/TIFF/WebP and camera RAW files into a float sRGB buffer.

use crate::color::{to_display, Rgb};
use crate::{Error, Photo};
use image::imageops::FilterType;
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageReader, Rgb32FImage};
use std::path::Path;

/// Camera RAW extensions we hand to the RAW decoder (rawler supports Canon CR2/CR3,
/// Nikon, Sony, Fuji, Panasonic, Olympus, Pentax, Leica, DNG and more).
pub const RAW_EXTENSIONS: &[&str] = &[
    "cr2", "cr3", "crw", "nef", "nrw", "arw", "srf", "sr2", "raf", "rw2", "rwl", "orf", "pef",
    "dng", "srw", "3fr", "fff", "iiq", "mos", "erf", "kdc", "dcr", "mrw", "x3f",
];
pub const RASTER_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "tif", "tiff", "webp"];
/// iPhone / modern camera formats. Read through macOS's built-in converter (`sips`).
pub const HEIF_EXTENSIONS: &[&str] = &["heic", "heif", "hif"];

fn ext_of(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

pub fn is_raw(path: &Path) -> bool {
    RAW_EXTENSIONS.contains(&ext_of(path).as_str())
}

pub fn is_jpeg(path: &Path) -> bool {
    matches!(ext_of(path).as_str(), "jpg" | "jpeg")
}

pub fn is_heif(path: &Path) -> bool {
    HEIF_EXTENSIONS.contains(&ext_of(path).as_str())
}

pub fn is_supported(path: &Path) -> bool {
    let e = ext_of(path);
    RAW_EXTENSIONS.contains(&e.as_str())
        || RASTER_EXTENSIONS.contains(&e.as_str())
        || (cfg!(target_os = "macos") && HEIF_EXTENSIONS.contains(&e.as_str()))
}

/// Load a photo.
/// * `max_dim` – downscale so the longest side is at most this (for fast previews).
/// * `apply_orientation` – rotate pixels per EXIF. Leave false when the original EXIF
///   (which still carries the orientation flag) will be copied into the output.
pub fn load(path: &Path, max_dim: Option<u32>, apply_orientation: bool) -> Result<Photo, Error> {
    let (mut img, orientation) = load_dynamic(path)?;
    if apply_orientation {
        img.apply_orientation(orientation);
    }
    Ok(to_photo(img, max_dim, is_raw(path)))
}

/// Decode to an `image::DynamicImage` plus its EXIF orientation (not yet applied).
pub fn load_dynamic(path: &Path) -> Result<(DynamicImage, Orientation), Error> {
    if is_raw(path) {
        load_raw(path)
    } else if is_heif(path) {
        load_heif(path)
    } else {
        load_raster(path)
    }
}

/// Convert (and optionally downscale) a decoded image into a float `Photo`.
pub fn to_photo(img: DynamicImage, max_dim: Option<u32>, from_raw: bool) -> Photo {
    let mut img = img;
    if let Some(m) = max_dim {
        if img.width().max(img.height()) > m {
            img = img.resize(m, m, FilterType::Triangle);
        }
    }
    let buf = match img {
        DynamicImage::ImageRgb32F(b) => b,
        other => other.to_rgb32f(),
    };
    let (w, h) = buf.dimensions();
    let data: Vec<Rgb> = buf
        .into_raw()
        .chunks_exact(3)
        .map(|c| [c[0].clamp(0.0, 1.0), c[1].clamp(0.0, 1.0), c[2].clamp(0.0, 1.0)])
        .collect();
    Photo { width: w, height: h, data, from_raw }
}

/// Fast small preview for file lists. RAW files use the camera's embedded JPEG preview
/// when there is one (much faster than developing the RAW).
pub fn thumbnail(path: &Path, size: u32) -> Result<Photo, Error> {
    if is_raw(path) {
        if let Some(img) = raw_embedded_preview(path) {
            return Ok(to_photo(img, Some(size), true));
        }
    }
    load(path, Some(size), true)
}

fn raw_embedded_preview(path: &Path) -> Option<DynamicImage> {
    use rawler::decoders::RawDecodeParams;
    use rawler::rawsource::RawSource;
    let src = RawSource::new(path).ok()?;
    let decoder = rawler::get_decoder(&src).ok()?;
    let params = RawDecodeParams::default();
    let img = decoder
        .thumbnail_image(&src, &params)
        .ok()
        .flatten()
        .or_else(|| decoder.preview_image(&src, &params).ok().flatten())?;
    let orientation = decoder
        .raw_metadata(&src, &params)
        .ok()
        .and_then(|md| md.exif.orientation)
        .and_then(|o| Orientation::from_exif(o as u8))
        .unwrap_or(Orientation::NoTransforms);
    let mut img = img;
    img.apply_orientation(orientation);
    Some(img)
}

/// HEIC/HEIF: let macOS convert it to a 16-bit TIFF in a temp file, then read that.
fn load_heif(path: &Path) -> Result<(DynamicImage, Orientation), Error> {
    let tmp = std::env::temp_dir().join(format!(
        "joshgrade-{}-{}.tiff",
        std::process::id(),
        path.file_stem().and_then(|s| s.to_str()).unwrap_or("photo")
    ));
    let status = std::process::Command::new("/usr/bin/sips")
        .args(["-s", "format", "tiff", "-s", "formatOptions", "lzw"])
        .arg(path)
        .arg("--out")
        .arg(&tmp)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map_err(|e| Error::Other(format!("couldn't convert HEIC: {e}")))?;
    if !status.success() {
        return Err(Error::Other("couldn't convert this HEIC file".into()));
    }
    let res = load_raster(&tmp);
    let _ = std::fs::remove_file(&tmp);
    // sips already applies the rotation.
    res.map(|(img, _)| (img, Orientation::NoTransforms))
}

fn load_raster(path: &Path) -> Result<(DynamicImage, Orientation), Error> {
    let reader = ImageReader::open(path)?.with_guessed_format()?;
    let mut decoder = reader.into_decoder()?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let img = DynamicImage::from_decoder(decoder)?;
    Ok((img, orientation))
}

fn load_raw(path: &Path) -> Result<(DynamicImage, Orientation), Error> {
    load_raw_scaled(path, None).map(|(i, o, _)| (i, o))
}

/// Open a photo for editing on screen: decoded straight to about `max_dim` on its long side
/// (RAW files are developed, then shrunk *before* the slower colour steps, so opening is
/// several times faster). Returns the photo, upright, and the full-size upright dimensions.
pub fn load_preview(path: &Path, max_dim: u32) -> Result<(Photo, (u32, u32)), Error> {
    if is_raw(path) {
        let (mut img, o, (fw, fh)) = load_raw_scaled(path, Some(max_dim))?;
        img.apply_orientation(o);
        let full = if matches!(o, Orientation::Rotate90 | Orientation::Rotate270 | Orientation::Rotate90FlipH | Orientation::Rotate270FlipH) { (fh, fw) } else { (fw, fh) };
        return Ok((to_photo(img, Some(max_dim), true), full));
    }
    let (mut img, o) = load_dynamic(path)?;
    img.apply_orientation(o);
    let full = (img.width(), img.height());
    Ok((to_photo(img, Some(max_dim), false), full))
}

/// Box-average a linear RGB buffer down so its long side is about `max_dim` (whole factor).
fn shrink_linear(flat: &[f32], w: usize, h: usize, max_dim: u32) -> (Vec<f32>, usize, usize) {
    let f = (w.max(h) as f32 / max_dim as f32).floor().max(1.0) as usize;
    if f <= 1 {
        return (flat.to_vec(), w, h);
    }
    let (nw, nh) = (w / f, h / f);
    use rayon::prelude::*;
    let mut out = vec![0f32; nw * nh * 3];
    out.par_chunks_mut(nw * 3).enumerate().for_each(|(y, row)| {
        for x in 0..nw {
            let mut acc = [0f32; 3];
            for yy in y * f..(y + 1) * f {
                let base = (yy * w + x * f) * 3;
                for xx in 0..f {
                    let p = base + xx * 3;
                    acc[0] += flat[p];
                    acc[1] += flat[p + 1];
                    acc[2] += flat[p + 2];
                }
            }
            let n = (f * f) as f32;
            row[x * 3] = acc[0] / n;
            row[x * 3 + 1] = acc[1] / n;
            row[x * 3 + 2] = acc[2] / n;
        }
    });
    (out, nw, nh)
}

fn load_raw_scaled(path: &Path, max_dim: Option<u32>) -> Result<(DynamicImage, Orientation, (u32, u32)), Error> {
    use rawler::decoders::RawDecodeParams;
    use rawler::imgop::develop::{Intermediate, ProcessingStep, RawDevelop};
    use rawler::rawsource::RawSource;

    let raw_err = |e: rawler::RawlerError| Error::Raw(e.to_string());

    let rawimage = rawler::decode_file(path).map_err(raw_err)?;

    // Orientation lives in the metadata, not the RawImage.
    let orientation = (|| {
        let src = RawSource::new(path).ok()?;
        let decoder = rawler::get_decoder(&src).ok()?;
        let md = decoder.raw_metadata(&src, &RawDecodeParams::default()).ok()?;
        md.exif.orientation.and_then(|o| Orientation::from_exif(o as u8))
    })()
    .unwrap_or(Orientation::NoTransforms);

    // Develop to *linear* sRGB (we skip rawler's gamma step and encode ourselves,
    // keeping full float precision and highlight headroom).
    // Process version 2 (default): our own white balance, colour matrix and highlight
    // reconstruction on unclipped data (see raw2). Version 1 (JOSHGRADE_PV1=1) is the old path.
    let pv2 = std::env::var_os("JOSHGRADE_PV1").is_none() && crate::process::current() >= 2;
    let pv2_out = if pv2 {
        let develop = RawDevelop::new_with(&[ProcessingStep::Rescale, ProcessingStep::Demosaic, ProcessingStep::FujiRotate, ProcessingStep::CropActiveArea, ProcessingStep::CropDefault]);
        match develop.develop_intermediate(&rawimage) {
            Ok(Intermediate::ThreeColor(px)) => {
                let (w, h) = (px.width, px.height);
                let cam: Vec<f32> = px.data.iter().flat_map(|p| p.iter().copied()).collect();
                crate::raw2::develop(cam, w, h, &rawimage).map(|d| {
                    if std::env::var_os("JOSHGRADE_DEBUG").is_some() {
                        eprintln!("  PV2: {:.2}% of the frame fully clipped, {:.2}% rebuilt", d.clipped_pct, d.rebuilt_pct);
                    }
                    (d.width, d.height, d.lin)
                })
            }
            _ => None, // 4-colour and monochrome sensors: version 1
        }
    } else {
        None
    };
    let (w, h, lin): (usize, usize, Vec<f32>) = match pv2_out {
        Some(v) => v,
        None => {
            let develop = RawDevelop::new_with(&[
                ProcessingStep::Rescale,
                ProcessingStep::Demosaic,
                ProcessingStep::FujiRotate,
                ProcessingStep::CropActiveArea,
                ProcessingStep::WhiteBalance,
                ProcessingStep::Calibrate,
                ProcessingStep::CropDefault,
            ]);
            let inter = develop.develop_intermediate(&rawimage).map_err(raw_err)?;
            // linear first (shrinking, if asked, happens in linear light), display encoding after
            let (w, h, mut lin): (usize, usize, Vec<f32>) = match inter {
                Intermediate::ThreeColor(px) => (px.width, px.height, px.data.iter().flat_map(|p| p.iter().copied()).collect()),
                Intermediate::Monochrome(px) => (px.width, px.height, px.data.iter().flat_map(|v| [*v, *v, *v]).collect()),
                Intermediate::FourColor(px) => (px.width, px.height, px.data.iter().flat_map(|p| [p[0], p[1], p[2]]).collect()),
            };
            fix_clipped_highlights(&mut lin);
            (w, h, lin)
        }
    };
    let full_dims = (w as u32, h as u32);
    let (lin, w, h) = match max_dim {
        Some(m) => shrink_linear(&lin, w, h, m),
        None => (lin, w, h),
    };
    use rayon::prelude::*;
    let flat: Vec<f32> = lin.par_iter().map(|v| to_display(*v)).collect();
    let mut flat = flat;
    // Look like the camera: fit the camera's own rendering (its embedded JPEG) and apply it
    // to the RAW data, so colours and brightness match what you saw on the back of the
    // camera — with the RAW's extra highlight and shadow detail.
    if pv2 && !crate::process::camera_match() && std::env::var_os("JOSHGRADE_FLAT_RAW").is_none() {
        crate::camera::CameraLook::joshgrade_standard().apply(&mut flat, w, h);
    } else if std::env::var_os("JOSHGRADE_FLAT_RAW").is_none() {
        let preview = (|| {
            let src = RawSource::new(path).ok()?;
            let decoder = rawler::get_decoder(&src).ok()?;
            let params = RawDecodeParams::default();
            decoder
                .preview_image(&src, &params)
                .ok()
                .flatten()
                .or_else(|| decoder.thumbnail_image(&src, &params).ok().flatten())
        })();
        let dbg = std::env::var_os("JOSHGRADE_DEBUG").is_some();
        if dbg {
            eprintln!("  camera look: preview {:?}", preview.as_ref().map(|p| (p.width(), p.height())));
        }
        let fitted = preview.and_then(|p| crate::camera::fit(&flat, w, h, &p));
        if dbg {
            eprintln!("  camera look fitted: {}", fitted.is_some());
        }
        if let (Some(f), Some(_)) = (&fitted, std::env::var_os("JOSHGRADE_DUMP_LOOK")) {
            eprintln!("LOOK {}", f.dump());
        }
        let m = fitted.unwrap_or_else(crate::camera::CameraLook::standard);
        m.apply(&mut flat, w, h);
    }
    let buf = Rgb32FImage::from_raw(w as u32, h as u32, flat)
        .ok_or_else(|| Error::Raw("RAW buffer size mismatch".into()))?;
    Ok((DynamicImage::ImageRgb32F(buf), orientation, full_dims))
}

/// Turn a photo by an EXIF orientation (or undo it with `inverse`).
pub fn orient_photo(p: &Photo, o: Orientation, inverse: bool) -> Photo {
    let o = if inverse {
        match o {
            Orientation::Rotate90 => Orientation::Rotate270,
            Orientation::Rotate270 => Orientation::Rotate90,
            other => other, // 180° and the mirrored ones undo themselves
        }
    } else {
        o
    };
    if o == Orientation::NoTransforms {
        return p.clone();
    }
    let raw: Vec<f32> = p.data.iter().flat_map(|c| c.iter().copied()).collect();
    let mut img = DynamicImage::ImageRgb32F(Rgb32FImage::from_raw(p.width, p.height, raw).expect("size"));
    img.apply_orientation(o);
    let buf = img.into_rgb32f();
    let (w, h) = buf.dimensions();
    Photo { width: w, height: h, data: buf.into_raw().chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect(), from_raw: p.from_raw }
}

/// Box-average downscale so the long side is at most `max` (fast, for analysis).
pub fn shrink_photo(p: &Photo, max: u32) -> Photo {
    let f = ((p.width.max(p.height) as f32) / max as f32).ceil().max(1.0) as u32;
    if f == 1 {
        return p.clone();
    }
    let (w, h) = ((p.width / f).max(1), (p.height / f).max(1));
    let mut data = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0f32; 3];
            for dy in 0..f {
                for dx in 0..f {
                    let px = p.data[((y * f + dy) * p.width + x * f + dx) as usize];
                    for c in 0..3 {
                        acc[c] += px[c];
                    }
                }
            }
            let n = (f * f) as f32;
            data.push(acc.map(|v| v / n));
        }
    }
    Photo { width: w, height: h, data, from_raw: p.from_raw }
}

/// Highlight reconstruction: where the sensor clipped, its channels clip at different points
/// once white balance is applied, so blown whites (a dress, a sky, a window) come out pink or
/// magenta. Find the colour a fully clipped pixel gets in this photo and fade pixels that
/// approach it to neutral white, smoothly, like Lightroom's highlight reconstruction.
pub(crate) fn fix_clipped_highlights(lin: &mut [f32]) {
    use rayon::prelude::*;
    let n = lin.len() / 3;
    if n < 1000 {
        return;
    }
    // the brightest channel value in the photo, and how many pixels sit right at it
    let mx = lin.par_chunks(3).map(|c| c[0].max(c[1]).max(c[2])).reduce(|| 0.0, f32::max);
    if mx <= 0.0 {
        return;
    }
    let at_top: Vec<[f32; 3]> = lin.chunks(3).filter(|c| c[0].max(c[1]).max(c[2]) >= mx * 0.995).map(|c| [c[0], c[1], c[2]]).collect();
    // a real clip is a plateau: lots of pixels with the same maximum
    if (at_top.len() as f32) < n as f32 * 0.0002 {
        return;
    }
    // colour of a fully clipped pixel: median of the plateau
    let mut wc = [0f32; 3];
    for k in 0..3 {
        let mut v: Vec<f32> = at_top.iter().map(|p| p[k]).collect();
        let m = v.len() / 2;
        wc[k] = *v.select_nth_unstable_by(m, |a, b| a.partial_cmp(b).unwrap()).1;
    }
    if wc.iter().any(|v| *v <= 0.0) {
        return;
    }
    let spread = wc[0].max(wc[1]).max(wc[2]) / wc[0].min(wc[1]).min(wc[2]);
    if spread < 1.04 {
        return; // clipped whites are already white
    }
    lin.par_chunks_mut(3).for_each(|c| {
        // how close the pixel is to clipping in any channel
        let k = (c[0] / wc[0]).max(c[1] / wc[1]).max(c[2] / wc[2]);
        if k < 0.8 {
            return;
        }
        let t = ((k - 0.8) / 0.2).clamp(0.0, 1.0);
        let t = t * t * (3.0 - 2.0 * t);
        let white = c[0].max(c[1]).max(c[2]);
        for i in 0..3 {
            c[i] = c[i] * (1.0 - t) + white * t;
        }
    });
}
