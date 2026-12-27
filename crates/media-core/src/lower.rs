//! Lower thirds: a person's name and title, built in so they need no After Effects or Premiere.
//!
//! [`layout`] works out every box and line of text with the real font measurements. The app's
//! preview draws those shapes and [`to_ass_events`] burns the same ones in.

use crate::kinetic::{ass_time, bgr, fonts};
use serde::{Deserialize, Serialize};
use std::fmt::Write as _;

#[derive(Debug, Clone, Deserialize)]
pub struct Lower {
    pub name: String,
    #[serde(default)]
    pub role: String,
    /// "bar", "box", "panel", "line" or "ribbon".
    pub design: String,
    /// "left", "center" or "right".
    #[serde(default)]
    pub side: String,
    /// Accent colour, "#RRGGBB".
    pub color: String,
    /// When it comes in, and how long it stays (seconds).
    pub start: f64,
    pub len: f64,
    #[serde(default = "one")]
    pub scale: f32,
}
fn one() -> f32 {
    1.0
}

/// A box or a line of text, in video pixels, with its entrance.
#[derive(Debug, Clone, Serialize)]
pub struct Part {
    /// None = a filled box.
    pub text: Option<String>,
    pub font: &'static str,
    pub px: f32,
    pub spacing: f32,
    /// Top left corner and size of the box; for text, the box its capitals fill.
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub color: String,
    /// 0..1
    pub alpha: f32,
    /// Seconds after the lower third starts, and how long the entrance takes.
    pub delay: f64,
    pub take: f64,
    /// "right" (opens left to right), "left", "middle" (opens from its centre), "down", "up"
    /// (rises into place from behind its lower edge), "drop" (comes down from behind its top edge).
    pub enter: &'static str,
}

fn dark(hex: &str) -> bool {
    let v = u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or(0xFFFFFF);
    let c = |s: u32| ((v >> s) & 255) as f32;
    0.299 * c(16) + 0.587 * c(8) + 0.114 * c(0) < 150.0
}
fn on(hex: &str) -> &'static str {
    if dark(hex) { "#FFFFFF" } else { "#141414" }
}

const SANS: usize = 3;

