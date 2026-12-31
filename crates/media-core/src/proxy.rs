//! Smooth playback: light preview copies of heavy camera files.
//!
//! The app's built-in player (the system web view) plays plain H.264 well, but stutters, shows
//! black, or refuses outright on what cameras record: 4K at high bit rates, 10-bit and 4:2:2
//! H.265/H.264 (Sony, Canon, Panasonic, iPhone HDR), ProRes, DNxHD, MXF/AVCHD. For those,
//! JoshGrade makes a small H.264 copy once (720p, a keyframe every half second so scrubbing is
//! instant) and plays that. Cutting, grading, captions and export always use the original file.

use crate::edit::run_with_progress;
use crate::ffmpeg::{probe, MediaInfo, Tools};
use crate::Error;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

/// Why a file needs a preview copy, in plain words (None = it plays fine as it is).
pub fn needs_proxy(info: &MediaInfo) -> Option<String> {
    if !info.has_video {
        return None;
    }
    let c = info.video_codec.as_str();
    let pf = info.pix_fmt.as_str();
    let ten_bit = pf.contains("10") || pf.contains("12");
    let not_420 = pf.contains("422") || pf.contains("444");
    let big = info.width.max(info.height) > 1920;
    let heavy = info.bit_rate > 30_000_000;
    // 50 and 60 fps at full HD is twice the work, which older laptops can't keep up with
    let high_fps = info.fps() > 61.0 || (info.fps() > 31.0 && info.width.max(info.height) > 1280);
    let simple = matches!(c, "h264" | "vp8" | "vp9" | "av1") || (c == "hevc" && cfg!(target_os = "macos"));
    if !simple {
        return Some(format!("{} video", c.to_uppercase()));
    }
    if ten_bit || not_420 {
        return Some("10-bit / 4:2:2 camera video".into());
    }
    if big || heavy {
        return Some(format!("{}×{} at {} Mbit/s", info.width, info.height, info.bit_rate / 1_000_000));
    }
    if high_fps {
        return Some(format!("{:.0} fps", info.fps()));
    }
    None
}

/// Why this file on disk needs one: as above, and HDR and log always, so that what is seen while editing
/// has the colours of the export and not the screen's own idea of them.
pub fn why(tools: &Tools, src: &Path, info: &MediaInfo) -> Option<String> {
    let c = crate::tone::of(tools, src);
    if info.has_video && c.is_special() {
        return Some(format!("{} video, shown in the colours it will export in", if c.log().is_some() { "log" } else { "HDR" }));
    }
    needs_proxy(info)
}

/// Why an easy file still got a copy.
pub const STRUGGLES: &str = "this computer can't keep up with the original";

/// Where the preview copy of `src` lives (changes if the file changes).
pub fn proxy_path(tools: &Tools, cache: &Path, src: &Path) -> PathBuf {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    src.to_string_lossy().hash(&mut h);
    let turned = crate::tone::of(tools, src).turned();
    if !turned.is_empty() {
        turned.hash(&mut h); // copies made before 0.6 kept the HDR signal
    }
    if let Ok(m) = std::fs::metadata(src) {
        m.len().hash(&mut h);
        if let Ok(t) = m.modified() {
            t.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0).hash(&mut h);
        }
    }
    let stem = src.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let stem: String = stem.chars().filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_').take(40).collect();
    cache.join(format!("{stem}-{:016x}.mp4", h.finish()))
}

/// The H.264 encoders this ffmpeg has, best first. On a Mac the video chip comes first: it leaves
/// the processor free for playing.
fn h264_encoders(tools: &Tools) -> Vec<&'static str> {
    let out = crate::ffmpeg::command(&tools.ffmpeg).args(["-hide_banner", "-encoders"]).output();
    let list = out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    let mut all = vec!["libx264", "h264_videotoolbox", "h264_mf", "h264_nvenc", "h264_qsv", "libopenh264"];
    if cfg!(target_os = "macos") {
        all.swap(0, 1);
    }
    all.retain(|e| list.contains(&format!(" {e} ")));
    all
}

