import { ReactNode, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { open as pickPath } from "@tauri-apps/plugin-dialog";
import { missingFiles } from "./work";
import { Choice, extOf, FORMATS, LEVELS, megabytes, mbpsOf, PLAIN, Preset, PRESETS, SIZES, SOUNDS, SPEEDS } from "./deliver";

/** The last choices and the user's own presets belong to the computer, not to one project. */
const LAST = "joshgrade.export";
const MINE = "joshgrade.export.presets";
const read = <T,>(k: string, or: T): T => {
  try {
    return (JSON.parse(localStorage.getItem(k) ?? "null") as T) ?? or;
  } catch {
    return or;
  }
};
const write = (k: string, v: unknown) => {
  try {
    localStorage.setItem(k, JSON.stringify(v));
  } catch { /* only remembered choices */ }
};

export type ExportAsk = {
  /** Which tab asks: each remembers its own choices. */
  from: "timeline" | "edit";
  name: string;
  dir: string;
  source: { w: number; h: number; fps: [number, number] };
  /** The picture's size when nothing else is asked for, for the timeline's own shapes. */
  sizeOf: (short: number, shape: "wide" | "tall") => [number, number];
  length: number;
  /** Wide and tall can be chosen; this one is on the screen now. */
  shapes?: "wide" | "tall";
  /** There are captions; are they in the picture? */
  captions?: { on: boolean };
  now?: () => number;
  /** For the note under Loudness. */
  level?: number | null;
};
export type Order = { choice: Choice; name: string; dir: string; part: [number, number] | null; burn: boolean; srt: boolean };

const clock = (t: number) => {
  const s = Math.max(0, t);
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  return `${h ? `${h}:${String(m).padStart(2, "0")}` : m}:${(s % 60).toFixed(1).padStart(4, "0")}`;
};
/** "1:02:03.5", "2:03" or "45" in seconds; null if it isn't a time. */
export const seconds = (t: string) => {
  const p = t.trim().replace(",", ".").split(":");
  if (!t.trim() || p.length > 3 || p.some((x) => !/^\d+(\.\d+)?$/.test(x))) return null;
  return p.reduce((a, x) => a * 60 + +x, 0);
};
const sizeText = (mb: number) => (mb >= 1000 ? `${(mb / 1000).toFixed(1)} GB` : mb >= 10 ? `${Math.round(mb)} MB` : `${Math.max(0.1, mb).toFixed(1)} MB`);

const Row = ({ label, children, hint }: { label: string; children: ReactNode; hint?: ReactNode }) => (
  <div className="xw-row"><span className="xw-label">{label}</span><div className="xw-field">{children}{hint && <p>{hint}</p>}</div></div>
);
const Pick = <T extends string | number>({ label, v, set, list }: { label: string; v: T; set: (v: T) => void; list: readonly (readonly [T, string])[] }) => (
  <select aria-label={label} value={String(v)} onChange={(e) => set(list.find((x) => String(x[0]) === e.target.value)![0])}>
    {list.map(([id, name]) => <option key={String(id)} value={String(id)}>{name}</option>)}
  </select>
);

/** Everything about the file that will be made, before it is made. */
export function ExportWindow({ ask, onClose, onExport }: { ask: ExportAsk; onClose: () => void; onExport: (o: Order) => Promise<boolean> }) {
  const start = useMemo((): Choice => ({ ...PLAIN, ...read<Record<string, Partial<Choice>>>(LAST, {})[ask.from], ...(ask.level !== undefined && !read<Record<string, unknown>>(LAST, {})[ask.from] ? { level: ask.level } : {}), ...(ask.shapes === "tall" ? { shape: "tall" as const } : ask.shapes ? {} : { shape: "wide" as const }) }), []); // as it was when the window opened
  const [c, setC] = useState<Choice>(start);
  const [name, setName] = useState(ask.name);
  const [dir, setDir] = useState(ask.dir);
  const [mine, setMine] = useState<Preset[]>(() => read(MINE, []));
  const [naming, setNaming] = useState<string | null>(null);
  const [whole, setWhole] = useState(true);
  const [from, setFrom] = useState("0:00.0");
  const [to, setTo] = useState(clock(ask.length));
  const [burn, setBurn] = useState(ask.captions?.on ?? false);
  const [srt, setSrt] = useState(false);
  const [busy, setBusy] = useState(false);
  const [gone, setGone] = useState(false); // the folder isn't there (a drive that was unplugged)
  useEffect(() => void (dir && missingFiles([dir]).then((m) => setGone(m.length > 0))), [dir]);
  const [free, setFree] = useState<number | null>(null); // megabytes on that drive
  useEffect(() => {
    let off = false;
    setFree(null);
    if (dir) invoke<number | null>("disk_free", { path: dir }).then((b) => !off && setFree(typeof b === "number" ? b / 1e6 : null)).catch(() => {});
    return () => void (off = true);
  }, [dir]);
  const box = useRef<HTMLDivElement>(null);
  const set = (p: Partial<Choice>) => setC((x) => ({ ...x, ...p }));
  useEffect(() => {
    const was = document.activeElement as HTMLElement | null;
    box.current?.querySelector<HTMLInputElement>("input")?.select();
    return () => was?.focus?.();
  }, []);

  const all = [...PRESETS.filter((p) => ask.shapes || p.set.shape === undefined), ...mine];
  const same = (p: Preset) => Object.entries({ ...PLAIN, ...p.set, ...(ask.shapes ? {} : { shape: "wide" }) }).every(([k, v]) => JSON.stringify(c[k as keyof Choice]) === JSON.stringify(v));
  const preset = all.find(same)?.name ?? "";
  const picture = c.what !== "sound";
  const sound = c.what !== "picture";
  const prores = picture && c.format.startsWith("prores");
  const [a, b] = whole ? [0, ask.length] : [seconds(from), seconds(to)];
  const wrong = a === null || b === null ? "Write times like 1:30 or 0:45.5." : b - a < 0.1 ? "The end must be after the start." : a >= ask.length ? "That is past the end of the video." : null;
  const len = wrong ? 0 : Math.min(b!, ask.length) - a!;
  const fps = c.fps[0] ? c.fps[0] / c.fps[1] : ask.source.fps[0] / Math.max(1, ask.source.fps[1]);
  const shapes = (c.shape === "both" ? ["wide", "tall"] : [c.shape]) as ("wide" | "tall")[];
  const sizes = shapes.map((s) => ask.sizeOf(c.short, s));
  const mb = sizes.reduce((x, [w, h]) => x + megabytes(c, w, h, fps, len), 0) / (picture ? 1 : sizes.length);
  const speed = (f: number) => `${+f.toFixed(3)} fps`;
  const bigger = picture && c.short > Math.min(ask.source.w, ask.source.h);
  // the parts and the finished file are both there for a moment
  const need = mb * (picture ? 2 : 1) + 100;
  const tight = free !== null && free < need;
  const rateNow = mbpsOf(c, ...sizes[0], fps);

  const go = async () => {
    if (wrong || !name.trim() || !dir || gone || busy) return;
    setBusy(true);
    write(LAST, { ...read(LAST, {}), [ask.from]: c });
    const ok = await onExport({ choice: c, name: name.trim(), dir, part: whole ? null : [a!, Math.min(b!, ask.length)], burn: !!ask.captions && burn, srt: !!ask.captions && srt });
    setBusy(false);
    if (ok) onClose();
  };
  const keepPreset = () => {
    const n = naming?.trim();
    if (!n) return setNaming(null);
    const list = [...mine.filter((p) => p.name !== n), { name: n, set: c }];
    setMine(list);
    write(MINE, list);
    setNaming(null);
  };
  const seg = <T extends string>(label: string, v: T, list: [T, string][], act: (v: T) => void) => (
    <div className="xw-seg" role="group" aria-label={label}>{list.map(([id, n]) => <button key={id} className={v === id ? "on" : ""} aria-pressed={v === id} onClick={() => act(id)}>{n}</button>)}</div>
  );

  return (
    <div className="modal-veil" onKeyDown={(e) => { e.stopPropagation(); if (e.key === "Escape") onClose(); if (e.key === "Enter" && (e.target as HTMLElement).tagName === "INPUT" && naming === null) void go(); }}>
      <div className="modal xw" ref={box} role="dialog" aria-modal="true" aria-labelledby="xw-t">
        <h3 id="xw-t">Export</h3>
        <div className="xw-body">
          <section>
            <Row label="File name"><div className="xw-name"><input type="text" aria-label="File name" value={name} onChange={(e) => setName(e.target.value)} spellCheck={false} /><b>.{extOf(c)}</b></div></Row>
            <Row label="Save in"><div className="xw-dir"><span title={dir}><bdi>{dir || "Choose a folder"}</bdi></span><button onClick={async () => { const d = await pickPath({ directory: true, title: "Where should it go?", defaultPath: dir || undefined }); if (typeof d === "string") setDir(d); }}>Change…</button></div>{gone && <p className="warn-text">That folder isn't there any more. Choose another one.</p>}</Row>
            <Row label="Preset">
              <select aria-label="Preset" value={preset} onChange={(e) => { const p = all.find((x) => x.name === e.target.value); if (p) setC({ ...PLAIN, ...p.set, ...(ask.shapes ? {} : { shape: "wide" }) }); }}>
                {!preset && <option value="">My own settings</option>}
                {PRESETS.filter((p) => all.includes(p)).map((p) => <option key={p.name}>{p.name}</option>)}
                {mine.length > 0 && <optgroup label="Saved by you">{mine.map((p) => <option key={p.name}>{p.name}</option>)}</optgroup>}
              </select>
              {naming !== null ? (
                <div className="xw-name xw-under"><input type="text" autoFocus placeholder="Name of the preset" aria-label="Name of the preset" value={naming} onChange={(e) => setNaming(e.target.value)} onKeyDown={(e) => { if (e.key === "Enter") keepPreset(); if (e.key === "Escape") { e.stopPropagation(); setNaming(null); } }} /><button onClick={keepPreset}>Save</button></div>
              ) : mine.some((p) => p.name === preset) ? (
                <button className="link xw-under" onClick={() => { const l = mine.filter((p) => p.name !== preset); setMine(l); write(MINE, l); }}>Delete this preset</button>
              ) : !preset && <button className="link xw-under" onClick={() => setNaming("")}>Save as a preset…</button>}
            </Row>
            <Row label="Export">{seg("What to export", c.what, [["both", "Video and sound"], ["picture", "Video only"], ["sound", "Sound only"]], (what) => set({ what }))}</Row>
            <Row label="Part">
              {seg("Part to export", whole ? "all" : "part", [["all", "Everything"], ["part", "Only a part"]], (x) => setWhole(x === "all"))}
              {!whole && (
                <div className="xw-part">
                  {([["From", from, setFrom], ["To", to, setTo]] as const).map(([l, v, s]) => (
                    <label key={l}><span>{l}</span><input type="text" aria-label={l} value={v} onChange={(e) => s(e.target.value)} />{ask.now && <button className="link" onClick={() => s(clock(ask.now!()))} title="Where the red line is on the timeline">Playhead</button>}</label>
                  ))}
                </div>
              )}
              {wrong && <p className="warn-text">{wrong}</p>}
            </Row>
            {ask.captions && (
              <Row label="Captions">
                {picture && <label className="check"><input type="checkbox" checked={burn} onChange={(e) => setBurn(e.target.checked)} /> In the picture</label>}
                <label className="check"><input type="checkbox" checked={srt} onChange={(e) => setSrt(e.target.checked)} /> Also as a text file (SRT)</label>
              </Row>
            )}
          </section>
          <section>
            {picture && (
              <>
                <h4>Picture</h4>
                <Row label="Format"><Pick label="Format" v={c.format} set={(format) => set({ format })} list={FORMATS.map((f) => [f.id, f.name] as [Choice["format"], string])} /></Row>
                {ask.shapes && <Row label="Shape">{seg("Shape", c.shape, [["wide", "Wide 16:9"], ["tall", "Tall 9:16"], ["both", "Both"]], (shape) => set({ shape }))}</Row>}
                <Row label="Size" hint={bigger ? "Bigger than your video. The file grows, but there is no more detail to see." : undefined}>
                  <Pick label="Size" v={c.short} set={(short) => set({ short })} list={[[0, `Same as my video (${ask.sizeOf(0, shapes[0]).join(" × ")})`], ...SIZES.map(([s, n]) => [s, `${n} (${ask.sizeOf(s, shapes[0]).join(" × ")})`] as [number, string])]} />
                </Row>
                <Row label="Frame rate"><Pick label="Frame rate" v={c.fps.join("/")} set={(f) => set({ fps: f.split("/").map(Number) as [number, number] })} list={[["0/0", `Same as my video (${speed(ask.source.fps[0] / Math.max(1, ask.source.fps[1]))})`], ...SPEEDS.map(([n, f]) => [f.join("/"), `${n} fps`] as [string, string])]} /></Row>
                {!prores && (
                  <>
                    <Row label="Quality">
                      <Pick label="Quality" v={c.mbps > 0 ? "own" : c.quality} set={(q) => (q === "own" ? set({ mbps: Math.max(1, Math.round(rateNow)) }) : set({ quality: q as Choice["quality"], mbps: 0 }))} list={[["high", "High"], ["medium", "Medium"], ["small", "Small file"], ["own", "Choose the bitrate"]]} />
                      {c.mbps > 0 && <div className="xw-slide"><input type="range" min={1} max={100} step={1} value={c.mbps} aria-label="Bitrate" onChange={(e) => set({ mbps: +e.target.value })} /><output>{c.mbps} Mbps</output></div>}
                    </Row>
                    <Row label="Speed"><Pick label="Speed" v={c.chip ? "fast" : "best"} set={(s) => set({ chip: s === "fast" })} list={[["fast", "Fast, with the video chip"], ["best", "Best picture (much slower)"]]} /></Row>
                  </>
                )}
              </>
            )}
            {sound && (
              <>
                <h4>Sound</h4>
                {!picture && <Row label="Format"><Pick label="Sound format" v={c.sound} set={(s) => set({ sound: s })} list={SOUNDS.map((f) => [f.id, f.name] as [Choice["sound"], string])} /></Row>}
                <Row label="Loudness"><Pick label="Loudness" v={String(c.level)} set={(l) => set({ level: l === "null" ? null : +l })} list={LEVELS.map(([l, n]) => [String(l), n] as [string, string])} /></Row>
                {["mp4", "mp3", "m4a"].includes(extOf(c)) ? (
                  <Row label="Quality"><Pick label="Sound quality" v={c.kbps} set={(kbps) => set({ kbps })} list={[[128, "128 kbps"], [192, "192 kbps"], [256, "256 kbps"], [320, "320 kbps"]]} /></Row>
                ) : (
                  <Row label="Quality"><Pick label="Sound quality" v={c.bits} set={(bits) => set({ bits })} list={[[16, "16-bit"], [24, "24-bit"]]} /></Row>
                )}
                <Row label="Channels"><div className="xw-two"><Pick label="Channels" v={c.channels} set={(channels) => set({ channels })} list={[[2, "Stereo"], [1, "Mono"]]} /><Pick label="Sample rate" v={c.rate} set={(rate) => set({ rate })} list={[[48000, "48 kHz"], [44100, "44.1 kHz"]]} /></div></Row>
              </>
            )}
          </section>
        </div>
        <div className="xw-foot">
          <dl>
            <dt>Your video</dt><dd>{ask.source.w} × {ask.source.h}, {speed(ask.source.fps[0] / Math.max(1, ask.source.fps[1]))}, {clock(ask.length)}</dd>
            <dt>The export</dt><dd>{picture ? `${sizes.map((s) => s.join(" × ")).join(" and ")}, ${speed(fps)}, ` : ""}{clock(len)}, {picture && !prores && !(c.mbps > 0) ? "up to about" : "about"} {sizeText(mb)}</dd>
            {free !== null && <><dt>Free there</dt><dd className={tight ? "warn-text" : ""}>{sizeText(free)}{tight ? `. While it is made the export needs about ${sizeText(need)}.` : ""}</dd></>}
          </dl>
          <button onClick={onClose}>Cancel</button>
          <button className="primary" disabled={!!wrong || !name.trim() || !dir || gone || busy} onClick={go}>Export</button>
        </div>
      </div>
    </div>
  );
}