pub fn layout(l: &Lower, width: u32, height: u32) -> Vec<Part> {
    let (w, h) = (width.max(16) as f32, height.max(16) as f32);
    let tall = h > w;
    let unit = w.min(h) * if l.scale > 0.0 { l.scale.clamp(0.4, 2.0) } else { 1.0 };
    let f = &fonts()[SANS];
    let accent = if l.color.len() == 7 { l.color.clone() } else { "#D8402F".into() };
    let (name, role) = (l.name.trim().to_string(), l.role.trim().to_uppercase());
    let margin = w * if tall { 0.07 } else { 0.065 };
    let max = w - margin * 2.0;
    let text = |s: &str, cap: f32, sp: f32| -> (f32, f32, f32) {
        let px = (cap / f.cap).min(max * 0.86 / f.width(s, sp).max(0.01));
        (px, f.width(s, sp) * px - sp * px, px * f.cap)
    };
    let (npx, nw, nh) = text(&name, unit * if tall { 0.044 } else { 0.040 }, 0.0);
    let (rpx, rw, rh) = text(&role, unit * if tall { 0.024 } else { 0.0205 }, 0.09);
    let has = !role.is_empty();
    let t = |s: &str, px: f32, sp: f32, x: f32, y: f32, wd: f32, ht: f32, color: &str, delay: f64, enter: &'static str| Part { text: Some(s.into()), font: f.name, px, spacing: sp * px, x, y, w: wd, h: ht, color: color.into(), alpha: 1.0, delay, take: 0.45, enter };
    let b = |x: f32, y: f32, wd: f32, ht: f32, color: &str, alpha: f32, delay: f64, enter: &'static str| Part { text: None, font: "", px: 0.0, spacing: 0.0, x, y, w: wd, h: ht, color: color.into(), alpha, delay, take: 0.45, enter };
    let gap = nh * 0.62;
    // laid out from (0, 0), then moved into place
    let mut v: Vec<Part> = match l.design.as_str() {
        "box" => {
            let (px, py) = (nh * 0.95, nh * 0.72);
            let (bw, bh) = (nw + px * 2.0, nh + py * 2.0);
            let mut v = vec![b(0.0, 0.0, bw, bh, "#FFFFFF", 1.0, 0.0, "right"), t(&name, npx, 0.0, px, py, nw, nh, "#141414", 0.18, "up")];
            if has {
                let (rx, ry) = (rh * 0.95, rh * 0.80);
                v.push(b(0.0, bh, rw + rx * 2.0, rh + ry * 2.0, &accent, 1.0, 0.22, "right"));
                v.push(t(&role, rpx, 0.09, rx, bh + ry, rw, rh, on(&accent), 0.40, "drop"));
            }
            v
        }
        "panel" => {
            let (px, py) = (nh * 1.1, nh * 0.95);
            let (bw, bh) = (nw.max(if has { rw } else { 0.0 }) + px * 2.0, nh + py * 2.0 + if has { gap + rh } else { 0.0 });
            let mut v = vec![b(0.0, 0.0, bw, bh, "#0C0D10", 0.72, 0.0, "up"), b(0.0, bh, bw, (unit * 0.005).max(2.0), &accent, 1.0, 0.15, "right"), t(&name, npx, 0.0, px, py, nw, nh, "#FFFFFF", 0.22, "up")];
            if has {
                v.push(t(&role, rpx, 0.09, px, py + nh + gap, rw, rh, &accent, 0.34, "up"));
            }
            v
        }
        "line" => {
            let lw = nw.max(if has { rw } else { 0.0 }) + nh * 1.2;
            let lh = (unit * 0.004).max(2.0);
            let g = nh * 0.60;
            let mut v = vec![t(&name, npx, 0.0, (lw - nw) / 2.0, 0.0, nw, nh, "#FFFFFF", 0.22, "up"), b(0.0, nh + g, lw, lh, &accent, 1.0, 0.0, "middle")];
            if has {
                v.push(t(&role, rpx, 0.09, (lw - rw) / 2.0, nh + g * 2.0 + lh, rw, rh, "#FFFFFF", 0.30, "drop"));
            }
            v
        }
        "ribbon" => {
            let (px, py) = (nh * 0.95, nh * 0.68);
            let (bw, bh) = (nw + px * 2.0, nh + py * 2.0);
            let mut v = Vec::new();
            let mut y = 0.0;
            if has {
                let (rx, ry) = (rh * 0.95, rh * 0.80);
                let rb = rh + ry * 2.0;
                v.push(b(0.0, 0.0, rw + rx * 2.0, rb, "#0C0D10", 0.92, 0.20, "up"));
                v.push(t(&role, rpx, 0.09, rx, ry, rw, rh, "#FFFFFF", 0.36, "up"));
                y = rb;
            }
            v.push(b(0.0, y, bw, bh, &accent, 1.0, 0.0, "right"));
            v.push(t(&name, npx, 0.0, px, y + py, nw, nh, on(&accent), 0.16, "up"));
            v
        }
        _ => {
            let bw = (unit * 0.0075).max(3.0);
            let x = bw + nh * 0.75;
            let bh = nh + if has { gap + rh } else { 0.0 } + nh * 0.3;
            let y = nh * 0.15;
            let mut v = vec![b(0.0, 0.0, bw, bh, &accent, 1.0, 0.0, "down"), t(&name, npx, 0.0, x, y, nw, nh, "#FFFFFF", 0.20, "right")];
            if has {
                v.push(t(&role, rpx, 0.09, x, y + nh + gap, rw, rh, "#FFFFFF", 0.32, "right"));
            }
            v
        }
    };
    if name.is_empty() {
        return vec![];
    }
    let bw = v.iter().map(|p| p.x + p.w).fold(0.0, f32::max);
    let bh = v.iter().map(|p| p.y + p.h).fold(0.0, f32::max);
    let x0 = match l.side.as_str() {
        "center" => (w - bw) / 2.0,
        "right" => w - margin - bw,
        _ => margin,
    };
    // clear of a TV's edge on wide; clear of the app's own buttons and text on tall
    let y0 = h * if tall { 0.74 } else { 0.90 } - bh;
    for p in &mut v {
        // mirror on the right, so the block hangs from that side
        if l.side == "right" && l.design != "line" {
            p.x = bw - p.x - p.w;
            p.enter = match p.enter {
                "right" => "left",
                e => e,
            };
        }
        p.x += x0;
        p.y += y0;
    }
    v
}

