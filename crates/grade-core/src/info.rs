//! What the camera recorded about a photo (camera, lens, ISO, aperture, shutter…), shown in
//! the app and written into every saved JPEG, like Lightroom and Photoshop do.

use serde::Serialize;
use std::path::Path;

#[derive(Debug, Clone, Default, Serialize)]
pub struct PhotoInfo {
    pub make: Option<String>,
    pub camera: Option<String>,
    pub lens: Option<String>,
    pub iso: Option<u32>,
    /// f-number, e.g. 1.4
    pub aperture: Option<f32>,
    /// seconds, e.g. 0.004
    pub shutter: Option<f64>,
    /// mm
    pub focal: Option<f32>,
    /// "2026:12:20 14:03:11"
    pub date: Option<String>,
    pub artist: Option<String>,
    pub copyright: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

impl PhotoInfo {
    /// "1/250 s", "2 s"
    pub fn shutter_text(&self) -> Option<String> {
        let s = self.shutter?;
        Some(if s >= 0.5 { format!("{} s", (s * 10.0).round() / 10.0) } else { format!("1/{} s", (1.0 / s).round()) })
    }
}

/// Read a photo's camera details (RAW files and JPEG/TIFF/HEIC with EXIF).
pub fn read(path: &Path) -> PhotoInfo {
    if crate::decode::is_raw(path) {
        if let Some(i) = read_raw(path) {
            return i;
        }
    }
    read_exif(path).unwrap_or_default()
}

fn read_raw(path: &Path) -> Option<PhotoInfo> {
    use rawler::decoders::RawDecodeParams;
    use rawler::rawsource::RawSource;
    let src = RawSource::new(path).ok()?;
    let dec = rawler::get_decoder(&src).ok()?;
    let md = dec.raw_metadata(&src, &RawDecodeParams::default()).ok()?;
    let e = &md.exif;
    let r = |x: &rawler::formats::tiff::Rational| if x.d == 0 { None } else { Some(x.n as f64 / x.d as f64) };
    let lens = md.lens.as_ref().map(|l| format!("{} {}", l.lens_make, l.lens_model).trim().to_string()).filter(|s| !s.is_empty()).or_else(|| e.lens_model.clone());
    Some(PhotoInfo {
        make: Some(md.make.clone()).filter(|s| !s.is_empty()),
        camera: Some(md.model.clone()).filter(|s| !s.is_empty()),
        lens,
        iso: e.iso_speed_ratings.map(|v| v as u32).or(e.iso_speed).or(e.recommended_exposure_index),
        aperture: e.fnumber.as_ref().and_then(r).map(|v| v as f32),
        shutter: e.exposure_time.as_ref().and_then(r),
        focal: e.focal_length.as_ref().and_then(r).map(|v| v as f32),
        date: e.date_time_original.clone().or_else(|| e.create_date.clone()),
        artist: e.artist.clone(),
        copyright: e.copyright.clone(),
        width: None,
        height: None,
    })
}

fn read_exif(path: &Path) -> Option<PhotoInfo> {
    use little_exif::exif_tag::ExifTag;
    let md = little_exif::metadata::Metadata::new_from_path(path).ok()?;
    let mut i = PhotoInfo::default();
    let rat = |v: &Vec<little_exif::rational::uR64>| v.first().filter(|r| r.denominator != 0).map(|r| r.nominator as f64 / r.denominator as f64);
    for t in &md {
        match t {
            ExifTag::Make(s) => i.make = Some(s.trim_matches('\0').to_string()),
            ExifTag::Model(s) => i.camera = Some(s.trim_matches('\0').to_string()),
            ExifTag::LensModel(s) => i.lens = Some(s.trim_matches('\0').to_string()),
            ExifTag::ISO(v) => i.iso = v.first().map(|x| *x as u32),
            ExifTag::FNumber(v) => i.aperture = rat(v).map(|x| x as f32),
            ExifTag::ExposureTime(v) => i.shutter = rat(v),
            ExifTag::FocalLength(v) => i.focal = rat(v).map(|x| x as f32),
            ExifTag::DateTimeOriginal(s) => i.date = Some(s.trim_matches('\0').to_string()),
            ExifTag::Artist(s) => i.artist = Some(s.trim_matches('\0').to_string()),
            ExifTag::Copyright(s) => i.copyright = Some(s.trim_matches('\0').to_string()),
            _ => {}
        }
    }
    Some(i)
}

fn ratio(v: f64) -> little_exif::rational::uR64 {
    // a fraction close to v (shutter speeds like 1/250 stay exact)
    if v > 0.0 && v < 1.0 && ((1.0 / v) - (1.0 / v).round()).abs() < 1e-6 {
        return little_exif::rational::uR64 { nominator: 1, denominator: (1.0 / v).round() as u32 };
    }
    little_exif::rational::uR64 { nominator: (v * 1000.0).round() as u32, denominator: 1000 }
}

/// Put the camera details into an encoded JPEG (for photos made from RAW files, whose
/// details would otherwise be lost).
pub fn write_jpeg(bytes: &mut Vec<u8>, i: &PhotoInfo) {
    use little_exif::exif_tag::ExifTag;
    let mut md = little_exif::metadata::Metadata::new();
    let s = |v: &str| v.to_string();
    if let Some(v) = &i.make {
        md.set_tag(ExifTag::Make(s(v)));
    }
    if let Some(v) = &i.camera {
        md.set_tag(ExifTag::Model(s(v)));
    }
    if let Some(v) = &i.lens {
        md.set_tag(ExifTag::LensModel(s(v)));
    }
    if let Some(v) = i.iso {
        md.set_tag(ExifTag::ISO(vec![v.min(65535) as u16]));
    }
    if let Some(v) = i.aperture {
        md.set_tag(ExifTag::FNumber(vec![ratio(v as f64)]));
    }
    if let Some(v) = i.shutter {
        md.set_tag(ExifTag::ExposureTime(vec![ratio(v)]));
    }
    if let Some(v) = i.focal {
        md.set_tag(ExifTag::FocalLength(vec![ratio(v as f64)]));
    }
    if let Some(v) = &i.date {
        md.set_tag(ExifTag::DateTimeOriginal(s(v)));
    }
    if let Some(v) = &i.artist {
        md.set_tag(ExifTag::Artist(s(v)));
    }
    if let Some(v) = &i.copyright {
        md.set_tag(ExifTag::Copyright(s(v)));
    }
    md.set_tag(ExifTag::Software(s("JoshGrade")));
    let mut out = bytes.clone();
    if md.write_to_vec(&mut out, little_exif::filetype::FileExtension::JPEG).is_ok() {
        *bytes = out;
    }
}
