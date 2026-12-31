import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open as pickPath, save } from "@tauri-apps/plugin-dialog";
import { FitFrame, PreviewNote, empty, give, playUrl, struggles, to, useLight, wantLight, watchPlay } from "./preview";
import { CapStyle, DesignGroup, EngineGroup } from "./CaptionPanel";
import { CaptionOverlay } from "./CaptionOverlay";
import { PlaceLayer } from "./Place";
import { TApi, TRow, TSel, Timeline } from "./Timeline";
import { Bar, EffectControls, EffectsPanel, Media, MediaInfo, ProjectPanel, SourceView, Tool, code } from "./Panels";
import { Carried, Dropped } from "./drag";
import { Fx, Into, crossing, effect, look, loudness, newFx, toOps, transitionName } from "./fx";
import { FilmedIn, useFilmed } from "./Filmed";
import { ExportWindow, Order } from "./ExportWindow";
import { db, toDeliver } from "./deliver";
import { keys } from "./keys";
import { thumbsRest } from "./thumbs";
import { CaptionTools, useCaptions } from "./useCaptions";
import { Cue, Word } from "./captionEdit";
import { saveNow, saved, useKept } from "./work";
import { Lower, LowerList, LowerView, plainLower } from "./Lowers";

type Source = { path: string; info: MediaInfo; camera: number | null; start: number; rate: number; from: number; to: number; /** Put in by hand, not part of the shoot. */ added?: boolean };
export type Scene = { sources: Source[]; cameras: string[]; sections: [number, number][]; extra: boolean[]; missing: string[] };
type Cut = { start: number; end: number; camera: number; focus?: number | null; note?: string | null; fx?: Fx[]; into?: Into };
/** A clip or picture over the video (V2). `at` is a moment on the shared clock, like a name's. */
type Over = { id: number; path: string; info: MediaInfo; from: number; at: number; len: number; fx?: Fx[]; vol: number };
/** Music or another sound (A2). `start` is in the finished video. */
type Track = { id: number; path: string; info: MediaInfo; from: number; start: number; len: number; vol: number; fin: number; fout: number; duck: boolean };
type Removed = { start: number; end: number; why: string };
type Plan = { cuts: Cut[]; removed: Removed[]; main: number };
type Look = { id: string; name: string; description: string };
/** What the Timeline is working on; `words` when it comes with captions already made. */
export type Opened = { scene: Scene; name: string; dir: string; words?: Word[] };
type Snap = { plan: Plan; words: Word[] | undefined; lowers: Lower[]; overs: Over[]; tracks: Track[] };
const ALL_ON = { names: true, captions: true, overs: true, sound: true, music: true };
type Kept = { open: Opened; plan: Plan | null; words?: Word[]; lowers: Lower[]; picked: number[]; o?: Partial<typeof FRESH>; T?: number; overs?: Over[]; tracks?: Track[]; bin?: Media[]; notes?: number[]; lit?: typeof ALL_ON; png?: boolean };
const FRESH = { pace: "normal", remove_bad: true, silence: true, main: -1, tall: false, grade: false, look: "natural", strength: 1, vibrance: 15, voice: true, wide: true, alsoTall: false, /** Volume of the whole tracks A1 and A2, in percent. */ a1: 100, a2: 100 };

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
const EPS = 1e-3;
const isPhoto = (p: string) => /\.(jpe?g|png|webp|bmp|tiff?)$/i.test(p);
const PHOTO_ROOM = 600; // seconds a picture can be stretched to
let lastId = Date.now();
const newId = () => ++lastId;
const kept = () => saved<Kept>("timeline");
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

/** Set a style only when it changes: this runs on every screen refresh. */
const worn = new WeakMap<HTMLElement, Record<string, string>>();
const css = (el: HTMLElement, k: string, v: string) => {
  const w = worn.get(el) ?? {};
  if (w[k] === v) return;
  w[k] = v;
  worn.set(el, w);
  (el.style as unknown as Record<string, string>)[k] = v;
};
const steps = new WeakMap<object, ReturnType<typeof toOps>>();
const opsOf = (x: { fx?: Fx[] }) => {
  let o = steps.get(x);
  if (!o) steps.set(x, (o = toOps(x.fx)));
  return o;
};
/** Everything effects do to one layer (see `Layer`). */
function dress(box: HTMLElement, ops: ReturnType<typeof toOps>, sec: number, len: number, h: number, focus?: number | null) {
  const k = look(ops, sec, len, h);
  const [tone, veil, top, foot] = [...box.children] as HTMLElement[];
  const inner = tone.firstElementChild as HTMLElement;
  css(tone, "filter", k.filter);
  css(tone, "webkitFilter", k.filter);
  const blur = ops.find((o) => o.k === "blur")?.v[0];
  css(tone, "transform", blur ? `scale(${(1 + blur * 5).toFixed(3)})` : "none"); // its soft edge stays outside
  css(inner, "transform", k.transform);
  for (const x of [...inner.children] as HTMLElement[]) {
    css(x, "objectFit", k.fit ? "contain" : "cover");
    css(x, "objectPosition", `${((focus ?? 0.5) * 100).toFixed(1)}% 50%`);
  }
  css(veil, "background", k.over);
  const bar = k.bars ? Math.max(0, (h - box.clientWidth / k.bars) / 2) : 0;
  css(top, "height", `${bar.toFixed(1)}px`);
  css(foot, "height", `${bar.toFixed(1)}px`);
}
/** A picture with room for its effects: colour > movement > the picture itself, then what lies over it. */
const Layer = ({ box, children, cls = "" }: { box: React.RefObject<HTMLDivElement>; children: React.ReactNode; cls?: string }) => (
  <div className={`lay ${cls}`} ref={box}><div className="lay-tone"><div className="lay-in">{children}</div></div><div className="lay-veil" /><div className="lay-bar" /><div className="lay-bar foot" /></div>
);