/// ffmpeg that gives way to everything else, so making a copy doesn't disturb what is playing.
fn quiet(tools: &Tools) -> std::process::Command {
    #[cfg(unix)]
    if Path::new("/usr/bin/nice").exists() {
        let mut c = std::process::Command::new("/usr/bin/nice");
        c.args(["-n", "15"]).arg(&tools.ffmpeg).args(["-hide_banner", "-nostdin", "-loglevel", "error"]);
        return c;
    }
    #[allow(unused_mut)]
    let mut c = tools.ffmpeg_cmd();
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000 | 0x0000_4000); // no window, below normal priority
    }
    c
}

/// The file to play for `src`: the original if it plays fine, else its preview copy (made now,
/// with progress 0..1, if it doesn't exist yet). `force` makes one for an easy file too, when the
/// computer turned out not to keep up with it. Returns (path, reason it was needed).
pub fn ensure_proxy(tools: &Tools, src: &Path, cache: &Path, force: bool, cancel: &AtomicBool, progress: &mut dyn FnMut(f32)) -> Result<(PathBuf, Option<String>), Error> {
    let info = probe(tools, src)?;
    let Some(reason) = why(tools, src, &info).or_else(|| (force && info.has_video).then(|| STRUGGLES.to_string())) else { return Ok((src.to_path_buf(), None)) };
    let out = proxy_path(tools, cache, src);
    if out.exists() {
        return Ok((out, Some(reason)));
    }
    std::fs::create_dir_all(cache)?;
    let encoders = h264_encoders(tools);
    let tmp = out.with_extension("part.mp4");
    let fps = info.fps();
    let mut last = Error::Other("this ffmpeg has no H.264 encoder".into());
    let mut done = false;
    // on a Mac first with the video chip reading too; if anything about that fails, the plain way
    let chip = encoders.first().filter(|_| cfg!(target_os = "macos")).map(|e| (*e, true));
    for (enc, chip) in chip.into_iter().chain(encoders.iter().map(|e| (*e, false))) {
        let mut cmd = quiet(tools);
        if chip {
            cmd.args(["-hwaccel", "videotoolbox"]);
        }
        cmd.args(["-threads", "2"]).arg("-y").arg("-i").arg(src);
        let mut vf = crate::tone::of(tools, src).bring("-2:'min(720,ih)':flags=bilinear", "")?;
        let mut rate = fps.max(24.0);
        if fps > 31.0 {
            // every second (or fourth) picture: half the work to play, same length to the frame
            let k = (fps / 30.5).ceil();
            rate = fps / k;
            vf = format!("fps={}/{},{vf}", info.fps_num, info.fps_den as f64 * k);
        }
        let gop = (rate / 2.0).round().max(1.0).to_string();
        cmd.args(["-map", "0:v:0", "-map", "0:a:0?", "-vf", &vf, "-c:v", enc]);
        match enc {
            "libx264" => cmd.args(["-preset", "veryfast", "-crf", "24", "-tune", "fastdecode", "-g", &gop, "-keyint_min", &gop, "-sc_threshold", "0", "-threads", "2"]),
            "h264_videotoolbox" => cmd.args(["-b:v", "4M", "-g", &gop, "-allow_sw", "1"]),
            _ => cmd.args(["-b:v", "4M", "-g", &gop]),
        };
        cmd.args(crate::tone::LABEL).args(["-c:a", "aac", "-b:a", "128k", "-ac", "2", "-movflags", "+faststart"]).arg(&tmp);
        match run_with_progress(cmd, info.duration, cancel, progress) {
            Ok(()) => {
                done = true;
                break;
            }
            Err(Error::Cancelled) => {
                let _ = std::fs::remove_file(&tmp);
                return Err(Error::Cancelled);
            }
            Err(e) => {
                let _ = std::fs::remove_file(&tmp);
                last = e;
            }
        }
    }
    if !done {
        return Err(last);
    }
    std::fs::rename(&tmp, &out)?;
    Ok((out, Some(reason)))
}

