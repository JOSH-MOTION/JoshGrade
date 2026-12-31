//! Trailer maker for preaching and talks: suggests the strongest lines from the transcript,
//! then renders them as one short film — cuts, cinematic titles, cleaned voice, music that
//! dips under the voice, colour, and wide (16:9) or tall (9:16) framing from the same edit.
//!
//! The suggestions are made on this computer with plain rules (no internet, nothing uploaded):
//! what is said (promises, contrasts, repetition, direct address), how it is said (louder than
//! the preacher's own average) and whether the line makes sense on its own.

use crate::tone::{TAG, TO_RGB, TO_YUV};
use crate::captions::{Cue, Word};
use crate::deliver::{even, Deliver};
use crate::edit::{filter_path, voice_chain};
use crate::parts::Encoder;
use crate::ffmpeg::{self, Tools};
use crate::lower::{self, Lower};
use crate::{kinetic, Error};
use serde::{Deserialize, Serialize};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

// ------------------------------------------------------------------ suggestions

#[derive(Debug, Clone, Serialize)]
pub struct Pick {
    pub start: f64,
    pub end: f64,
    pub text: String,
    pub words: Vec<Word>,
    pub score: f32,
    /// Why it was picked, in plain words.
    pub why: Vec<String>,
}

/// Loudness of a file, ten values a second (RMS), for finding the raised-voice moments.
pub fn energy(tools: &Tools, path: &Path) -> Result<Vec<f32>, Error> {
    const RATE: usize = 8000;
    let step = RATE / 10;
    let (mut out, mut sum, mut n) = (Vec::new(), 0.0f64, 0usize);
    ffmpeg::stream_audio(tools, path, RATE as u32, None, None, |c| {
        for v in c {
            sum += (*v as f64).powi(2);
            n += 1;
            if n == step {
                out.push((sum / step as f64).sqrt() as f32);
                sum = 0.0;
                n = 0;
            }
        }
    })?;
    Ok(out)
}

fn bare(w: &str) -> String {
    w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase()
}

/// Sentences, or stretches between breaths where the transcript has no full stops.
fn sentences(words: &[Word]) -> Vec<&[Word]> {
    let mut out = Vec::new();
    let mut a = 0;
    for i in 0..words.len() {
        let stop = words[i].text.ends_with(['.', '!', '?']);
        let gap = words.get(i + 1).map(|n| n.start - words[i].end).unwrap_or(9.0);
        let long = words[i].end - words[a].start > 9.0 && (gap > 0.25 || words[i].text.ends_with(','));
        if stop || gap > 0.9 || long || i - a >= 34 {
            out.push(&words[a..=i]);
            a = i + 1;
        }
    }
    out
}

const PROMISE: &[&str] = &["god will", "god is", "you will", "you shall", "he will", "i declare", "i prophesy", "i decree", "in the name", "never again", "this year", "your season", "the lord", "is coming", "has given", "belongs to"];
const HOUSEKEEPING: &[&str] = &["offering", "announcement", "announcements", "tithe", "momo", "parking", "microphone", "projector", "screen", "page", "verse", "chapter", "sit down", "be seated", "minutes", "turn to", "open your bible", "last week", "next week", "sunday school", "sound man", "camera"];
const GREETING: &[&str] = &["my name is", "good morning", "good evening", "good afternoon", "bye", "see you", "thank you for", "god bless you god bless you", "welcome to", "welcome back", "junction", "subscribe"];
const DANGLING: &[&str] = &["and", "but", "so", "because", "which", "that", "then", "or", "also"];
const FILLER: &[&str] = &["um", "uh", "erm", "eh", "ah", "like", "basically", "actually"];

