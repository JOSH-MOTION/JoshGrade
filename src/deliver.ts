/** What an export is saved as. The engine reads the same names (crates/media-core/src/deliver.rs). */
export type Deliver = {
  format: "h264" | "hevc" | "prores" | "prores_hq" | "mp3" | "wav" | "m4a" | "flac";
  audio: boolean; short: number; fps: [number, number]; quality: "high" | "medium" | "small"; mbps: number;
  chip: boolean; rate: number; channels: number; kbps: number; bits: number; level: number | null;
};
export type Shape = "wide" | "tall" | "both";
export type Choice = Deliver & { shape: Shape; what: "both" | "picture" | "sound"; sound: "mp3" | "wav" | "m4a" | "flac" };

export const FORMATS = [
  { id: "h264", name: "MP4, H.264 (plays everywhere)" },
  { id: "hevc", name: "MP4, H.265 (smaller file, newer devices)" },
  { id: "prores", name: "MOV, ProRes 422 (to edit again)" },
  { id: "prores_hq", name: "MOV, ProRes 422 HQ (biggest)" },
] as const;
export const SOUNDS = [
  { id: "mp3", name: "MP3 (plays everywhere)" },
  { id: "m4a", name: "M4A, AAC (small, good on phones)" },
  { id: "wav", name: "WAV (full quality)" },
  { id: "flac", name: "FLAC (full quality, smaller)" },
] as const;
export const SIZES = [[2160, "4K"], [1440, "2K"], [1080, "Full HD"], [720, "HD"], [480, "Small"]] as const;
export const SPEEDS: [string, [number, number]][] = [["23.976", [24000, 1001]], ["24", [24, 1]], ["25", [25, 1]], ["29.97", [30000, 1001]], ["30", [30, 1]], ["50", [50, 1]], ["59.94", [60000, 1001]], ["60", [60, 1]]];
export const LEVELS: [number | null, string][] = [[-14, "For online, −14 LUFS"], [-16, "For podcasts, −16 LUFS"], [-23, "For TV and radio, −23 LUFS"], [null, "Leave as it was recorded"]];

export const PLAIN: Choice = { format: "h264", audio: true, short: 0, fps: [0, 0], quality: "high", mbps: 0, chip: true, rate: 48000, channels: 2, kbps: 256, bits: 24, level: -14, shape: "wide", what: "both", sound: "mp3" };
export type Preset = { name: string; set: Partial<Choice> };
export const PRESETS: Preset[] = [
  { name: "Same as my video, high quality", set: {} },
  { name: "YouTube 4K", set: { short: 2160 } },
  { name: "YouTube Full HD", set: { short: 1080 } },
  { name: "Reels, TikTok, Shorts (tall)", set: { short: 1080, shape: "tall" } },
  { name: "WhatsApp (small file)", set: { short: 720, quality: "small", kbps: 128 } },
  { name: "To edit again (ProRes)", set: { format: "prores", level: null } },
  { name: "Sound only, MP3", set: { what: "sound", sound: "mp3", kbps: 256 } },
  { name: "Sound only, WAV", set: { what: "sound", sound: "wav" } },
];

/** What the engine is told. */
export const toDeliver = (c: Choice): Deliver => {
  const { shape: _s, what, sound, ...d } = c;
  return { ...d, format: what === "sound" ? sound : c.format, audio: what !== "picture", mbps: d.mbps || 0 };
};
export const extOf = (c: Choice) => (c.what === "sound" ? c.sound : c.format.startsWith("prores") ? "mov" : "mp4");

/** Megabits a second of the picture: the same numbers as `kbps` in crates/media-core/src/edit.rs. */
export function mbpsOf(c: Choice, w: number, h: number, fps: number) {
  const px = w * h * Math.max(24, fps);
  if (c.format === "prores" || c.format === "prores_hq") return (px / (1920 * 1080 * 30)) * (c.format === "prores" ? 147 : 220);
  if (c.mbps > 0) return c.mbps;
  const [bits, least] = { high: [0.2, 4], medium: [0.1, 2], small: [0.045, 0.9] }[c.quality];
  return Math.min(80, Math.max(least, (px * bits) / 1e6)) * (c.format === "hevc" ? 0.6 : 1) * (!c.chip && c.quality === "high" ? 2 : 1);
}
const soundMbps = (c: Choice) => {
  if (c.what === "picture") return 0;
  const f = extOf(c);
  const plain = (c.rate * c.channels * c.bits) / 1e6;
  return f === "wav" || f === "mov" ? plain : f === "flac" ? plain * 0.6 : (f === "mp3" ? Math.min(320, c.kbps) : c.kbps) / 1000;
};
/** About how many megabytes the file takes. */
export const megabytes = (c: Choice, w: number, h: number, fps: number, secs: number) => (((c.what === "sound" ? 0 : mbpsOf(c, w, h, fps)) + soundMbps(c)) * secs) / 8;

export const db = (v: number) => (v <= 0.001 ? "silent" : `${v >= 1 ? "+" : "−"}${Math.abs(20 * Math.log10(v)).toFixed(1)} dB`);
