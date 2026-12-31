//! What an export is saved as: the kind of file, its size and speed, how much room it may take,
//! and its sound. The app's Export window fills this in; without it an export is an H.264 video
//! like its source with sound ready for online, as before.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Deliver {
    /// Video: "h264", "hevc", "prores", "prores_hq". Sound only: "mp3", "wav", "m4a", "flac".
    pub format: String,
    /// The video has sound.
    pub audio: bool,
    /// The shorter side of the picture (1080 = 1920×1080, or 1080×1920 when tall). 0 = like the source.
    pub short: u32,
    /// Pictures a second as a fraction. (0, 0) = like the source.
    pub fps: (u32, u32),
    /// "high", "medium" or "small", unless `mbps` says it exactly.
    pub quality: String,
    pub mbps: f64,
    /// Use the computer's video chip. Off = the processor takes its time over every picture.
    pub chip: bool,
    pub rate: u32,
    pub channels: u32,
    pub kbps: u32,
    /// Bits in WAV, FLAC and ProRes sound.
    pub bits: u32,
    /// Loudness of the finished sound in LUFS. None = left as it was recorded.
    pub level: Option<f64>,
}

impl Default for Deliver {
    fn default() -> Self {
        Deliver { format: "h264".into(), audio: true, short: 0, fps: (0, 0), quality: "high".into(), mbps: 0.0, chip: true, rate: 48000, channels: 2, kbps: 256, bits: 24, level: Some(-14.0) }
    }
}

/// The loudness filter. Given less than three seconds it measures the whole of it, and silence
/// then comes out as numbers no encoder takes; so a short sound is repeated for the measuring.
pub fn even(how: &str, secs: f64) -> String {
    if !(0.001..3.3).contains(&secs) {
        return format!("loudnorm={how}");
    }
    let n = (secs * 48000.0).round().max(1.0);
    format!("atrim=end_sample={n},aloop=loop={}:size={n},loudnorm={how},atrim=duration={secs:.5}", (3.3 / secs).ceil())
}

/// How much room the picture may take.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Room {
    High,
    Medium,
    Small,
    Mbps(f64),
}

impl Deliver {
    pub fn sound_only(&self) -> bool {
        matches!(self.format.as_str(), "mp3" | "wav" | "m4a" | "flac")
    }
    pub fn ext(&self) -> &'static str {
        match self.format.as_str() {
            "mp3" => "mp3",
            "wav" => "wav",
            "m4a" => "m4a",
            "flac" => "flac",
            "prores" | "prores_hq" => "mov",
            _ => "mp4",
        }
    }
    pub fn has_sound(&self) -> bool {
        self.audio || self.sound_only()
    }
    pub fn prores(&self) -> bool {
        self.format.starts_with("prores")
    }
    pub fn hevc(&self) -> bool {
        self.format == "hevc"
    }
    pub fn room(&self) -> Room {
        match self.quality.as_str() {
            _ if self.mbps > 0.0 => Room::Mbps(self.mbps.clamp(0.2, 400.0)),
            "medium" => Room::Medium,
            "small" => Room::Small,
            _ => Room::High,
        }
    }
    /// Pictures a second, if they are to be other than the source's.
    pub fn speed(&self) -> Option<(f64, String)> {
        let (n, d) = self.fps;
        (n > 0 && d > 0 && (1.0..=240.0).contains(&(n as f64 / d as f64))).then(|| (n as f64 / d as f64, format!("{n}/{d}")))
    }
    /// The sound's own arguments for the finished file.
    pub fn sound_args(&self) -> Vec<String> {
        let kbps = format!("{}k", self.kbps.clamp(64, 512));
        let mut a: Vec<String> = match self.ext() {
            "mp3" => vec!["-c:a".into(), "libmp3lame".into(), "-b:a".into(), format!("{}k", self.kbps.clamp(64, 320))],
            "flac" => vec!["-c:a".into(), "flac".into(), "-sample_fmt".into(), if self.bits > 16 { "s32" } else { "s16" }.into()],
            "wav" | "mov" => vec!["-c:a".into(), if self.bits > 16 { "pcm_s24le" } else { "pcm_s16le" }.into()],
            _ => vec!["-c:a".into(), "aac".into(), "-b:a".into(), kbps],
        };
        if self.ext() == "flac" && self.bits > 16 {
            a.extend(["-bits_per_raw_sample".into(), "24".into()]);
        }
        a.extend(["-ar".into(), if self.rate == 44100 { "44100" } else { "48000" }.into(), "-ac".into(), if self.channels == 1 { "1" } else { "2" }.into()]);
        a
    }
    /// Filters that bring `secs` of sound to its loudness.
    pub fn loudness(&self, secs: f64) -> String {
        match self.level {
            Some(l) => format!("aresample=48000,{},aresample=48000", even(&format!("I={:.1}:TP=-1.5:LRA=9", l.clamp(-40.0, -8.0)), secs)),
            None => "aresample=48000".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn what_the_window_leaves_out_is_as_before() {
        let d: Deliver = serde_json::from_str("{}").unwrap();
        assert_eq!(d, Deliver::default());
        assert_eq!(d.loudness(60.0), "aresample=48000,loudnorm=I=-14.0:TP=-1.5:LRA=9,aresample=48000");
        assert_eq!((d.ext(), d.sound_only(), d.room(), d.speed()), ("mp4", false, Room::High, None));
        let d: Deliver = serde_json::from_str(r#"{"format":"mp3","level":null,"fps":[30000,1001],"mbps":6}"#).unwrap();
        assert_eq!((d.ext(), d.sound_only(), d.has_sound(), d.level, d.room()), ("mp3", true, true, None, Room::Mbps(6.0)));
        assert_eq!(d.speed().unwrap().1, "30000/1001");
    }
}