/// ASS events for these lower thirds (PlayRes = the video size). `shift` seconds are taken off
/// their times, for burning into a piece that starts later than 0.
pub fn to_ass_events(lowers: &[Lower], width: u32, height: u32, shift: f64) -> String {
    let mut s = String::new();
    for l in lowers {
        let (st, en) = (l.start - shift, l.start - shift + l.len.max(1.0));
        if en <= 0.0 {
            continue;
        }
        for (k, p) in layout(l, width, height).iter().enumerate() {
            let a = st + p.delay;
            let take = (p.take * 1000.0) as i64;
            // room around the part: descenders, and the soft shadow
            let pad = if p.text.is_some() { p.h * 0.45 } else { 0.0 };
            let (x1, y1, x2, y2) = (p.x - pad, p.y - pad, p.x + p.w + pad, p.y + p.h + pad);
            let full = format!("{x1:.0},{y1:.0},{x2:.0},{y2:.0}");
            let from = match p.enter {
                "left" => format!("{x2:.0},{y1:.0},{x2:.0},{y2:.0}"),
                "middle" => format!("{0:.0},{y1:.0},{0:.0},{y2:.0}", (x1 + x2) / 2.0),
                "down" => format!("{x1:.0},{y1:.0},{x2:.0},{y1:.0}"),
                "up" => format!("{x1:.0},{y2:.0},{x2:.0},{y2:.0}"),
                _ => format!("{x1:.0},{y1:.0},{x1:.0},{y2:.0}"),
            };
            let col = format!("\\1c{}\\1a&H{:02X}&", bgr(&p.color), ((1.0 - p.alpha.clamp(0.0, 1.0)) * 255.0) as u8);
            // events can't start before 0: a piece that begins halfway through skips the entrance
            let late = a < 0.0;
            let (body, wipe) = match &p.text {
                None => (format!("{{\\an7\\pos({:.1},{:.1})\\bord0\\shad0{col}", p.x, p.y), true),
                Some(_) => {
                    let f = &fonts()[SANS];
                    let y = p.y + p.h - f.asc * p.px;
                    let place = match p.enter {
                        "up" if !late => format!("\\move({0:.1},{1:.1},{0:.1},{y:.1},0,{take})", p.x, y + p.h + pad * 2.0),
                        "drop" if !late => format!("\\move({0:.1},{1:.1},{0:.1},{y:.1},0,{take})", p.x, y - p.h - pad * 2.0),
                        _ => format!("\\pos({:.1},{y:.1})", p.x),
                    };
                    (format!("{{\\an7{place}\\fn{}\\fs{:.1}\\fsp{:.1}\\bord0\\shad0{col}", p.font, p.px / f.em, p.spacing), !matches!(p.enter, "up" | "drop"))
                }
            };
            let clip = if wipe && !late { format!("\\clip({from})\\t(0,{take},0.35,\\clip({full}))") } else if p.text.is_some() { format!("\\clip({full})") } else { String::new() };
            let what = match &p.text {
                None => format!("\\p1}}m 0 0 l {0:.0} 0 {0:.0} {1:.0} 0 {1:.0}", p.w, p.h),
                Some(t) => format!("}}{}", t.replace(['{', '}', '\\'], "")),
            };
            let _ = writeln!(s, "Dialogue: {},{},{},K,,0,0,0,,{body}{clip}\\fad(0,300){what}", 10 + k, ass_time(a.max(0.0)), ass_time(en));
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_design_stays_inside_the_frame() {
        for d in ["bar", "box", "panel", "line", "ribbon"] {
            for side in ["left", "center", "right"] {
                for (w, h) in [(1920, 1080), (1080, 1920)] {
                    for name in ["Yaw", "Apostle Professor Emmanuel Nana Kwame Ɔsɛe-Boateng"] {
                        let l = Lower { name: name.into(), role: "General Overseer, Restoration House".into(), design: d.into(), side: side.into(), color: "#D8402F".into(), start: 0.0, len: 5.0, scale: 1.4 };
                        let v = layout(&l, w, h);
                        assert!(v.len() >= 3);
                        for p in v {
                            assert!(p.x >= 0.0 && p.x + p.w <= w as f32 && p.y >= 0.0 && p.y + p.h <= h as f32, "{d} {side} {w}: {p:?}");
                        }
                    }
                }
            }
        }
    }
}
