/**
 * Effects and transitions. Each effect is turned into a few simple steps ("ops"); the same steps
 * draw the preview here and the export in the engine (crates/media-core/src/fx.rs), so both match.
 */
export type Op = { k: string; v: number[] };
export type Fx = { id: string; p: Record<string, number>; off?: boolean };
export type Into = { kind: string; len: number };
type Param = { k: string; name: string; min: number; max: number; step?: number; def: number; unit?: string };
export type Effect = { id: string; name: string; group: string; params: Param[]; ops: (p: Record<string, number>) => Op[]; sound?: boolean; /** Not drawn while editing. */ later?: boolean };

const op = (k: string, ...v: number[]): Op => ({ k, v });
const amount = (def = 100): Param => ({ k: "a", name: "Amount", min: 0, max: 100, def, unit: "%" });
const secs = (def = 1): Param => ({ k: "s", name: "Length", min: 0.1, max: 6, step: 0.1, def, unit: " s" });

export const EFFECTS: Effect[] = [
  { id: "cinema", name: "Cinema", group: "Colour", params: [amount(80)], ops: ({ a }) => [op("sepia", 0.14 * a), op("con", 1 + 0.2 * a), op("sat", 1 - 0.12 * a), op("tint", 0.02, 0.16, 0.24, 0.1 * a)] },
  { id: "vivid", name: "Vivid", group: "Colour", params: [amount(50)], ops: ({ a }) => [op("sat", 1 + 0.9 * a), op("con", 1 + 0.14 * a)] },
  { id: "warm", name: "Warm", group: "Colour", params: [amount(50)], ops: ({ a }) => [op("con", 1 + 0.1 * a), op("sat", 1 + 0.15 * a), op("tint", 1, 0.62, 0.22, 0.2 * a)] },
  { id: "cool", name: "Cool", group: "Colour", params: [amount(50)], ops: ({ a }) => [op("con", 1 + 0.1 * a), op("sat", 1 + 0.1 * a), op("tint", 0.16, 0.42, 1, 0.2 * a)] },
  { id: "faded", name: "Faded film", group: "Colour", params: [amount(60)], ops: ({ a }) => [op("sat", 1 - 0.3 * a), op("con", 1 - 0.16 * a), op("tint", 0.56, 0.5, 0.48, 0.16 * a)] },
  { id: "bw", name: "Black & white", group: "Colour", params: [amount()], ops: ({ a }) => [op("gray", a)] },
  { id: "noir", name: "Dark black & white", group: "Colour", params: [amount(70)], ops: ({ a }) => [op("gray", 1), op("con", 1 + 0.6 * a), op("bri", 1 - 0.1 * a), op("vig", 0.75 * a, 0.35)] },
  { id: "sepia", name: "Old photo", group: "Colour", params: [amount(80)], ops: ({ a }) => [op("sepia", a)] },
  { id: "light", name: "Light, contrast, colour", group: "Colour", params: [{ k: "b", name: "Light", min: -60, max: 60, def: 0 }, { k: "c", name: "Contrast", min: -60, max: 60, def: 0 }, { k: "s", name: "Colour", min: -100, max: 100, def: 0 }], ops: ({ b, c, s }) => [op("bri", 1 + b), op("con", 1 + c), op("sat", 1 + s)] },
  { id: "hue", name: "Change colours", group: "Colour", params: [{ k: "h", name: "Turn", min: -180, max: 180, def: 40, unit: "°" }], ops: ({ h }) => [op("hue", h * 100)] },

  { id: "zoomin", name: "Slow zoom in", group: "Movement", params: [{ k: "a", name: "How far", min: 2, max: 60, def: 12, unit: "%" }], ops: ({ a }) => [op("zoom", 1, 1 + a)] },
  { id: "zoomout", name: "Slow zoom out", group: "Movement", params: [{ k: "a", name: "How far", min: 2, max: 60, def: 12, unit: "%" }], ops: ({ a }) => [op("zoom", 1 + a, 1)] },
  { id: "shake", name: "Camera shake", group: "Movement", params: [amount(35)], ops: ({ a }) => [op("shake", 0.03 * a)] },
  { id: "flip", name: "Mirror", group: "Movement", params: [], ops: () => [op("flip")] },

  { id: "blur", name: "Blur", group: "Blur and texture", params: [amount(30)], ops: ({ a }) => [op("blur", 0.04 * a * a + 0.004 * a)] },
  { id: "vignette", name: "Dark edges", group: "Blur and texture", params: [amount(60), { k: "i", name: "Clear middle", min: 0, max: 80, def: 45, unit: "%" }], ops: ({ a, i }) => [op("vig", a, i)] },
  { id: "sharp", name: "Sharpen", group: "Blur and texture", params: [amount(40)], later: true, ops: ({ a }) => [op("sharp", 2 * a)] },
  { id: "grain", name: "Film grain", group: "Blur and texture", params: [amount(35)], later: true, ops: ({ a }) => [op("grain", a)] },

  { id: "bars", name: "Cinema bars", group: "Frame and fades", params: [{ k: "r", name: "Shape", min: 180, max: 280, step: 1, def: 239, unit: "" }], ops: ({ r }) => [op("bars", r)] },
  { id: "fadein", name: "Fade in from black", group: "Frame and fades", params: [secs()], ops: ({ s }) => [op("fade", s * 100, 0)] },
  { id: "fadeout", name: "Fade out to black", group: "Frame and fades", params: [secs()], ops: ({ s }) => [op("fade", 0, s * 100)] },

  { id: "soundin", name: "Sound fades in", group: "Sound", sound: true, params: [secs()], ops: ({ s }) => [op("afade", s * 100, 0)] },
  { id: "soundout", name: "Sound fades out", group: "Sound", sound: true, params: [secs()], ops: ({ s }) => [op("afade", 0, s * 100)] },
  { id: "phone", name: "Telephone voice", group: "Sound", sound: true, later: true, params: [], ops: () => [op("phone")] },
  { id: "echo", name: "Big hall echo", group: "Sound", sound: true, later: true, params: [amount(50)], ops: ({ a }) => [op("echo", a)] },
];
export const TRANSITIONS = [
  { id: "dissolve", name: "Cross dissolve" }, { id: "black", name: "Dip to black" }, { id: "white", name: "Dip to white" },
  { id: "slideleft", name: "Push left" }, { id: "slideright", name: "Push right" }, { id: "slideup", name: "Push up" },
  { id: "wipeleft", name: "Wipe left" }, { id: "wiperight", name: "Wipe right" }, { id: "circle", name: "Circle" }, { id: "zoom", name: "Zoom through" },
];
export const effect = (id: string) => EFFECTS.find((e) => e.id === id);
export const transitionName = (id: string) => TRANSITIONS.find((t) => t.id === id)?.name ?? id;
export const newFx = (id: string): Fx => ({ id, p: Object.fromEntries((effect(id)?.params ?? []).map((x) => [x.k, x.def])) });