fn score(ws: &[Word], loud: f32) -> (f32, Vec<String>) {
    let toks: Vec<String> = ws.iter().map(|w| bare(&w.text)).filter(|w| !w.is_empty()).collect();
    let line = toks.join(" ");
    let has = |w: &str| toks.iter().any(|t| t == w);
    let n = toks.len() as f32;
    let dur = ws[ws.len() - 1].end - ws[0].start;
    let (mut s, mut why) = (0.0f32, Vec::new());
    let power = {
        let mut p: Vec<&String> = toks.iter().filter(|t| kinetic::POWER.contains(&t.as_str())).collect();
        p.sort();
        p.dedup();
        p.len() as f32
    };
    s += (power * 1.1).min(4.0);
    if power >= 2.0 {
        why.push("Strong words".into());
    }
    if PROMISE.iter().any(|p| line.contains(p)) {
        s += 2.0;
        why.push("A promise or declaration".into());
    }
    if ["you", "your", "somebody"].iter().any(|w| has(w)) {
        s += 1.2;
        why.push("Speaks to the listener".into());
    }
    // "not X but Y", "when X, Y", "if X"
    if (has("not") || has("never") || line.contains("n't") || line.contains("no ")) && (has("but") || has("until") || ws[..ws.len() - 1].iter().any(|w| w.text.ends_with(','))) {
        s += 1.4;
        why.push("A contrast".into());
    }
    if ws[ws.len() - 1].text.ends_with('?') {
        s += 0.6;
        why.push("A question that hooks".into());
    }
    // said twice on purpose: "it is over, it is over"
    let tri: Vec<String> = toks.windows(3).map(|w| w.join(" ")).collect();
    if tri.iter().enumerate().any(|(i, t)| tri[i + 1..].contains(t)) {
        s += 1.0;
        why.push("Repeated for emphasis".into());
    }
    if loud > 1.25 {
        s += ((loud - 1.0) * 2.5).min(2.5);
        why.push("Raised voice".into());
    }
    // easy to put on screen
    s += if (4.0..=14.0).contains(&n) { 1.2 } else if n <= 22.0 { 0.3 } else { -1.5 };
    if !(1.2..=11.0).contains(&dur) || n < 3.0 {
        s -= 3.0;
    }
    if HOUSEKEEPING.iter().any(|h| line.contains(h)) {
        s -= 4.0;
    }
    if GREETING.iter().any(|h| line.contains(h)) {
        s -= 4.0;
    }
    if DANGLING.contains(&toks.first().map(String::as_str).unwrap_or("")) {
        s -= 0.9;
    }
    if why.is_empty() && (4.0..=14.0).contains(&n) {
        why.push("Short and clear".into());
    }
    s -= toks.iter().filter(|t| FILLER.contains(&t.as_str())).count() as f32 * 0.6;
    let sure = ws.iter().map(|w| w.prob).sum::<f32>() / ws.len() as f32;
    if sure < 0.55 {
        s -= (0.55 - sure) * 6.0;
    }
    (s, why)
}

/// The strongest lines, enough for about `target` seconds, in the order they should play:
/// the best short line first as the hook, the rest as preached.
pub fn suggest(words: &[Word], loudness: &[f32], target: f64) -> Vec<Pick> {
    let level = |a: f64, b: f64| -> Option<f32> {
        let (i, j) = ((a * 10.0) as usize, ((b * 10.0) as usize + 1).min(loudness.len()));
        (i < j).then(|| (loudness[i..j].iter().map(|v| v * v).sum::<f32>() / (j - i) as f32).sqrt())
    };
    // the preacher's own usual level: measured while speaking, not over music or silence
    let typical = {
        let mut v: Vec<f32> = sentences(words).iter().filter_map(|s| level(s[0].start, s[s.len() - 1].end)).collect();
        v.sort_by(f32::total_cmp);
        v.get(v.len().saturating_sub(1) / 2).copied().unwrap_or(0.0)
    };
    let loud = |a: f64, b: f64| -> f32 { if typical > 0.0 { level(a, b).unwrap_or(typical) / typical } else { 1.0 } };
    let mut all: Vec<Pick> = sentences(words)
        .into_iter()
        .filter(|s| s.iter().any(|w| !bare(&w.text).is_empty()))
        .map(|ws| {
            let (start, end) = (ws[0].start, ws[ws.len() - 1].end);
            let (score, why) = score(ws, loud(start, end));
            Pick { start, end, text: ws.iter().map(|w| w.text.trim()).collect::<Vec<_>>().join(" "), words: ws.to_vec(), score, why }
        })
        .collect();
    all.sort_by(|a, b| b.score.total_cmp(&a.score));
    let set = |t: &str| t.split_whitespace().map(bare).collect::<std::collections::BTreeSet<_>>();
    let mut got: Vec<Pick> = Vec::new();
    let mut len = 0.0;
    for p in all {
        if len >= target || p.score < 1.3 {
            break;
        }
        let d = p.end - p.start + 0.6;
        if len + d > target * 1.15 && !got.is_empty() {
            continue;
        }
        // not the same thing twice
        let a = set(&p.text);
        if got.iter().any(|g| {
            let b = set(&g.text);
            a.intersection(&b).count() as f32 / a.union(&b).count().max(1) as f32 > 0.55
        }) {
            continue;
        }
        len += d;
        got.push(p);
    }
    if got.is_empty() {
        return got;
    }
    let hook = got.iter().position(|p| p.end - p.start <= 6.0).unwrap_or(0);
    let hook = got.remove(hook);
    got.sort_by(|a, b| a.start.total_cmp(&b.start));
    got.insert(0, hook);
    got
}

