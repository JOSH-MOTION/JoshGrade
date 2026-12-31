import { Word } from "./captionEdit";

/** Finished captions, remembered on this computer for each video (the newest dozen). */
type Kept = { language: string; duration: number; words: Word[] };
export const KEY = "joshgrade-captions:";
const id = (path: string, d: number) => `${KEY}${path}|${d.toFixed(2)}`;

export function loadCaptions(path: string, duration: number): Kept | null {
  try {
    const v = localStorage.getItem(id(path, duration));
    return v ? (JSON.parse(v) as { at: number; t: Kept }).t : null;
  } catch {
    return null;
  }
}

/** Save under `key`, dropping the oldest remembered captions if there is no room. */
export function put(key: string, value: string) {
  for (let i = 0; i < 14; i++) {
    try {
      localStorage.setItem(key, value);
      return;
    } catch {
      if (!dropOldest(key)) return;
    }
  }
}
function dropOldest(but: string) {
  let old: [string, number] | null = null;
  for (let i = 0; i < localStorage.length; i++) {
    const k = localStorage.key(i)!;
    if (!k.startsWith(KEY) || k === but) continue;
    const at = +(localStorage.getItem(k)?.match(/^{"at":(\d+)/)?.[1] ?? 0);
    if (!old || at < old[1]) old = [k, at];
  }
  if (old) localStorage.removeItem(old[0]);
  return !!old;
}

export function saveCaptions(path: string, duration: number, t: Kept) {
  const key = id(path, duration);
  // times to the millisecond keep an hour of speech well under a megabyte
  const ms = (v: number) => Math.round(v * 1000) / 1000;
  const words = t.words.map((w) => ({ ...w, start: ms(w.start), end: ms(w.end), prob: Math.round(w.prob * 100) / 100, hold: w.hold == null ? undefined : ms(w.hold), brk: w.brk || undefined }));
  put(key, JSON.stringify({ at: Date.now(), t: { ...t, words } }));
  try {
    const n = Array.from({ length: localStorage.length }, (_, i) => localStorage.key(i)!).filter((k) => k.startsWith(KEY)).length;
    if (n > 12) dropOldest(key);
  } catch { /* nothing to tidy */ }
}
