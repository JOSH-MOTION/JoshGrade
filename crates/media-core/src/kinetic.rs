//! Cinematic "sermon trailer" titles: a few big words at a time, the key word filling the
//! screen, each part landing as it is spoken.
//!
//! [`layout`] turns captions into blocks of positioned text rows, measured with the real font
//! files so words always fit the frame. The app's live preview draws those rows, and [`to_ass`]
//! burns the very same rows into the video, so both show the same thing.

use crate::captions::{Cue, Word};
use serde::Serialize;
use std::fmt::Write as _;

const ANTON: &[u8] = include_bytes!("../../../public/fonts/Anton-Regular.ttf");
const BEBAS: &[u8] = include_bytes!("../../../public/fonts/BebasNeue-Regular.ttf");
const SANS: &[u8] = include_bytes!("../../../public/fonts/Montserrat-ExtraBold.ttf");
const SERIF: &[u8] = include_bytes!("../../../public/fonts/DMSerifDisplay-Italic.ttf");

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    /// Small words around one huge key word.
    Stack,
    /// Like Stack, the key word repeated in outline above and below.
    Echo,
    /// One word at a time, slamming in at full width.
    Slam,
}

pub struct Design {
    pub id: &'static str,
    kind: Kind,
    key_font: usize,
    small_font: usize,
    key_color: &'static str,
    small_color: &'static str,
    small_caps: bool,
}

pub const DESIGNS: &[Design] = &[
    Design { id: "sermon-impact", kind: Kind::Stack, key_font: 0, small_font: 1, key_color: "#FFFFFF", small_color: "#FFFFFF", small_caps: true },
    Design { id: "sermon-gold", kind: Kind::Stack, key_font: 0, small_font: 1, key_color: "#F4C04E", small_color: "#FFFFFF", small_caps: true },
    Design { id: "sermon-echo", kind: Kind::Echo, key_font: 0, small_font: 1, key_color: "#FFFFFF", small_color: "#FFFFFF", small_caps: true },
    Design { id: "sermon-slam", kind: Kind::Slam, key_font: 0, small_font: 0, key_color: "#FFFFFF", small_color: "#FFFFFF", small_caps: true },
    Design { id: "sermon-elegant", kind: Kind::Stack, key_font: 1, small_font: 2, key_color: "#FFFFFF", small_color: "#F1DFBE", small_caps: false },
];

pub fn design(id: &str) -> Option<&'static Design> {
    DESIGNS.iter().find(|d| d.id == id)
}

pub(crate) struct Font {
    pub name: &'static str,
    face: ttf_parser::Face<'static>,
    /// Em size as a fraction of the ASS font size (ASS sizes by the font's full height).
    pub em: f32,
    /// Capital height, ascent: fractions of the em.
    pub cap: f32,
    pub asc: f32,
}

impl Font {
    fn load(name: &'static str, data: &'static [u8]) -> Font {
        let face = ttf_parser::Face::parse(data, 0).expect("bundled font");
        let u = face.units_per_em() as f32;
        // libass sizes by the Windows ascent + descent
        let (asc, desc) = match face.tables().os2 {
            Some(o) => (o.windows_ascender() as f32, -(o.windows_descender() as f32)),
            None => (face.ascender() as f32, -(face.descender() as f32)),
        };
        let desc = desc.abs();
        let cap = face.capital_height().map(|c| c as f32).filter(|c| *c > 0.0).unwrap_or(u * 0.7);
        Font { name, em: u / (asc + desc), cap: cap / u, asc: asc / u, face }
    }
    /// Width in ems, letter spacing included.
    pub fn width(&self, s: &str, spacing: f32) -> f32 {
        let u = self.face.units_per_em() as f32;
        s.chars()
            .map(|c| {
                let g = self.face.glyph_index(c).or_else(|| self.face.glyph_index('n'));
                g.and_then(|g| self.face.glyph_hor_advance(g)).unwrap_or(0) as f32 / u + spacing
            })
            .sum()
    }
}

pub(crate) fn fonts() -> &'static [Font; 4] {
    static F: std::sync::OnceLock<[Font; 4]> = std::sync::OnceLock::new();
    F.get_or_init(|| [Font::load("Anton", ANTON), Font::load("Bebas Neue", BEBAS), Font::load("DM Serif Display", SERIF), Font::load("Montserrat ExtraBold", SANS)])
}