/** Always there on a shot: where the picture sits, and how loud it is. Kept only when changed. */
export const MOTION: Param[] = [
  { k: "scale", name: "Size", min: 20, max: 400, def: 100, unit: "%" },
  { k: "x", name: "Left / right", min: -100, max: 100, step: 0.5, def: 0, unit: "%" },
  { k: "y", name: "Up / down", min: -100, max: 100, step: 0.5, def: 0, unit: "%" },
  { k: "rot", name: "Turn", min: -180, max: 180, step: 0.5, def: 0, unit: "°" },
];
export const VOLUME: Param = { k: "vol", name: "Volume", min: 0, max: 200, def: 100, unit: "%" };
export const value = (fx: Fx[] | undefined, id: string, k: string, def: number) => fx?.find((f) => f.id === id)?.p[k] ?? def;

/** Everything on a shot as steps for the engine and the preview. */
export function toOps(fx: Fx[] | undefined): Op[] {
  if (!fx?.length) return [];
  const all = fx.filter((f) => !f.off).flatMap((f) => effect(f.id)?.ops(Object.fromEntries((effect(f.id)!.params ?? []).map((x) => [x.k, (f.p[x.k] ?? x.def) / 100]))) ?? []);
  const out: Op[] = [];
  const add = (k: string, n: number) => {
    const l = all.filter((o) => o.k === k);
    return Array.from({ length: n }, (_, i) => l.reduce((a, o) => a + (o.v[i] ?? 0), 0));
  };
  const m = fx.find((f) => f.id === "motion" && !f.off)?.p ?? {};
  const shake = add("shake", 1)[0];
  const zoom = all.filter((o) => o.k === "zoom").reduce((a, o) => [a[0] * o.v[0], a[1] * o.v[1]], [1, 1]);
  // a shaking picture is made a little larger, so its edges don't show
  const s = ((m.scale ?? 100) / 100) * (1 + shake * 3);
  if (s !== 1 || zoom[0] !== 1 || zoom[1] !== 1 || m.x || m.y || m.rot || shake) out.push(op("move", s * zoom[0], s * zoom[1], (m.x ?? 0) / 100, (m.y ?? 0) / 100, m.rot ?? 0, shake));
  if (m.fit) out.push(op("fit"));
  if (all.filter((o) => o.k === "flip").length % 2) out.push(op("flip"));
  out.push(...all.filter((o) => ["gray", "sepia", "sat", "con", "bri", "hue", "tint"].includes(o.k)));
  for (const k of ["sharp", "grain", "blur", "bars"]) {
    const l = all.filter((o) => o.k === k);
    if (l.length) out.push(op(k, Math.max(...l.map((o) => o.v[0]))));
  }
  const vig = all.filter((o) => o.k === "vig");
  if (vig.length) out.push(vig.reduce((a, o) => (o.v[0] > a.v[0] ? o : a)));
  for (const k of ["fade", "afade"]) {
    const [i, u] = add(k, 2);
    if (i || u) out.push(op(k, i, u));
  }
  for (const o of all.filter((o) => o.k === "phone" || o.k === "echo")) if (!out.some((x) => x.k === o.k)) out.push(o);
  const vol = fx.find((f) => f.id === "volume" && !f.off)?.p.vol;
  if (vol !== undefined && vol !== 100) out.push(op("vol", vol / 100));
  return out;
}

