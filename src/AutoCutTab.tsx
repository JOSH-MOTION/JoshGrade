import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open as pickPath, save } from "@tauri-apps/plugin-dialog";
import { FitFrame, PreviewNote, empty, give, playUrl, struggles, to, useLight, wantLight, watchPlay } from "./preview";
import { CapStyle, DesignGroup, EngineGroup } from "./CaptionPanel";
import { CaptionOverlay } from "./CaptionOverlay";
import { PlaceLayer } from "./Place";
import { TRow, TSel, Timeline } from "./Timeline";
import { CaptionTools, useCaptions } from "./useCaptions";
import { Cue, Word } from "./captionEdit";
import { missingFiles, saveNow, saved, useKept } from "./work";
import { Lower, LowerList, LowerView, plainLower } from "./Lowers";

type MediaInfo = { path: string; duration: number; has_video: boolean; has_audio: boolean };
type Source = { path: string; info: MediaInfo; camera: number | null; start: number; rate: number; from: number; to: number };
export type Scene = { sources: Source[]; cameras: string[]; sections: [number, number][]; extra: boolean[]; missing: string[] };
type Cut = { start: number; end: number; camera: number; focus?: number | null; note?: string | null };
type Removed = { start: number; end: number; why: string };
type Plan = { cuts: Cut[]; removed: Removed[]; main: number };
type Look = { id: string; name: string; description: string };
/** What the Timeline is working on; `words` when it comes with captions already made. */
export type Opened = { scene: Scene; name: string; dir: string; words?: Word[] };
type Snap = { plan: Plan; words: Word[] | undefined; lowers: Lower[] };
type Kept = { open: Opened; plan: Plan | null; words?: Word[]; lowers: Lower[]; picked: number[]; o?: Partial<typeof FRESH>; T?: number };
const FRESH = { pace: "normal", remove_bad: true, silence: true, main: -1, tall: false, grade: false, look: "natural", strength: 1, vibrance: 15, voice: true, wide: true, alsoTall: false };

const baseName = (p: string) => p.split(/[\\/]/).pop() ?? p;
const dirName = (p: string) => p.slice(0, Math.max(p.lastIndexOf("/"), p.lastIndexOf("\\")));
const fmt = (t: number) => {
  const s = Math.max(0, Math.round(t));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  return `${h ? `${h}:${String(m).padStart(2, "0")}` : m}:${String(s % 60).padStart(2, "0")}`;
};
const CAMS = ["#4f86d9", "#d98a3d", "#57a773", "#a86bd1", "#c9564f", "#5bb3b8"];
const camColor = (c: number) => CAMS[c % CAMS.length];
const LONG = 45 * 60;
const KEEP = "joshgrade-timeline";
const EPS = 1e-3;
const kept = (): Kept | null => {
  const k = saved<Kept>("timeline");
  if (k) return k;
  try {
    return JSON.parse(localStorage.getItem(KEEP) ?? "null"); // where 0.5.0 kept it
  } catch {
    return null;
  }
};
/** What was open last time comes back by itself, unless it was closed on purpose. */
const begun = { read: false, k: null as Kept | null };
export const lastOpen = (): Opened | null => {
  if (!begun.read) {
    begun.read = true;
    const k = kept();
    begun.k = k?.open?.scene && saved<{ cutOpen?: boolean }>("video")?.cutOpen !== false ? k : null;
  }
  return begun.k?.open ?? null;
};

const at = (s: Source, t: number) => Math.max(0, (t - s.start) * s.rate);
const shotOf = (sc: Scene, cam: number, t: number) => sc.sources.find((s) => s.camera === cam && t >= s.from - 1e-6 && t < s.to - 1e-6);
/** Same choice as the export: the recorder, else the main camera, else any camera. */
const soundOf = (sc: Scene, main: number, t: number) => {
  const has = (s: Source) => s.info.has_audio && t >= s.from - 1e-6 && t < s.to - 1e-6;
  return sc.sources.find((s) => s.camera === null && has(s)) ?? sc.sources.find((s) => s.camera === main && has(s)) ?? sc.sources.find(has);
};

/** What is taken out, after the shots changed: nothing that is shown, plus what just left. */
function fixRemoved(removed: Removed[], before: Cut[], after: Cut[]): Removed[] {
  const minus = (a: number, b: number, cuts: Cut[]) => {
    const out: [number, number][] = [];
    let t = a;
    for (const c of cuts) {
      if (c.end <= t || c.start >= b) continue;
      if (c.start > t + EPS) out.push([t, c.start]);
      t = Math.max(t, c.end);
    }
    if (t < b - EPS) out.push([t, b]);
    return out;
  };
  const list = removed.flatMap((r) => minus(r.start, r.end, after).map(([start, end]) => ({ ...r, start, end })));
  for (const c of before)
    for (const [start, end] of minus(c.start, c.end, after)) {
      const l = list.find((r) => r.why === "Taken out by you" && (Math.abs(r.end - start) < EPS || Math.abs(r.start - end) < EPS));
      if (l) {
        l.start = Math.min(l.start, start);
        l.end = Math.max(l.end, end);
      } else list.push({ start, end, why: "Taken out by you" });
    }
  return list.filter((r) => r.end - r.start > 0.02).sort((a, b) => a.start - b.start);
}

/** Drag the edge of a shot. Between two shots that run on, the moment of the switch moves; at a place where something was taken out, the shot gets longer or shorter. */
function trimShot(sc: Scene, cuts: Cut[], i: number, how: "start" | "end", d: number): Cut[] {
  const [c, n, p] = [cuts[i], cuts[i + 1], cuts[i - 1]];
  const out = [...cuts];
  if (how === "start") {
    if (p && Math.abs(p.end - c.start) < EPS) return trimShot(sc, cuts, i - 1, "end", d);
    const s = shotOf(sc, c.camera, c.start + 0.02);
    out[i] = { ...c, start: Math.min(c.end - 0.3, Math.max(c.start + d, p?.end ?? 0, s?.from ?? c.start)) };
    return out;
  }
  if (n && Math.abs(n.start - c.end) < EPS) {
    const [a, b] = [shotOf(sc, c.camera, c.end - 0.02), shotOf(sc, n.camera, n.start + 0.02)];
    const t = Math.min(Math.max(c.end + d, c.start + 0.3, b?.from ?? c.end), n.end - 0.3, a?.to ?? c.end);
    out[i] = { ...c, end: t };
    out[i + 1] = { ...n, start: t };
    return out;
  }
  const s = shotOf(sc, c.camera, c.end - 0.02);
  out[i] = { ...c, end: Math.max(c.start + 0.3, Math.min(c.end + d, n?.start ?? Infinity, s?.to ?? c.end)) };
  return out;
}