/// One line of text, placed by the middle of its capitals. Sizes are in video pixels.
#[derive(Debug, Clone, Serialize)]
pub struct Row {
    pub text: String,
    pub font: &'static str,
    pub italic: bool,
    /// Em size (CSS font-size).
    pub px: f32,
    /// Letter spacing in pixels.
    pub spacing: f32,
    pub y: f32,
    /// Middle of the row, left to right.
    pub x: f32,
    /// Capital height in pixels, and the ascent (for placing the baseline).
    pub cap: f32,
    pub color: &'static str,
    /// Only the outline of the letters (the echo copies).
    pub hollow: bool,
    /// When this row lands.
    pub at: f64,
    /// "rise" (soft blur-in) or "slam" (drops from large to size).
    pub enter: &'static str,
    #[serde(skip)]
    font_i: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct Block {
    pub start: f64,
    pub end: f64,
    pub rows: Vec<Row>,
}

const SMALL: &[&str] = &[
    "a", "an", "the", "and", "or", "but", "of", "to", "in", "on", "at", "for", "from", "by", "with", "is", "are", "was", "were", "be", "been", "am", "it", "its", "it's",
    "that", "this", "these", "those", "he", "she", "they", "we", "i", "you", "your", "my", "his", "her", "their", "our", "me", "him", "them", "us", "as", "so", "if",
    "when", "then", "than", "there", "here", "what", "who", "which", "will", "shall", "can", "could", "would", "should", "do", "does", "did", "has", "have", "had", "just",
    "not", "no", "don't", "i'm", "you're", "he's", "going", "gonna", "got", "get", "because", "about", "into", "up", "out", "say", "said", "says", "come", "some", "somebody", "again", "man", "men", "very", "also", "let", "went",
];

/// Words that carry a sermon; they win the big spot over merely long words.
pub const POWER: &[&str] = &[
    "god", "jesus", "christ", "lord", "holy", "spirit", "faith", "hope", "love", "grace", "mercy", "glory", "blood", "cross", "power", "miracle", "miracles", "breakthrough",
    "victory", "favour", "favor", "blessing", "blessed", "bless", "anointing", "destiny", "purpose", "prayer", "pray", "praise", "worship", "fire", "heaven", "kingdom", "king",
    "salvation", "saved", "free", "freedom", "healing", "healed", "deliverance", "delivered", "redeemed", "forgiven", "eternal", "alive", "risen", "resurrection", "covenant",
    "promise", "enemy", "devil", "battle", "war", "fear", "storm", "mountain", "giant", "chains", "open", "door", "doors", "rise", "arise", "stand", "fight", "believe",
    "never", "always", "everything", "nothing", "impossible", "possible", "greater", "stronger", "finished", "now", "today", "tonight", "hallelujah", "amen", "nyame", "yesu", "awurade",
];

fn bare(w: &str) -> String {
    w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase()
}

/// Which word gets the big spot: one marked *like this*, else a power word, else the longest
/// word that means something; later words win ties, because speech builds to its point.
fn key_index(words: &[String]) -> usize {
    if let Some(i) = words.iter().position(|w| w.starts_with('*') && w.trim_end_matches(|c: char| c.is_ascii_punctuation() && c != '*').ends_with('*') && w.len() > 2) {
        return i;
    }
    let score = |i: usize| -> f32 {
        let b = bare(&words[i]);
        let mut s = b.chars().count().min(11) as f32;
        if SMALL.contains(&b.as_str()) {
            s -= 20.0;
        }
        if POWER.contains(&b.as_str()) {
            s += 7.0;
        }
        s + i as f32 * 0.3
    };
    (0..words.len()).max_by(|&a, &b| score(a).total_cmp(&score(b))).unwrap_or(0)
}

/// What is shown for a word: no edge punctuation except ! and ?, no emphasis stars.
fn shown(w: &str, caps: bool) -> String {
    let t = w.replace('*', "");
    let t = t.trim_matches(|c: char| ",.;:\"“”()[]{}\\…-–—".contains(c));
    if caps { t.to_uppercase() } else { t.to_string() }
}

/// Words of a caption with timings (spread by length if the text was typed or edited).
fn timed(cue: &Cue) -> Vec<(String, f64)> {
    let toks: Vec<String> = cue.text.split_whitespace().map(String::from).collect();
    if cue.words.len() == toks.len() {
        return toks.into_iter().zip(&cue.words).map(|(t, w): (String, &Word)| (t, w.start.clamp(cue.start, cue.end))).collect();
    }
    let total: usize = toks.iter().map(|t| t.chars().count() + 1).sum::<usize>().max(1);
    let mut t = cue.start;
    toks.into_iter()
        .map(|w| {
            let a = t;
            // speech leaves the tail of a caption quiet
            t += (cue.end - cue.start) * 0.85 * (w.chars().count() + 1) as f64 / total as f64;
            (w, a)
        })
        .collect()
}

/// Split a caption into phrases of a few words: at punctuation, at pauses, and never longer
/// than `max` words; a phrase never ends on a dangling "the" / "of" if it can be helped.
fn phrases(words: &[(String, f64)], max: usize) -> Vec<Vec<(String, f64)>> {
    let mut out: Vec<Vec<(String, f64)>> = Vec::new();
    let mut cur: Vec<(String, f64)> = Vec::new();
    for (i, w) in words.iter().enumerate() {
        cur.push(w.clone());
        let ends = w.0.ends_with(['.', ',', '!', '?', ';', ':']);
        let gap = words.get(i + 1).map(|n| n.1 - w.1 > 0.9).unwrap_or(true);
        if ends || gap || cur.len() >= max {
            let mut carry = Vec::new();
            if !ends && !gap {
                while cur.len() > 2 && SMALL.contains(&bare(&cur[cur.len() - 1].0).as_str()) {
                    carry.insert(0, cur.pop().unwrap());
                }
            }
            out.push(std::mem::replace(&mut cur, carry));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    // a lone small word joins its neighbour
    let mut i = 0;
    while i < out.len() {
        if out.len() > 1 && out[i].len() == 1 && SMALL.contains(&bare(&out[i][0].0).as_str()) {
            let p = out.remove(i);
            if i < out.len() {
                out[i].splice(0..0, p);
            } else {
                out[i - 1].extend(p);
            }
        } else {
            i += 1;
        }
    }
    out
}

struct Frame {
    w: f32,
    h: f32,
    scale: f32,
}

impl Frame {
    /// A row that is as big as it can be: at most `max_cap` tall and `max_w` wide.
    fn row(&self, text: String, f: usize, spacing: f32, cap: f32, max_w: f32, color: &'static str, at: f64, enter: &'static str) -> Row {
        // Twi, Ga and Ewe letters (ɛ, ɔ…) aren't in every font; Anton has them
        let f = if text.chars().all(|c| c == ' ' || fonts()[f].face.glyph_index(c).is_some()) { f } else { 0 };
        let font = &fonts()[f];
        let px = (cap / font.cap).min(max_w / font.width(&text, spacing).max(0.01));
        Row { text, font: font.name, italic: f == 2, px, spacing: spacing * px, y: 0.0, x: self.w / 2.0, cap: px * font.cap, color, hollow: false, at, enter, font_i: f }
    }
}

/// A position given as a point: "0.30,0.72" = the words' middle at 30% across, 72% down.
pub fn point(position: &str) -> Option<(f32, f32)> {
    let (x, y) = position.split_once(',')?;
    Some((x.trim().parse::<f32>().ok()?.clamp(0.0, 1.0), y.trim().parse::<f32>().ok()?.clamp(0.0, 1.0)))
}

/// Lay out these captions in a design. `position`: "" / "middle", "lower", "bottom", "top", or
/// a point (see [`point`]).
pub fn layout(cues: &[Cue], design_id: &str, width: u32, height: u32, scale: f32, position: &str) -> Vec<Block> {
    let Some(d) = design(design_id) else { return vec![] };
    let fr = Frame { w: width.max(16) as f32, h: height.max(16) as f32, scale: scale.clamp(0.4, 2.0) };
    let short = fr.w.min(fr.h);
    let max_w = fr.w * 0.86;
    let mut out: Vec<Block> = Vec::new();
    for cue in cues {
        let words: Vec<(String, f64)> = timed(cue).into_iter().filter(|w| !shown(&w.0, false).is_empty()).collect();
        if words.is_empty() || cue.end - cue.start < 0.05 {
            continue;
        }
        let groups = if d.kind == Kind::Slam { words.iter().map(|w| vec![w.clone()]).collect() } else { phrases(&words, 4) };
        for (gi, g) in groups.iter().enumerate() {
            let start = if gi == 0 { cue.start } else { g[0].1 };
            let end = groups.get(gi + 1).map(|n| n[0].1).unwrap_or(cue.end).max(start + 0.05);
            let texts: Vec<String> = g.iter().map(|w| w.0.clone()).collect();
            let k = key_index(&texts);
            let at = |i: usize| if i == 0 { start } else { g[i].1.clamp(start, end) };
            let mut rows: Vec<Row> = Vec::new();
            if d.kind == Kind::Slam {
                rows.push(fr.row(shown(&texts[0], true), d.key_font, 0.0, short * 0.34 * fr.scale, max_w, d.key_color, start, "slam"));
            } else {
                let small_cap = short * if d.small_caps { 0.072 } else { 0.076 } * fr.scale;
                let sp = if d.small_caps { 0.10 } else { 0.0 };
                let join = |r: std::ops::Range<usize>| texts[r].iter().map(|w| shown(w, d.small_caps)).collect::<Vec<_>>().join(" ");
                if k > 0 {
                    rows.push(fr.row(join(0..k), d.small_font, sp, small_cap, max_w, d.small_color, start, "rise"));
                }
                let key_sp = if d.key_font == 1 { 0.05 } else { 0.0 };
                let key_cap = if d.kind == Kind::Echo { 0.19 } else { 0.27 };
                let key = fr.row(shown(&texts[k], true), d.key_font, key_sp, short * key_cap * fr.scale, max_w, d.key_color, at(k), if d.kind == Kind::Echo { "slam" } else { "rise" });
                if d.kind == Kind::Echo {
                    for (n, hollow) in [(1, true), (0, false), (2, true)] {
                        rows.push(Row { hollow, at: (at(k) + n as f64 * 0.12).min(end), enter: if hollow { "rise" } else { "slam" }, ..key.clone() });
                    }
                } else {
                    rows.push(key);
                }
                if k + 1 < texts.len() {
                    rows.push(fr.row(join(k + 1..texts.len()), d.small_font, sp, small_cap, max_w, d.small_color, at(k + 1), "rise"));
                }
            }
            // stack the rows by their capitals
            let gap = short * 0.035 * fr.scale;
            let gaps: Vec<f32> = rows.windows(2).map(|p| if p[0].text == p[1].text { gap * 0.7 } else { gap }).collect();
            let mut total: f32 = rows.iter().map(|r| r.cap).sum::<f32>() + gaps.iter().sum::<f32>();
            let mut gaps = gaps;
            // never taller than the frame, whatever the size slider says
            let fit = (fr.h * 0.8 / total).min(1.0);
            if fit < 1.0 {
                rows.iter_mut().for_each(|r| {
                    r.px *= fit;
                    r.cap *= fit;
                    r.spacing *= fit;
                });
                gaps.iter_mut().for_each(|g| *g *= fit);
                total *= fit;
            }
            let mut y = match position {
                "top" => fr.h * 0.09,
                // clear of the face on a wide shot; clear of the TikTok / Reels buttons on a tall one
                "lower" => fr.h * if fr.h > fr.w { 0.78 } else { 0.90 } - total,
                "bottom" => fr.h * 0.92 - total,
                p => match point(p) {
                    Some((_, py)) => fr.h * py - total / 2.0,
                    None => (fr.h - total) / 2.0,
                },
            };
            // left to right: as far as the widest row can go and still fit
            if let Some((px, _)) = point(position) {
                let half = rows.iter().map(|r| r.px * fonts()[r.font_i].width(&r.text, r.spacing / r.px.max(0.01)) / 2.0).fold(0.0f32, f32::max) + fr.w * 0.02;
                let x = if half * 2.0 >= fr.w { fr.w / 2.0 } else { (fr.w * px).clamp(half, fr.w - half) };
                rows.iter_mut().for_each(|r| r.x = x);
            }
            // a tall stack may not leave the frame
            y = y.min(fr.h * 0.95 - total).max(fr.h * 0.05);
            for (i, r) in rows.iter_mut().enumerate() {
                r.y = y + r.cap / 2.0;
                y += r.cap + gaps.get(i).copied().unwrap_or(0.0);
            }
            out.push(Block { start, end, rows });
        }
    }
    out
}

/// A closing card: the title big (on two lines if it is long), a small line under it.
pub fn card(title: &str, subtitle: &str, design_id: &str, width: u32, height: u32, start: f64, end: f64) -> Block {
    let d = design(design_id).unwrap_or(&DESIGNS[0]);
    let fr = Frame { w: width.max(16) as f32, h: height.max(16) as f32, scale: 1.0 };
    let (short, max_w) = (fr.w.min(fr.h), fr.w * 0.82);
    let words: Vec<String> = title.split_whitespace().map(|w| w.replace('*', "").to_uppercase()).collect();
    // as many lines as it takes for the words to be large
    let lines = |n: usize| -> Vec<String> {
        let total: usize = words.iter().map(|w| w.chars().count() + 1).sum();
        let mut v = vec![String::new()];
        for w in &words {
            let made = v.len();
            let l = v.last_mut().unwrap();
            if !l.is_empty() && l.chars().count() + w.chars().count() / 2 >= total.div_ceil(n) && made < n {
                v.push(w.clone());
            } else {
                if !l.is_empty() {
                    l.push(' ');
                }
                l.push_str(w);
            }
        }
        v
    };
    let mut rows: Vec<Row> = Vec::new();
    for n in 1..=4 {
        let v: Vec<Row> = lines(n).into_iter().enumerate().map(|(i, t)| fr.row(t, d.key_font, 0.02, short * 0.17, max_w, d.key_color, start + i as f64 * 0.18, "rise")).collect();
        let small = v.iter().map(|r| r.cap).fold(f32::MAX, f32::min);
        rows = v;
        if small > short * 0.11 {
            break;
        }
    }
    // one size for all the title lines
    let cap = rows.iter().map(|r| r.cap).fold(f32::MAX, f32::min);
    for r in rows.iter_mut() {
        let k = cap / r.cap;
        r.px *= k;
        r.cap *= k;
        r.spacing *= k;
    }
    if !subtitle.trim().is_empty() {
        let t = if d.small_caps { subtitle.trim().to_uppercase() } else { subtitle.trim().to_string() };
        rows.push(fr.row(t, d.small_font, if d.small_caps { 0.12 } else { 0.0 }, short * 0.042, max_w, d.small_color, start + 0.5, "rise"));
    }
    let n = rows.len();
    let gaps: Vec<f32> = (0..n.saturating_sub(1)).map(|i| if i + 2 == n && !subtitle.trim().is_empty() { short * 0.055 } else { short * 0.03 }).collect();
    let mut y = (fr.h - rows.iter().map(|r| r.cap).sum::<f32>() - gaps.iter().sum::<f32>()) / 2.0;
    for (i, r) in rows.iter_mut().enumerate() {
        r.y = y + r.cap / 2.0;
        y += r.cap + gaps.get(i).copied().unwrap_or(0.0);
    }
    Block { start, end, rows }
}

/// Write the title fonts into `dir`, for burning in without the app's font folder.
pub fn write_fonts(dir: &std::path::Path) -> std::io::Result<()> {
    std::fs::write(dir.join("Anton.ttf"), ANTON)?;
    std::fs::write(dir.join("BebasNeue.ttf"), BEBAS)?;
    std::fs::write(dir.join("Montserrat-ExtraBold.ttf"), SANS)?;
    std::fs::write(dir.join("DMSerifDisplay-Italic.ttf"), SERIF)
}

pub(crate) fn ass_time(t: f64) -> String {
    let cs = (t.max(0.0) * 100.0).round() as u64;
    format!("{}:{:02}:{:02}.{:02}", cs / 360_000, cs / 6000 % 60, cs / 100 % 60, cs % 100)
}

pub(crate) fn bgr(hex: &str) -> String {
    let v = u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or(0xFFFFFF);
    format!("&H{:02X}{:02X}{:02X}&", v & 255, (v >> 8) & 255, (v >> 16) & 255)
}

/// The same rows as an ASS subtitle script, for burning in.
pub fn to_ass(blocks: &[Block], width: u32, height: u32) -> String {
    let (w, h) = (width.max(16), height.max(16));
    let mut s = format!(
        "[Script Info]\nScriptType: v4.00+\nPlayResX: {w}\nPlayResY: {h}\nWrapStyle: 2\nScaledBorderAndShadow: yes\nYCbCr Matrix: TV.709\n\n[V4+ Styles]\n\
Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n\
Style: K,Anton,60,&H00FFFFFF,&H00FFFFFF,&H00000000,&H80000000,0,0,0,0,100,100,0,0,1,0,0,5,0,0,0,1\n\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n"
    );
    let short = w.min(h) as f32;
    for b in blocks {
        for r in &b.rows {
            if b.end - r.at < 0.04 {
                continue;
            }
            let f = &fonts()[r.font_i];
            let fs = r.px / f.em;
            // \an5 centres the whole line box; move it so the capitals are centred on y
            let cap_mid = f.asc * r.px - r.cap / 2.0;
            let y = r.y + fs / 2.0 - cap_mid;
            // trailing letter spacing pushes centred text left by half a space
            let x = r.x + r.spacing / 2.0;
            let ms = ((b.end - r.at) * 1000.0) as i64;
            let look = if r.hollow {
                format!("\\1a&HFF&\\bord{:.1}\\3c{}\\3a&H50&\\shad0", (short * 0.0026).max(1.0), bgr(r.color))
            } else {
                String::new()
            };
            let italic = if r.italic { "\\i1" } else { "" };
            let base = format!("\\an5\\pos({x:.1},{y:.1})\\fn{}\\fs{fs:.1}\\fsp{:.1}{italic}", f.name, r.spacing);
            let out_ms = (ms / 4).min(140);
            let blur = short * 0.012;
            let mv = if r.enter == "slam" {
                format!("\\fscx150\\fscy150\\blur{:.1}\\t(0,130,0.5,\\fscx100\\fscy100\\blur0)\\t(130,{ms},\\fscx104\\fscy104)\\fad(50,{out_ms})", blur * 0.8)
            } else {
                format!("\\fscx94\\fscy94\\blur{blur:.1}\\t(0,260,0.5,\\fscx100\\fscy100\\blur0)\\t(260,{ms},\\fscx103\\fscy103)\\fad(160,{out_ms})")
            };
            let text = r.text.replace(['{', '}', '\\'], "");
            let (a, z) = (ass_time(r.at), ass_time(b.end));
            if !r.hollow {
                // soft dark glow so white words read over a bright shirt or screen
                let _ = writeln!(s, "Dialogue: 0,{a},{z},K,,0,0,0,,{{{base}\\1c&H000000&\\1a&H70&\\3c&H000000&\\3a&H90&\\bord{:.1}\\blur{:.1}\\fad(200,{out_ms})}}{text}", short * 0.012, short * 0.02);
            }
            let _ = writeln!(s, "Dialogue: 1,{a},{z},K,,0,0,0,,{{{base}\\1c{}{look}{mv}}}{text}", bgr(r.color));
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cue(text: &str, a: f64, b: f64) -> Cue {
        Cue { start: a, end: b, text: text.into(), words: vec![] }
    }

    #[test]
    fn words_always_fit_the_frame() {
        let c = [cue("Your breakthrough is not determined by the unrighteousness of men, it is determined by God!", 0.0, 8.0)];
        for d in DESIGNS {
            for (w, h) in [(1920, 1080), (1080, 1920), (1080, 1080)] {
                let bl: Vec<Block> = ["", "top", "lower", "bottom", "0,0", "1,1", "0.2,0.7"].iter().flat_map(|p| layout(&c, d.id, w, h, 1.4, p)).collect();
                assert!(!bl.is_empty());
                for b in &bl {
                    assert!(b.end > b.start);
                    for r in &b.rows {
                        let wd = fonts()[r.font_i].width(&r.text, r.spacing / r.px) * r.px;
                        assert!(wd <= w as f32 * 0.87, "{} too wide in {}: {wd}", r.text, d.id);
                        assert!(r.x - wd / 2.0 >= 0.0 && r.x + wd / 2.0 <= w as f32, "{} off the side in {}", r.text, d.id);
                        assert!(r.y - r.cap / 2.0 > 0.0 && r.y + r.cap / 2.0 < h as f32, "{} off screen in {}", r.text, d.id);
                    }
                }
            }
        }
    }

    #[test]
    fn picks_the_word_that_matters() {
        let k = |s: &str| {
            let w: Vec<String> = s.split(' ').map(String::from).collect();
            bare(&w[key_index(&w)])
        };
        assert_eq!(k("when God opens it"), "god");
        assert_eq!(k("you will never be the same"), "never");
        assert_eq!(k("he is *with* you"), "with");
        assert_eq!(k("this is your season"), "season");
    }

    #[test]
    fn typed_words_and_every_word_is_shown_once() {
        let c = [cue("Onyame adom nti, yɛte ase", 1.0, 5.0)];
        let b = layout(&c, "sermon-impact", 1920, 1080, 1.0, "");
        // the Twi letter is drawn with a font that has it
        assert!(b.iter().flat_map(|b| &b.rows).filter(|r| r.text.contains('Ɛ')).all(|r| r.font == "Anton"));
        let all: Vec<String> = b.iter().flat_map(|b| b.rows.iter().flat_map(|r| r.text.split(' ').map(String::from).collect::<Vec<_>>())).collect();
        assert_eq!(all, ["ONYAME", "ADOM", "NTI", "YƐTE", "ASE"]);
        assert!(b.iter().all(|b| b.start >= 1.0 && b.end <= 5.0));
    }
}