/** How a layer looks at a moment: `t` seconds into a shot of `len`, in a frame `h` pixels high. */
export function look(ops: Op[], t: number, len: number, h: number) {
  const get = (k: string) => ops.find((o) => o.k === k)?.v;
  const p = Math.min(1, Math.max(0, t / len));
  let transform = "";
  const m = get("move");
  if (m) {
    const a = m[5];
    const [sx, sy, sr] = a ? [(a * (Math.sin(5.1 * t) + 0.6 * Math.sin(11.3 * t + 1))) / 1.6, (a * (Math.sin(6.7 * t + 2) + 0.6 * Math.sin(9.1 * t))) / 1.6, a * 20 * Math.sin(4.3 * t + 0.5)] : [0, 0, 0];
    transform = `translate(${((m[2] + sx) * 100).toFixed(3)}%, ${((m[3] + sy) * 100).toFixed(3)}%) rotate(${(m[4] + sr).toFixed(3)}deg) scale(${(m[0] + (m[1] - m[0]) * p).toFixed(5)})`;
  }
  if (get("flip")) transform += " scaleX(-1)";
  const css: Record<string, string> = { gray: "grayscale", sepia: "sepia", sat: "saturate", con: "contrast", bri: "brightness" };
  const filter = ops.map((o) => (css[o.k] ? `${css[o.k]}(${o.v[0].toFixed(4)})` : o.k === "hue" ? `hue-rotate(${o.v[0]}deg)` : "")).filter(Boolean);
  const blur = get("blur");
  if (blur) filter.push(`blur(${(blur[0] * h).toFixed(2)}px)`);
  const layers: string[] = [];
  const black = (a: number) => a > 0.001 && layers.unshift(`linear-gradient(rgba(0,0,0,${a.toFixed(3)}),rgba(0,0,0,${a.toFixed(3)}))`);
  for (const o of ops) if (o.k === "tint") { const c = `rgba(${o.v.slice(0, 3).map((x) => Math.round(x * 255)).join()},${o.v[3].toFixed(4)})`; layers.unshift(`linear-gradient(${c},${c})`); }
  const vig = get("vig");
  if (vig) layers.unshift(`radial-gradient(farthest-corner, rgba(0,0,0,0) ${(vig[1] * 100).toFixed(1)}%, rgba(0,0,0,${vig[0].toFixed(3)}) 100%)`);
  const fade = get("fade");
  if (fade) black(1 - (fade[0] ? Math.min(1, t / fade[0]) : 1) * (fade[1] ? Math.min(1, Math.max(0, (len - t) / fade[1])) : 1));
  return { transform: transform || "none", filter: filter.join(" ") || "none", over: layers.join(",") || "none", bars: get("bars")?.[0] ?? 0, fit: !!get("fit") };
}
/** Loudness at a moment, from the volume and the fades. */
export function loudness(ops: Op[], t: number, len: number) {
  const get = (k: string) => ops.find((o) => o.k === k)?.v;
  const f = get("afade");
  return (get("vol")?.[0] ?? 1) * (f?.[0] ? Math.min(1, t / f[0]) : 1) * (f?.[1] ? Math.min(1, Math.max(0, (len - t) / f[1])) : 1);
}
/** A transition at `q` (0..1): styles for the picture coming in, the one leaving, and a flash. */
export function crossing(kind: string, q: number, w: number, h: number) {
  const pc = (x: number) => `${(x * 100).toFixed(2)}%`;
  const n = { o: 1, t: "", c: "none" };
  const smooth = (a: number, b: number, x: number) => { const k = Math.min(1, Math.max(0, (x - a) / (b - a))); return k * k * (3 - 2 * k); };
  switch (kind) {
    case "black":
    case "white":
      return { now: { ...n, o: q < 0.5 ? 0 : 1 }, was: n, flash: { c: kind === "black" ? "#000" : "#fff", o: 1 - Math.abs(2 * q - 1) } };
    case "slideleft": return { now: { ...n, t: `translateX(${pc(1 - q)})` }, was: { ...n, t: `translateX(${pc(-q)})` } };
    case "slideright": return { now: { ...n, t: `translateX(${pc(q - 1)})` }, was: { ...n, t: `translateX(${pc(q)})` } };
    case "slideup": return { now: { ...n, t: `translateY(${pc(1 - q)})` }, was: { ...n, t: `translateY(${pc(-q)})` } };
    case "wipeleft": return { now: { ...n, c: `inset(0 0 0 ${pc(1 - q)})` }, was: n };
    case "wiperight": return { now: { ...n, c: `inset(0 ${pc(1 - q)} 0 0)` }, was: n };
    case "circle": return { now: { ...n, c: `circle(${Math.max(0, (3 * q - 1) * Math.hypot(w / 2, h / 2)).toFixed(1)}px at 50% 50%)` }, was: n };
    case "zoom": return { now: { ...n, o: 1 - smooth(0, 0.5, 1 - q) }, was: { ...n, t: `scale(${(1 / Math.max(0.02, smooth(0.5, 1, 1 - q))).toFixed(3)})` } };
    default: return { now: { ...n, o: q }, was: n };
  }
}