export function AutoCutTab({ open, setOpen, synced, toSync, toast, visible, cap, ready, capRun }: {
  open: Opened | null;
  setOpen: (o: Opened | null) => void;
  /** Use what the Sync tab just lined up (null = nothing synced yet). */
  synced: (() => void) | null;
  toSync: () => void;
  toast: (text: string, reveal?: string) => void;
  visible: boolean;
  cap: CapStyle;
  /** The caption engine is downloaded. */
  ready: boolean;
  capRun: { percent: number; latest: string } | null;
}) {
  const [step, setStep] = useState<{ step: string; p: number } | null>(null);
  const [busy, setBusy] = useState(false);
  const [need, setNeed] = useState<{ path: string; clips: number } | null>(null); // XML opened, clips not found
  const [plan, setPlan] = useState<Plan | null>(null);
  const [past, setPast] = useState<Snap[]>([]);
  const [words, setWords] = useState<Word[] | undefined>(); // everything heard, on the shared clock
  const [gen, setGen] = useState(0); // counts words that didn't come from the user's own changes
  const [levels, setLevels] = useState<[number, number[]][]>([]);
  const [hearing, setHearing] = useState(false);
  const [picked, setPicked] = useState<number[]>([]);
  const [o, setO] = useState(FRESH);
  const set = <K extends keyof typeof o>(k: K, v: (typeof o)[K]) => setO((p) => ({ ...p, [k]: v }));
  const [lowers, setLowers] = useState<Lower[]>([]);
  const [looks, setLooks] = useState<Look[]>([]);
  const [pick, setPick] = useState<TSel>(null); // what is chosen on the timeline
  const sel = pick?.row === "picture" ? pick.id : null;
  const setSel = (i: number | null) => setPick(i === null ? null : { row: "picture", id: i });
  const [gone, setGone] = useState<number | null>(null); // chosen removed part
  const [T, setT] = useState(0); // shared clock
  const [playing, setPlaying] = useState(false);
  const [draft, setDraft] = useState<string | null>(null);
  const [frame, setFrame] = useState<string | null>(null);

  const scene = open?.scene;
  const cuts = plan?.cuts ?? [];
  const main = plan?.main ?? 0;

  useEffect(() => {
    invoke<Look[]>("list_looks").then((l) => setLooks(l ?? [])).catch(() => {});
    const un = listen<{ step: string; p: number }>("autocut-progress", (e) => setStep(e.payload));
    return () => void un.then((f) => f());
  }, []);

  // ---------- opening
  const openXml = useCallback(async (path: string, folder?: string) => {
    setBusy(true);
    setNeed(null);
    setStep({ step: "Reading the timeline…", p: 0 });
    try {
      const r = await invoke<{ scene: Scene | null; clips: number; missing: string[] }>("cut_open_xml", { path, folder: folder ?? null });
      if (!r.scene) {
        setNeed({ path, clips: r.clips });
        if (folder) toast("Those clips aren't in that folder either. Choose the folder that holds the camera folders.");
      } else {
        setOpen({ scene: r.scene, name: baseName(path).replace(/\.[^.]+$/, ""), dir: dirName(path) });
        if (r.missing.length) toast(`${r.missing.length} of ${r.clips} clips weren't found, for example ${baseName(r.missing[0])}. The rest are ready.`);
      }
    } catch (e) {
      if (!/cancel/i.test(String(e))) toast(`Couldn't open the timeline: ${e}`);
    }
    setBusy(false);
    setStep(null);
  }, [setOpen, toast]);
  const openVideos = useCallback(async (paths: string[]) => {
    try {
      const scene = await invoke<Scene>("cut_open_videos", { paths });
      setOpen({ scene, name: baseName(scene.sources[0].path).replace(/\.[^.]+$/, ""), dir: dirName(scene.sources[0].path) });
    } catch (e) {
      toast(String(e));
    }
  }, [setOpen, toast]);
  useEffect(() => {
    const f = (e: Event) => {
      const d = (e as CustomEvent<{ xml?: string; videos?: string[] }>).detail;
      if (d.xml) openXml(d.xml);
      else if (d.videos) openVideos(d.videos);
    };
    window.addEventListener("jg-open-cut", f);
    return () => window.removeEventListener("jg-open-cut", f);
  }, [openXml, openVideos]);
  const chooseVideos = async () => {
    const r = await pickPath({ multiple: true, title: "Choose your video", filters: [{ name: "Video", extensions: ["mp4", "mov", "m4v", "mkv", "avi", "mts", "m2ts", "webm", "MP4", "MOV", "M4V", "MKV", "AVI", "MTS"] }] });
    const v = Array.isArray(r) ? r : r ? [r] : [];
    if (v.length) openVideos(v);
  };
  const chooseXml = async () => {
    const r = await pickPath({ multiple: false, title: "Choose the synced timeline", filters: [{ name: "XML timeline", extensions: ["xml", "XML"] }] });
    if (typeof r === "string") openXml(r);
  };
  const chooseFolder = async () => {
    const r = await pickPath({ directory: true, title: "Where are the clips?" });
    if (typeof r === "string" && need) openXml(need.path, r);
  };

  const plain = !!scene && scene.cameras.length === 1; // one camera: usable before any cutting
  const resume = useRef<Kept | null>(begun.k);
  const began = useRef<Scene | undefined>(undefined);
  useEffect(() => {
    if (began.current === scene) return;
    began.current = scene;
    const k = resume.current?.open.scene === scene ? resume.current : null;
    resume.current = null;
    setO((p) => (k ? { ...FRESH, ...k.o } : { ...p, grade: false }));
    setPast([]);
    setPick(null);
    setGone(null);
    setDraft(null);
    setLevels([]);
    setPlaying(false);
    setLowers(k?.lowers ?? []);
    setWords(k ? k.words : open?.words);
    setGen((g) => g + 1);
    setPlan(k?.plan ?? null);
    if (!scene) return;
    const ok = scene.sections.map((_, i) => i).filter((i) => !scene.extra[i]);
    const use = ok.length ? ok : scene.sections.map((_, i) => i);
    const len = use.reduce((a, i) => a + scene.sections[i][1] - scene.sections[i][0], 0);
    // a whole wedding takes a long time to watch: begin with what fits in about 45 minutes
    let room = LONG;
    const start = use.filter((i) => (room -= scene.sections[i][1] - scene.sections[i][0]) > 0);
    const parts = k?.picked ?? (!plain && len > LONG && start.length ? start : use);
    setPicked(parts);
    if (!k && plain) setPlan({ main: 0, removed: [], cuts: parts.map((i) => ({ start: scene.sections[i][0], end: scene.sections[i][1], camera: 0 })) });
    const t = k?.T ?? k?.plan?.cuts[0]?.start ?? scene.sections[parts[0]]?.[0] ?? 0;
    live.current.T = t;
    setT(t);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [scene]);
  useEffect(() => {
    const k = begun.k;
    if (k) missingFiles(k.open.scene.sources.map((s) => s.path)).then((m) => m.length && toast(`${baseName(m[0])}${m.length > 1 ? ` and ${m.length - 1} more` : ""} can't be reached. Plug in the drive and open the Timeline again. Your work is kept.`));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // ---------- making the cut
  const make = async () => {
    if (!scene) return;
    setBusy(true);
    setPlaying(false);
    setDraft(null);
    setStep({ step: "Starting…", p: 0 });
    try {
      const p = await invoke<Plan>("cut_plan", { scene, options: { pace: o.pace, remove_bad: o.remove_bad, silence: o.silence ? 2.5 : 0, main: o.main < 0 ? null : o.main, sections: picked } });
      if (!p.cuts.length) toast("Nothing usable was found in those parts. Try with Remove bad scenes off.");
      else {
        if (plan) keepPast();
        setPlan(p);
        setSel(null);
        setGone(null);
        live.current.T = p.cuts[0].start;
        setT(p.cuts[0].start);
      }
    } catch (e) {
      if (!/cancel/i.test(String(e))) toast(`Couldn't make the cut: ${e}`);
    }
    setBusy(false);
    setStep(null);
  };
  const state = useRef<{ plan: Plan | null; words: Word[] | undefined; lowers: Lower[] }>({ plan, words, lowers });
  state.current = { plan, words, lowers };
  const keepPast = (s = state.current) => s.plan && setPast((x) => [...x.slice(-60), { plan: s.plan!, words: s.words, lowers: s.lowers }]);
  const change = (cuts: Cut[], removed?: Removed[], from?: Plan) => {
    if (!plan || !scene) return;
    keepPast({ ...state.current, plan: from ?? plan });
    const next = { ...plan, cuts, removed: removed ?? plan.removed };
    setPlan(next);
    setDraft(null);
    invoke<Cut[]>("cut_describe", { scene, cuts }).then((c) => c?.length === cuts.length && setPlan((p) => (p === next ? { ...p, cuts: c } : p))).catch(() => {});
  };
  const undo = () => {
    const s = past[past.length - 1];
    if (!s) return;
    setPlan(s.plan);
    setWords(s.words);
    setLowers(s.lowers);
    setGen((g) => g + 1);
    setPast((x) => x.slice(0, -1));
    setPick(null);
    setGone(null);
  };

  // ---------- the finished video's clock
  const starts = useMemo(() => {
    let t = 0;
    return cuts.map((c) => {
      const s = t;
      t += c.end - c.start;
      return s;
    });
  }, [cuts]);
  const total = cuts.reduce((a, c) => a + c.end - c.start, 0);
  const outOf = useCallback((t: number) => {
    let last = 0;
    for (let i = 0; i < cuts.length; i++) {
      if (t < cuts[i].start) return last;
      if (t < cuts[i].end) return starts[i] + t - cuts[i].start;
      last = starts[i] + cuts[i].end - cuts[i].start;
    }
    return last;
  }, [cuts, starts]);
  /** Stretches that play straight through, with where they sit in the finished video. */
  const runs = useMemo(() => {
    const v: { a: number; b: number; out: number }[] = [];
    cuts.forEach((c, i) => {
      const l = v[v.length - 1];
      if (l && Math.abs(l.b - c.start) < EPS) l.b = c.end;
      else v.push({ a: c.start, b: c.end, out: starts[i] });
    });
    return v;
  }, [cuts, starts]);
  const inOf = useCallback((u: number, end = false) => {
    const r = [...runs].reverse().find((r) => (end ? u > r.out + EPS : u >= r.out - EPS)) ?? runs[0];
    return r ? Math.min(r.b, r.a + Math.max(0, u - r.out)) : 0;
  }, [runs]);
  const { outWords, hidden } = useMemo(() => {
    const [outWords, hidden]: [Word[], Word[]] = [[], []];
    let [last, skipped] = [-1, false];
    for (const w of words ?? []) {
      const mid = (w.start + w.end) / 2;
      const r = runs.find((r) => mid >= r.a && mid < r.b);
      if (!r) {
        hidden.push(w);
        skipped = true;
      } else {
        // words were taken out in between: don't run two half sentences into one caption
        const fresh = skipped && outWords.length > 0 && runs.indexOf(r) !== last;
        last = runs.indexOf(r);
        skipped = false;
        const f = (t: number) => r.out + Math.min(r.b, Math.max(r.a, t)) - r.a;
        outWords.push({ ...w, brk: fresh ? 1 : w.brk, start: f(w.start), end: f(w.end), hold: w.hold == null ? w.hold : f(w.hold) });
      }
    }
    return { outWords, hidden };
  }, [words, runs]);
  const [W, H] = o.tall ? [1080, 1920] : [1920, 1080];
  const caps = useCaptions({
    words: words && plan ? outWords : undefined, rev: `${gen}|${!!words}|${runs.map((r) => `${r.a.toFixed(2)}-${r.b.toFixed(2)}`).join()}`, style: cap, w: W, h: H, length: total || Infinity,
    before: () => keepPast(),
    save: (list) => {
      setDraft(null);
      setWords([...hidden, ...list.map((w) => ({ ...w, start: inOf(w.start), end: inOf(w.end, true), hold: w.hold == null ? w.hold : inOf(w.hold, true) }))].sort((a, b) => a.start - b.start));
    },
    toast,
  });
  const cues = caps.cues;
  const pickedCue = pick?.row === "captions" && pick.id < cues.length ? pick.id : null;
  const makeCaptions = async () => {
    if (!scene || !plan) return;
    // short parts taken out are listened to as well, so their words are there if they come back
    const parts: [number, number][] = [];
    for (const r of runs) {
      const l = parts[parts.length - 1];
      if (l && r.a >= l[1] && r.a - l[1] < 20 && scene.sections.some(([a, b]) => a <= l[0] + EPS && b >= r.b - EPS)) l[1] = r.b;
      else parts.push([r.a, r.b]);
    }
    setHearing(true);
    setPlaying(false);
    try {
      const t = await invoke<{ words: Word[] }>("cut_transcribe", { scene, main, parts, model: cap.model, language: cap.language, translate: cap.translate });
      if (!t.words.length) toast("No speech was found in this video.");
      else {
        keepPast();
        setWords(t.words);
        setGen((g) => g + 1);
      }
    } catch (e) {
      if (!/cancel/i.test(String(e))) toast(`Listening stopped: ${e}`);
    }
    setHearing(false);
  };
  // the sound, drawn along the finished video
  const parts = plan && scene ? scene.sections.filter(([a, b]) => cuts.some((c) => c.start < b && c.end > a)) : [];
  useEffect(() => {
    if (!scene || !parts.length || !visible) return;
    let off = false;
    invoke<[number, number[]][]>("cut_levels", { scene, main, parts }).then((l) => !off && setLevels(l ?? [])).catch(() => {});
    return () => void (off = true);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [scene, main, JSON.stringify(parts), visible]);
  const sound = useMemo(() => {
    const out = new Float32Array(Math.ceil(total * 10));
    for (const r of runs) {
      const l = [...levels].reverse().find((l) => l[0] <= r.a + 0.05);
      if (l) for (let t = r.a; t < r.b; t += 0.1) out[Math.floor((r.out + t - r.a) * 10)] = l[1][Math.floor((t - l[0]) * 10)] ?? 0;
    }
    return out;
  }, [levels, runs, total]);

  const cur = cuts.findIndex((c) => T >= c.start - 1e-6 && T < c.end - 1e-6);
  const section = scene?.sections.findIndex(([a, b]) => T >= a - 0.01 && T <= b + 0.01) ?? -1;

  // ---------- playing: the sound leads, two players take turns with the picture
  const vids = [useRef<HTMLVideoElement>(null), useRef<HTMLVideoElement>(null)];
  const snd = useRef<HTMLAudioElement>(null);
  const live = useRef({ on: 0, T: 0, last: 0, hop: 0, held: 0, ask: 0 });
  const shownT = useRef(0);
  const [front, setFront] = useState(0);
  // the work is kept by itself, so nothing is lost by moving away or closing the app
  useKept("timeline", open && began.current === scene ? { open: { ...open, words: undefined }, plan, words, lowers, picked, o, T: live.current.T, at: Date.now() } : null, [plan, words, lowers, picked, o, playing]);
  const close = async () => {
    setPlaying(false);
    await saveNow();
    setOpen(null);
  };
  const load = (v: HTMLVideoElement | HTMLAudioElement, p: string, time: number) => {
    const u = playUrl(p);
    if (v.dataset.url !== u) {
      v.dataset.url = u;
      v.dataset.path = p;
      give(v, u, time);
    } else if (Math.abs(v.currentTime - time) > 0.04) to(v, time);
  };
  /** The picture's own file is also where the sound comes from: one player does both, so nothing can drift. */
  const ownSound = (s: Source, t: number) => soundOf(scene!, main, t) === s;
  const cutAt = (t: number) => cuts.findIndex((c) => t >= c.start - 1e-6 && t < c.end - 1e-6);
  /** Put the right picture up for this moment. `jump` = something was taken out just before it. */
  const show = (t: number, run: boolean, jump = false) => {
    if (!scene) return;
    const i = cutAt(t);
    const c = cuts[i];
    const s = c ? shotOf(scene, c.camera, t + 0.001) : scene.sources.find((x) => x.camera !== null && t >= x.from && t < x.to);
    if (!s) return;
    const L = live.current;
    const [a, b] = [vids[L.on].current, vids[1 - L.on].current];
    if (!a || !b) return;
    const want = at(s, t);
    const swap = () => {
      a.pause();
      a.playbackRate = 1;
      L.on = 1 - L.on;
      setFront(L.on);
    };
    if (!run) {
      a.pause();
      b.pause();
      const v = a.dataset.url === playUrl(s.path) || !a.dataset.url ? a : b;
      v.playbackRate = 1;
      load(v, s.path, want);
      const mine = ++L.ask;
      if (v === a) return;
      // keep the old picture until the new one is there, instead of a black flash
      if (v.readyState >= 2 || !a.dataset.url) swap();
      else v.addEventListener("loadeddata", () => L.ask === mine && swap(), { once: true });
      return;
    }
    L.ask++;
    const own = ownSound(s, t);
    const off = want - a.currentTime;
    if (a.dataset.path === s.path && (!jump || Math.abs(off) < 0.04)) {
      a.muted = !own;
      if (a.paused && !a.ended) a.play().catch(() => {});
      if (!own && !a.seeking) {
        // Small differences are closed by running a touch faster or slower: seeking while
        // playing is what makes a picture stutter.
        const now = performance.now();
        if (Math.abs(off) > 0.8) {
          if (now - L.hop > 2000) {
            L.hop = now;
            a.playbackRate = 1;
            a.currentTime = want + 0.15;
          }
        } else {
          const rate = Math.abs(off) > 0.06 ? 1 + Math.max(-0.12, Math.min(0.12, off * 0.6)) : Math.abs(off) < 0.025 ? 1 : a.playbackRate;
          if (Math.abs(rate - a.playbackRate) > 0.02 || (rate === 1 && a.playbackRate !== 1)) a.playbackRate = rate;
        }
      }
      // have the next picture ready behind it, but only just before it is needed
      const n = cuts[i + 1];
      const ns = n && c.end - t < 4 ? shotOf(scene, n.camera, n.start + 0.02) : undefined;
      if (ns && !b.seeking && !(ns === s && n.start - c.end < EPS)) {
        if (!b.paused) b.pause();
        load(b, ns.path, at(ns, n.start));
      }
      return;
    }
    // another picture is needed: the player behind takes over as soon as it has it
    const there = b.dataset.path === s.path && Math.abs(b.currentTime - want) < (own ? 0.08 : 0.5);
    if (there && b.readyState >= 2 && !b.seeking) {
      b.muted = !own;
      b.play().catch(() => {});
      swap();
      L.hop = performance.now();
    } else if (jump && a.dataset.path === s.path) a.currentTime = want;
    else if (!there && !(b.dataset.path === s.path && b.seeking)) load(b, s.path, own ? want : want + 0.1);
  };
  const seek = (t: number) => {
    live.current.T = t;
    setT(t);
    setDraft(null);
    show(t, false);
    if (playing) setTurn((n) => n + 1); // carry on from there
  };
  const [turn, setTurn] = useState(0);
  useEffect(() => {
    const L = live.current;
    if (!playing || !visible || !scene || !cuts.length) {
      vids.forEach((v) => v.current?.pause());
      snd.current?.pause();
      if (scene && visible) {
        if (Math.abs(T - L.T) > 1e-6) setT(L.T);
        show(L.T, false);
      }
      return;
    }
    let raf = 0;
    if (!cuts.some((c) => L.T < c.end - 0.05)) L.T = cuts[0].start;
    L.last = performance.now();
    L.held = 0;
    let first = true;
    const tick = (now: number) => {
      const dt = Math.min(0.2, (now - L.last) / 1000);
      L.last = now;
      let t = L.T;
      let i = cutAt(t);
      let jump = false;
      if (i >= 0) {
        const c = cuts[i];
        const s = shotOf(scene, c.camera, t + 0.001);
        const own = !!s && ownSound(s, t);
        const src = own ? s : soundOf(scene, main, t + 0.001);
        const el = own ? vids[L.on].current : snd.current;
        if (own) snd.current?.pause();
        let ended = false;
        if (src && el) {
          // what is heard is the clock; if it isn't there yet, everything waits for it
          let ok = el.dataset.path === src.path;
          if (!own) {
            if (!ok || first) load(el, src.path, at(src, t));
            ok = true;
            if (el.paused && !el.ended) el.play().catch(() => {});
          }
          if (ok && el.ended) ended = true;
          else if (ok && !el.paused && !el.seeking && el.readyState >= 2) {
            const heard = src.start + el.currentTime / src.rate;
            if (Math.abs(heard - t) < 0.7) t = Math.max(t, heard);
            else el.currentTime = at(src, t);
            L.held = 0;
          } else if ((L.held += dt) > 4) t += dt; // this file won't play: don't stand still for ever
        } else {
          if (!own) snd.current?.pause();
          t += dt;
        }
        if (ended) t = Math.max(t, Math.min(c.end, src!.to));
        if (t >= c.end - 1e-3 && !(cuts[i + 1] && cuts[i + 1].start - c.end < EPS)) i = -1;
        else if (t >= c.end - 1e-3) {
          // straight on into the next shot
          t = Math.max(t, cuts[i + 1].start);
          const ns = shotOf(scene, cuts[i + 1].camera, t + 0.001);
          jump = !!ns && ns !== s && ownSound(ns, t);
        }
      }
      if (i < 0) {
        const n = cuts.find((c) => c.start > t - 0.02 && c.end > t + 0.02);
        if (!n) {
          L.T = Math.min(t, cuts[cuts.length - 1].end - 0.03);
          setPlaying(false);
          return;
        }
        t = n.start;
        jump = true;
        const ns = shotOf(scene, n.camera, t + 0.001);
        const src = soundOf(scene, main, t + 0.001);
        if (snd.current && src && src !== ns) load(snd.current, src.path, at(src, t));
      }
      L.T = t;
      // the timeline and captions read the clock themselves; the rest needs it now and then
      const u = outOf(t);
      const name = state.current.lowers.some((l) => { const x = u - outOf(l.at); return x > -0.1 && x < l.len + 0.1; });
      if (t < shownT.current || t - shownT.current > (name ? 0.03 : 0.25) || cutAt(t) !== cutAt(shownT.current)) {
        shownT.current = t;
        setT(t);
      }
      show(t, true, jump || first);
      first = false;
      raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [playing, visible, scene, plan, turn]);
  // out of sight: hold no video in memory
  useEffect(() => {
    if (visible) return;
    setPlaying(false);
    setDraft(null);
    for (const r of [...vids, snd]) if (r.current) {
      empty(r.current);
      delete r.current.dataset.url;
      delete r.current.dataset.path;
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [visible, scene]);
  useEffect(() => watchPlay(() => (visible ? vids[live.current.on].current : null)), [visible]);
  // light copies for what is on screen and the shots after it
  const soonPaths = useMemo(() => {
    if (!scene || !visible) return [];
    const k = Math.max(0, cur);
    return [...new Set(cuts.slice(k, k + 4).map((c) => shotOf(scene, c.camera, c.start + 0.02)?.path).filter((x): x is string => !!x))];
  }, [scene, visible, cur, cuts]);
  useEffect(() => wantLight("timeline", soonPaths), [soonPaths.join("|")]);
  const light = useLight(soonPaths);
  useEffect(() => {
    if (!playing && visible) show(live.current.T, false);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [light.url]);

  // ---------- colour on the paused picture
  const grade = o.grade ? { auto: true, look: o.look, strength: o.strength, adjust: { vibrance: o.vibrance }, process: 2 } : null;
  const shown = scene && cur >= 0 ? shotOf(scene, cuts[cur].camera, T) : undefined;
  const fileTime = shown ? at(shown, T) : 0;
  useEffect(() => {
    setFrame(null);
    if (!grade || playing || !shown || !visible || draft) return;
    let off = false;
    const t = setTimeout(() => {
      invoke<string>("cut_graded_frame", { scene, main, file: scene!.sources.indexOf(shown), time: fileTime, grade }).then((u) => !off && setFrame(u)).catch(() => {});
    }, 220);
    return () => {
      off = true;
      clearTimeout(t);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [JSON.stringify(grade), playing, shown?.path, Math.round(fileTime * 10), visible, draft]);

  // ---------- changing shots by hand
  const setCamera = (cam: number) => {
    if (!plan || !scene) return;
    // on a chosen shot: that shot. While playing: from here to the end of the shot, like a switcher.
    const i = playing || sel === null ? cuts.findIndex((c) => live.current.T >= c.start && live.current.T < c.end) : sel;
    const c = cuts[i];
    if (!c || c.camera === cam) return;
    const t = live.current.T;
    const split = (playing || sel === null) && t - c.start > 0.5 && c.end - t > 0.5;
    const from = split ? t : c.start;
    if (!shotOf(scene, cam, from + 0.02) || !shotOf(scene, cam, c.end - 0.05)) return toast(`${scene.cameras[cam]} wasn't recording for all of that shot.`);
    const fresh = split ? [{ ...c, end: t }, { ...c, start: t, camera: cam }] : [{ ...c, camera: cam }];
    change([...cuts.slice(0, i), ...fresh, ...cuts.slice(i + 1)]);
    if (split && sel !== null) setSel(null);
  };
  const split = () => {
    const c = cuts[cur];
    if (!c || T - c.start < 0.3 || c.end - T < 0.3) return;
    change([...cuts.slice(0, cur), { ...c, end: T }, { ...c, start: T }, ...cuts.slice(cur + 1)]);
    setSel(cur + 1);
  };
  const deletePicked = () => {
    if (pickedCue !== null) {
      caps.remove(pickedCue);
      setPick(null);
    } else if (pick?.row === "names") {
      keepPast();
      setLowers((l) => l.filter((x) => x.id !== pick.id));
      setPick(null);
    } else takeOut();
  };
  const takeOut = () => {
    const i = sel ?? cur;
    const c = cuts[i];
    if (!c || !plan || cuts.length < 2) return;
    change(cuts.filter((_, j) => j !== i), [...plan.removed, { start: c.start, end: c.end, why: "Taken out by you" }].sort((a, b) => a.start - b.start));
    setSel(null);
    setPlaying(false);
    seek(cuts[i + 1]?.start ?? cuts[i - 1].start);
  };
  const putBack = (k: number) => {
    if (!plan || !scene) return;
    const r = plan.removed[k];
    const cam = [main, ...scene.cameras.map((_, i) => i)].find((c) => shotOf(scene, c, r.start + 0.05) && shotOf(scene, c, r.end - 0.05));
    if (cam === undefined) return toast("No camera was recording for all of that part.");
    change([...cuts, { start: r.start, end: r.end, camera: cam }].sort((a, b) => a.start - b.start), plan.removed.filter((_, j) => j !== k));
    setGone(null);
    setPlaying(false);
    seek(r.start);
  };
  useEffect(() => {
    if (!visible || !plan) return;
    const k = (e: KeyboardEvent) => {
      const el = e.target as HTMLElement;
      if (["TEXTAREA", "SELECT"].includes(el.tagName) || (el.tagName === "INPUT" && !["checkbox", "range"].includes((el as HTMLInputElement).type))) return;
      if ((e.metaKey || e.ctrlKey) && e.key === "z") return e.preventDefault(), undo();
      if (pickedCue !== null && e.altKey && (e.key === "ArrowLeft" || e.key === "ArrowRight")) return e.preventDefault(), caps.grab(pickedCue, "move", e.key === "ArrowLeft" ? -0.04 : 0.04, true);
      if (e.metaKey || e.ctrlKey || e.altKey) return;
      if (e.key === " ") {
        e.preventDefault();
        setDraft(null);
        setPlaying((p) => !p);
      } else if (/^[1-9]$/.test(e.key) && scene && +e.key <= scene.cameras.length) setCamera(+e.key - 1);
      else if (e.key === "s") pickedCue !== null ? caps.split(pickedCue, outOf(live.current.T)) : split();
      else if (e.key === "Delete" || e.key === "Backspace") deletePicked();
    };
    window.addEventListener("keydown", k);
    return () => window.removeEventListener("keydown", k);
  });

  // ---------- results
  const captionsFor = async (tall: boolean, base = 0) => {
    if (!cues.length) return null;
    const list = tall === o.tall ? cues : await caps.build(tall ? 1080 : 1920, tall ? 1920 : 1080, outWords);
    const at = (t: number) => t - base;
    const moved = base ? list.filter((c) => c.end > base).map((c): Cue => ({ ...c, start: Math.max(0, at(c.start)), end: at(c.end), words: c.words.map((w) => ({ ...w, start: Math.max(0, at(w.start)), end: Math.max(0, at(w.end)) })) })) : list;
    return { cues: moved, template: cap.tplId, scale: cap.scale, position: cap.position };
  };
  const spec = async (list: Cut[], tall: boolean) => {
    const base = list.length ? outOf(list[0].start) : 0;
    return {
      cuts: list, main, tall, voice: o.voice, captions: await captionsFor(tall, base),
      lowers: lowers.filter((l) => l.name.trim()).map((l) => plainLower(l, outOf(l.at) - base)).filter((l) => l.start + l.len > 0),
    };
  };
  const preview = async () => {
    if (!scene || !cuts.length) return;
    // a minute from here is enough to judge sound, colour and names
    const list: Cut[] = [];
    let left = 60;
    for (const c of cuts) {
      if (c.end <= T + 0.05 || left <= 0.2) continue;
      const s = Math.max(c.start, T);
      const e = Math.min(c.end, s + left);
      list.push({ ...c, start: s, end: e });
      left -= e - s;
    }
    setPlaying(false);
    setBusy(true);
    setStep({ step: "Making the preview…", p: 0 });
    try {
      setDraft(convertFileSrc(await invoke<string>("cut_draft", { scene, spec: await spec(list.length ? list : cuts.slice(0, 1), o.tall), grade })));
    } catch (e) {
      if (!/cancel/i.test(String(e))) toast(`Couldn't make the preview: ${e}`);
    }
    setBusy(false);
    setStep(null);
  };
  const exportVideo = async () => {
    if (!scene || !open) return;
    const dir = await pickPath({ directory: true, title: "Where should the video go?", defaultPath: open.dir });
    if (typeof dir !== "string") return;
    try {
      await invoke("job_autocut", { scene, spec: await spec(cuts, false), grade, shape: { wide: o.wide, tall: o.alsoTall, tall_captions: o.alsoTall ? await captionsFor(true) : null }, outDir: dir, name: `${open.name}_cut` });
      toast("Exporting in the background. Follow it in Jobs (bottom left).");
    } catch (e) {
      toast(String(e));
    }
  };
  const exportSrt = async () => {
    if (!open || !cues.length) return;
    const dest = await save({ title: "Save the captions", defaultPath: `${open.dir}/${open.name}_cut.srt`, filters: [{ name: "SRT", extensions: ["srt"] }] });
    if (!dest) return;
    try {
      await invoke("caption_save", { cues, words: [], format: "srt", dest });
      toast(`Saved ${baseName(dest)}`, dest);
    } catch (e) {
      toast(`Couldn't save: ${e}`);
    }
  };
  const exportXml = async () => {
    if (!scene || !open) return;
    const dest = await save({ title: "Save the cut for Premiere / DaVinci", defaultPath: `${open.dir}/${open.name} cut.xml`, filters: [{ name: "XML timeline", extensions: ["xml"] }] });
    if (!dest) return;
    try {
      await invoke("cut_save_xml", { scene, cuts, main, dest });
      toast("Cut timeline saved. In Premiere: File › Import. In DaVinci Resolve: File › Import › Timeline.", dest);
    } catch (e) {
      toast(`Couldn't save the timeline: ${e}`);
    }
  };

  const last = useMemo(() => (scene ? null : kept()), [scene]);
  const nowOut = useCallback(() => outOf(live.current.T), [outOf]);
  const rows = useMemo<TRow[]>(() => {
    if (!scene || !plan) return [];
    const many = scene.cameras.length > 1;
    return [
      { id: "names", label: "Names", height: 26, hint: "Double-click to add a name", items: lowers.map((l) => ({ id: l.id, start: outOf(l.at), end: Math.min(total, outOf(l.at) + l.len), text: l.name || "Name", color: "#7a5a2c" })),
        onAdd: (t) => { keepPast(); const id = Date.now(); setLowers((x) => [...x, { ...(x[x.length - 1] ?? { design: "box", side: "left", color: "#D8402F", len: 5, scale: 1 }), id, name: "", role: "", at: inOf(t) } as Lower]); setPick({ row: "names", id }); } },
      { id: "captions", label: "Captions", height: 34, hint: words ? "No words here" : "Press Generate captions on the right", items: cues.map((c, i) => ({ id: i, start: c.start, end: c.end, text: c.text.replace(/\n/g, " ") })), onAdd: words ? (t) => setPick({ row: "captions", id: caps.add(t) }) : undefined },
      { id: "picture", label: many ? "Cameras" : "Video", height: 38, items: cuts.map((c, i) => ({ id: i, start: starts[i], end: starts[i] + c.end - c.start, text: many ? scene.cameras[c.camera] : baseName(shotOf(scene, c.camera, c.start + 0.02)?.path ?? ""), color: camColor(c.camera), flag: !!c.note, title: `${(c.end - c.start).toFixed(1)} s${c.note ? `. ${c.note}` : ""}` })) },
      { id: "sound", label: "Sound", height: 34, levels: { perSec: 10, data: sound } },
    ];
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [scene, plan, lowers, cues, starts, sound, outOf, inOf, total, !!words]);
  const held = useRef<{ plan: Plan; lowers: Lower[] } | null>(null);
  const grab = (row: string, id: number, how: "move" | "start" | "end", d: number, done: boolean) => {
    if (!scene || !plan) return;
    if (row === "captions") return caps.grab(id, how, d, done);
    const from = (held.current ??= { plan, lowers });
    if (done) held.current = null;
    if (row === "names") {
      const l = from.lowers.find((x) => x.id === id);
      if (!l) return;
      const u = outOf(l.at);
      const s = how === "end" ? u : Math.max(0, Math.min(u + d, how === "start" ? u + l.len - 1 : total - 1));
      if (done) keepPast({ ...state.current, lowers: from.lowers });
      setLowers(from.lowers.map((x) => (x.id !== id ? x : { ...x, at: how === "end" ? l.at : inOf(s), len: how === "move" ? l.len : how === "end" ? Math.max(1, l.len + d) : l.len + u - s })));
      setDraft(null);
    } else if (row === "picture" && how !== "move") {
      const next = trimShot(scene, from.plan.cuts, id, how, d);
      const out = fixRemoved(from.plan.removed, from.plan.cuts, next);
      if (done) change(next, out, from.plan);
      else setPlan({ ...from.plan, cuts: next, removed: out });
    }
  };

  // ================================================================ nothing open yet
  if (!scene)
    return (
      <>
        <aside className="strip media-lists" aria-label="Parts of the shoot"><section><h2>Parts</h2><p className="hint-small">The parts of your shoot show here once a synced timeline is open.</p></section></aside>
        <main className="stage">
          <div className="empty">
            <div className="empty-frame">
              <h1>{need ? "Where are the clips?" : "Edit it all in one place"}</h1>
              {busy ? (
                <div className="progress big" aria-live="polite">
                  <div className="bar"><span style={{ width: `${(step?.p ?? 0) * 100}%` }} /></div>
                  <p>{step?.step}</p>
                  <button onClick={() => invoke("cut_cancel")}>Stop</button>
                </div>
              ) : need ? (
                <>
                  <p>{baseName(need.path)} names {need.clips} clips, but they aren't where it says. Connect the drive they are on, then choose the folder that holds them.</p>
                  <div className="empty-actions"><button className="primary" onClick={chooseFolder}>Choose the folder…</button><button onClick={() => setNeed(null)}>Back</button></div>
                </>
              ) : (
                <>
                  <p>Cut, captions, names, colour and sound on one timeline. Auto cut takes out what you would not use (covered lens, lost focus, bumps, empty shots, long silences) and switches between synced cameras. Everything it takes out can be put back.</p>
                  <div className="empty-actions">
                    {last && <button className="primary" onClick={() => { resume.current = last; began.current = undefined; setOpen(last.open); }}>Continue “{last.open.name}”</button>}
                    <button className={last ? "" : "primary"} onClick={chooseVideos}>Open a video…</button>
                    <button onClick={chooseXml}>Open a synced timeline (XML)…</button>
                    <button onClick={synced ?? toSync}>{synced ? "Use the clips from Sync" : "Sync clips first"}</button>
                  </div>
                  <p className="formats">Synced timelines from PluralEyes, Premiere Pro and DaVinci Resolve open as Final Cut Pro 7 XML.</p>
                </>
              )}
            </div>
          </div>
        </main>
        <section className="panel" aria-label="Timeline"><div className="group"><h2>How it works</h2><ol className="howto"><li>Open one video, or a synced timeline with your cameras.</li><li>Press <strong>Auto cut</strong>, or cut it yourself.</li><li>Press <strong>Generate captions</strong> and choose a design.</li><li>Drag anything on the timeline to move it, or pull its edges.</li><li>Export the video.</li></ol></div></section>
      </>
    );

  // ================================================================ open
  const whole = section >= 0 ? scene.sections[section] : scene.sections[picked[0] ?? 0];
  const seg = whole;
  const pct = (t: number) => `${((t - seg[0]) / (seg[1] - seg[0])) * 100}%`;
  const extras = scene.extra.filter(Boolean).length;
  const pickedLen = picked.reduce((a, i) => a + scene.sections[i][1] - scene.sections[i][0], 0);
  const chosen = sel !== null ? cuts[sel] : undefined;
  const camsAt = (t: number) => scene.cameras.map((_, c) => !!shotOf(scene, c, t));
  const row = (i: number) => {
    const [a, b] = scene.sections[i];
    const cams = scene.cameras.filter((_, c) => scene.sources.some((s) => s.camera === c && s.from < b && s.to > a)).length;
    return (
      <li key={i} className={i === section ? "on" : ""} onClick={() => { setPlaying(false); seek(cuts.find((c) => c.end > a && c.start < b)?.start ?? a); setSel(null); setGone(null); }}>
        <input type="checkbox" checked={picked.includes(i)} aria-label={`Use part ${i + 1}`} onClick={(e) => e.stopPropagation()} onChange={(e) => setPicked((p) => (e.target.checked ? [...p, i].sort((x, y) => x - y) : p.filter((x) => x !== i)))} />
        <span className="mi-name">{scene.extra[i] ? baseName(scene.sources.find((s) => s.camera !== null && s.from >= a - 0.01 && s.from < b)?.path ?? "") : `Part ${i + 1}`}</span>
        <span className="mi-dur">{fmt(b - a)}{cams > 1 ? ` · ${cams} cams` : ""}</span>
      </li>
    );
  };

  return (
    <>
      <aside className="strip media-lists ac-parts" aria-label="Parts of the shoot">
        <section>
          <h2>{open!.name}</h2>
          <button className="link" onClick={close}>Open another…</button>
          <ul className="media-list">{scene.sections.map((_, i) => i).filter((i) => !scene.extra[i]).map(row)}</ul>
          {extras > 0 && (
            <details>
              <summary>{extras} clips not synced</summary>
              <p className="hint-small">Their sound doesn't match the other camera where the timeline puts them, so they are kept apart. Tick any you want added at the end.</p>
              <ul className="media-list">{scene.sections.map((_, i) => i).filter((i) => scene.extra[i]).map(row)}</ul>
            </details>
          )}
        </section>
      </aside>

      <main className="stage ac-stage">
        <div className="tr-player">
          <FitFrame className={`tr-frame ac-frame ${o.tall ? "tall" : ""}`} ratio={o.tall ? 9 / 16 : 16 / 9}>
            {(fw, fh) => (
              <>
                {[0, 1].map((k) => (
                  <video key={k} ref={vids[k]} playsInline preload="auto" className={front === k ? "front" : ""} style={{ objectPosition: `${(cuts[cur]?.focus ?? 0.5) * 100}% 50%` }} onClick={() => plan && setPlaying((p) => !p)} onError={(e) => e.currentTarget.dataset.path && struggles(e.currentTarget.dataset.path)} />
                ))}
                <audio ref={snd} preload="auto" />
                {frame && !playing && <img className="ac-graded" src={frame} alt="" style={{ objectPosition: `${(cuts[cur]?.focus ?? 0.5) * 100}% 50%` }} />}
                {cur >= 0 && lowers.map((l) => <LowerView key={l.id} l={l} t={outOf(T) - outOf(l.at)} w={W} h={H} />)}
                {!!cues.length && caps.tpl && !draft && (
                  <PlaceLayer drawn={caps.tpl.mode === "kinetic" ? caps.blocks : cap.position} onPlace={cap.setPosition} onTap={() => setPlaying((p) => !p)}>
                    <CaptionOverlay clock={() => ({ t: outOf(live.current.T), stopped: !playing })} tpl={caps.tpl} cues={cues} blocks={caps.blocks} vw={W} vh={H} frameW={fw} frameH={fh} scale={cap.scale} position={cap.position} />
                  </PlaceLayer>
                )}
                {cur >= 0 && !draft && scene.cameras.length > 1 && <span className="ac-tag" style={{ background: camColor(cuts[cur].camera) }}>{scene.cameras[cuts[cur].camera]}</span>}
                {draft && <video className="ac-draft" src={draft} controls autoPlay />}
                {(busy || hearing) && (
                  <div className="tr-veil" role="status">
                    <p>{hearing ? (capRun && capRun.percent >= 1 ? `Listening… ${capRun.percent.toFixed(0)}%` : capRun?.latest || "Listening…") : step?.step}</p>
                    <div className="bar"><span style={{ width: hearing ? `${capRun?.percent ?? 0}%` : `${(step?.p ?? 0) * 100}%` }} /></div>
                    <button onClick={() => invoke(hearing ? "media_cancel" : "cut_cancel")}>Stop</button>
                  </div>
                )}
              </>
            )}
          </FitFrame>
          {plan && (
            <div className="etl-tools">
              <button className="primary" onClick={() => { setDraft(null); setPlaying((p) => !p); }}>{playing ? "Pause" : "Play"}</button>
              <button disabled={busy} onClick={preview} title="A quick small render from here, exactly as the export will look and sound">Preview a minute as it will export</button>
              {draft && <button onClick={() => setDraft(null)}>Back to editing</button>}
              <span className="muted small">{fmt(outOf(T))} of {fmt(total)}</span>
            </div>
          )}
          {plan && !draft && <PreviewNote p={light} />}
        </div>

        {plan ? (
          <div className="ac-edit">
            <Timeline
              length={total}
              now={nowOut}
              playing={playing}
              rows={rows}
              marks={plan.removed.map((x, i) => ({ t: outOf(x.start), title: `${x.why}, ${(x.end - x.start).toFixed(1)} s taken out. Click to see or put back.`, on: i === gone, onClick: () => { setPlaying(false); setPick(null); setGone(i); } }))}
              sel={pick}
              onSelect={(p) => {
                setPick(p);
                setGone(null);
                const it = p && rows.find((x) => x.id === p.row)?.items?.find((x) => x.id === p.id);
                if (it && !playing && (nowOut() < it.start || nowOut() >= it.end)) seek(inOf(it.start) + 0.02);
              }}
              onSeek={(t) => seek(Math.min(inOf(t), cuts[cuts.length - 1].end - 0.03))}
              onOpen={(row, id) => { const it = rows.find((x) => x.id === row)?.items?.find((x) => x.id === id); if (it) { seek(inOf(it.start) + 0.01); setPlaying(true); } }}
              onGrab={grab}
              tools={
                gone !== null && plan.removed[gone] ? (
                  <>
                    <span className="small">{plan.removed[gone].why}, {(plan.removed[gone].end - plan.removed[gone].start).toFixed(1)} s</span>
                    <button className="primary" onClick={() => putBack(gone)}>Put it back</button>
                    <button onClick={() => setGone(null)}>Leave it out</button>
                  </>
                ) : (
                  <>
                    {pickedCue !== null || pick?.row === "captions" ? (
                      <>
                        {pickedCue !== null && <input className="tml-text" type="text" aria-label="Caption text" value={cues[pickedCue].text.replace(/\n/g, " ")} onChange={(e) => caps.text(pickedCue, e.target.value)} />}
                        <CaptionTools c={caps} sel={pickedCue} setSel={(i) => setPick(i === null ? null : { row: "captions", id: i })} now={nowOut} />
                      </>
                    ) : pick?.row === "names" ? (
                      <button onClick={deletePicked}>Delete this name</button>
                    ) : (
                      <>
                        {scene.cameras.length > 1 && scene.cameras.map((n, c) => (
                          <button key={c} className={(chosen ?? cuts[cur])?.camera === c ? "on" : ""} aria-pressed={(chosen ?? cuts[cur])?.camera === c} disabled={!camsAt(chosen ? chosen.start + 0.05 : T)[c]} onClick={() => setCamera(c)} title={`Shortcut: ${c + 1}`}><i className="cam" style={{ background: camColor(c) }} />{c + 1}. {n}</button>
                        ))}
                        {scene.cameras.length > 1 && <span className="sep" />}
                        <button onClick={split} title="Shortcut: S">Split here</button>
                        <button onClick={takeOut} disabled={cuts.length < 2} title="Shortcut: Delete">Take out this shot</button>
                        {chosen?.note && <span className="warn-text small">{chosen.note}. Kept because someone is speaking.</span>}
                      </>
                    )}
                    <span className="sep" />
                    <button className="link" disabled={!past.length} onClick={undo}>Undo</button>
                  </>
                )
              }
            />
            <p className="save-hint">Drag captions and names to move them, or pull the edges of any block. Red marks show where something was taken out: click one to put it back.{scene.cameras.length > 1 ? " Press 1 or 2 while it plays to change the camera." : ""}</p>
          </div>
        ) : (
          <div className="ac-edit">
            <div
              className="ac-line"
              role="slider"
              aria-label="Position in this part"
              aria-valuemin={0}
              aria-valuemax={Math.round(seg[1] - seg[0])}
              aria-valuenow={Math.round(T - seg[0])}
              onClick={(e) => {
                const r = e.currentTarget.getBoundingClientRect();
                seek(Math.min(seg[1] - 0.05, seg[0] + ((e.clientX - r.left) / r.width) * (seg[1] - seg[0])));
              }}
            >
              {scene.sources.filter((s) => s.camera !== null && s.from < seg[1] && s.to > seg[0]).map((s, i) => (
                <span key={i} className="ac-src" style={{ left: pct(s.from), width: `${((s.to - s.from) / (seg[1] - seg[0])) * 100}%`, background: camColor(s.camera!), top: `${(s.camera! / scene.cameras.length) * 100}%`, height: `${100 / scene.cameras.length}%` }} />
              ))}
              <span className="etl-head" style={{ left: pct(T) }} />
            </div>
            <div className="ac-key">{scene.cameras.map((n, c) => <span key={c}><i style={{ background: camColor(c) }} />{n}</span>)}</div>
            <p className="save-hint">Tick the parts you want on the left, then press Auto cut on the right.</p>
          </div>
        )}
      </main>

      <section className="panel" aria-label="Timeline settings">
        <div className="group">
          <h2>Auto cut</h2>
          <label className="field"><span>Pace</span>
            <select value={o.pace} onChange={(e) => set("pace", e.target.value)}>
              <option value="calm">Calm (sermons, vows)</option>
              <option value="normal">Normal</option>
              <option value="fast">Fast (dancing, highlights)</option>
            </select>
          </label>
          {scene.cameras.length > 1 && (
            <label className="field"><span>Main camera</span>
              <select value={o.main} onChange={(e) => set("main", +e.target.value)}>
                <option value={-1}>Let JoshGrade choose</option>
                {scene.cameras.map((n, c) => <option key={c} value={c}>{n}</option>)}
              </select>
            </label>
          )}
          <label className="check"><input type="checkbox" checked={o.remove_bad} onChange={(e) => set("remove_bad", e.target.checked)} /> Remove bad scenes</label>
          <label className="check"><input type="checkbox" checked={o.silence} onChange={(e) => set("silence", e.target.checked)} /> Take out long silences in speeches</label>
          <button className="primary wide" disabled={busy || !picked.length} onClick={make}>{plan ? "Cut again" : "Auto cut"}</button>
          <p className="save-hint">
            {picked.length} part{picked.length === 1 ? "" : "s"} ticked, {fmt(pickedLen)} of footage. {pickedLen > 20 * 60 ? "The first time takes a while because every camera has to be watched. After that it is remembered." : ""}
            {plan && plan.removed.length > 0 ? ` ${plan.removed.length} piece${plan.removed.length === 1 ? "" : "s"} taken out.` : ""}
          </p>
        </div>

        {plan && (
          <>
            <EngineGroup c={cap}>
              <button className={`${words ? "" : "primary "}wide`} disabled={hearing || busy || !ready} onClick={makeCaptions}>{hearing ? "Listening…" : words ? "Generate again" : "Generate captions"}</button>
              {words && <p className="save-hint">Generating again replaces the captions, with your changes. Undo brings them back.</p>}
            </EngineGroup>
            {words && <DesignGroup c={cap} />}
          </>
        )}

        <div className="group">
          <h2>Colour</h2>
          {!o.grade && (
            <>
              <button className="wide" onClick={() => set("grade", true)}>Auto colour</button>
              <p className="save-hint">Off until you press it: the preview and the export keep the colours of the original.{scene.cameras.length > 1 ? " It corrects each clip and matches the cameras." : ""}</p>
            </>
          )}
          {o.grade && (
            <>
              <div className="look-chips">{looks.map((l) => <button key={l.id} className={l.id === o.look ? "on" : ""} title={l.description} onClick={() => set("look", l.id)}>{l.name}</button>)}</div>
              <label className="field"><span>Strength: {Math.round(o.strength * 100)}%</span><input type="range" min={0} max={2} step={0.05} value={o.strength} onChange={(e) => set("strength", +e.target.value)} onDoubleClick={() => set("strength", 1)} /></label>
              <label className="field"><span>Vibrance: {o.vibrance > 0 ? "+" : ""}{o.vibrance}</span><input type="range" min={-50} max={60} value={o.vibrance} onChange={(e) => set("vibrance", +e.target.value)} onDoubleClick={() => set("vibrance", 15)} /></label>
              <p className="save-hint">The other cameras are matched to the main one by a face both can see. You see the colour when the video is paused, in the minute preview, and in the export.</p>
              <button className="link" onClick={() => set("grade", false)}>Turn auto colour off</button>
            </>
          )}
        </div>

        <div className="group">
          <h2>Sound</h2>
          <label className="check"><input type="checkbox" checked={o.voice} onChange={(e) => set("voice", e.target.checked)} /> Clean up the voice</label>
          <p className="save-hint">The recorder is used if there is one, otherwise the main camera, so the sound doesn't jump when the picture changes. Turn this off for music and dancing.</p>
        </div>

        {plan && (
          <div className="group">
            <h2>Names (lower thirds)</h2>
            <LowerList list={lowers} set={(l) => { if (l.length !== lowers.length) keepPast(); setLowers(l); setDraft(null); }} now={() => T} clock={(t) => fmt(outOf(t))} show={(l) => { setPlaying(false); seek(l.at + 1.2); }} />
          </div>
        )}

        <div className="group export">
          <h2>Export</h2>
          <div className="btn-row" role="group" aria-label="Shape to preview">
            <button className={!o.tall ? "on" : ""} aria-pressed={!o.tall} onClick={() => set("tall", false)}>See wide</button>
            <button className={o.tall ? "on" : ""} aria-pressed={o.tall} onClick={() => set("tall", true)}>See tall</button>
          </div>
          <label className="check"><input type="checkbox" checked={o.wide} onChange={(e) => set("wide", e.target.checked)} /> Wide 16:9</label>
          <label className="check"><input type="checkbox" checked={o.alsoTall} onChange={(e) => set("alsoTall", e.target.checked)} /> Tall 9:16 (follows the face)</label>
          <button className="primary wide" disabled={!cuts.length || !(o.wide || o.alsoTall)} onClick={exportVideo}>Export video…</button>
          <button className="wide" disabled={!cues.length} onClick={exportSrt}>Save captions (SRT)…</button>
          <button className="wide" disabled={!cuts.length} onClick={exportXml}>Export cut for Premiere / DaVinci…</button>
          <p className="save-hint">The Premiere / DaVinci timeline has the cuts and the sound, without the colour, names and captions. Bring the captions in with the SRT.</p>
        </div>
      </section>
    </>
  );
}