// ------------------------------------------------------------------ rendering

/// One line of the trailer: a piece of a video and the words on screen while it plays.
#[derive(Debug, Clone, Deserialize)]
pub struct Line {
    pub path: String,
    pub start: f64,
    pub end: f64,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub words: Vec<Word>,
    /// Where the preacher is, left to right (0..1), for the tall crop. None = middle.
    #[serde(default)]
    pub focus: Option<f64>,
    /// Where this line's words go, if not where the others are.
    #[serde(default)]
    pub position: Option<String>,
}

/// A graphic laid over the trailer: a video or picture from a graphics pack.
#[derive(Debug, Clone, Deserialize)]
pub struct Overlay {
    pub path: String,
    /// When it comes in, in trailer time.
    pub start: f64,
    /// "alpha" (see-through file) or "screen" (light effects on black).
    #[serde(default)]
    pub blend: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Spec {
    pub lines: Vec<Line>,
    /// Title design id (see kinetic), "" = no words on screen.
    pub style: String,
    pub scale: f32,
    pub position: String,
    pub tall: bool,
    /// Text on the closing card ("" = no card), and the small line under it.
    pub title: String,
    pub subtitle: String,
    pub lut: Option<String>,
    /// Clean the voice.
    pub voice: bool,
    pub music: Option<String>,
    /// Music level 0..1.
    pub music_level: f32,
    pub overlays: Vec<Overlay>,
    /// Names and titles (lower thirds), in trailer time.
    pub lowers: Vec<Lower>,
    /// Darken the picture a little so the words stand out (0..1).
    pub darken: f32,
    /// Film bars on the wide version.
    pub bars: bool,
    /// Fast small version for checking.
    pub draft: bool,
}

/// Room left around each line, so words aren't clipped and the cut can breathe.
const LEAD: f64 = 0.12;
const TAIL: f64 = 0.40;
const CARD: f64 = 3.5;

/// Where each line plays: (start in the source, start in the trailer, length).
pub fn schedule(lines: &[Line]) -> Vec<(f64, f64, f64)> {
    let mut t = 0.0;
    lines
        .iter()
        .map(|l| {
            let a = (l.start - LEAD).max(0.0);
            let d = (l.end - a).max(0.2) + TAIL;
            let r = (a, t, d);
            t += d;
            r
        })
        .collect()
}

/// The captions of the whole trailer in trailer time, each with its own position if it has one.
fn cues(spec: &Spec) -> Vec<(Cue, Option<&str>)> {
    schedule(&spec.lines)
        .iter()
        .zip(&spec.lines)
        .filter(|(_, l)| !l.text.trim().is_empty())
        .map(|((a, t, d), l)| {
            let sh = t - a;
            let words = l.words.iter().map(|w| Word { start: w.start + sh, end: w.end + sh, ..w.clone() }).collect();
            (Cue { start: l.start + sh, end: (t + d - 0.08).min(l.end + sh + TAIL - 0.08), text: l.text.clone(), words }, l.position.as_deref())
        })
        .collect()
}

pub fn size(spec: &Spec) -> (u32, u32) {
    match (spec.tall, spec.draft) {
        (false, false) => (1920, 1080),
        (true, false) => (1080, 1920),
        (false, true) => (960, 540),
        (true, true) => (540, 960),
    }
}

pub fn render(tools: &Tools, spec: &Spec, fonts: Option<&Path>, out: &Path, cancel: &AtomicBool, progress: &mut dyn FnMut(f32)) -> Result<PathBuf, Error> {
    if spec.lines.is_empty() {
        return Err(Error::Other("Add at least one line to the trailer.".into()));
    }
    let (w, h) = size(spec);
    let plan = schedule(&spec.lines);
    let body: f64 = plan.iter().map(|p| p.2).sum();
    let card = !spec.title.trim().is_empty();
    let total = body + if card { CARD } else { 0.0 };
    let first = ffmpeg::probe(tools, Path::new(&spec.lines[0].path))?;
    let fps = if spec.draft { 25.0 } else if first.fps() > 1.0 { first.fps().min(60.0) } else { 25.0 };
    let fps_s = if !spec.draft && first.fps() > 1.0 && first.fps() <= 60.0 { format!("{}/{}", first.fps_num, first.fps_den) } else { format!("{fps}") };

    let mut cmd = tools.ffmpeg_cmd();
    cmd.arg("-y");
    let mut g = String::new();
    // one clean-up per video, set from the room noise around its lines
    let mut clean: std::collections::BTreeMap<&str, String> = Default::default();
    if spec.voice {
        for l in &spec.lines {
            if !clean.contains_key(l.path.as_str()) {
                let parts: Vec<(f64, f64)> = spec.lines.iter().filter(|x| x.path == l.path).take(12).map(|x| ((x.start - 3.0).max(0.0), (x.end - x.start).min(12.0) + 6.0)).collect();
                clean.insert(&l.path, voice_chain(tools, Path::new(&l.path), &parts) + ",");
            }
        }
    }
    for (i, (l, (a, _, d))) in spec.lines.iter().zip(&plan).enumerate() {
        let info = if l.path == spec.lines[0].path { first.clone() } else { ffmpeg::probe(tools, Path::new(&l.path))? };
        // seek straight to the line: a two-hour sermon isn't decoded from the beginning
        cmd.args(["-ss", &format!("{a:.4}"), "-t", &format!("{d:.4}"), "-i"]).arg(&l.path);
        let x = l.focus.unwrap_or(0.5).clamp(0.0, 1.0);
        if info.has_video {
            let form = crate::tone::of(tools, Path::new(&l.path)).bring(&format!("{w}:{h}:force_original_aspect_ratio=increase:flags=bicubic"), &format!("crop={w}:{h}:'max(0,min(iw-ow,iw*{x:.4}-ow/2))':(ih-oh)/2,setsar=1,fps={fps_s},"))?;
            let _ = write!(
                g,
                "[{i}:v:0]setpts=PTS-STARTPTS,{form},tpad=stop_mode=clone:stop_duration=1,trim=duration={d:.4},setpts=PTS-STARTPTS,fade=t=in:st=0:d=0.10,fade=t=out:st={:.4}:d=0.12[v{i}];",
                (d - 0.12).max(0.0)
            );
        } else {
            let _ = write!(g, "color=c=black:s={w}x{h}:r={fps_s}:d={d:.4},format=yuv420p,setsar=1,{TAG}[v{i}];");
        }
        if info.has_audio {
            let _ = write!(
                g,
                "[{i}:a:0]asetpts=PTS-STARTPTS,{}aresample=48000,aformat=sample_fmts=fltp:channel_layouts=stereo,apad,atrim=duration={d:.4},afade=t=in:d=0.04,afade=t=out:st={:.4}:d=0.25[a{i}];",
                clean.get(l.path.as_str()).map(String::as_str).unwrap_or(""),
                (d - 0.25).max(0.0)
            );
        } else {
            let _ = write!(g, "anullsrc=r=48000:cl=stereo,aformat=sample_fmts=fltp,atrim=duration={d:.4}[a{i}];");
        }
    }
    let n = spec.lines.len();
    for i in 0..n {
        let _ = write!(g, "[v{i}][a{i}]");
    }
    let _ = write!(g, "concat=n={n}:v=1:a=1[bv][ba];");

    // picture: colour, then darker for the words
    let mut chain: Vec<String> = Vec::new();
    if let Some(l) = &spec.lut {
        chain.push(crate::tone::lut(l));
    }
    let dark = spec.darken.clamp(0.0, 0.8);
    if dark > 0.01 {
        chain.push(format!("{TO_RGB},colorlevels=romax={0:.3}:gomax={0:.3}:bomax={0:.3},vignette=angle=PI/5,{TO_YUV}", 1.0 - dark));
    }
    chain.push("null".into());
    let _ = write!(g, "[bv]{}[pv];", chain.join(","));
    let mut v = "pv".to_string();
    if card {
        let _ = write!(g, "color=c=black:s={w}x{h}:r={fps_s}:d={CARD},format=yuv420p,setsar=1,{TAG}[cv];anullsrc=r=48000:cl=stereo,aformat=sample_fmts=fltp,atrim=duration={CARD}[ca];[pv][ba][cv][ca]concat=n=2:v=1:a=1[fv][fa];");
        v = "fv".into();
    } else {
        g.push_str("[ba]anull[fa];");
    }
    let mut inputs = n;
    for (k, o) in spec.overlays.iter().enumerate() {
        if o.start >= total {
            continue;
        }
        let still = matches!(Path::new(&o.path).extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase().as_str(), "png" | "jpg" | "jpeg" | "webp" | "tif" | "tiff");
        if still {
            cmd.args(["-loop", "1", "-t", &format!("{:.3}", if o.start < body { body - o.start } else { total - o.start })]);
        } else if o.path.to_lowercase().ends_with(".webm") {
            // ffmpeg's own VP9 decoder drops the see-through part
            cmd.args(["-c:v", "libvpx-vp9"]);
        }
        cmd.arg("-i").arg(&o.path);
        let st = o.start.max(0.0);
        if o.blend == "screen" {
            let read = crate::tone::of(tools, Path::new(&o.path)).read();
            let _ = write!(
                g,
                "color=c=black:s={w}x{h}:r={fps_s}:d={total:.4},format=gbrp[sb{k}];[{inputs}:v:0]scale={w}:{h}:force_original_aspect_ratio=increase{read},format=gbrp,crop={w}:{h},setsar=1,fps={fps_s},setpts=PTS-STARTPTS+{st:.4}/TB[so{k}];[sb{k}][so{k}]overlay=eof_action=pass:format=gbrp,format=gbrp[sl{k}];[{v}]{TO_RGB}[sv{k}];[sv{k}][sl{k}]blend=all_mode=screen:shortest=1,{TO_YUV}[ov{k}];"
            );
        } else {
            let _ = write!(
                g,
                "[{inputs}:v:0]format=rgba,scale={w}:{h}:force_original_aspect_ratio=decrease:out_color_matrix=bt709:out_range=tv,format=yuva420p,{TAG},setsar=1,fps={fps_s},setpts=PTS-STARTPTS+{st:.4}/TB[so{k}];[{v}][so{k}]overlay=(W-w)/2:(H-h)/2:eof_action=pass,format=yuv420p[ov{k}];"
            );
        }
        v = format!("ov{k}");
        inputs += 1;
    }

    // words
    let scale = if spec.scale > 0.0 { spec.scale } else { 1.0 };
    let mut blocks: Vec<kinetic::Block> = cues(spec).into_iter().flat_map(|(c, p)| kinetic::layout(&[c], &spec.style, w, h, scale, p.unwrap_or(&spec.position))).collect();
    if card {
        let id = if kinetic::design(&spec.style).is_some() && spec.style != "sermon-slam" && spec.style != "sermon-echo" { spec.style.as_str() } else { "sermon-impact" };
        blocks.push(kinetic::card(&spec.title, &spec.subtitle, id, w, h, body + 0.15, total));
    }
    static N: AtomicU64 = AtomicU64::new(0);
    let work = std::env::temp_dir().join(format!("joshgrade-trailer-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    std::fs::create_dir_all(&work)?;
    std::fs::write(work.join("t.ass"), crate::tone::drawn(&(kinetic::to_ass(&blocks, w, h) + &lower::to_ass_events(&spec.lowers, w, h, 0.0))))?;
    let fd = match fonts {
        Some(p) => p.to_path_buf(),
        None => {
            // works without the app's resources folder too
            kinetic::write_fonts(&work)?;
            work.clone()
        }
    };
    let _ = write!(g, "[{v}]ass=t.ass:fontsdir='{}'", filter_path(&fd.to_string_lossy()));
    if spec.bars && !spec.tall {
        let _ = write!(g, ",drawbox=y=0:h=ih*0.115:w=iw:color=black:t=fill,drawbox=y=ih*0.885:h=ih*0.115:w=iw:color=black:t=fill");
    }
    let _ = write!(g, ",format=yuv420p,{TAG}[vout];");

    // sound: voice, music under it, one broadcast-style level at the end
    if let Some(m) = spec.music.as_ref().filter(|m| !m.is_empty()) {
        cmd.args(["-stream_loop", "-1", "-i"]).arg(m);
        let lv = spec.music_level.clamp(0.0, 1.0).max(0.02);
        let _ = write!(
            g,
            "[fa]aresample=48000,{},aresample=48000,asplit[vo1][vo2];[{inputs}:a:0]aresample=48000,aformat=sample_fmts=fltp:channel_layouts=stereo,atrim=duration={total:.4},{},aresample=48000,volume={lv:.3},afade=t=in:d=0.8,afade=t=out:st={:.4}:d=1.8[mu];[mu][vo2]sidechaincompress=threshold=0.03:ratio=6:attack=40:release=600[md];[vo1][md]amix=inputs=2:duration=first:normalize=0,{}[aout]",
            even("I=-16:TP=-2:LRA=9", total),
            even("I=-20:TP=-3", total),
            (total - 1.8).max(0.0),
            Deliver::default().loudness(total)
        );
    } else {
        let _ = write!(g, "[fa]{}[aout]", Deliver::default().loudness(total));
    }
    std::fs::write(work.join("graph.txt"), &g)?;
    if let Some(d) = out.parent() {
        std::fs::create_dir_all(d)?;
    }
    let out_abs = if out.is_absolute() { out.to_path_buf() } else { std::env::current_dir()?.join(out) };
    cmd.current_dir(&work);
    cmd.arg(if crate::edit::script_flag_new(tools) { "-/filter_complex" } else { "-filter_complex_script" }).arg("graph.txt");
    cmd.args(["-map", "[vout]", "-map", "[aout]", "-t", &format!("{total:.4}")]);
    let mut enc = if spec.draft {
        Encoder::with(tools, ["-c:v", "libx264", "-preset", "ultrafast", "-crf", "26", "-pix_fmt", "yuv420p"].map(String::from).to_vec())
    } else {
        Encoder::new(tools, &Deliver::default(), (w, h), fps)
    };
    let tail: Vec<String> = crate::tone::LABEL.into_iter().chain(["-c:a", "aac", "-b:a", if spec.draft { "128k" } else { "256k" }, "-ar", "48000", "-movflags", "+faststart"]).map(String::from).chain([out_abs.to_string_lossy().into_owned()]).collect();
    let r = enc.run(&cmd, &tail, total, cancel, progress);
    let _ = std::fs::remove_dir_all(&work);
    if r.is_err() {
        let _ = std::fs::remove_file(&out_abs);
    }
    let sources: Vec<&str> = spec.lines.iter().map(|l| l.path.as_str()).collect();
    r.map(|_| out_abs.clone()).map_err(|e| crate::parts::explain(e, &out_abs, &sources, false))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn say(text: &str, at: f64) -> Vec<Word> {
        text.split(' ').enumerate().map(|(i, w)| Word { text: w.into(), start: at + i as f64 * 0.4, end: at + i as f64 * 0.4 + 0.35, prob: 0.9, brk: 0, hold: None }).collect()
    }

    #[test]
    fn picks_the_preaching_not_the_housekeeping() {
        let mut w = Vec::new();
        w.extend(say("Please turn to page twelve of the hymn book.", 0.0));
        w.extend(say("The offering will be taken by the ushers in a few minutes.", 10.0));
        w.extend(say("It is not over until God says it is over.", 20.0));
        w.extend(say("And then we went there to do the thing.", 30.0));
        w.extend(say("Your breakthrough is not determined by men, it is determined by God!", 40.0));
        w.extend(say("Your breakthrough is not determined by men, it is determined by God!", 50.0));
        let p = suggest(&w, &[], 14.0);
        let t: Vec<&str> = p.iter().map(|p| p.text.as_str()).collect();
        assert!(t.iter().any(|t| t.contains("breakthrough")) && t.iter().any(|t| t.contains("not over")), "{t:?}");
        assert!(!t.iter().any(|t| t.contains("offering") || t.contains("page")), "{t:?}");
        assert_eq!(t.iter().filter(|t| t.contains("breakthrough")).count(), 1, "same line once: {t:?}");
        assert!(p.iter().all(|p| !p.why.is_empty()));
    }

    #[test]
    fn a_raised_voice_counts() {
        let mut w = say("we are walking into a new place.", 0.0);
        w.extend(say("we are standing on this new ground.", 10.0));
        let mut e = vec![0.05f32; 200];
        e[100..130].iter_mut().for_each(|v| *v = 0.2);
        let p = suggest(&w, &e, 4.0);
        assert!(p[0].text.contains("ground"), "{:?}", p);
    }

    #[test]
    fn renders_both_shapes_with_everything_on() {
        let Ok(tools) = Tools::locate() else { return };
        let dir = std::env::temp_dir().join(format!("jg-trailer-test {}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("it's a sermon.mp4");
        // tone bursts (the "voice") over steady noise
        let made = tools.ffmpeg_cmd()
            .args(["-y", "-f", "lavfi", "-i", "testsrc2=s=640x360:r=25:d=8", "-f", "lavfi", "-i", "aevalsrc='0.3*sin(2*PI*600*t)*lt(mod(t,1),0.5)+0.02*(random(0)*2-1)':s=48000:d=8", "-c:v", "libx264", "-preset", "ultrafast", "-c:a", "aac", "-shortest"])
            .arg(&src).status().map(|s| s.success()).unwrap_or(false);
        if !made { return; }
        let music = dir.join("m.wav");
        tools.ffmpeg_cmd().args(["-y", "-f", "lavfi", "-i", "sine=f=220:d=2"]).arg(&music).status().unwrap();
        let png = dir.join("logo.png");
        tools.ffmpeg_cmd().args(["-y", "-f", "lavfi", "-i", "color=red:s=64x64", "-frames:v", "1"]).arg(&png).status().unwrap();
        let p = |x: &Path| x.to_string_lossy().into_owned();
        // the second line runs past the end of the file, as a careless "Mark end" can
        let line = |a: f64, b: f64, t: &str| Line { path: p(&src), start: a, end: b, text: t.into(), words: vec![], focus: Some(0.9), position: Some("0.4,0.6".into()) };
        for tall in [false, true] {
            let spec = Spec {
                lines: vec![line(1.0, 3.0, "When God opens a door"), line(6.0, 8.6, "Yɛn {Awurade}\\ yɛ ɔdɔ")], style: "sermon-gold".into(), scale: 1.0, position: "lower".into(), tall,
                title: "Open Doors".into(), subtitle: "Live".into(), voice: true, music: Some(p(&music)), music_level: 0.5,
                overlays: vec![Overlay { path: p(&png), start: 1.0, blend: "alpha".into() }, Overlay { path: p(&png), start: 0.5, blend: "screen".into() }], darken: 0.3, bars: true, draft: true, lut: None,
                lowers: vec![Lower { name: "Pastor Kofi".into(), role: "Lead Pastor".into(), design: "box".into(), side: "left".into(), color: "#D8402F".into(), start: 0.5, len: 2.0, scale: 1.0 }],
            };
            let out = dir.join(format!("t{tall}.mp4"));
            let mut last = 0.0;
            render(&tools, &spec, None, &out, &AtomicBool::new(false), &mut |v| last = v).unwrap();
            let i = ffmpeg::probe(&tools, &out).unwrap();
            let want: f64 = schedule(&spec.lines).iter().map(|s| s.2).sum::<f64>() + CARD;
            assert_eq!((i.width, i.height), size(&spec));
            assert!((i.duration - want).abs() < 0.15, "{} vs {want}", i.duration);
            assert!(i.has_audio && last == 1.0);
        }
        // the clean-up lowers what is between the words by a clear margin
        let gap = |af: &str| -> f32 {
            let w = dir.join("x.wav");
            let mut c = tools.ffmpeg_cmd();
            c.arg("-y").arg("-i").arg(&src).args(["-af", af]).arg(&w);
            assert!(c.status().unwrap().success());
            let mut v = Vec::new();
            ffmpeg::stream_audio(&tools, &w, 16000, None, None, |c| v.extend_from_slice(c)).unwrap();
            let rms = |a: f64, b: f64| { let s = &v[(a * 16000.0) as usize..(b * 16000.0) as usize]; (s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32).sqrt() };
            20.0 * (rms(4.1, 4.4) / rms(4.8, 4.95)).log10()
        };
        let (before, after) = (gap("anull"), gap(&voice_chain(&tools, &src, &[(0.0, 8.0)])));
        assert!(after > before + 4.0, "voice over noise: {before:.1} dB -> {after:.1} dB");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
