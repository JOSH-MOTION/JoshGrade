import { ReactNode, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import { carry } from "./drag";
import { db } from "./deliver";
import { EFFECTS, Fx, Into, MOTION, TRANSITIONS, VOLUME, effect, newFx, value } from "./fx";
import { FitFrame, PreviewNote, usePlayer, usePreviewSource } from "./preview";
import { useThumb } from "./thumbs";

export type MediaInfo = { path: string; duration: number; has_video: boolean; has_audio: boolean; width?: number; height?: number; fps_num?: number; fps_den?: number };
export type Media = { path: string; kind: "video" | "photo" | "sound"; info: MediaInfo };
const baseName = (p: string) => p.split(/[\\/]/).pop() ?? p;

/** 83.48 s at 25 fps → 00:01:23:12 */
export const code = (t: number, fps: number) => {
  const f = Math.max(0, Math.round(t * fps));
  const n = Math.max(1, Math.round(fps));
  const s = Math.floor(f / n);
  const z = (x: number) => String(x).padStart(2, "0");
  return `${z(Math.floor(s / 3600))}:${z(Math.floor(s / 60) % 60)}:${z(s % 60)}:${z(f % n)}`;
};

const PATHS: Record<string, string> = {
  play: "M5 3.5v9l7.5-4.5z", pause: "M4.5 3.5h2.6v9H4.5zM8.9 3.5h2.6v9H8.9z",
  back: "M10.8 3.5v9L5 8zM3.6 3.5h1.3v9H3.6z", next: "M5.2 3.5v9L11 8zM11.1 3.5h1.3v9h-1.3z",
  frameback: "M10.5 3.5v9L4.5 8z", framenext: "M5.5 3.5v9l6-4.5z",
  in: "M9.5 2.8H7.2v3.7L5.4 8l1.8 1.5v3.7h2.3v-1.1H8.4V8.9L7.3 8l1.1-.9V3.9h1.1z", out: "M6.5 2.8h2.3v3.7L10.6 8 8.8 9.5v3.7H6.5v-1.1h1.1V8.9L8.7 8l-1.1-.9V3.9H6.5z",
  insert: "M2.5 10.5h4v2h-4zM9.5 10.5h4v2h-4zM7.3 2.8h1.4v4h1.9L8 9.7 5.4 6.8h1.9z", over: "M2.5 10.5h11v2h-11zM5 6.6h6v2.2H5zM7.3 2.2h1.4v1.9H10L8 6.1 6 4.1h1.3z",
  select: "M4 2.5l8 6-3.6.5 2 3.9-1.6.8-2-3.9L4 12.3z", cut: "M5.6 10.2L12 2.6M10.4 10.2L4 2.6M4.4 13.6a1.9 1.9 0 1 0 0-3.8 1.9 1.9 0 0 0 0 3.8zM11.6 13.6a1.9 1.9 0 1 0 0-3.8 1.9 1.9 0 0 0 0 3.8z",
  magnet: "M3.5 3h2.6v5a1.9 1.9 0 0 0 3.8 0V3h2.6v5a4.5 4.5 0 0 1-9 0zM3.5 4.7h2.6M9.9 4.7h2.6", marker: "M4.5 2.5h7v7L8 13.2 4.5 9.5z",
  eye: "M8 4C4.6 4 2.4 6.6 1.7 8c.7 1.4 2.9 4 6.3 4s5.6-2.6 6.3-4C13.6 6.6 11.4 4 8 4zm0 6.4A2.4 2.4 0 1 1 8 5.6a2.4 2.4 0 0 1 0 4.8z",
  sound: "M2.5 6v4h2.3L8 12.8V3.2L4.8 6zM9.6 5.4a3.4 3.4 0 0 1 0 5.2M11 3.8a5.6 5.6 0 0 1 0 8.4",
  big: "M3 3h4v1.4H4.4V7H3zM9 11.6h2.6V9H13v4H9z", undo: "M6.2 3.2L2.6 6.6l3.6 3.4V7.8h3a2 2 0 0 1 0 4H6v1.5h3.2a3.5 3.5 0 0 0 0-7h-3z",
};
export const Icon = ({ n }: { n: string }) => <svg className="ico" viewBox="0 0 16 16" aria-hidden><path d={PATHS[n]} fill={["sound", "cut"].includes(n) ? "none" : "currentColor"} stroke={["sound", "magnet", "cut"].includes(n) ? "currentColor" : "none"} strokeWidth="1.3" /></svg>;
export const Tool = ({ n, label, on, ...p }: { n: string; label: string; on?: boolean } & React.ButtonHTMLAttributes<HTMLButtonElement>) => (
  <button className={`tool ${on ? "on" : ""}`} aria-label={label} title={label} aria-pressed={on} {...p}><Icon n={n} /></button>
);

/** A bar between two panels that can be dragged. `size` is a share (0..1) of the parent. */
export function Bar({ dir, size, set, min, max, from }: { dir: "x" | "y"; size: number; set: (v: number) => void; min: number; max: number; /** Measured from the far side. */ from?: "end" }) {
  return (
    <div
      className={`gutter ${dir}`}
      role="separator"
      aria-orientation={dir === "x" ? "vertical" : "horizontal"}
      aria-valuenow={Math.round(size * 100)}
      tabIndex={0}
      onPointerDown={(e) => e.currentTarget.setPointerCapture(e.pointerId)}
      onPointerMove={(e) => {
        if (!(e.buttons & 1)) return;
        const r = e.currentTarget.parentElement!.getBoundingClientRect();
        const v = dir === "x" ? (e.clientX - r.left) / r.width : (e.clientY - r.top) / r.height;
        set(Math.min(max, Math.max(min, from ? 1 - v : v)));
      }}
      onKeyDown={(e) => {
        const d = { ArrowLeft: -0.02, ArrowUp: -0.02, ArrowRight: 0.02, ArrowDown: 0.02 }[e.key];
        if (d) { e.preventDefault(); e.stopPropagation(); set(Math.min(max, Math.max(min, size + (from ? -d : d)))); }
      }}
    />
  );
}

// ------------------------------------------------------------------ project

const Row = ({ m, on, used, open, pick, remove }: { m: Media; on: boolean; used: boolean; open: () => void; pick: () => void; remove?: () => void }) => {
  const src = useThumb(m.kind === "sound" ? "" : m.path, m.kind === "photo" ? 0 : Math.min(2, m.info.duration / 3));
  const d = m.info.duration;
  return (
    <li className={on ? "on" : ""} onPointerDown={(e) => { if ((e.target as HTMLElement).closest("button")) return; pick(); carry(e, { kind: "media", path: m.path }, baseName(m.path)); }} onDoubleClick={open} title={m.path}>
      <span className="pj-pic">{m.kind === "sound" ? <Icon n="sound" /> : src ? <img src={src} alt="" draggable={false} /> : null}</span>
      <span className="pj-name">{baseName(m.path)}</span>
      <span className="pj-info">{m.kind === "photo" ? "Picture" : `${Math.floor(d / 60)}:${String(Math.floor(d % 60)).padStart(2, "0")}`}{used ? " · on the timeline" : ""}</span>
      {remove && <button className="link" aria-label={`Remove ${baseName(m.path)}`} onClick={remove}>×</button>}
    </li>
  );
};
export function ProjectPanel({ items, current, used, onOpen, onAdd, onRemove, children }: { items: Media[]; current?: string; used: (p: string) => boolean; onOpen: (m: Media) => void; onAdd: () => void; onRemove: (p: string) => void; children?: ReactNode }) {
  const [q, setQ] = useState("");
  const [sel, setSel] = useState<string>();
  const list = items.filter((m) => baseName(m.path).toLowerCase().includes(q.toLowerCase()));
  const group = (name: string, kind: Media["kind"]) => {
    const l = list.filter((m) => m.kind === kind);
    return l.length > 0 && (
      <section key={kind}>
        <h3>{name} <span>{l.length}</span></h3>
        <ul className="pj-list">{l.slice(0, 400).map((m) => <Row key={m.path} m={m} on={(sel ?? current) === m.path} used={used(m.path)} pick={() => setSel(m.path)} open={() => onOpen(m)} remove={used(m.path) ? undefined : () => onRemove(m.path)} />)}</ul>
      </section>
    );
  };
  return (
    <div className="pj">
      <div className="pj-top"><input type="search" placeholder="Search clips" aria-label="Search clips" value={q} onChange={(e) => setQ(e.target.value)} /><button onClick={onAdd}>Add files…</button></div>
      <div className="pj-scroll">
        {group("Clips", "video")}{group("Pictures", "photo")}{group("Music and sound", "sound")}
        {!list.length && <p className="hint-small">{q ? "Nothing with that name." : "Add clips, pictures and music here."}</p>}
        {children}
        <p className="hint-small">Double-click to open one in Source. Or drag it onto the timeline.</p>
      </div>
    </div>
  );
}

// ------------------------------------------------------------------ source

export function SourceView({ item, mark, setMark, live, onPut, fps, active }: {
  item: Media | null; mark: [number, number] | undefined; setMark: (m: [number, number] | undefined) => void; live: boolean; fps: number;
  /** Keys go here. */
  active: boolean;
  onPut: (how: "insert" | "over" | "music", from: number, to: number) => void;
}) {
  const ref = useRef<HTMLVideoElement>(null);
  const [t, setT] = useState(0);
  const [on, setOn] = useState(false);
  const photo = item?.kind === "photo";
  const sound = item?.kind === "sound";
  const src = usePreviewSource(item && !photo && !sound ? item.path : undefined, live);
  usePlayer(ref, item && !photo ? item.path : undefined, item && !photo ? (sound ? convertFileSrc(item.path) : src.url) : "", live);
  const len = photo ? 5 : (item?.info.duration ?? 0);
  const [a, b] = mark ?? [0, len];
  const go = useCallback((x: number) => { const v = ref.current; if (v) v.currentTime = Math.min(len - 0.02, Math.max(0, x)); setT(Math.min(len, Math.max(0, x))); }, [len]);
  const play = useCallback(() => { const v = ref.current; if (!v || photo) return; if (v.paused) v.play().catch(() => {}); else v.pause(); }, [photo]);
  const now = () => ref.current?.currentTime ?? 0;
  const setIn = () => setMark([now(), b > now() + 0.1 ? b : len]);
  const setOut = () => setMark([a < now() - 0.1 ? a : 0, now()]);
  const keys = useRef((_: KeyboardEvent) => {});
  keys.current = (e) => {
    const el = e.target as HTMLElement;
    if (!item || e.metaKey || e.ctrlKey || e.altKey || ["TEXTAREA", "SELECT"].includes(el.tagName) || (el.tagName === "INPUT" && !["checkbox", "range"].includes((el as HTMLInputElement).type))) return;
    const f: Record<string, () => void> = {
      " ": play, k: () => ref.current?.pause(), l: () => ref.current?.play().catch(() => {}), j: () => go(now() - 2), i: setIn, o: setOut,
      ArrowLeft: () => go(now() - (e.shiftKey ? 5 : 1) / fps), ArrowRight: () => go(now() + (e.shiftKey ? 5 : 1) / fps), Home: () => go(0), End: () => go(len),
      ",": () => onPut(sound ? "music" : "insert", a, b), ".": () => onPut(sound ? "music" : "over", a, b),
    };
    if (f[e.key]) { e.preventDefault(); f[e.key](); }
  };
  useEffect(() => {
    if (!active || !live) return;
    const k = (e: KeyboardEvent) => keys.current(e);
    window.addEventListener("keydown", k);
    return () => window.removeEventListener("keydown", k);
  }, [active, live]);
  useEffect(() => { setT(0); setOn(false); }, [item?.path]);
  if (!item) return <div className="mon-empty"><p>Double-click a clip in Project to open it here. Mark the part you want, then put it on the timeline.</p></div>;
  return (
    <>
      <FitFrame className="mon-frame" ratio={16 / 9}>
        {photo ? <img src={convertFileSrc(item.path)} alt="" /> : <video ref={ref} playsInline preload="auto" onClick={play} onTimeUpdate={(e) => setT(e.currentTarget.currentTime)} onPlay={() => setOn(true)} onPause={() => setOn(false)} />}
        {sound && <span className="mon-sound"><Icon n="sound" />{baseName(item.path)}</span>}
      </FitFrame>
      <PreviewNote p={src} />
      <div className="mon-line" role="slider" aria-label="Position in the clip" aria-valuemin={0} aria-valuemax={Math.round(len)} aria-valuenow={Math.round(t)} tabIndex={-1}
        onPointerDown={(e) => { e.currentTarget.setPointerCapture(e.pointerId); const r = e.currentTarget.getBoundingClientRect(); go(((e.clientX - r.left) / r.width) * len); }}
        onPointerMove={(e) => { if (e.buttons & 1) { const r = e.currentTarget.getBoundingClientRect(); go(((e.clientX - r.left) / r.width) * len); } }}>
        <i style={{ left: `${(a / len) * 100}%`, width: `${((b - a) / len) * 100}%` }} />
        {!photo && <b style={{ left: `${(t / len) * 100}%` }} />}
      </div>
      <div className="mon-tools">
        <span className="mon-code">{code(t, fps)}</span>
        <span className="mon-mid">
          {!photo && (
            <>
              <Tool n="in" label="Mark in (I)" onClick={setIn} /><Tool n="out" label="Mark out (O)" onClick={setOut} />
              <Tool n="frameback" label="One picture back (←)" onClick={() => go(now() - 1 / fps)} />
              <Tool n={on ? "pause" : "play"} label={on ? "Pause (Space)" : "Play (Space)"} onClick={play} />
              <Tool n="framenext" label="One picture on (→)" onClick={() => go(now() + 1 / fps)} />
            </>
          )}
          {sound ? <Tool n="insert" label="Put under the video at the playhead (,)" onClick={() => onPut("music", a, b)} /> : (
            <>
              <Tool n="insert" label="Insert at the playhead: the rest moves along (,)" onClick={() => onPut("insert", a, b)} />
              <Tool n="over" label="Lay over the video at the playhead: the sound goes on (.)" onClick={() => onPut("over", a, b)} />
            </>
          )}
        </span>
        <span className="mon-code dim">{code(b - a, fps)}</span>
      </div>
    </>
  );
}

// ------------------------------------------------------------------ effects

export function EffectsPanel({ onUse }: { onUse: (l: { kind: "effect" | "transition"; id: string }) => void }) {
  const [q, setQ] = useState("");
  const [shut, setShut] = useState<string[]>([]);
  const groups = useMemo(() => {
    const m = new Map<string, { id: string; name: string; kind: "effect" | "transition"; later?: boolean }[]>();
    m.set("Transitions", TRANSITIONS.map((t) => ({ ...t, kind: "transition" })));
    for (const e of EFFECTS) m.set(e.group, [...(m.get(e.group) ?? []), { id: e.id, name: e.name, kind: "effect", later: e.later }]);
    return [...m];
  }, []);
  return (
    <div className="pj fxp">
      <div className="pj-top"><input type="search" placeholder="Search effects" aria-label="Search effects" value={q} onChange={(e) => setQ(e.target.value)} /></div>
      <div className="pj-scroll">
        {groups.map(([g, l]) => {
          const list = l.filter((x) => `${x.name} ${g}`.toLowerCase().includes(q.toLowerCase()));
          const open = !!q || !shut.includes(g);
          return list.length > 0 && (
            <section key={g}>
              <h3><button className="fold" aria-expanded={open} onClick={() => setShut((s) => (s.includes(g) ? s.filter((x) => x !== g) : [...s, g]))}><span>{open ? "▾" : "▸"}</span>{g}</button></h3>
              {open && <ul className="fx-list">{list.map((x) => (
                <li key={x.id} data-fx={x.id} className={x.kind} tabIndex={0} onPointerDown={(e) => carry(e, { kind: x.kind, id: x.id }, x.name)} onDoubleClick={() => onUse(x)} onKeyDown={(e) => e.key === "Enter" && onUse(x)}><i aria-hidden />{x.name}</li>
              ))}</ul>}
            </section>
          );
        })}
        <p className="hint-small">Drag one onto a clip, or choose a clip and double-click.</p>
      </div>
    </div>
  );
}

type P = { k: string; name: string; min: number; max: number; step?: number; def: number; unit?: string };
const Slide = ({ p, v, set }: { p: P; v: number; set: (v: number) => void }) => (
  <label className="fx-row">
    <span>{p.name}</span>
    <input type="range" min={p.min} max={p.max} step={p.step ?? 1} value={v} onChange={(e) => set(+e.target.value)} onDoubleClick={() => set(p.def)} aria-label={p.name} />
    <output>{p.k === "r" ? (v / 100).toFixed(2) : `${+v.toFixed(2)}${p.unit ?? ""}`}</output>
  </label>
);
/** What is on the chosen clip, with everything that can be changed. */
export function EffectControls({ name, fx, set, into, setInto, sound, soundFirst, soundMore, picture, canCopy, onCopy, onPaste, onAll }: {
  name: string | null; fx: Fx[]; set: (fx: Fx[], what: string) => void;
  into?: Into | null; setInto?: (i: Into | null, what: string) => void;
  sound: boolean; /** The sound was clicked, not the picture. */ soundFirst?: boolean; soundMore?: ReactNode; picture: boolean; canCopy: boolean; onCopy: () => void; onPaste?: () => void; onAll?: () => void;
}) {
  if (name === null) return <div className="mon-empty"><p>Choose a clip on the timeline to see and change what is on it.</p></div>;
  const put = (id: string, k: string, v: number, def: number) => {
    const had = fx.find((f) => f.id === id);
    const p = { ...(had?.p ?? {}), [k]: v };
    if (v === def) delete p[k];
    set(had ? (Object.keys(p).length ? fx.map((f) => (f === had ? { ...f, p } : f)) : fx.filter((f) => f !== had)) : v === def ? fx : [...fx, { id, p }], `${id}.${k}`);
  };
  const vol = value(fx, "volume", "vol", 100);
  const loud = sound && <section><h3>Sound <em>{db(vol / 100)}</em></h3><Slide p={VOLUME} v={vol} set={(v) => put("volume", "vol", v, 100)} />{soundMore}</section>;
  const own = fx.map((f, i) => ({ f, i, e: effect(f.id) })).filter((x) => x.e);
  return (
    <div className="fxc">
      <div className="fxc-top"><strong title={name}>{name}</strong><button disabled={!canCopy} onClick={onCopy}>Copy</button>{onPaste && <button onClick={onPaste}>Paste</button>}{onAll && <button disabled={!canCopy} onClick={onAll} title="Put the same effects on every shot">Use on all</button>}</div>
      <div className="pj-scroll">
        {soundFirst && loud}
        {picture && (
          <section><h3>Motion {fx.some((f) => f.id === "motion") && <button className="link" onClick={() => set(fx.filter((f) => f.id !== "motion"), "motion")}>Reset</button>}</h3>
            {MOTION.map((p) => <Slide key={p.k} p={p} v={value(fx, "motion", p.k, p.def)} set={(v) => put("motion", p.k, v, p.def)} />)}
            <label className="check"><input type="checkbox" checked={!!value(fx, "motion", "fit", 0)} onChange={(e) => put("motion", "fit", e.target.checked ? 1 : 0, 0)} /> Show the whole picture (black at the sides)</label>
          </section>
        )}
        {!soundFirst && loud}
        {setInto && into !== undefined && (
          <section><h3>Transition in</h3>
            <label className="fx-row"><span>Kind</span>
              <select value={into?.kind ?? ""} onChange={(e) => setInto(e.target.value ? { kind: e.target.value, len: into?.len ?? 0.8 } : null, "into")}><option value="">None</option>{TRANSITIONS.map((t) => <option key={t.id} value={t.id}>{t.name}</option>)}</select>
            </label>
            {into && <Slide p={{ k: "len", name: "Length", min: 0.2, max: 4, step: 0.1, def: 0.8, unit: " s" }} v={into.len} set={(v) => setInto({ ...into, len: v }, "into.len")} />}
          </section>
        )}
        {own.map(({ f, i, e }) => (
          <section key={i} className={f.off ? "off" : ""}>
            <h3><input type="checkbox" checked={!f.off} aria-label={`${e!.name} on`} onChange={(x) => set(fx.map((y, j) => (j === i ? { ...y, off: !x.target.checked } : y)), `off${i}`)} />{e!.name}{e!.later && <em>shown in the export</em>}
              <button className="link" onClick={() => set(fx.map((y, j) => (j === i ? { ...newFx(f.id), off: f.off } : y)), `reset${i}`)}>Reset</button><button className="link" aria-label={`Remove ${e!.name}`} onClick={() => set(fx.filter((_, j) => j !== i), `del${i}`)}>×</button></h3>
            {e!.params.map((p) => <Slide key={p.k} p={p} v={f.p[p.k] ?? p.def} set={(v) => set(fx.map((y, j) => (j === i ? { ...y, p: { ...y.p, [p.k]: v } } : y)), `${i}.${p.k}`)} />)}
          </section>
        ))}
        {!own.length && <p className="hint-small">No effects on this clip yet. Find them in the Effects panel.</p>}
      </div>
    </div>
  );
}