/// Remove preview copies not used for `keep_days` days (they are only a cache).
pub fn clean_cache(cache: &Path, keep_days: u64) {
    let Ok(rd) = std::fs::read_dir(cache) else { return };
    let limit = std::time::SystemTime::now() - std::time::Duration::from_secs(keep_days * 86400);
    for e in rd.flatten() {
        let old = e.metadata().and_then(|m| m.accessed().or_else(|_| m.modified())).map(|t| t < limit).unwrap_or(false);
        if old {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn info(c: &str, pf: &str, w: u32, br: u64) -> MediaInfo {
        MediaInfo { has_video: true, video_codec: c.into(), pix_fmt: pf.into(), width: w, height: w * 9 / 16, bit_rate: br, fps_num: 25, fps_den: 1, ..Default::default() }
    }
    #[test]
    fn decides_what_needs_a_preview_copy() {
        assert!(needs_proxy(&info("h264", "yuv420p", 1920, 12_000_000)).is_none(), "phone 1080p plays as is");
        assert!(needs_proxy(&info("h264", "yuv420p", 3840, 100_000_000)).is_some(), "4K camera file");
        assert!(needs_proxy(&info("h264", "yuv422p10le", 1920, 50_000_000)).is_some(), "10-bit 4:2:2");
        assert!(needs_proxy(&info("prores", "yuv422p10le", 1920, 150_000_000)).is_some(), "ProRes");
        assert!(needs_proxy(&MediaInfo { fps_num: 50, ..info("h264", "yuv420p", 1920, 12_000_000) }).is_some(), "50 fps full HD");
        assert!(needs_proxy(&MediaInfo { has_video: false, ..Default::default() }).is_none(), "audio only");
    }

    #[test]
    fn makes_a_light_copy_of_a_camera_file_once() {
        let Ok(tools) = Tools::locate() else { return };
        let dir = std::env::temp_dir().join(format!("jg-proxy-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("cam prores.mov");
        let ok = tools.ffmpeg_cmd()
            .args(["-y", "-f", "lavfi", "-i", "testsrc2=s=3840x2160:r=25:d=2", "-f", "lavfi", "-i", "sine=d=2", "-c:v", "prores_ks", "-profile:v", "2", "-c:a", "pcm_s16le"])
            .arg(&src).status().map(|s| s.success()).unwrap_or(false);
        if !ok { return; } // this ffmpeg can't make the test file
        let cache = dir.join("cache");
        let cancel = AtomicBool::new(false);
        let mut last = 0.0;
        let (p, why) = ensure_proxy(&tools, &src, &cache, false, &cancel, &mut |v| last = v).unwrap();
        assert!(why.is_some() && p.starts_with(&cache));
        assert_eq!(last, 1.0);
        let i = probe(&tools, &p).unwrap();
        assert_eq!((i.video_codec.as_str(), i.pix_fmt.as_str(), i.height), ("h264", "yuv420p", 720));
        assert!((i.duration - 2.0).abs() < 0.2 && i.has_audio);
        // second time: reused, not made again
        let t = std::time::Instant::now();
        let (p2, _) = ensure_proxy(&tools, &src, &cache, false, &cancel, &mut |_| panic!("made twice")).unwrap();
        assert_eq!(p, p2);
        assert!(t.elapsed().as_secs() < 2);
        // a 50 fps file is halved to the frame, and an easy one is copied only when asked for
        let fast = dir.join("fast.mp4");
        let made = tools.ffmpeg_cmd().args(["-y", "-f", "lavfi", "-i", "testsrc2=s=1920x1080:r=50:d=4", "-pix_fmt", "yuv420p"]).arg(&fast).status().unwrap().success();
        if made {
            let i = probe(&tools, &ensure_proxy(&tools, &fast, &cache, false, &cancel, &mut |_| {}).unwrap().0).unwrap();
            assert!((i.fps() - 25.0).abs() < 0.01 && (i.duration - 4.0).abs() < 0.05, "{} fps, {} s", i.fps(), i.duration);
        }
        assert_eq!(ensure_proxy(&tools, &p, &cache, false, &cancel, &mut |_| {}).unwrap(), (p.clone(), None));
        assert!(ensure_proxy(&tools, &p, &cache, true, &cancel, &mut |_| {}).unwrap().0 != p);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
