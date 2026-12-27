import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open as pickPath, save } from "@tauri-apps/plugin-dialog";
import { FitFrame } from "./preview";
import { Lower, LowerList, LowerView, plainLower } from "./Lowers";

type MediaInfo = { path: string; duration: number; has_video: boolean; has_audio: boolean };
type Source = { path: string; info: MediaInfo; camera: number | null; start: number; rate: number; from: number; to: number };
export type Scene = { sources: Source[]; cameras: string[]; sections: [number, number][]; extra: boolean[]; missing: string[] };
type Cut = { start: number; end: number; camera: number; focus?: number | null; note?: string | null };
type Removed = { start: number; end: number; why: string };
type Plan = { cuts: Cut[]; removed: Removed[]; main: number };
type Look = { id: string; name: string; description: string };
type Opened = { scene: Scene; name: string; dir: string };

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
const PAGE = 5 * 60;

const at = (s: Source, t: number) => Math.max(0, (t - s.start) * s.rate);
const shotOf = (sc: Scene, cam: number, t: number) => sc.sources.find((s) => s.camera === cam && t >= s.from - 1e-6 && t < s.to - 1e-6);
/** Same choice as the export: the recorder, else the main camera, else any camera. */
const soundOf = (sc: Scene, main: number, t: number) => {
  const has = (s: Source) => s.info.has_audio && t >= s.from - 1e-6 && t < s.to - 1e-6;
  return sc.sources.find((s) => s.camera === null && has(s)) ?? sc.sources.find((s) => s.camera === main && has(s)) ?? sc.sources.find(has);
};