/** What is taken out, after the shots changed: nothing that is shown, plus what just left. */
function fixRemoved(removed: Removed[], before: Cut[], after: Cut[]): Removed[] {
  const minus = (a: number, b: number, cuts: Cut[]) => {
    const out: [number, number][] = [];
    let t = a;
    for (const c of [...cuts].sort((x, y) => x.start - y.start)) {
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
  // shots can stand in any order, but no moment is shown twice
  const before = Math.max(0, ...cuts.filter((x) => x !== c && x.end <= c.start + EPS).map((x) => x.end));
  const after = Math.min(Infinity, ...cuts.filter((x) => x !== c && x.start >= c.end - EPS).map((x) => x.start));
  if (how === "start") {
    if (p && Math.abs(p.end - c.start) < EPS) return trimShot(sc, cuts, i - 1, "end", d);
    const s = shotOf(sc, c.camera, c.start + 0.02);
    out[i] = { ...c, start: Math.min(c.end - 0.3, Math.max(c.start + d, before, s?.from ?? c.start)) };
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
  out[i] = { ...c, end: Math.max(c.start + 0.3, Math.min(c.end + d, after, s?.to ?? c.end)) };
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
  const sel = pick?.row === "picture" || pick?.row === "sound" ? pick.id : null; // a clip, by its picture or its sound
  const setSel = (i: number | null) => setPick(i === null ? null : { row: "picture", id: i });
  const [gone, setGone] = useState<number | null>(null); // chosen removed part
  const [T, setT] = useState(0); // shared clock
  const [playing, setPlaying] = useState(false);
  const [draft, setDraft] = useState<string | null>(null);
  const [frame, setFrame] = useState<string | null>(null);
  const [overs, setOvers] = useState<Over[]>([]);
  const [tracks, setTracks] = useState<Track[]>([]);
  const [bin, setBin] = useState<Media[]>([]); // files added to the project by hand
  const [notes, setNotes] = useState<number[]>([]); // markers, on the shared clock
  const [lit, setLit] = useState(ALL_ON); // tracks that are seen and heard
  const [png, setPng] = useState(false);
  // the screen: what is in Source, which panels are open, how big they are
  const [source, setSource] = useState<Media | null>(null);
  const [marks, setMarks] = useState<Record<string, [number, number]>>({});
  const [left, setLeft] = useState<"source" | "controls">("source");
  const [low, setLow] = useState<"project" | "effects">("project");
  const [side, setSide] = useState<"cut" | "captions" | "names" | "colour" | "sound" | "export">("cut");
  const [focus, setFocus] = useState<"source" | "edit">("edit"); // where the keys go
  const [big, setBig] = useState(false);
  const [sizes, setSizes] = useState(() => ({ top: 0.54, source: 0.36, low: 0.23, ...(saved<{ sizes?: object }>("layout")?.sizes ?? {}) }));
  useKept("layout", { sizes }, [sizes]);
  const [razor, setRazor] = useState(false);
  const [snapping, setSnapping] = useState(true);
  const [hot, setHot] = useState<{ row: string; id: number } | null>(null);
  const clip = useRef<{ fx: Fx[] } | null>(null); // copied effects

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
      else if (d.videos) scene ? addRef.current(d.videos) : openVideos(d.videos);
    };
    window.addEventListener("jg-open-cut", f);
    return () => window.removeEventListener("jg-open-cut", f);
  }, [openXml, openVideos, scene]);
  const addRef = useRef((_: string[]) => {});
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
    setOvers(k?.overs ?? []);
    setTracks(k?.tracks ?? []);
    setBin(k?.bin ?? []);
    setNotes(k?.notes ?? []);
    setLit({ ...ALL_ON, ...k?.lit });
    setPng(!!k?.png);
    setSource(null);
    setMarks({});
    setLeft("source");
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
  type Now = Omit<Snap, "plan"> & { plan: Plan | null };
  const state = useRef<Now>({ plan, words, lowers, overs, tracks });
  state.current = { plan, words, lowers, overs, tracks };
  const keepPast = (s = state.current) => s.plan && setPast((x) => [...x.slice(-60), { ...s, plan: s.plan! }]);
  // many small changes of one thing (a slider) are one step back
  const tweak = useRef({ what: "", at: 0 });
  const keepOnce = (what: string) => {
    if (tweak.current.what !== what || Date.now() - tweak.current.at > 1500) keepPast();
    tweak.current = { what, at: Date.now() };
  };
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
    setOvers(s.overs);
    setTracks(s.tracks);
    tweak.current.what = "";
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
    let near = -1;
    for (let i = 0; i < cuts.length; i++) {
      if (t >= cuts[i].start && t < cuts[i].end) return starts[i] + t - cuts[i].start;
      if (cuts[i].end <= t && (near < 0 || cuts[i].end > cuts[near].end)) near = i;
    }
    // a moment that was taken out: where the picture before it stops
    return near < 0 ? 0 : starts[near] + cuts[near].end - cuts[near].start;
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
    const hidden: Word[] = [];
    const per: { w: Word; k: number }[][] = runs.map(() => []);
    (words ?? []).forEach((w, k) => {
      const mid = (w.start + w.end) / 2;
      const r = runs.findIndex((r) => mid >= r.a && mid < r.b);
      if (r < 0) hidden.push(w);
      else per[r].push({ w, k });
    });
    let last = -1;
    const outWords = per.flatMap((l, i) => l.map(({ w, k }, j) => {
      // words were taken out, or shots moved, in between: don't run two half sentences into one caption
      const fresh = j === 0 && last >= 0 && k !== last + 1;
      last = k;
      const r = runs[i];
      const f = (t: number) => r.out + Math.min(r.b, Math.max(r.a, t)) - r.a;
      return { ...w, brk: fresh ? 1 : w.brk, start: f(w.start), end: f(w.end), hold: w.hold == null ? w.hold : f(w.hold) };
    }));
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

  // ---------- playing: the sound leads, two layers take turns with the picture
  const vids = [useRef<HTMLVideoElement>(null), useRef<HTMLVideoElement>(null)];
  const lays = [useRef<HTMLDivElement>(null), useRef<HTMLDivElement>(null)];
  const [overLay, overVid, flash] = [useRef<HTMLDivElement>(null), useRef<HTMLVideoElement>(null), useRef<HTMLDivElement>(null)];
  const snd = useRef<HTMLAudioElement>(null);
  const music = useRef(new Map<number, HTMLAudioElement>());
  const live = useRef({ on: 0, T: 0, last: 0, hop: 0, held: 0, ask: 0, /** The shot whose transition the back layer is ready for. */ was: -1, oHop: 0 });
  const shownT = useRef(0);
  const size = useRef<[number, number]>([1, 1]);
  const [front, setFront] = useState(0);
  // the work is kept by itself, so nothing is lost by moving away or closing the app
  useKept("timeline", open && began.current === scene ? { open: { ...open, words: undefined }, plan, words, lowers, overs, tracks, bin, notes, lit, png, picked, o, T: live.current.T, at: Date.now() } : null, [plan, words, lowers, overs, tracks, bin, notes, lit, png, picked, o, playing]);
  const close = async () => {
    setPlaying(false);
    await saveNow();
    setOpen(null);
  };
  const playingNow = useRef(false);
  playingNow.current = playing;
  const load = (v: HTMLVideoElement | HTMLAudioElement, p: string, time: number) => {
    const u = playUrl(p);
    if (v.dataset.url !== u) {
      v.dataset.url = u;
      v.dataset.path = p;
      give(v, u, time);
    } else if (Math.abs(v.currentTime - time) > (playingNow.current ? 0.04 : 0.01)) to(v, time); // paused: exactly this frame
  };
  /** Put a file (video or picture) into a layer. */
  const place = (v: HTMLVideoElement, p: string, time: number) => {
    const img = v.nextElementSibling as HTMLImageElement;
    if (isPhoto(p)) {
      if (v.dataset.photo === p) return;
      if (v.dataset.url) {
        empty(v);
        delete v.dataset.url;
        delete v.dataset.path;
      }
      v.dataset.photo = p;
      img.src = convertFileSrc(p);
      css(img, "display", "block");
      css(v, "display", "none");
    } else {
      if (v.dataset.photo) {
        delete v.dataset.photo;
        css(img, "display", "none");
        css(v, "display", "block");
      }
      load(v, p, time);
    }
  };
  const holds = (v: HTMLVideoElement, p: string) => (v.dataset.photo ?? v.dataset.path) === p;
  const isReady = (v: HTMLVideoElement) => !!v.dataset.photo || (v.readyState >= 2 && !v.seeking);
  /** The picture's own file is also where the sound comes from: one player does both, so nothing can drift. */
  const ownSound = (s: Source, t: number) => soundOf(scene!, main, t) === s;
  const cutAt = (t: number) => cuts.findIndex((c) => t >= c.start - 1e-6 && t < c.end - 1e-6);

  // ---------- effects, transitions and what lies over the video, drawn as the export will
  const paint = (t: number) => {
    const L = live.current;
    const [A, B] = [lays[L.on].current, lays[1 - L.on].current];
    if (!A || !B) return;
    const [w, h] = size.current;
    const i = cutAt(t);
    const c = cuts[i];
    const sec = c ? t - c.start : 0;
    dress(A, c ? opsOf(c) : [], sec, c ? c.end - c.start : 1, h, c?.focus);
    const into = c?.into && sec < c.into.len ? crossing(c.into.kind, Math.min(1, sec / Math.min(c.into.len, c.end - c.start)), w, h) : null;
    const p = into && cuts[i - 1];
    const under = !!p && L.was === i;
    if (p && under) dress(B, opsOf(p), p.end - p.start + sec, p.end - p.start, h, p.focus);
    const at = (el: HTMLElement, x?: { o: number; t: string; c: string }) => {
      css(el, "opacity", String(x ? +x.o.toFixed(3) : 1));
      css(el, "transform", x?.t || "none");
      css(el, "clipPath", x?.c ?? "none");
      css(el, "webkitClipPath", x?.c ?? "none");
    };
    css(A, "visibility", "visible");
    css(A, "zIndex", "1");
    css(B, "zIndex", "0");
    css(B, "visibility", under ? "visible" : "hidden");
    at(A, into?.now);
    if (under) at(B, into?.was);
    if (flash.current) {
      css(flash.current, "opacity", into?.flash ? into.flash.o.toFixed(3) : "0");
      if (into?.flash) css(flash.current, "background", into.flash.c);
    }
  };
  // a player can't go louder than its file: when something is turned up, everything else goes down
  const loudest = useMemo(() => Math.max(1, ...cuts.map((c) => (loudness(opsOf(c), 1e9, 2e9) || 0) * (o.a1 / 100)), ...tracks.map((x) => x.vol * (o.a2 / 100)), ...overs.map((x) => x.vol)), [cuts, tracks, overs, o.a1, o.a2]);
  const heardAt = (v: number) => Math.min(1, Math.max(0, v / loudest));
  const overAt = (u: number) => (lit.overs ? overs.filter((x) => { const a = outOf(x.at); return u >= a - 1e-6 && u < a + x.len; }).pop() : undefined);
  const paintOver = (u: number, run: boolean) => {
    const [box, v] = [overLay.current, overVid.current];
    if (!box || !v) return;
    const now = overAt(u);
    // the next one is made ready a little before it is needed
    const x = now ?? (lit.overs ? overs.find((x) => { const a = outOf(x.at) - u; return a > 0 && a < 3; }) : undefined);
    if (!x) {
      css(box, "visibility", "hidden");
      if (!v.paused) v.pause();
      if (!run && !overs.length && v.dataset.url) { empty(v); delete v.dataset.url; delete v.dataset.path; }
      return;
    }
    const sec = Math.max(0, u - outOf(x.at));
    const want = x.from + sec;
    const L = live.current;
    if (!run || !now || !holds(v, x.path)) place(v, x.path, want);
    else if (!v.dataset.photo && !v.seeking && Math.abs(v.currentTime - want) > 0.3 && performance.now() - L.oHop > 1500) {
      L.oHop = performance.now();
      v.currentTime = want + 0.05;
    }
    if (!v.dataset.photo) {
      v.muted = !x.vol;
      v.volume = heardAt(x.vol);
      if (run && now && v.paused && !v.ended) v.play().catch(() => {});
      else if ((!run || !now) && !v.paused) v.pause();
    }
    css(box, "visibility", now && isReady(v) ? "visible" : now ? box.style.visibility || "hidden" : "hidden");
    dress(box, opsOf(x), sec, x.len, size.current[1]);
  };
  const playTracks = (u: number, run: boolean) => {
    const m = music.current;
    for (const [id, a] of m) if (!tracks.some((x) => x.id === id && u > x.start - 3 && u < x.start + x.len + 1) || !lit.music) {
      empty(a);
      m.delete(id);
    }
    if (!lit.music) return;
    for (const x of tracks) {
      if (u < x.start - 3 || u >= x.start + x.len) { m.get(x.id)?.pause(); continue; }
      let a = m.get(x.id);
      if (!a) {
        if (!run) continue;
        a = new Audio();
        a.preload = "auto";
        a.src = convertFileSrc(x.path);
        m.set(x.id, a);
      }
      const sec = u - x.start;
      const want = x.from + Math.max(0, sec);
      if (!run || sec < 0) { a.pause(); if (a.readyState > 0 && Math.abs(a.currentTime - want) > 0.05) a.currentTime = want; continue; }
      if (a.readyState > 0 && !a.seeking && Math.abs(a.currentTime - want) > 0.25) a.currentTime = want;
      a.volume = heardAt((x.vol * o.a2 / 100) * (x.fin ? Math.min(1, sec / x.fin) : 1) * (x.fout ? Math.min(1, (x.len - sec) / x.fout) : 1));
      if (a.paused && !a.ended) a.play().catch(() => {});
    }
  };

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
    const crossingNow = !!c?.into && i > 0 && t - c.start < c.into.len;
    const swap = () => {
      // through a transition the shot before plays on underneath
      const on = run && crossingNow && t - c.start < 0.25;
      L.was = on ? i : -1;
      if (on) a.muted = true;
      else a.pause();
      a.playbackRate = 1;
      L.on = 1 - L.on;
      setFront(L.on);
    };
    if (!run) {
      a.pause();
      b.pause();
      L.was = -1;
      const photo = isPhoto(s.path);
      const v = photo ? (holds(a, s.path) || !holds(b, s.path) ? a : b) : a.dataset.url === playUrl(s.path) || (!a.dataset.url && !a.dataset.photo) ? a : b;
      v.playbackRate = 1;
      place(v, s.path, want);
      const mine = ++L.ask;
      if (v !== a) {
        // keep the old picture until the new one is there, instead of a black flash
        if (v.dataset.photo || v.readyState >= 2 || (!a.dataset.url && !a.dataset.photo)) swap();
        else return void v.addEventListener("loadeddata", () => { if (L.ask === mine) { swap(); show(L.T, false); } }, { once: true });
      }
      if (crossingNow) {
        const p = cuts[i - 1];
        const ps = shotOf(scene, p.camera, p.end - 0.02);
        const under = vids[1 - L.on].current!;
        if (ps) {
          place(under, ps.path, Math.min(at(ps, p.end) + t - c.start, (ps.info.duration || PHOTO_ROOM) - 0.05));
          L.was = i;
        }
      }
      paint(t);
      return;
    }
    L.ask++;
    const own = ownSound(s, t);
    const off = want - a.currentTime;
    const ops = c ? opsOf(c) : [];
    const vol = lit.sound ? heardAt((c ? loudness(ops, t - c.start, c.end - c.start) : 1) * (o.a1 / 100)) : 0;
    if (holds(a, s.path) && (a.dataset.photo || ((!jump || Math.abs(off) < 0.04) && !(jump && crossingNow)) || (jump && crossingNow && L.was === i))) {
      a.muted = !own || !vol;
      if (own) a.volume = vol;
      else if (snd.current) snd.current.volume = vol;
      if (a.paused && !a.ended && !a.dataset.photo) a.play().catch(() => {});
      if (!own && !a.seeking && !a.dataset.photo) {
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
      if (crossingNow && L.was === i) return; // the layer behind is still on screen
      if (L.was >= 0) {
        L.was = -1;
        b.pause();
      }
      // have the next picture ready behind it, but only just before it is needed
      const n = cuts[i + 1];
      const ns = n && c.end - t < 4 ? shotOf(scene, n.camera, n.start + 0.02) : undefined;
      if (ns && !b.seeking && !(ns === s && Math.abs(n.start - c.end) < EPS && !n.into)) {
        if (!b.paused) b.pause();
        place(b, ns.path, at(ns, n.start));
      }
      return;
    }
    // another picture is needed: the player behind takes over as soon as it has it
    const there = holds(b, s.path) && (!!b.dataset.photo || Math.abs(b.currentTime - want) < (own ? 0.08 : 0.5));
    if (there && isReady(b)) {
      b.muted = !own || !vol;
      if (own) b.volume = vol;
      if (!b.dataset.photo) b.play().catch(() => {});
      swap();
      L.hop = performance.now();
    } else if (jump && holds(a, s.path)) a.currentTime = want;
    else if (!there && !(holds(b, s.path) && b.seeking)) place(b, s.path, own ? want : want + 0.1);
  };
  const seek = (t: number) => {
    live.current.T = t;
    setT(t);
    setDraft(null);
    show(t, false);
    paintOver(outOf(t), false);
    playTracks(outOf(t), false);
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
        paintOver(outOf(L.T), false);
      }
      playTracks(outOf(L.T), false);
      return;
    }
    let raf = 0;
    // from the end, or from something that was taken out: to where it goes on
    if (cutAt(L.T) < 0) L.T = inOf(outOf(L.T));
    if (cutAt(L.T) < 0 || outOf(L.T) > total - 0.06) L.T = cuts[0].start;
    L.last = performance.now();
    L.held = 0;
    let first = true;
    const tick = (now: number) => {
      const dt = Math.min(0.2, (now - L.last) / 1000);
      L.last = now;
      let t = L.T;
      let i = cutAt(t);
      let jump = false;
      if (i < 0) return setPlaying(false);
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
      if (t >= c.end - 1e-3) {
        const n = cuts[i + 1];
        if (!n) {
          L.T = c.end - 0.03;
          setPlaying(false);
          return;
        }
        const ns = shotOf(scene, n.camera, n.start + 0.001);
        if (Math.abs(n.start - c.end) < EPS) {
          // straight on into the next shot
          t = Math.min(Math.max(t, n.start), n.end - 0.01);
          jump = !!n.into || (!!ns && ns !== s && ownSound(ns, t));
        } else {
          t = n.start;
          jump = true;
          const src = soundOf(scene, main, t + 0.001);
          if (snd.current && src && src !== ns) load(snd.current, src.path, at(src, t));
        }
        i++;
      }
      L.T = t;
      // the timeline and captions read the clock themselves; the rest needs it now and then
      const u = outOf(t);
      const name = lit.names && state.current.lowers.some((l) => { const x = u - outOf(l.at); return x > -0.1 && x < l.len + 0.1; });
      if (t < shownT.current || t - shownT.current > (name ? 0.03 : 0.25) || i !== cutAt(shownT.current)) {
        shownT.current = t;
        setT(t);
      }
      show(t, true, jump || first);
      paint(t);
      paintOver(u, true);
      playTracks(u, true);
      first = false;
      raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [playing, visible, scene, plan, turn, overs, tracks, lit, o.a1, o.a2]);
  useEffect(() => {
    thumbsRest(playing || !visible);
  }, [playing, visible]);
  // out of sight: hold no video in memory
  useEffect(() => {
    if (visible) return;
    setPlaying(false);
    setDraft(null);
    for (const r of [...vids, snd, overVid]) if (r.current) {
      empty(r.current);
      delete r.current.dataset.url;
      delete r.current.dataset.path;
    }
    music.current.forEach(empty);
    music.current.clear();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [visible, scene]);
  useEffect(() => watchPlay(() => (visible ? vids[live.current.on].current : null)), [visible]);
  // light copies for what is on screen and the shots after it
  const soonPaths = useMemo(() => {
    if (!scene || !visible) return [];
    const k = Math.max(0, cur);
    const u = outOf(live.current.T);
    return [...new Set([...cuts.slice(k, k + 4).map((c) => shotOf(scene, c.camera, c.start + 0.02)?.path), ...overs.filter((x) => Math.abs(outOf(x.at) - u) < 60).map((x) => x.path)].filter((x): x is string => !!x && !isPhoto(x)))];
  }, [scene, visible, cur, cuts, overs, outOf]);
  useEffect(() => wantLight("timeline", soonPaths), [soonPaths.join("|")]);
  const light = useLight(soonPaths);
  useEffect(() => {
    if (!playing && visible) show(live.current.T, false);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [light.url]);
  // the frame got another size: blur and shapes follow
  const frameIs = (w: number, h: number) => {
    if (size.current[0] === w && size.current[1] === h) return;
    size.current = [w, h];
    requestAnimationFrame(() => { paint(live.current.T); paintOver(outOf(live.current.T), playing); });
  };

  // ---------- colour on the paused picture
  const filmed = useFilmed();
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
  }, [JSON.stringify(grade), filmed, playing, shown?.path, Math.round(fileTime * 10), visible, draft]);

  // ---------- the project, and putting things on the timeline
  const fps = useMemo(() => {
    const i = scene?.sources.find((s) => s.camera !== null && !isPhoto(s.path))?.info;
    const f = i?.fps_num && i.fps_den ? i.fps_num / i.fps_den : 25;
    return f > 1 && f < 61 ? f : 25;
  }, [scene]);
  const items = useMemo<Media[]>(() => {
    const m = new Map<string, Media>();
    for (const s of scene?.sources ?? []) if (!s.added && !m.has(s.path)) m.set(s.path, { path: s.path, info: s.info, kind: s.info.has_video ? "video" : "sound" });
    for (const b of bin) if (!m.has(b.path)) m.set(b.path, b);
    return [...m.values()];
  }, [scene, bin]);
  const usedPaths = useMemo(() => new Set([...cuts.map((c) => (scene ? shotOf(scene, c.camera, c.start + 0.02)?.path : "")), ...overs.map((x) => x.path), ...tracks.map((x) => x.path)]), [scene, cuts, overs, tracks]);
  const addFiles = useCallback(async (paths: string[]) => {
    const got = await invoke<Media[]>("project_media", { paths }).catch(() => []);
    if (!got?.length) return toast(`${paths.length > 1 ? "Those files aren't" : `“${baseName(paths[0])}” isn't`} something JoshGrade can open.`);
    setBin((b) => [...b, ...got.filter((g) => !b.some((x) => x.path === g.path))]);
    setLow("project");
    if (got.length < paths.length) toast(`${paths.length - got.length} of ${paths.length} files couldn't be opened.`);
  }, [toast]);
  addRef.current = addFiles;
  const chooseFiles = async () => {
    const x = ["mp4", "mov", "m4v", "mkv", "avi", "mts", "m2ts", "webm", "mxf", "jpg", "jpeg", "png", "webp", "tif", "tiff", "bmp", "mp3", "wav", "m4a", "aac", "aif", "aiff", "flac", "ogg"];
    const r = await pickPath({ multiple: true, title: "Add clips, pictures or music", filters: [{ name: "Clips, pictures and sound", extensions: [...x, ...x.map((e) => e.toUpperCase())] }] });
    const v = Array.isArray(r) ? r : r ? [r] : [];
    if (v.length) addFiles(v);
  };
  const openSource = (m: Media) => {
    setSource(m);
    setLeft("source");
    setFocus("source");
    setPlaying(false);
  };
  /** Between shots: the rest moves along. `u` = where in the finished video. */
  const insertClip = (m: Media, a: number, b: number, u: number) => {
    if (!scene || !plan || !open) return;
    // the clip gets a stretch of the shared clock of its own, so it can be cut like the rest
    const base = Math.ceil(Math.max(0, ...scene.sections.map((s) => s[1]))) + 10;
    const len = m.kind === "photo" ? PHOTO_ROOM : m.info.duration;
    const src: Source = { path: m.path, info: m.info, camera: main, start: base, rate: 1, from: base, to: base + len, added: true };
    const next: Scene = { ...scene, sources: [...scene.sources, src], sections: [...scene.sections, [base, base + len]], extra: [...scene.extra, true] };
    began.current = next;
    setOpen({ ...open, scene: next });
    const shot: Cut = { start: base + a, end: base + Math.max(a + 0.2, b), camera: main };
    let i = cuts.findIndex((_, k) => u < starts[k] + cuts[k].end - cuts[k].start);
    const list = [...cuts];
    if (i < 0) i = cuts.length;
    else {
      const [c, into] = [cuts[i], u - starts[i]];
      if (into > 0.15 && c.end - c.start - into > 0.15) {
        list.splice(i, 1, { ...c, end: c.start + into }, { ...c, start: c.start + into, into: undefined });
        i++;
      } else if (into > (c.end - c.start) / 2) i++;
    }
    list.splice(i, 0, shot);
    change(list);
    setPlaying(false);
    setPick({ row: "picture", id: i });
    live.current.T = shot.start;
    setT(shot.start);
  };
  const layOver = (m: Media, a: number, b: number, u: number) => {
    keepPast();
    const x: Over = { id: newId(), path: m.path, info: m.info, from: a, at: inOf(Math.min(u, total - 0.1)), len: Math.max(0.2, b - a), vol: 0 };
    setOvers((v) => [...v, x]);
    setDraft(null);
    setPick({ row: "overs", id: x.id });
  };
  const addTrack = (m: Media, a: number, b: number, u: number) => {
    keepPast();
    const len = Math.max(0.2, Math.min(b - a, total - u > 1 ? total - u : b - a));
    const x: Track = { id: newId(), path: m.path, info: m.info, from: a, start: u, len, vol: 0.35, fin: 1, fout: 2, duck: true };
    setTracks((v) => [...v, x]);
    setDraft(null);
    setPick({ row: "music", id: x.id });
    setLeft("controls"); // its loudness is the first thing to set
  };
  const put = (m: Media, how: "insert" | "over" | "music", a: number, b: number, u = Math.min(total, outOf(live.current.T))) => (how === "music" || m.kind === "sound" ? addTrack(m, a, b, u) : how === "over" ? layOver(m, a, b, u) : insertClip(m, a, b, u));
  const partOf = (m: Media): [number, number] => marks[m.path] ?? [0, m.kind === "photo" ? 5 : m.info.duration];

  // ---------- effects
  const chosenOver = pick?.row === "overs" ? overs.find((x) => x.id === pick.id) : undefined;
  const chosenTrack = pick?.row === "music" ? tracks.find((x) => x.id === pick.id) : undefined;
  const onShot = chosenOver ? -1 : (sel ?? (pick?.row === "music" ? -1 : cur));
  const fxNow = chosenOver ? (chosenOver.fx ?? []) : (cuts[onShot]?.fx ?? []);
  const setFx = (fx: Fx[], what: string, where: { over?: number; shot?: number } = { over: chosenOver?.id, shot: onShot }) => {
    keepOnce(`fx${where.over ?? where.shot}${what}`);
    setDraft(null);
    if (where.over !== undefined) setOvers((v) => v.map((x) => (x.id === where.over ? { ...x, fx } : x)));
    else setPlan((p) => p && { ...p, cuts: p.cuts.map((c, i) => (i === where.shot ? { ...c, fx } : c)) });
  };
  /** The volume of one clip, or of every clip, in percent. */
  const withVol = (fx: Fx[] | undefined, v: number): Fx[] => [...(fx ?? []).filter((f) => f.id !== "volume"), ...(v === 100 ? [] : [{ id: "volume", p: { vol: v } }])];
  const volOf = (c?: { fx?: Fx[] }) => (c?.fx?.find((f) => f.id === "volume" && !f.off)?.p.vol ?? 100);
  const setVol = (i: number | "all", v: number) => {
    const n = Math.round(Math.min(200, Math.max(0, v)));
    if (i === "all") keepPast();
    else keepOnce(`fx${i}volume.vol`);
    setDraft(null);
    setPlan((p) => p && { ...p, cuts: p.cuts.map((c, k) => (i === "all" || k === i ? { ...c, fx: withVol(c.fx, n) } : c)) });
  };
  const setInto = (i: number, into: Into | null, what: string) => {
    keepOnce(`into${i}${what}`);
    setDraft(null);
    setPlan((p) => p && { ...p, cuts: p.cuts.map((c, k) => (k === i ? { ...c, into: into ? { ...into, len: Math.min(into.len, c.end - c.start) } : undefined } : c)) });
  };
  const useEffectOn = (l: { kind: "effect" | "transition"; id: string }, where?: { over?: number; shot?: number }) => {
    const w = where ?? { over: chosenOver?.id, shot: onShot };
    if (l.kind === "transition") {
      if (w.over !== undefined || !cuts[w.shot ?? -1]) return toast("Transitions go between the clips on V1. Drop one where two clips meet.");
      setInto(w.shot!, { kind: l.id, len: Math.min(0.8, (cuts[w.shot!].end - cuts[w.shot!].start) / 2) }, l.id);
      setPick({ row: "picture", id: w.shot! });
    } else {
      if (w.over !== undefined && effect(l.id)?.sound) return toast("Sound effects go on the clips on V1.");
      const had = w.over !== undefined ? (overs.find((x) => x.id === w.over)?.fx ?? []) : cuts[w.shot ?? -1]?.fx;
      if (!had && !cuts[w.shot ?? -1]) return toast("Choose a clip on the timeline first.");
      if (!had?.some((f) => f.id === l.id)) setFx([...(had ?? []), newFx(l.id)], l.id, w);
      setPick(w.over !== undefined ? { row: "overs", id: w.over } : { row: "picture", id: w.shot! });
    }
    setLeft("controls");
  };

  // ---------- things carried from a panel and let go somewhere
  const api = useRef<TApi | null>(null);
  const under = (x: number, y: number) => {
    const el = document.elementFromPoint(x, y);
    const row = el?.closest<HTMLElement>(".tml-row")?.dataset.row;
    const it = el?.closest<HTMLElement>(".tml-item");
    return { row, id: it ? Number(it.dataset.id) : undefined, tml: !!el?.closest(".tml-box"), screen: !!el?.closest(".ac-frame"), source: !!el?.closest(".mon.source") };
  };
  const dropped = useRef((_: Dropped) => {});
  dropped.current = ({ load: l, x, y }) => {
    setHot(null);
    const at = under(x, y);
    const u = at.tml ? Math.min(total, api.current?.timeAt(x) ?? 0) : outOf(live.current.T);
    if (l.kind === "media") {
      const m = items.find((i) => i.path === l.path);
      if (!m) return;
      if (at.source) return openSource(m);
      if (!at.tml && !at.screen) return;
      const [a, b] = partOf(m);
      return put(m, at.row === "music" ? "music" : ["overs", "names", "captions"].includes(at.row ?? "") ? "over" : "insert", a, b, u);
    }
    if (at.screen) return useEffectOn(l, l.kind === "transition" ? { shot: cur } : undefined);
    if (at.id === undefined || !(at.row === "picture" || at.row === "sound" || at.row === "overs")) return at.tml ? toast("Drop it on a clip.") : undefined;
    if (at.row === "overs") return useEffectOn(l, { over: at.id });
    const c = cuts[at.id];
    // a transition goes to the end that is nearest
    const late = l.kind === "transition" && u - starts[at.id] > (c.end - c.start) / 2 && !!cuts[at.id + 1];
    useEffectOn(l, { shot: at.id + (late ? 1 : 0) });
  };
  useEffect(() => {
    if (!visible) return;
    const d = (e: Event) => dropped.current((e as CustomEvent<Dropped>).detail);
    const c = (e: Event) => {
      const h = (e as CustomEvent<Dropped | null>).detail;
      const at = h && under(h.x, h.y);
      setHot(at && at.id !== undefined && at.row && h.load.kind !== "media" ? { row: at.row, id: at.id } : null);
    };
    window.addEventListener("jg-drop", d);
    window.addEventListener("jg-carry", c);
    return () => {
      window.removeEventListener("jg-drop", d);
      window.removeEventListener("jg-carry", c);
    };
  }, [visible]);
  // changes that don't move the playhead still show at once
  useEffect(() => {
    if (!visible || playing || !scene) return;
    show(live.current.T, false);
    paint(live.current.T);
    paintOver(outOf(live.current.T), false);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [plan, overs, lit, front, o.tall, frame]);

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
  /** Cut a block in two at `u` in the finished video. */
  const splitAt = (row: string, id: number, u: number) => {
    if (row === "picture" || row === "sound") {
      const c = cuts[id];
      const t = c.start + u - starts[id];
      if (t - c.start < 0.1 || c.end - t < 0.1) return;
      change([...cuts.slice(0, id), { ...c, end: t }, { ...c, start: t, into: undefined }, ...cuts.slice(id + 1)]);
      setSel(id + 1);
    } else if (row === "captions") caps.split(id, u);
    else if (row === "overs") {
      const x = overs.find((x) => x.id === id)!;
      const d = u - outOf(x.at);
      if (d < 0.1 || x.len - d < 0.1) return;
      keepPast();
      setOvers((v) => v.flatMap((y) => (y.id === id ? [{ ...y, len: d }, { ...y, id: newId(), at: inOf(u), from: isPhoto(y.path) ? y.from : y.from + d, len: y.len - d }] : [y])));
    } else if (row === "music") {
      const x = tracks.find((x) => x.id === id)!;
      const d = u - x.start;
      if (d < 0.1 || x.len - d < 0.1) return;
      keepPast();
      setTracks((v) => v.flatMap((y) => (y.id === id ? [{ ...y, len: d, fout: 0 }, { ...y, id: newId(), start: u, from: y.from + d, len: y.len - d, fin: 0 }] : [y])));
    }
  };
  const split = () => {
    const u = outOf(live.current.T);
    if (pick?.row === "overs" || pick?.row === "music") splitAt(pick.row, pick.id, u);
    else if (cur >= 0) splitAt("picture", cur, starts[cur] + live.current.T - cuts[cur].start);
  };
  const deletePicked = () => {
    if (pickedCue !== null) {
      caps.remove(pickedCue);
      setPick(null);
    } else if (pick?.row === "names") {
      keepPast();
      setLowers((l) => l.filter((x) => x.id !== pick.id));
      setPick(null);
    } else if (pick?.row === "overs" || pick?.row === "music") {
      keepPast();
      if (pick.row === "overs") setOvers((v) => v.filter((x) => x.id !== pick.id));
      else setTracks((v) => v.filter((x) => x.id !== pick.id));
      setPick(null);
      setDraft(null);
    } else takeOut();
  };
  /** A clip that was put in by hand simply goes; it isn't something taken out of the shoot. */
  const wasAdded = (c: { camera?: number; start: number }) => !!scene?.sources.some((x) => x.added && c.start >= x.from - EPS && c.start < x.to);
  const takeOut = () => {
    const i = sel ?? cur;
    const c = cuts[i];
    if (!c || !plan || cuts.length < 2) return;
    change(cuts.filter((_, j) => j !== i), wasAdded(c) ? plan.removed : [...plan.removed, { start: c.start, end: c.end, why: "Taken out by you" }].sort((a, b) => a.start - b.start));
    setSel(null);
    setPlaying(false);
    seek(cuts[i + 1]?.start ?? cuts[i - 1].start);
  };
  const putBack = (k: number) => {
    if (!plan || !scene) return;
    const r = plan.removed[k];
    const cam = [main, ...scene.cameras.map((_, i) => i)].find((c) => shotOf(scene, c, r.start + 0.05) && shotOf(scene, c, r.end - 0.05));
    if (cam === undefined) return toast("No camera was recording for all of that part.");
    // where it came from: after the shot that ends there, or before the one that begins there
    const after = cuts.findIndex((c) => Math.abs(c.end - r.start) < 0.05);
    const before = cuts.findIndex((c) => Math.abs(c.start - r.end) < 0.05);
    const next = cuts.findIndex((c) => c.start > r.start);
    const i = after >= 0 ? after + 1 : before >= 0 ? before : next >= 0 ? next : cuts.length;
    change([...cuts.slice(0, i), { start: r.start, end: r.end, camera: cam }, ...cuts.slice(i)], plan.removed.filter((_, j) => j !== k));
    setGone(null);
    setPlaying(false);
    seek(r.start);
  };
  /** Move along the finished video. */
  const hop = (d: number) => seek(Math.min(inOf(Math.max(0, outOf(live.current.T) + d)), cuts.length ? cuts[cuts.length - 1].end - 0.03 : Infinity) || 0);
  /** To the edit before or after. */
  const edge = (way: 1 | -1) => {
    const u = outOf(live.current.T);
    const all = [...new Set([0, ...starts, ...overs.flatMap((x) => [outOf(x.at), outOf(x.at) + x.len])])].sort((a, b) => a - b);
    const x = way > 0 ? all.find((a) => a > u + 0.03) : [...all].reverse().find((a) => a < u - 0.03);
    if (x === undefined) return way > 0 && seek(cuts[cuts.length - 1].end - 0.03);
    const i = starts.findIndex((a) => Math.abs(a - x) < 1e-6);
    seek(i >= 0 ? cuts[i].start : inOf(x));
  };
  const note = () => {
    const t = live.current.T;
    setNotes((n) => (n.some((x) => Math.abs(x - t) < 0.05) ? n.filter((x) => Math.abs(x - t) >= 0.05) : [...n, t]));
  };
  useEffect(() => {
    if (!visible || !plan) return;
    const k = (e: KeyboardEvent) => {
      const el = e.target as HTMLElement;
      if (["TEXTAREA", "SELECT"].includes(el.tagName) || (el.tagName === "INPUT" && !["checkbox", "range"].includes((el as HTMLInputElement).type))) return;
      if ((e.metaKey || e.ctrlKey) && e.key === "z") return e.preventDefault(), undo();
      if ((e.metaKey || e.ctrlKey) && e.key === "k") return e.preventDefault(), split();
      if (pickedCue !== null && e.altKey && (e.key === "ArrowLeft" || e.key === "ArrowRight")) return e.preventDefault(), caps.grab(pickedCue, "move", e.key === "ArrowLeft" ? -0.04 : 0.04, true);
      if (e.metaKey || e.ctrlKey || e.altKey) return;
      if (e.key === "Delete" || e.key === "Backspace") return deletePicked();
      if (e.key === "`") return setBig((b) => !b);
      if (e.key === "Escape" && razor) return setRazor(false);
      if ((e.key === "[" || e.key === "]") && cuts[onShot]) {
        // one decibel down or up, as in Premiere
        const k = 10 ** ((e.key === "[" ? -1 : 1) / 20);
        if (chosenTrack) return keepOnce(`track${chosenTrack.id}vol`), setDraft(null), setTracks((v) => v.map((x) => (x.id === chosenTrack.id ? { ...x, vol: Math.min(2, x.vol * k) } : x)));
        const v = volOf(cuts[onShot]);
        return setVol(onShot, e.key === "[" ? Math.min(v - 1, v * k) : Math.max(v + 1, v * k));
      }
      if (e.key === "v") return setRazor(false);
      if (e.key === "c") return setRazor(true);
      if (focus === "source" && source && left === "source" && !big) return; // these belong to the Source screen
      if (e.key === " " || e.key === "l" || e.key === "k") {
        e.preventDefault();
        setDraft(null);
        setPlaying((p) => (e.key === " " ? !p : e.key === "l"));
      } else if (/^[1-9]$/.test(e.key) && scene && +e.key <= scene.cameras.length) setCamera(+e.key - 1);
      else if (e.key === "s") pickedCue !== null ? caps.split(pickedCue, outOf(live.current.T)) : split();
      else if (e.key === "m") note();
      else if (e.key === "j") hop(-2);
      else if ((e.key === "ArrowLeft" || e.key === "ArrowRight") && !(e.target as HTMLElement).closest?.("input")) e.preventDefault(), hop(((e.key === "ArrowLeft" ? -1 : 1) * (e.shiftKey ? 5 : 1)) / fps);
      else if (e.key === "ArrowUp" || e.key === "ArrowDown") e.preventDefault(), edge(e.key === "ArrowUp" ? -1 : 1);
      else if (e.key === "Home") seek(cuts[0].start);
      else if (e.key === "End") seek(cuts[cuts.length - 1].end - 0.03);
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
  const spec = async (list: Cut[], tall: boolean, base = 0) => {
    const late = <X extends { from: number }>(x: X & { len: number }, start: number, photo = false) => {
      // what began before this piece comes in where it is by now
      const gone = Math.max(0, -start);
      return { ...x, start: Math.max(0, start), from: photo ? x.from : x.from + gone, len: x.len - gone };
    };
    return {
      cuts: list.map((c) => ({ ...c, ops: toOps(c.fx) })), main, tall, voice: o.voice, levels: [lit.sound ? o.a1 / 100 : 0, o.a2 / 100],
      captions: lit.captions ? await captionsFor(tall, base) : null,
      lowers: lit.names ? lowers.filter((l) => l.name.trim()).map((l) => plainLower(l, outOf(l.at) - base)).filter((l) => l.start + l.len > 0) : [],
      overs: lit.overs ? overs.map((x) => { const { fx, ...r } = late(x, outOf(x.at) - base, isPhoto(x.path)); return { ...r, ops: toOps(fx) }; }).filter((x) => x.len > 0.04) : [],
      tracks: lit.music ? tracks.map((x) => { const r = late(x, x.start - base); return { ...r, fade_in: r.start > 0 || x.start === base ? x.fin : 0, fade_out: x.fout }; }).filter((x) => x.len > 0.05) : [],
    };
  };
  const preview = async () => {
    if (!scene || !cuts.length) return;
    // a minute from here is enough to judge sound, colour and names
    const list: Cut[] = [];
    let left = 60;
    const T = live.current.T;
    for (const [k, c] of cuts.entries()) {
      if (k < cur || (k === cur && c.end <= T + 0.05) || left <= 0.2) continue;
      const s = k === cur ? T : c.start;
      const e = Math.min(c.end, s + left);
      list.push({ ...c, start: s, end: e, into: k === cur ? undefined : c.into });
      left -= e - s;
    }
    setPlaying(false);
    setBusy(true);
    setStep({ step: "Making the preview…", p: 0 });
    try {
      setDraft(convertFileSrc(await invoke<string>("cut_draft", { scene, spec: await spec(list.length ? list : cuts.slice(0, 1), o.tall, list.length ? starts[cur] + list[0].start - cuts[cur].start : 0), grade })));
    } catch (e) {
      if (!/cancel/i.test(String(e))) toast(`Couldn't make the preview: ${e}`);
    }
    setBusy(false);
    setStep(null);
  };
  // ---------- export
  const [asking, setAsking] = useState(false);
  const lead = scene?.sources.find((x) => x.camera === main && !isPhoto(x.path))?.info ?? scene?.sources.find((x) => x.camera !== null && !isPhoto(x.path))?.info;
  /** The same sizes as `size` in crates/media-core/src/multicam.rs. */
  const sizeOf = (short: number, shape: "wide" | "tall"): [number, number] => {
    const big = Math.max(lead?.width ?? 1920, lead?.height ?? 1080);
    const s = short || (big >= 3840 ? 2160 : big >= 1900 ? 1080 : 720);
    const l = Math.round((s * 16) / 9 / 2) * 2;
    return shape === "wide" ? [l, s] : short ? [s, l] : [Math.min(1080, s), Math.min(1920, l)];
  };
  /** The clips of a stretch of the finished video. */
  const between = (a: number, b: number) => cuts.flatMap((c, i): Cut[] => {
    const [x, y] = [Math.max(a, starts[i]), Math.min(b, starts[i] + c.end - c.start)];
    return y - x < 0.03 ? [] : [{ ...c, start: c.start + x - starts[i], end: c.start + y - starts[i], into: x > starts[i] + EPS ? undefined : c.into }];
  });
  const exportNow = async (e: Order): Promise<boolean> => {
    if (!scene || !open) return false;
    const [a, b] = e.part ?? [0, total];
    const list = e.part ? between(a, b) : cuts;
    if (!list.length) return toast("There is nothing in that part."), false;
    const [wide, tall] = [e.choice.shape !== "tall", e.choice.shape !== "wide"];
    const text = async (t: boolean) => (e.burn ? await captionsFor(t, a) : null);
    try {
      const main = await spec(list, false, a);
      const srt = e.srt ? ((await captionsFor(false, a))?.cues ?? []).filter((c) => c.start < b - a).map((c) => ({ ...c, end: Math.min(c.end, b - a) })) : null;
      await invoke("job_autocut", { scene, spec: { ...main, captions: wide ? await text(false) : null, deliver: toDeliver(e.choice) }, grade, shape: { wide, tall, tall_captions: tall ? await text(true) : null }, srt, outDir: e.dir, name: e.name });
      return true;
    } catch (x) {
      toast(String(x));
      return false;
    }
  };
  useEffect(() => {
    if (!visible) return;
    const f = (e: Event) => {
      if (!cuts.length) return;
      e.preventDefault();
      setPlaying(false);
      setAsking(true);
    };
    window.addEventListener("jg-export", f);
    return () => window.removeEventListener("jg-export", f);
  }, [visible, cuts.length]);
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
    const dest = await save({ title: "Save the timeline for Premiere / DaVinci", defaultPath: `${open.dir}/${open.name} cut.xml`, filters: [{ name: "XML timeline", extensions: ["xml"] }] });
    if (!dest) return;
    try {
      await invoke("cut_save_xml", { scene, spec: await spec(cuts, false), name: open.name, dest });
      toast("Timeline saved. In Premiere: File › Import. In DaVinci Resolve: File › Import › Timeline.", dest);
    } catch (e) {
      toast(`Couldn't save the timeline: ${e}`);
    }
  };
  const toPremiere = async () => {
    if (!scene || !open) return;
    const dir = await pickPath({ directory: true, title: "Where should the Premiere folder go?", defaultPath: open.dir });
    if (typeof dir !== "string") return;
    try {
      await invoke("job_premiere", { scene, spec: await spec(cuts, false), png, outDir: dir, name: open.name });
      toast(`Making the folder “${open.name} for Premiere”. Follow it in Jobs (bottom left). Then in Premiere: File › Import, and choose the .xml inside it.`);
    } catch (e) {
      toast(String(e));
    }
  };

  const last = useMemo(() => (scene ? null : kept()), [scene]);
  const nowOut = useCallback(() => outOf(live.current.T), [outOf]);
  const rows = useMemo<TRow[]>(() => {
    if (!scene || !plan) return [];
    const many = scene.cameras.length > 1;
    const eye = (k: keyof typeof ALL_ON) => ({ on: lit[k], set: (on: boolean) => { setDraft(null); setLit((l) => ({ ...l, [k]: on })); }, kind: "eye" as const });
    return [
      { id: "names", tag: "V4", label: "Names", height: 26, shown: eye("names"), hint: "Double-click to add a name", items: lowers.map((l) => ({ id: l.id, start: outOf(l.at), end: Math.min(total, outOf(l.at) + l.len), text: l.name || "Name", color: "#7a5a2c" })),
        onAdd: (t) => { keepPast(); const id = newId(); setLowers((x) => [...x, { ...(x[x.length - 1] ?? { design: "box", side: "left", color: "#D8402F", len: 5, scale: 1 }), id, name: "", role: "", at: inOf(t) } as Lower]); setPick({ row: "names", id }); setSide("names"); } },
      { id: "captions", tag: "V3", label: "Captions", height: 32, shown: eye("captions"), hint: words ? "No words here" : "Captions, on the right, then Generate captions", items: cues.map((c, i) => ({ id: i, start: c.start, end: c.end, text: c.text.replace(/\n/g, " ") })), onAdd: words ? (t) => setPick({ row: "captions", id: caps.add(t) }) : undefined },
      { id: "overs", tag: "V2", label: "Over", height: 50, shown: eye("overs"), hint: "Drop a clip or picture here to lay it over the video", items: overs.map((x) => ({ id: x.id, start: outOf(x.at), end: Math.min(total, outOf(x.at) + x.len), text: baseName(x.path), color: "#4b5f86", fx: !!x.fx?.length, pics: { path: x.path, from: x.from, still: isPhoto(x.path) } })) },
      { id: "picture", tag: "V1", label: many ? "Cameras" : "Video", height: 66, items: cuts.map((c, i) => {
        const x = shotOf(scene, c.camera, c.start + 0.02);
        return { id: i, start: starts[i], end: starts[i] + c.end - c.start, text: many && !x?.added ? scene.cameras[c.camera] : baseName(x?.path ?? ""), color: x?.added ? "#5b6b5a" : camColor(c.camera), flag: !!c.note, fx: !!c.fx?.some((f) => f.id !== "volume"), into: c.into ? { name: transitionName(c.into.kind), len: c.into.len } : undefined, pics: x ? { path: x.path, from: at(x, c.start), still: isPhoto(x.path) } : undefined, title: `${(c.end - c.start).toFixed(1)} s${c.note ? `. ${c.note}` : ""}` };
      }) },
      { id: "sound", tag: "A1", label: "Sound", height: 56, shown: { ...eye("sound"), kind: "sound" }, levels: { perSec: 10, data: sound, vol: o.a1 / 100 }, items: cuts.map((c, i) => ({ id: i, start: starts[i], end: starts[i] + c.end - c.start, fixed: true, vol: volOf(c) / 100, title: "The sound of this clip" })) },
      { id: "music", tag: "A2", label: "Music", height: 32, shown: { ...eye("music"), kind: "sound" }, hint: "Drop music here", items: tracks.map((x) => ({ id: x.id, start: x.start, end: Math.min(total, x.start + x.len), text: baseName(x.path), color: "#3f7a58", vol: x.vol })) },
    ];
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [scene, plan, lowers, overs, tracks, lit, cues, starts, sound, outOf, inOf, total, !!words, o.a1]);
  const held = useRef<{ plan: Plan; lowers: Lower[]; overs: Over[]; tracks: Track[] } | null>(null);
  const grab = (row: string, id: number, how: "move" | "start" | "end", d: number, done: boolean) => {
    if (!scene || !plan) return;
    if (row === "captions") return caps.grab(id, how, d, done);
    const from = (held.current ??= { plan, lowers, overs, tracks });
    if (done) held.current = null;
    if (row === "names") {
      const l = from.lowers.find((x) => x.id === id);
      if (!l) return;
      const u = outOf(l.at);
      const s = how === "end" ? u : Math.max(0, Math.min(u + d, how === "start" ? u + l.len - 1 : total - 1));
      if (done) keepPast({ ...state.current, lowers: from.lowers });
      setLowers(from.lowers.map((x) => (x.id !== id ? x : { ...x, at: how === "end" ? l.at : inOf(s), len: how === "move" ? l.len : how === "end" ? Math.max(1, l.len + d) : l.len + u - s })));
      setDraft(null);
    } else if (row === "overs") {
      const x = from.overs.find((x) => x.id === id);
      if (!x) return;
      const photo = isPhoto(x.path);
      const u = outOf(x.at);
      const most = photo ? Infinity : x.info.duration;
      let y = x;
      if (how === "move") y = { ...x, at: inOf(Math.max(0, Math.min(u + d, total - 0.2))) };
      else if (how === "end") y = { ...x, len: Math.max(0.2, Math.min(x.len + d, most - x.from)) };
      else {
        const k = Math.max(photo ? -u : -Math.min(u, x.from), Math.min(d, x.len - 0.2));
        y = { ...x, at: inOf(u + k), from: photo ? x.from : x.from + k, len: x.len - k };
      }
      if (done) keepPast({ ...state.current, overs: from.overs });
      setOvers(from.overs.map((z) => (z === x ? y : z)));
      setDraft(null);
    } else if (row === "music") {
      const x = from.tracks.find((x) => x.id === id);
      if (!x) return;
      let y = x;
      if (how === "move") y = { ...x, start: Math.max(0, Math.min(x.start + d, total - 0.2)) };
      else if (how === "end") y = { ...x, len: Math.max(0.2, Math.min(x.len + d, x.info.duration - x.from)) };
      else {
        const k = Math.max(-Math.min(x.start, x.from), Math.min(d, x.len - 0.2));
        y = { ...x, start: x.start + k, from: x.from + k, len: x.len - k };
      }
      if (done) keepPast({ ...state.current, tracks: from.tracks });
      setTracks(from.tracks.map((z) => (z === x ? y : z)));
      setDraft(null);
    } else if (row === "picture" && how === "move") {
      // to another place in the order: before the first shot whose middle its beginning hasn't passed
      const c = from.plan.cuts[id];
      const rest = from.plan.cuts.filter((_, i) => i !== id);
      const head = from.plan.cuts.slice(0, id).reduce((a, x) => a + x.end - x.start, 0) + d;
      let [t, k] = [0, 0];
      while (k < rest.length && t + (rest[k].end - rest[k].start) / 2 < head) t += rest[k].end - rest[k].start, k++;
      const next = [...rest.slice(0, k), c, ...rest.slice(k)];
      if (done && k !== id) change(next, undefined, from.plan);
      else setPlan(k === id ? from.plan : { ...from.plan, cuts: next });
      setPick({ row: "picture", id: k });
    } else if (row === "picture") {
      const next = trimShot(scene, from.plan.cuts, id, how as "start" | "end", d);
      const out = fixRemoved(from.plan.removed, from.plan.cuts, next).filter((r) => !wasAdded(r));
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
        <section className="panel" aria-label="Timeline"><div className="group"><h2>How it works</h2><ol className="howto"><li>Open one video, or a synced timeline with your cameras.</li><li>Press <strong>Auto cut</strong>, or cut it yourself.</li><li>Add clips, pictures and music under Project, and drag them onto the timeline.</li><li>Drag effects and transitions onto your clips.</li><li>Press <strong>Generate captions</strong> and choose a design.</li><li>Export the video, or a folder that opens in Premiere Pro.</li></ol></div></section>
      </>
    );

  // ================================================================ open
  const whole = section >= 0 ? scene.sections[section] : scene.sections[picked[0] ?? 0];
  const seg = whole;
  const pct = (t: number) => `${((t - seg[0]) / (seg[1] - seg[0])) * 100}%`;
  const added = (i: number) => scene.sources.some((x) => x.added && x.from >= scene.sections[i][0] - EPS && x.to <= scene.sections[i][1] + EPS);
  const shoot = scene.sections.map((_, i) => i).filter((i) => !scene.extra[i]);
  const extras = scene.sections.map((_, i) => i).filter((i) => scene.extra[i] && !added(i));
  const pickedLen = picked.reduce((a, i) => a + scene.sections[i][1] - scene.sections[i][0], 0);
  const chosen = sel !== null ? cuts[sel] : undefined;
  // a camera films everything the same way; what was put in by hand stands for itself
  const filmedOf = (() => {
    if (chosenOver) return isPhoto(chosenOver.path) ? null : { paths: [chosenOver.path], what: "the clip on V2" };
    const c = chosen ?? cuts[cur];
    const s = c && shotOf(scene, c.camera, c.start + 0.02);
    if (!s || isPhoto(s.path)) return null;
    return s.added ? { paths: [s.path], what: "this clip" } : { paths: [...new Set([s.path, ...scene.sources.filter((x) => x.camera === s.camera && !x.added && !isPhoto(x.path)).map((x) => x.path)])], what: scene.cameras.length > 1 ? scene.cameras[c.camera] : "this video" };
  })();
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
    <main className={`nle ${big ? "big" : ""}`} style={{ gridTemplateRows: big ? "minmax(0,1fr)" : `${sizes.top * 100}% 7px minmax(0,1fr)` }}>
      <Carried />
      {asking && lead && (
        <ExportWindow
          ask={{ from: "timeline", name: `${open!.name}_cut`, dir: open!.dir, source: { w: lead.width || 1920, h: lead.height || 1080, fps: [lead.fps_num || 25, lead.fps_den || 1] }, sizeOf, length: total, shapes: o.tall ? "tall" : "wide", captions: cues.length ? { on: lit.captions } : undefined, now: nowOut }}
          onClose={() => setAsking(false)}
          onExport={exportNow}
        />
      )}
      <div className="nle-top">
        <div className="nle-mons" style={{ gridTemplateColumns: big ? "minmax(0,1fr)" : `${sizes.source * 100}% 7px minmax(0,1fr)` }}>
          <section className={`mon source ${focus === "source" ? "focus" : ""}`} aria-label="Source" onPointerDown={() => setFocus("source")}>
            <div className="ptabs" role="tablist" aria-label="Source and effect controls">
              <button role="tab" aria-selected={left === "source"} className={left === "source" ? "on" : ""} onClick={() => setLeft("source")}>Source{source ? `: ${baseName(source.path)}` : ""}</button>
              <button role="tab" aria-selected={left === "controls"} className={left === "controls" ? "on" : ""} onClick={() => setLeft("controls")}>Effect controls</button>
            </div>
            <div className="mon-body" hidden={left !== "source"}>
              <SourceView item={source} mark={source ? marks[source.path] : undefined} setMark={(m) => source && setMarks((x) => { const y = { ...x }; if (m) y[source.path] = m; else delete y[source.path]; return y; })} live={visible && left === "source" && !big} fps={fps} active={focus === "source" && left === "source"} onPut={(how, a, b) => source && put(source, how, a, b)} />
            </div>
            {left === "controls" && (
              <div className="mon-body">
                {chosenTrack ? (
                  <TrackControls x={chosenTrack} set={(p, what) => { keepOnce(`track${chosenTrack.id}${what}`); setDraft(null); setTracks((v) => v.map((x) => (x.id === chosenTrack.id ? { ...x, ...p } : x))); }} />
                ) : (
                  <EffectControls
                    name={chosenOver ? baseName(chosenOver.path) : cuts[onShot] ? `${baseName(shotOf(scene, cuts[onShot].camera, cuts[onShot].start + 0.02)?.path ?? "")}, clip ${onShot + 1}` : null}
                    fx={fxNow} set={(f, w) => setFx(f, w)} into={chosenOver ? undefined : (cuts[onShot]?.into ?? null)} setInto={(x, w) => setInto(onShot, x, w)}
                    picture sound={!chosenOver} canCopy={fxNow.length > 0} soundFirst={pick?.row === "sound"}
                    soundMore={cuts.length > 1 && <button className="wide" disabled={cuts.every((c) => volOf(c) === volOf(cuts[onShot]))} onClick={() => setVol("all", volOf(cuts[onShot]))}>This volume on all {cuts.length} clips</button>}
                    onCopy={() => { clip.current = { fx: fxNow }; setFocus("edit"); toast("Effects copied. Choose another clip and press Paste."); }}
                    onPaste={clip.current ? () => setFx(clip.current!.fx, "paste") : undefined}
                    onAll={chosenOver ? undefined : () => { keepPast(); setPlan((p) => p && { ...p, cuts: p.cuts.map((c) => ({ ...c, fx: fxNow })) }); toast(`The same effects are now on all ${cuts.length} clips. Undo brings the old ones back.`); }}
                  />
                )}
                {chosenOver?.info.has_audio && <label className="fx-row own-sound"><span>Its own sound</span><input type="range" min={0} max={150} value={Math.round(chosenOver.vol * 100)} aria-label="Its own sound" onChange={(e) => { keepOnce(`ovol${chosenOver.id}`); setDraft(null); setOvers((v) => v.map((x) => (x.id === chosenOver.id ? { ...x, vol: +e.target.value / 100 } : x))); }} /><output>{Math.round(chosenOver.vol * 100)}%</output></label>}
              </div>
            )}
          </section>
          <Bar dir="x" size={sizes.source} set={(v) => setSizes((s) => ({ ...s, source: v }))} min={0.2} max={0.65} />
          <section className={`mon program ${focus === "edit" ? "focus" : ""}`} aria-label="Program" onPointerDown={() => setFocus("edit")}>
            <div className="ptabs"><span className="on">Program: {open!.name}</span><button className="link" onClick={close}>Open another…</button></div>
            <div className="mon-body">
              <FitFrame className={`tr-frame ac-frame ${o.tall ? "tall" : ""}`} ratio={o.tall ? 9 / 16 : 16 / 9}>
                {(fw, fh) => {
                  frameIs(fw, fh);
                  return (
                    <>
                      <div className="ac-stack" onClick={() => plan && setPlaying((p) => !p)}>
                        {[0, 1].map((k) => (
                          <Layer key={k} box={lays[k]}>
                            <video ref={vids[k]} playsInline preload="auto" className={front === k ? "front" : ""} onError={(e) => e.currentTarget.dataset.path && struggles(e.currentTarget.dataset.path)} />
                            <img alt="" style={{ display: "none" }} />
                            {frame && !playing && front === k && <img className="ac-graded" src={frame} alt="" />}
                          </Layer>
                        ))}
                        <div className="ac-flash" ref={flash} />
                        <Layer box={overLay} cls="over"><video ref={overVid} playsInline preload="auto" muted /><img alt="" style={{ display: "none" }} /></Layer>
                      </div>
                      <audio ref={snd} preload="auto" />
                      {cur >= 0 && lit.names && lowers.map((l) => <LowerView key={l.id} l={l} t={outOf(T) - outOf(l.at)} w={W} h={H} />)}
                      {!!cues.length && lit.captions && caps.tpl && !draft && (
                        <PlaceLayer drawn={caps.tpl.mode === "kinetic" ? caps.blocks : cap.position} onPlace={cap.setPosition} onTap={() => setPlaying((p) => !p)}>
                          <CaptionOverlay clock={() => ({ t: outOf(live.current.T), stopped: !playing && side === "captions" })} tpl={caps.tpl} cues={cues} blocks={caps.blocks} vw={W} vh={H} frameW={fw} frameH={fh} scale={cap.scale} position={cap.position} />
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
                  );
                }}
              </FitFrame>
              {plan && !draft && <PreviewNote p={light} />}
              {plan ? (
                <div className="mon-tools etl-tools">
                  <span className="mon-code">{code(outOf(T), fps)}</span>
                  <span className="mon-mid">
                    <Tool n="marker" label="Marker here (M)" onClick={note} />
                    <Tool n="back" label="Edit before (↑)" onClick={() => edge(-1)} />
                    <Tool n="frameback" label="One picture back (←)" onClick={() => hop(-1 / fps)} />
                    <Tool n={playing ? "pause" : "play"} label={playing ? "Pause" : "Play"} onClick={() => { setDraft(null); setPlaying((p) => !p); }} />
                    <Tool n="framenext" label="One picture on (→)" onClick={() => hop(1 / fps)} />
                    <Tool n="next" label="Edit after (↓)" onClick={() => edge(1)} />
                    <Tool n="big" label="Only this screen, large (`)" on={big} onClick={() => setBig((b) => !b)} />
                  </span>
                  <span className="mon-code dim">{code(total, fps)}</span>
                </div>
              ) : <div className="mon-tools"><span className="mon-code">{code(T - whole[0], fps)}</span></div>}
              {draft && <button className="ac-back" onClick={() => setDraft(null)}>Back to editing</button>}
            </div>
          </section>
        </div>

        <section className="nle-side" aria-label="Timeline settings">
          <div className="ptabs" role="tablist" aria-label="Settings">
            {([["cut", "Cut"], ["captions", "Captions"], ["names", "Names"], ["colour", "Colour"], ["sound", "Sound"], ["export", "Export"]] as const).map(([id, n]) => <button key={id} role="tab" aria-selected={side === id} className={side === id ? "on" : ""} onClick={() => setSide(id)}>{n}</button>)}
          </div>
          <div className="panel nle-panel">
            {side === "cut" && (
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
                  {plan && (cuts.some(wasAdded) || cuts.some((c) => c.fx?.length || c.into)) ? " Cutting again starts from the shoot, without the clips and effects you added to it. Undo brings them back." : ""}
                </p>
              </div>
            )}
            {side === "captions" && (plan ? (
              <>
                <EngineGroup c={cap}>
                  <button className={`${words ? "" : "primary "}wide`} disabled={hearing || busy || !ready} onClick={makeCaptions}>{hearing ? "Listening…" : words ? "Generate again" : "Generate captions"}</button>
                  {words && <p className="save-hint">Generating again replaces the captions, with your changes. Undo brings them back.</p>}
                </EngineGroup>
                {words && <DesignGroup c={cap} />}
              </>
            ) : <p className="save-hint pad">Cut the video first, then make its captions here.</p>)}
            {side === "names" && (plan ? (
              <div className="group">
                <h2>Names (lower thirds)</h2>
                <LowerList list={lowers} set={(l) => { if (l.length !== lowers.length) keepPast(); setLowers(l); setDraft(null); }} now={() => T} clock={(t) => fmt(outOf(t))} show={(l) => { setPlaying(false); seek(l.at + 1.2); }} />
              </div>
            ) : <p className="save-hint pad">Cut the video first, then add names here.</p>)}
            {side === "colour" && (
              <div className="group">
                <h2>Colour</h2>
                {filmedOf && <FilmedIn {...filmedOf} />}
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
                    <p className="save-hint">{scene.cameras.length > 1 ? "The other cameras are matched to the main one by a face both can see. " : ""}You see the colour when the video is paused, in the minute preview, and in the export.</p>
                    <button className="link" onClick={() => set("grade", false)}>Turn auto colour off</button>
                  </>
                )}
                <p className="save-hint">For one clip only, use the colour effects in the Effects panel.</p>
              </div>
            )}
            {side === "sound" && (
              <div className="group">
                <h2>Sound</h2>
                <label className="check"><input type="checkbox" checked={o.voice} onChange={(e) => set("voice", e.target.checked)} /> Clean up the voice</label>
                <p className="save-hint">The recorder is used if there is one, otherwise the main camera, so the sound doesn't jump when the picture changes. Turn this off for music and dancing.</p>
                <h3>Volume</h3>
                {([["a1", "Voice, A1"], ["a2", "Music, A2"]] as const).map(([k, n]) => (
                  <label key={k} className="fx-row"><span>{n}</span><input type="range" min={0} max={200} value={o[k]} aria-label={`Volume of ${n}`} onChange={(e) => { setDraft(null); set(k, +e.target.value); }} onDoubleClick={() => set(k, 100)} /><output>{o[k]}%</output></label>
                ))}
                <p className="save-hint">These change the whole track. For one clip, click its sound on A1 and pull its line up or down.</p>
                <h3>Music</h3>
                <button className="wide" onClick={chooseFiles}>Add music…</button>
                <p className="save-hint">Music lies on its own track (A2) and goes down by itself while someone speaks. You hear that in the preview minute and the export.</p>
              </div>
            )}
            {side === "export" && (
              <>
                <div className="group export">
                  <h2>Video</h2>
                  <div className="btn-row" role="group" aria-label="Shape to preview">
                    <button className={!o.tall ? "on" : ""} aria-pressed={!o.tall} onClick={() => set("tall", false)}>See wide</button>
                    <button className={o.tall ? "on" : ""} aria-pressed={o.tall} onClick={() => set("tall", true)}>See tall</button>
                  </div>
                  <button className="wide" disabled={busy || !cuts.length} onClick={preview} title="A quick small render from here, exactly as the export will look and sound">Preview a minute as it will export</button>
                  <button className="primary wide" disabled={!cuts.length} onClick={() => { setPlaying(false); setAsking(true); }}>Export…</button>
                  <p className="save-hint">Choose the kind of file, size, quality and sound, or the sound alone. Shortcut: {keys("E")}</p>
                </div>
                <div className="group export">
                  <h2>Continue in Premiere Pro</h2>
                  <button className="wide" disabled={!cuts.length} onClick={toPremiere}>Make a Premiere folder…</button>
                  <p className="save-hint">A timeline with your clips, music, captions and names already in place. The captions keep their design: they are a see-through video on their own track. The text is there too, as SRT.</p>
                  <label className="check"><input type="checkbox" checked={png} onChange={(e) => setPng(e.target.checked)} /> PNG video (bigger files)</label>
                  <p className="save-hint">Tick this only if Premiere shows the captions on black. Effects, transitions and auto colour stay in JoshGrade: export the video if you need those.</p>
                  <div className="btn-row">
                    <button disabled={!cues.length} onClick={exportSrt}>Captions (SRT)…</button>
                    <button disabled={!cuts.length} onClick={exportXml}>Timeline (XML)…</button>
                  </div>
                </div>
              </>
            )}
          </div>
        </section>
      </div>

      {!big && <Bar dir="y" size={sizes.top} set={(v) => setSizes((s) => ({ ...s, top: v }))} min={0.3} max={0.75} />}

      <div className="nle-low" hidden={big} style={{ gridTemplateColumns: `${sizes.low * 100}% 7px minmax(0,1fr)` }}>
        <aside className="nle-lib" aria-label="Project and effects">
          <div className="ptabs" role="tablist" aria-label="Project and effects">
            <button role="tab" aria-selected={low === "project"} className={low === "project" ? "on" : ""} onClick={() => setLow("project")}>Project</button>
            <button role="tab" aria-selected={low === "effects"} className={low === "effects" ? "on" : ""} onClick={() => setLow("effects")}>Effects</button>
          </div>
          {low === "effects" ? <EffectsPanel onUse={(l) => useEffectOn(l)} /> : (
            <ProjectPanel items={items} current={source?.path} used={(p) => usedPaths.has(p) || !bin.some((b) => b.path === p)} onOpen={openSource} onAdd={chooseFiles} onRemove={(p) => { setBin((b) => b.filter((x) => x.path !== p)); if (source?.path === p) setSource(null); }}>
              {(shoot.length > 1 || extras.length > 0) && (
                <section className="ac-parts">
                  <h3>Parts of the shoot</h3>
                  <ul className="media-list">{shoot.map(row)}</ul>
                  {extras.length > 0 && (
                    <details>
                      <summary>{extras.length} clips not synced</summary>
                      <p className="hint-small">Their sound doesn't match the other camera where the timeline puts them, so they are kept apart. Tick any you want added at the end.</p>
                      <ul className="media-list">{extras.map(row)}</ul>
                    </details>
                  )}
                </section>
              )}
            </ProjectPanel>
          )}
        </aside>
        <Bar dir="x" size={sizes.low} set={(v) => setSizes((s) => ({ ...s, low: v }))} min={0.14} max={0.45} />
        <section className="nle-line" aria-label="Timeline" onPointerDown={() => setFocus("edit")}>
          {plan ? (
            <>
              <div className="nle-toolbox" role="toolbar" aria-label="Tools" aria-orientation="vertical">
                <Tool n="select" label="Choose and move (V)" on={!razor} onClick={() => setRazor(false)} />
                <Tool n="cut" label="Cutting tool: click a clip to cut it there (C)" on={razor} onClick={() => setRazor(true)} />
                <Tool n="magnet" label="Blocks catch on edges" on={snapping} onClick={() => setSnapping((x) => !x)} />
                <Tool n="undo" label="Undo" disabled={!past.length} onClick={undo} />
              </div>
              <Timeline
                length={total}
                now={nowOut}
                playing={playing}
                rows={rows}
                razor={razor}
                onRazor={splitAt}
                snapping={snapping}
                notes={notes.map(outOf)}
                onNote={(i) => setNotes((n) => n.filter((_, j) => j !== i))}
                api={api}
                hot={hot}
                marks={plan.removed.map((x, i) => ({ t: outOf(x.start), title: `${x.why}, ${(x.end - x.start).toFixed(1)} s taken out. Click to see or put back.`, on: i === gone, onClick: () => { setPlaying(false); setPick(null); setGone(i); } }))}
                sel={pick}
                onSelect={(p) => {
                  setPick(p);
                  setGone(null);
                  const it = p && rows.find((x) => x.id === p.row)?.items?.find((x) => x.id === p.id);
                  if (it && !playing && (nowOut() < it.start || nowOut() >= it.end)) seek(p.row === "picture" || p.row === "sound" ? cuts[p.id].start + 0.02 : inOf(it.start) + 0.02);
                }}
                onSeek={(t) => seek(Math.min(inOf(t), t > total - 0.03 ? cuts[cuts.length - 1].end - 0.03 : Infinity))}
                onOpen={(row, id) => {
                  if (row === "picture" || row === "sound" || row === "overs" || row === "music") return setLeft("controls");
                  const it = rows.find((x) => x.id === row)?.items?.find((x) => x.id === id);
                  if (it) { seek(inOf(it.start) + 0.01); setPlaying(true); }
                }}
                onGrab={grab}
                onVolume={(row, id, vol) => {
                  if (row === "sound") return setVol(id, vol * 100);
                  keepOnce(`track${id}vol`);
                  setDraft(null);
                  setTracks((v) => v.map((x) => (x.id === id ? { ...x, vol } : x)));
                }}
                tools={
                  gone !== null && plan.removed[gone] ? (
                    <>
                      <span className="small">{plan.removed[gone].why}, {(plan.removed[gone].end - plan.removed[gone].start).toFixed(1)} s</span>
                      <button className="primary" onClick={() => putBack(gone)}>Put it back</button>
                      <button onClick={() => setGone(null)}>Leave it out</button>
                    </>
                  ) : pickedCue !== null || pick?.row === "captions" ? (
                    <>
                      {pickedCue !== null && <input key={pickedCue} className="tml-text" type="text" aria-label="Caption text" autoFocus={cues[pickedCue].text === "New caption"} onFocus={(e) => e.target.value === "New caption" && e.target.select()} value={cues[pickedCue].text.replace(/\n/g, " ")} onChange={(e) => caps.text(pickedCue, e.target.value)} />}
                      <CaptionTools c={caps} sel={pickedCue} setSel={(i) => setPick(i === null ? null : { row: "captions", id: i })} now={nowOut} />
                    </>
                  ) : pick?.row === "names" ? (
                    <button onClick={deletePicked}>Delete this name</button>
                  ) : pick?.row === "sound" && chosen ? (
                    <>
                      <label className="tml-loud"><span>Volume of this clip</span><input type="range" min={0} max={200} value={volOf(chosen)} aria-label="Volume of this clip" onChange={(e) => setVol(sel!, +e.target.value)} onDoubleClick={() => setVol(sel!, 100)} /><output>{volOf(chosen)}%, {db(volOf(chosen) / 100)}</output></label>
                      <button disabled={cuts.length < 2 || cuts.every((c) => volOf(c) === volOf(chosen))} onClick={() => { setVol("all", volOf(chosen)); toast(`All ${cuts.length} clips are at ${volOf(chosen)}% now. Undo brings the old volumes back.`); }}>Same on all clips</button>
                      <button onClick={() => setVol(sel!, volOf(chosen) ? 0 : 100)}>{volOf(chosen) ? "Silence it" : "Sound on"}</button>
                      <span className="sep" />
                      <button onClick={split} title="Shortcut: S">Split here</button>
                    </>
                  ) : chosenOver || chosenTrack ? (
                    <>
                      {chosenTrack && <label className="tml-loud"><span>Volume</span><input type="range" min={0} max={200} value={Math.round(chosenTrack.vol * 100)} aria-label="Volume of this sound" onChange={(e) => { keepOnce(`track${chosenTrack.id}vol`); setDraft(null); const vol = +e.target.value / 100; setTracks((v) => v.map((x) => (x.id === chosenTrack.id ? { ...x, vol } : x))); }} /><output>{Math.round(chosenTrack.vol * 100)}%, {db(chosenTrack.vol)}</output></label>}
                      <button onClick={split} title="Shortcut: S">Split here</button>
                      <button onClick={deletePicked} title="Shortcut: Delete">{chosenOver ? "Remove this layer" : "Remove this sound"}</button>
                    </>
                  ) : (
                    <>
                      {scene.cameras.length > 1 && scene.cameras.map((n, c) => (
                        <button key={c} className={(chosen ?? cuts[cur])?.camera === c ? "on" : ""} aria-pressed={(chosen ?? cuts[cur])?.camera === c} disabled={!camsAt(chosen ? chosen.start + 0.05 : T)[c]} onClick={() => setCamera(c)} title={`Shortcut: ${c + 1}`}><i className="cam" style={{ background: camColor(c) }} />{n}</button>
                      ))}
                      {scene.cameras.length > 1 && <span className="sep" />}
                      <button onClick={split} title="Shortcut: S">Split here</button>
                      <button onClick={takeOut} disabled={cuts.length < 2} title="Shortcut: Delete">Take out this shot</button>
                      {chosen?.note && <span className="warn-text small">{chosen.note}. Kept because someone is speaking.</span>}
                    </>
                  )
                }
              />
            </>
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
                  <span key={i} className="ac-src" style={{ left: pct(s.from), width: `${((s.to - s.from) / (seg[1] - seg[0])) * 100}%`, background: camColor(s.camera!), top: `${(s.camera! / scene.cameras.length) * 100}%`, height: `${100 / scene.cameras.length}%` }} title={baseName(s.path)} />
                ))}
                <span className="etl-head" style={{ left: pct(T) }} />
              </div>
              <div className="ac-key">{scene.cameras.map((n, c) => <span key={c}><i style={{ background: camColor(c) }} />{n}</span>)}</div>
              <p className="save-hint">Tick the parts you want in Project, on the left, then press Auto cut under Cut, on the right.</p>
            </div>
          )}
        </section>
      </div>
    </main>
  );
}

/** Music and other sounds on A2. */
function TrackControls({ x, set }: { x: Track; set: (p: Partial<Track>, what: string) => void }) {
  const row = (name: string, k: "vol" | "fin" | "fout", max: number, by: number, unit: string) => (
    <label className="fx-row"><span>{name}</span><input type="range" min={0} max={max} step={by === 100 ? 1 : 0.1} value={x[k] * by} aria-label={name} onChange={(e) => set({ [k]: +e.target.value / by }, k)} /><output>{+(x[k] * by).toFixed(1)}{unit}</output></label>
  );
  return (
    <div className="fxc">
      <div className="fxc-top"><strong title={x.path}>{baseName(x.path)}</strong></div>
      <div className="pj-scroll"><section><h3>Sound</h3>
        {row("Volume", "vol", 200, 100, "%")}{row("Fades in", "fin", 8, 1, " s")}{row("Fades out", "fout", 8, 1, " s")}
        <label className="check"><input type="checkbox" checked={x.duck} onChange={(e) => set({ duck: e.target.checked }, "duck")} /> Goes down while someone speaks (in the export)</label>
      </section></div>
    </div>
  );
}
