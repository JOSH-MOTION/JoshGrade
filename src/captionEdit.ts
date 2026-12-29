/**
 * Changing captions by hand. A caption's words always carry the change (text, time, where a
 * caption starts and how long it stays), so choosing another design, size or line length
 * rebuilds the captions from the corrected words and nothing is lost.
 */
export type Word = { text: string; start: number; end: number; prob: number; brk?: number; hold?: number | null };
export type Cue = { start: number; end: number; text: string; words: Word[] };

const MIN = 0.2; // shortest caption, seconds
const tokens = (s: string) => s.split(/\s+/).filter(Boolean);
const norm = (s: string) => s.toLowerCase().replace(/[^\p{L}\p{N}]/gu, "");

export const wordsOf = (cues: Cue[]): Word[] => cues.flatMap((c) => c.words);

/** New text for a caption. Words that stayed keep their time; new ones share the time of what they replace. */
export function setText(c: Cue, text: string): Cue {
  const next = tokens(text);
  const old = c.words;
  if (!next.length) return { ...c, text, words: [] };
  // longest run of words in common
  const L = Array.from({ length: old.length + 1 }, () => new Array<number>(next.length + 1).fill(0));
  for (let i = old.length - 1; i >= 0; i--)
    for (let j = next.length - 1; j >= 0; j--) L[i][j] = norm(old[i].text) === norm(next[j]) ? L[i + 1][j + 1] + 1 : Math.max(L[i + 1][j], L[i][j + 1]);
  const words: Word[] = [];
  let [i, j, i0, j0] = [0, 0, 0, 0];
  const fill = () => {
    // next[j0..j) replaces old[i0..i)
    const n = next.slice(j0, j);
    if (n.length) {
      const from = i0 < i ? old[i0].start : words.length ? words[words.length - 1].end : c.start;
      let to = i0 < i ? old[i - 1].end : i < old.length ? old[i].start : c.end;
      if (to - from < 0.08 * n.length) {
        // no room between two words: take it from the word before
        const p = words[words.length - 1];
        if (p) {
          const mid = p.start + (Math.max(to, p.end) - p.start) / (n.length + 1);
          words[words.length - 1] = { ...p, end: mid };
          spread(n, mid, Math.max(to, p.end), words);
          return;
        }
        to = from + 0.08 * n.length;
      }
      spread(n, from, to, words);
    }
  };
  while (i < old.length && j < next.length) {
    if (norm(old[i].text) === norm(next[j])) {
      fill();
      words.push({ ...old[i], text: next[j] });
      i0 = ++i;
      j0 = ++j;
    } else if (L[i + 1][j] >= L[i][j + 1]) i++;
    else j++;
  }
  i = old.length;
  j = next.length;
  fill();
  // marks belong to the caption, not to a word that may have been replaced
  const strip = words.map((w) => ({ ...w, brk: w.brk === 1 ? 0 : w.brk, hold: null as number | null }));
  strip[0].brk = old[0]?.brk ?? 0;
  strip[strip.length - 1].hold = old[old.length - 1]?.hold ?? null;
  return { ...c, text, words: strip };
}
function spread(n: string[], from: number, to: number, out: Word[]) {
  const total = n.reduce((a, w) => a + w.length + 2, 0);
  let t = from;
  for (const w of n) {
    const d = ((to - from) * (w.length + 2)) / total;
    out.push({ text: w, start: t, end: t + d, prob: 1 });
    t += d;
  }
}

/** Put a caption in a new stretch of time; its words are squeezed or stretched with it. */
function fit(c: Cue, start: number, end: number): Cue {
  const k = (end - start) / Math.max(0.01, c.end - c.start);
  const f = (t: number) => start + (t - c.start) * k;
  return { ...c, start, end, words: c.words.map((w) => ({ ...w, start: f(w.start), end: f(w.end), hold: w.hold == null ? w.hold : f(w.hold) })) };
}
/** Remember this caption's start and end, whatever design is chosen next. */
function pin(c: Cue): Cue {
  if (!c.words.length) return c;
  const words = c.words.map((w, i) => (i === 0 ? { ...w, brk: 1, start: Math.min(w.start, Math.max(c.start, w.start)) } : { ...w, brk: w.brk === 1 ? 0 : w.brk }));
  words[words.length - 1] = { ...words[words.length - 1], hold: c.end };
  words[0] = { ...words[0], start: c.start };
  return { ...c, words };
}
/** Only its start. */
const pinStart = (c: Cue | undefined): Cue | undefined => (c && c.words.length ? { ...c, words: c.words.map((w, i) => (i ? w : { ...w, brk: 1, start: c.start })) } : c);

/** Neighbours give way to caption `i`, but never disappear. */
function settle(cues: Cue[], i: number, c: Cue): Cue[] {
  const out = [...cues];
  const [p, n] = [cues[i - 1], cues[i + 1]];
  out[i] = pin(c);
  if (p) out[i - 1] = pin(p.end > c.start ? fit(p, p.start, c.start) : p);
  if (n) out[i + 1] = c.end > n.start ? pinStart(fit(n, c.end, n.end))! : pinStart(n)!;
  return out;
}

export type Grab = "move" | "start" | "end";