export function AutoCutTab({ open, setOpen, synced, toSync, toast, visible }: {
  open: Opened | null;
  setOpen: (o: Opened | null) => void;
  /** Use what the Sync tab just lined up (null = nothing synced yet). */
  synced: (() => void) | null;
  toSync: () => void;
  toast: (text: string, reveal?: string) => void;
  visible: boolean;
}) {
  const [step, setStep] = useState<{ step: string; p: number } | null>(null);
  const [busy, setBusy] = useState(false);
  const [need, setNeed] = useState<{ path: string; clips: number } | null>(null); // XML opened, clips not found
  const [plan, setPlan] = useState<Plan | null>(null);
  const [past, setPast] = useState<Plan[]>([]);
  const [picked, setPicked] = useState<number[]>([]);
  const [o, setO] = useState({ pace: "normal", remove_bad: true, silence: true, main: -1, tall: false, grade: true, look: "natural", strength: 1, vibrance: 15, voice: true, wide: true, alsoTall: false });
  const set = <K extends keyof typeof o>(k: K, v: (typeof o)[K]) => setO((p) => ({ ...p, [k]: v }));
  const [lowers, setLowers] = useState<Lower[]>([]);
  const [looks, setLooks] = useState<Look[]>([]);
  const [sel, setSel] = useState<number | null>(null); // chosen shot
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
  useEffect(() => {
    const f = (e: Event) => openXml((e as CustomEvent<string>).detail);
    window.addEventListener("jg-open-xml", f);
    return () => window.removeEventListener("jg-open-xml", f);
  }, [openXml]);
  const chooseXml = async () => {
    const r = await pickPath({ multiple: false, title: "Choose the synced timeline", filters: [{ name: "XML timeline", extensions: ["xml", "XML"] }] });
    if (typeof r === "string") openXml(r);
  };
  const chooseFolder = async () => {
    const r = await pickPath({ directory: true, title: "Where are the clips?" });
    if (typeof r === "string" && need) openXml(need.path, r);
  };

  useEffect(() => {
    setPlan(null);
    setPast([]);
    setLowers([]);
    setSel(null);
    setGone(null);
    setDraft(null);
    if (!scene) return;
    const ok = scene.sections.map((_, i) => i).filter((i) => !scene.extra[i]);
    const use = ok.length ? ok : scene.sections.map((_, i) => i);
    const len = use.reduce((a, i) => a + scene.sections[i][1] - scene.sections[i][0], 0);
    // a whole wedding takes a long time to watch: begin with what fits in about 45 minutes
    let room = LONG;
    const start = use.filter((i) => (room -= scene.sections[i][1] - scene.sections[i][0]) > 0);
    setPicked(len > LONG && start.length ? start : use);
    setT(scene.sections[use[0]]?.[0] ?? 0);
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
        if (plan) setPast((x) => [...x, plan]);
        setPlan(p);
        setSel(null);
        setGone(null);
        setT(p.cuts[0].start);
      }
    } catch (e) {
      if (!/cancel/i.test(String(e))) toast(`Couldn't make the cut: ${e}`);
    }
    setBusy(false);
    setStep(null);
  };
  const change = (cuts: Cut[], removed?: Removed[]) => {
    if (!plan || !scene) return;
    setPast((x) => [...x.slice(-60), plan]);
    const next = { ...plan, cuts, removed: removed ?? plan.removed };
    setPlan(next);
    setDraft(null);
    invoke<Cut[]>("cut_describe", { scene, cuts }).then((c) => c?.length === cuts.length && setPlan((p) => (p === next ? { ...p, cuts: c } : p))).catch(() => {});
  };
  const undo = () => {
    if (!past.length) return;
    setPlan(past[past.length - 1]);
    setPast((x) => x.slice(0, -1));
    setSel(null);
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
  const cur = cuts.findIndex((c) => T >= c.start - 1e-6 && T < c.end - 1e-6);
  const section = scene?.sections.findIndex(([a, b]) => T >= a - 0.01 && T <= b + 0.01) ?? -1;

  // ---------- playing: the sound leads, two players take turns with the picture
  const vids = [useRef<HTMLVideoElement>(null), useRef<HTMLVideoElement>(null)];
  const snd = useRef<HTMLAudioElement>(null);
  const live = useRef({ on: 0, T: 0, last: 0, light: {} as Record<string, string>, asked: new Set<string>() });
  const [front, setFront] = useState(0);
  const urlOf = (p: string) => convertFileSrc(live.current.light[p] ?? p);
  const lighten = (p: string | undefined) => {
    // the built-in player can't show this file: make a light copy once
    if (!p || live.current.asked.has(p)) return;
    live.current.asked.add(p);
    toast(`Making a light copy of ${baseName(p)} so it can play here.`);
    invoke<{ src: string }>("preview_source", { path: p }).then((s) => { if (s?.src && s.src !== p) live.current.light[p] = s.src; }).catch(() => {});
  };
  const load = (v: HTMLVideoElement | HTMLAudioElement, p: string, time: number) => {
    const u = urlOf(p);
    if (v.dataset.url !== u) {
      v.dataset.url = u;
      v.dataset.path = p;
      v.src = u;
      v.currentTime = time;
    } else if (Math.abs(v.currentTime - time) > 0.09 && !v.seeking) v.currentTime = time;
  };
  const show = (t: number, run: boolean) => {
    if (!scene) return;
    const i = cuts.findIndex((c) => t >= c.start - 1e-6 && t < c.end - 1e-6);
    const c = cuts[i];
    const s = c ? shotOf(scene, c.camera, t) : scene.sources.find((x) => x.camera !== null && t >= x.from && t < x.to);
    if (!s) return;
    const L = live.current;
    const [a, b] = [vids[L.on].current, vids[1 - L.on].current];
    if (!a || !b) return;
    const want = at(s, t);
    const have = a.dataset.path === s.path && a.dataset.url === urlOf(s.path) && Math.abs(a.currentTime - want) < 0.6;
    if (have) {
      if (!run) load(a, s.path, want);
      // let small differences be: seeking while playing is what makes a player stutter
      else if (Math.abs(a.currentTime - want) > 0.2 && !a.seeking) a.currentTime = want + 0.05;
      if (run && a.paused) a.play().catch(() => {});
      if (!run && !a.paused) a.pause();
      // get the next shot ready behind it
      const n = cuts[i + 1];
      const ns = n && shotOf(scene, n.camera, n.start + 0.02);
      if (run && ns) {
        if (!b.paused) b.pause();
        load(b, ns.path, at(ns, n.start));
      }
    } else {
      const ready = b.dataset.path === s.path && Math.abs(b.currentTime - want) < 0.6 && b.readyState >= 2;
      load(b, s.path, ready && run ? b.currentTime : want);
      if (run) b.play().catch(() => {});
      if (ready || !a.dataset.path || !run) {
        a.pause();
        L.on = 1 - L.on;
        setFront(L.on);
      }
    }
  };
  const seek = (t: number) => {
    live.current.T = t;
    setT(t);
    setDraft(null);
    show(t, playing);
    if (snd.current && scene) {
      const s = soundOf(scene, main, t + 0.001);
      if (s) load(snd.current, s.path, at(s, t));
    }
  };
  useEffect(() => {
    if (!playing || !visible || !scene || !cuts.length) {
      vids.forEach((v) => v.current?.pause());
      snd.current?.pause();
      if (scene && visible) show(T, false);
      return;
    }
    let raf = 0;
    const L = live.current;
    L.T = cuts.some((c) => T < c.end - 0.05) ? T : cuts[0].start;
    L.last = performance.now();
    const tick = (now: number) => {
      const a = snd.current;
      const dt = Math.min(0.2, (now - L.last) / 1000);
      L.last = now;
      let t = L.T + dt;
      const s = soundOf(scene, main, t);
      const inShot = cuts.find((c) => t >= c.start - 1e-6 && t < c.end - 1e-6);
      if (!inShot) {
        const n = cuts.find((c) => c.start > t - 0.02);
        if (!n) {
          setPlaying(false);
          return;
        }
        t = n.start;
        const ns = soundOf(scene, main, t + 0.001);
        if (a && ns) {
          load(a, ns.path, at(ns, t));
          a.play().catch(() => {});
        }
      } else if (a && s) {
        if (a.dataset.path !== s.path) {
          load(a, s.path, at(s, t));
          a.play().catch(() => {});
        } else if (!a.paused && !a.seeking && a.readyState >= 2) {
          const heard = s.start + a.currentTime / s.rate;
          if (Math.abs(heard - t) < 0.5) t = Math.max(L.T, heard);
          else a.currentTime = at(s, t);
        } else if (a.paused) a.play().catch(() => {});
      } else a?.pause();
      L.T = t;
      setT(t);
      show(t, true);
      raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [playing, visible, scene, plan]);
  useEffect(() => {
    if (!playing && visible) show(T, false);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [plan, scene, visible]);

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
      if (["INPUT", "TEXTAREA", "SELECT"].includes(el.tagName)) return;
      if ((e.metaKey || e.ctrlKey) && e.key === "z") return e.preventDefault(), undo();
      if (e.metaKey || e.ctrlKey || e.altKey) return;
      if (e.key === " ") {
        e.preventDefault();
        setDraft(null);
        setPlaying((p) => !p);
      } else if (/^[1-9]$/.test(e.key) && scene && +e.key <= scene.cameras.length) setCamera(+e.key - 1);
      else if (e.key === "s") split();
      else if (e.key === "Delete" || e.key === "Backspace") takeOut();
    };
    window.addEventListener("keydown", k);
    return () => window.removeEventListener("keydown", k);
  });

  // ---------- results
  const spec = (list: Cut[], tall: boolean) => {
    const base = list.length ? outOf(list[0].start) : 0;
    return {
      cuts: list, main, tall, voice: o.voice,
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
      setDraft(convertFileSrc(await invoke<string>("cut_draft", { scene, spec: spec(list.length ? list : cuts.slice(0, 1), o.tall), grade })));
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
      await invoke("job_autocut", { scene, spec: spec(cuts, false), grade, shape: { wide: o.wide, tall: o.alsoTall }, outDir: dir, name: `${open.name}_cut` });
      toast("Exporting in the background. Follow it in Jobs (bottom left).");
    } catch (e) {
      toast(String(e));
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

  // ================================================================ nothing open yet
  if (!scene)
    return (
      <>
        <aside className="strip media-lists" aria-label="Parts of the shoot"><section><h2>Parts</h2><p className="hint-small">The parts of your shoot show here once a synced timeline is open.</p></section></aside>
        <main className="stage">
          <div className="empty">
            <div className="empty-frame">
              <h1>{need ? "Where are the clips?" : "Cut your synced cameras"}</h1>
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
                  <p>JoshGrade watches every camera, switches between them, and takes out what you would not use: covered lens, lost focus, bumps, empty shots and long silences. Everything it takes out can be put back.</p>
                  <div className="empty-actions">
                    <button className="primary" onClick={chooseXml}>Open a synced timeline (XML)…</button>
                    <button onClick={synced ?? toSync}>{synced ? "Use the clips from Sync" : "Sync clips first"}</button>
                  </div>
                  <p className="formats">Opens timelines from PluralEyes, Premiere Pro and DaVinci Resolve (Final Cut Pro 7 XML). One camera works too.</p>
                </>
              )}
            </div>
          </div>
        </main>
        <section className="panel" aria-label="Auto cut"><div className="group"><h2>How it works</h2><ol className="howto"><li>Open the synced timeline, or sync the clips here first.</li><li>Tick the parts you want and press <strong>Auto cut</strong>.</li><li>Play it. Press 1 or 2 to change the camera, or take a shot out.</li><li>Export the video, or a cut timeline for Premiere or DaVinci.</li></ol></div></section>
      </>
    );

  // ================================================================ open
  const whole = section >= 0 ? scene.sections[section] : scene.sections[picked[0] ?? 0];
  // a long part is shown a few minutes at a time, or its shots would be too thin to click
  const pages = whole[1] - whole[0] > PAGE * 1.5 ? Math.ceil((whole[1] - whole[0]) / PAGE) : 1;
  const page = Math.max(0, Math.min(pages - 1, Math.floor((T - whole[0]) / PAGE)));
  const seg: [number, number] = pages > 1 ? [whole[0] + page * PAGE, Math.min(whole[1], whole[0] + (page + 1) * PAGE)] : whole;
  const pct = (t: number) => `${((t - seg[0]) / (seg[1] - seg[0])) * 100}%`;
  const inSeg = (x: { start: number; end: number }) => x.end > seg[0] && x.start < seg[1];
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
          <button className="link" onClick={() => setOpen(null)}>Open another…</button>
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
            {[0, 1].map((k) => (
              <video key={k} ref={vids[k]} muted playsInline preload="auto" className={front === k ? "front" : ""} style={{ objectPosition: `${(cuts[cur]?.focus ?? 0.5) * 100}% 50%` }} onClick={() => plan && setPlaying((p) => !p)} onError={(e) => lighten(e.currentTarget.dataset.path)} />
            ))}
            <audio ref={snd} preload="auto" />
            {frame && !playing && <img className="ac-graded" src={frame} alt="" style={{ objectPosition: `${(cuts[cur]?.focus ?? 0.5) * 100}% 50%` }} />}
            {cur >= 0 && lowers.map((l) => <LowerView key={l.id} l={l} t={outOf(T) - outOf(l.at)} w={o.tall ? 1080 : 1920} h={o.tall ? 1920 : 1080} />)}
            {cur >= 0 && !draft && <span className="ac-tag" style={{ background: camColor(cuts[cur].camera) }}>{scene.cameras[cuts[cur].camera]}</span>}
            {draft && <video className="ac-draft" src={draft} controls autoPlay />}
            {busy && (
              <div className="tr-veil" role="status">
                <p>{step?.step}</p>
                <div className="bar"><span style={{ width: `${(step?.p ?? 0) * 100}%` }} /></div>
                <button onClick={() => invoke("cut_cancel")}>Stop</button>
              </div>
            )}
          </FitFrame>
          {plan && (
            <div className="etl-tools">
              <button className="primary" onClick={() => { setDraft(null); setSel(null); setPlaying((p) => !p); }}>{playing ? "Pause" : "Play the cut"}</button>
              <button disabled={busy} onClick={preview} title="A quick small render from here with the real colour, sound and names">Preview a minute with colour and sound</button>
              {draft && <button onClick={() => setDraft(null)}>Back to the cut</button>}
              <span className="muted small">{fmt(outOf(T))} of {fmt(total)}</span>
            </div>
          )}
        </div>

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
              const t = seg[0] + ((e.clientX - r.left) / r.width) * (seg[1] - seg[0]);
              const i = cuts.findIndex((c) => t >= c.start && t < c.end);
              const g = plan?.removed.findIndex((c) => t >= c.start && t < c.end) ?? -1;
              setSel(i >= 0 ? i : null);
              setGone(i < 0 && g >= 0 ? g : null);
              seek(Math.min(seg[1] - 0.05, t));
            }}
          >
            {!plan && scene.sources.filter((s) => s.camera !== null && s.from < seg[1] && s.to > seg[0]).map((s, i) => (
              <span key={i} className="ac-src" style={{ left: pct(s.from), width: `${((s.to - s.from) / (seg[1] - seg[0])) * 100}%`, background: camColor(s.camera!), top: `${(s.camera! / scene.cameras.length) * 100}%`, height: `${100 / scene.cameras.length}%` }} />
            ))}
            {cuts.map((c, i) => inSeg(c) && (
              <span key={i} className={`ac-shot ${i === sel ? "on" : ""}`} title={`${scene.cameras[c.camera]}, ${(c.end - c.start).toFixed(1)} s${c.note ? `. ${c.note}` : ""}`} style={{ left: pct(c.start), width: `${((c.end - c.start) / (seg[1] - seg[0])) * 100}%`, background: camColor(c.camera) }}>{c.note && <i aria-hidden>!</i>}</span>
            ))}
            {plan?.removed.map((r, i) => inSeg(r) && (
              <span key={`r${i}`} className={`ac-gone ${i === gone ? "on" : ""}`} title={r.why} style={{ left: pct(r.start), width: `${((r.end - r.start) / (seg[1] - seg[0])) * 100}%` }} />
            ))}
            <span className="etl-head" style={{ left: pct(T) }} />
          </div>
          <div className="ac-key">
            {pages > 1 && (
              <span className="ac-pages">
                <button className="link" aria-label="Earlier" disabled={page === 0} onClick={() => seek(whole[0] + (page - 1) * PAGE)}>‹</button>
                {fmt(seg[0] - whole[0])} to {fmt(seg[1] - whole[0])} of {fmt(whole[1] - whole[0])}
                <button className="link" aria-label="Later" disabled={page === pages - 1} onClick={() => seek(whole[0] + (page + 1) * PAGE + 0.01)}>›</button>
              </span>
            )}
            {scene.cameras.map((n, c) => <span key={c}><i style={{ background: camColor(c) }} />{n}{plan && c === main ? " (main)" : ""}</span>)}
            {plan && <span><i className="cutout" />Taken out</span>}
          </div>
          {plan && (
            <div className="etl-tools">
              {gone !== null && plan.removed[gone] ? (
                <>
                  <span className="small">{plan.removed[gone].why}, {(plan.removed[gone].end - plan.removed[gone].start).toFixed(1)} s</span>
                  <button className="primary" onClick={() => putBack(gone)}>Put it back</button>
                </>
              ) : (
                <>
                  {scene.cameras.length > 1 && scene.cameras.map((n, c) => (
                    <button key={c} className={(chosen ?? cuts[cur])?.camera === c ? "on" : ""} aria-pressed={(chosen ?? cuts[cur])?.camera === c} disabled={!camsAt(chosen ? chosen.start + 0.05 : T)[c]} onClick={() => setCamera(c)} title={`Shortcut: ${c + 1}`}>{c + 1}. {n}</button>
                  ))}
                  <span className="sep" />
                  <button onClick={split} title="Shortcut: S">Split here</button>
                  <button onClick={takeOut} disabled={cuts.length < 2} title="Shortcut: Delete">Take out this shot</button>
                  {chosen?.note && <span className="warn-text small">{chosen.note}. Kept because someone is speaking.</span>}
                </>
              )}
              <span className="sep" />
              <button className="link" disabled={!past.length} onClick={undo}>Undo</button>
            </div>
          )}
          {plan ? (
            <p className="save-hint">Press 1 or 2 while it plays to change the camera from that moment. Click a shot to change just that one. Click a striped part to see why it went, or put it back.</p>
          ) : (
            <p className="save-hint">Tick the parts you want on the left, then press Auto cut on the right.</p>
          )}
        </div>
      </main>

      <section className="panel" aria-label="Auto cut settings">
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

        <div className="group">
          <h2>Colour</h2>
          <label className="check"><input type="checkbox" checked={o.grade} onChange={(e) => set("grade", e.target.checked)} /> Correct and match the cameras</label>
          {o.grade && (
            <>
              <div className="look-chips">{looks.map((l) => <button key={l.id} className={l.id === o.look ? "on" : ""} title={l.description} onClick={() => set("look", l.id)}>{l.name}</button>)}</div>
              <label className="field"><span>Strength: {Math.round(o.strength * 100)}%</span><input type="range" min={0} max={2} step={0.05} value={o.strength} onChange={(e) => set("strength", +e.target.value)} onDoubleClick={() => set("strength", 1)} /></label>
              <label className="field"><span>Vibrance: {o.vibrance > 0 ? "+" : ""}{o.vibrance}</span><input type="range" min={-50} max={60} value={o.vibrance} onChange={(e) => set("vibrance", +e.target.value)} onDoubleClick={() => set("vibrance", 15)} /></label>
              <p className="save-hint">The other cameras are matched to the main one by a face both can see. You see the colour when the video is paused, in the minute preview, and in the export.</p>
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
            <LowerList list={lowers} set={(l) => { setLowers(l); setDraft(null); }} now={() => T} clock={(t) => fmt(outOf(t))} show={(l) => { setPlaying(false); seek(l.at + 1.2); }} />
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
          <button className="wide" disabled={!cuts.length} onClick={exportXml}>Export cut for Premiere / DaVinci…</button>
          <p className="save-hint">The Premiere / DaVinci timeline has the cuts and the sound, without the colour and names.</p>
        </div>
      </section>
    </>
  );
}