/** Drag a caption, or one of its edges, by `d` seconds. `later`: everything after it moves too. */
export function drag(cues: Cue[], i: number, how: Grab, d: number, later: boolean, length = Infinity): Cue[] {
  const c = cues[i];
  if (!c) return cues;
  const [p, n] = [cues[i - 1], cues[i + 1]];
  const lo = p ? p.start + MIN : 0;
  if (how === "move" && later) {
    d = Math.max(d, lo - c.start);
    const moved = cues.map((x, j) => (j < i ? x : fit(x, x.start + d, x.end + d)));
    moved[i] = pin(moved[i]);
    if (n) moved[i + 1] = pinStart(moved[i + 1])!;
    if (p) moved[i - 1] = pin(p.end > moved[i].start ? fit(p, p.start, moved[i].start) : p);
    return moved;
  }
  const hi = n ? n.end - MIN : length;
  if (how === "move") {
    d = Math.min(Math.max(d, lo - c.start), Math.max(hi - c.end, lo - c.start));
    return settle(cues, i, fit(c, c.start + d, c.end + d));
  }
  if (how === "start") return settle(cues, i, fit(c, Math.min(Math.max(c.start + d, lo), c.end - MIN), c.end));
  return settle(cues, i, fit(c, c.start, Math.max(Math.min(c.end + d, hi), c.start + MIN)));
}

/** All captions earlier or later. */
export function shiftAll(cues: Cue[], d: number): Cue[] {
  if (cues.length) d = Math.max(d, -cues[0].start);
  return cues.map((c) => fit(c, c.start + d, c.end + d));
}
/** All captions faster (k < 1) or slower, from the first one on. */
export function stretchAll(cues: Cue[], k: number): Cue[] {
  const a = cues[0]?.start ?? 0;
  return cues.map((c) => fit(c, a + (c.start - a) * k, a + (c.end - a) * k));
}

const join = (w: Word[], like: string) => {
  const s = w.map((x) => x.text).join(" ");
  const max = Math.max(24, ...like.split("\n").map((l) => l.length));
  if (s.length <= max) return s;
  // two even lines
  let best = 1;
  const len = (a: number, b: number) => w.slice(a, b).reduce((n, x) => n + x.text.length + 1, 0);
  for (let k = 1; k < w.length; k++) if (Math.abs(len(0, k) - len(k, w.length)) < Math.abs(len(0, best) - len(best, w.length))) best = k;
  return `${w.slice(0, best).map((x) => x.text).join(" ")}\n${w.slice(best).map((x) => x.text).join(" ")}`;
};

/** Cut a caption in two at time `t` (or in the middle when `t` isn't inside it). */
export function split(cues: Cue[], i: number, t: number): Cue[] {
  const c = cues[i];
  if (!c || c.words.length < 2) return cues;
  let k = t > c.start + 0.1 && t < c.end - 0.1 ? c.words.findIndex((w) => (w.start + w.end) / 2 > t) : Math.ceil(c.words.length / 2);
  k = Math.min(Math.max(k < 0 ? c.words.length - 1 : k, 1), c.words.length - 1);
  const [a, b] = [c.words.slice(0, k), c.words.slice(k)];
  const mid = b[0].start;
  const A = pin({ start: c.start, end: mid, text: join(a, c.text), words: a });
  const B = pin({ start: mid, end: c.end, text: join(b, c.text), words: b });
  const out = [...cues.slice(0, i), A, B, ...cues.slice(i + 1)];
  if (out[i + 2]) out[i + 2] = pinStart(out[i + 2])!;
  return out;
}

export function joinNext(cues: Cue[], i: number): Cue[] {
  const [a, b] = [cues[i], cues[i + 1]];
  if (!a || !b) return cues;
  const words = [...a.words, ...b.words].map((w, k) => (k ? { ...w, brk: -1, hold: k === a.words.length + b.words.length - 1 ? w.hold : null } : { ...w, hold: null }));
  const c = pin({ start: a.start, end: b.end, text: join(words, a.text), words });
  const out = [...cues.slice(0, i), c, ...cues.slice(i + 2)];
  if (out[i + 1]) out[i + 1] = pinStart(out[i + 1])!;
  return out;
}

export const remove = (cues: Cue[], i: number): Cue[] => cues.filter((_, j) => j !== i).map((c, j) => (j === i - 1 ? pin(c) : j === i ? pinStart(c)! : c));

/** A new caption at `t`, in whatever room there is. Returns the list and where it went. */
export function add(cues: Cue[], t: number, text: string, length = Infinity): [Cue[], number] {
  const inside = cues.findIndex((c) => t >= c.start && t < c.end - 0.05);
  let start = t;
  if (inside >= 0) start = cues[inside].end;
  let i = cues.findIndex((c) => c.start >= start - 1e-6);
  if (i < 0) i = cues.length;
  let end = Math.min(start + 2, length, cues[i]?.start ?? Infinity);
  let out = [...cues];
  if (end - start < 0.6) {
    // no gap here: the caption before it gives up its second half
    const p = out[i - 1];
    if (p) {
      start = p.start + (p.end - p.start) / 2;
      end = Math.max(end, p.end);
      out[i - 1] = pin(fit(p, p.start, start));
    } else end = start + 0.6;
  }
  const words: Word[] = [];
  spread(tokens(text), start, end, words);
  out = [...out.slice(0, i), pin({ start, end, text, words }), ...out.slice(i)];
  if (out[i + 1]) out[i + 1] = pinStart(out[i + 1])!;
  return [out, i];
}
