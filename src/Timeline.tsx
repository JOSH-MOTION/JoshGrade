import { ReactNode, memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";

export type TItem = {
  id: number;
  start: number;
  end: number;
  text?: string;
  color?: string;
  title?: string;
  flag?: boolean; // something to look at
  fixed?: boolean; // can be chosen, not dragged
};
export type TRow = {
  id: string;
  label: string;
  height: number;
  items?: TItem[];
  /** Loudness along the row instead of blocks. */
  levels?: { perSec: number; data: ArrayLike<number> };
  hint?: string; // shown when the row is empty
  /** Double click on an empty place. */
  onAdd?: (t: number) => void;
};
export type TMark = { t: number; title: string; on: boolean; onClick: () => void };
export type TSel = { row: string; id: number } | null;

const STEPS = [0.1, 0.2, 0.5, 1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 1800];
const label = (t: number, step: number) => {
  const h = Math.floor(t / 3600);
  const m = Math.floor((t % 3600) / 60);
  const s = t % 60;
  return `${h ? `${h}:${String(m).padStart(2, "0")}` : m}:${step < 1 ? s.toFixed(1).padStart(4, "0") : String(Math.round(s)).padStart(2, "0")}`;
};
const HEAD = 76; // width of the row names

type Act = { down: (e: React.PointerEvent, row: string, it: TItem) => void; move: (e: React.PointerEvent) => void; up: () => void; open: (row: string, id: number) => void };
/** The blocks of one row. Drawn again only when they change, not while the video plays. */
const Blocks = memo(function Blocks({ row, items, pps, t0, t1, chosen, act }: { row: string; items: TItem[]; pps: number; t0: number; t1: number; chosen: number | null; act: { current: Act } }) {
  return (
    <>
      {items.map((i) => i.end > t0 && i.start < t1 && (
        <div
          key={i.id}
          className={`tml-item ${chosen === i.id ? "on" : ""} ${i.fixed ? "fixed" : ""}`}
          data-id={i.id}
          title={i.title ?? i.text}
          style={{ left: HEAD + i.start * pps, width: Math.max(2, (i.end - i.start) * pps - 1), background: i.color }}
          onPointerDown={(e) => act.current.down(e, row, i)}
          onPointerMove={(e) => act.current.move(e)}
          onPointerUp={() => act.current.up()}
          onPointerCancel={() => act.current.up()}
          onDoubleClick={() => act.current.open(row, i.id)}
        >
          {i.flag && <i aria-hidden>!</i>}
          <span>{i.text}</span>
        </div>
      ))}
    </>
  );
});

/**
 * An editing timeline: rows of blocks that can be dragged and trimmed, a ruler to scrub, and a
 * playhead. It knows nothing about captions or cameras; the tab that uses it decides what a drag means.
 */
export function Timeline({ length, now, playing, rows, marks = [], sel, onSelect, onSeek, onGrab, onOpen, tools }: {
  length: number;
  /** Where the playhead is; read on every screen refresh. */
  now: () => number;
  playing: boolean;
  rows: TRow[];
  marks?: TMark[];
  sel: TSel;
  onSelect: (s: TSel) => void;
  onSeek: (t: number) => void;
  /** A block (or an edge of it) dragged `d` seconds from where it was; `done` on release. */
  onGrab: (row: string, id: number, how: "move" | "start" | "end", d: number, done: boolean) => void;
  onOpen?: (row: string, id: number) => void;
  tools?: ReactNode;
}) {
  const box = useRef<HTMLDivElement>(null);
  const head = useRef<HTMLDivElement>(null);
  const wave = useRef<Record<string, HTMLCanvasElement | null>>({});
  const [room, setRoom] = useState(600);
  const [zoom, setZoom] = useState(0); // pixels a second; 0 = everything in view
  const [left, setLeft] = useState(0);
  const [snap, setSnap] = useState<number | null>(null);
  const len = Math.max(length, 0.5);
  const fitted = Math.max(0.01, (room - 12) / len);
  const pps = zoom ? Math.max(zoom, fitted) : fitted;
  const width = Math.max(room, len * pps + 12);

  useLayoutEffect(() => {
    const el = box.current!;
    const ro = new ResizeObserver(() => setRoom(Math.max(200, el.clientWidth - HEAD)));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  // keep the same moment under the pointer (or the playhead) when zooming
  const zoomTo = useCallback((next: number, at?: number) => {
    const el = box.current!;
    const max = 400;
    const z = Math.min(max, Math.max(fitted, next));
    const x = at ?? Math.min(Math.max(now() * pps - el.scrollLeft, 0), room);
    const t = (el.scrollLeft + x) / pps;
    setZoom(z <= fitted * 1.01 ? 0 : z);
    requestAnimationFrame(() => {
      el.scrollLeft = t * z - x;
      setLeft(el.scrollLeft);
    });
  }, [fitted, now, pps, room]);
  useEffect(() => {
    const el = box.current!;
    const wheel = (e: WheelEvent) => {
      if (e.ctrlKey || e.metaKey) {
        e.preventDefault();
        zoomTo(pps * Math.exp(-e.deltaY * 0.004), e.clientX - el.getBoundingClientRect().left - HEAD);
      } else if (Math.abs(e.deltaY) > Math.abs(e.deltaX) && el.scrollHeight <= el.clientHeight + 1) {
        e.preventDefault();
        el.scrollLeft += e.deltaY;
      }
    };
    el.addEventListener("wheel", wheel, { passive: false });
    return () => el.removeEventListener("wheel", wheel);
  }, [pps, zoomTo]);

  // the playhead moves without redrawing the rows
  const held = useRef(0);
  useEffect(() => {
    let raf = 0;
    let was = -1;
    const f = () => {
      raf = requestAnimationFrame(f);
      const el = box.current;
      const x = now() * pps;
      if (x === was) return;
      was = x;
      if (head.current) head.current.style.transform = `translateX(${x}px)`;
      if (el && playing && performance.now() > held.current && (x < el.scrollLeft || x > el.scrollLeft + room - 30)) el.scrollLeft = Math.max(0, x - 40);
    };
    raf = requestAnimationFrame(f);
    return () => cancelAnimationFrame(raf);
  }, [now, pps, playing, room]);

  // bring a newly chosen block into view
  useEffect(() => {
    const it = sel && rows.find((r) => r.id === sel.row)?.items?.find((i) => i.id === sel.id);
    const el = box.current;
    if (!it || !el || drag.current) return;
    if (it.end * pps < el.scrollLeft || it.start * pps > el.scrollLeft + room) el.scrollLeft = Math.max(0, it.start * pps - room / 3);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sel?.row, sel?.id]);

  const [t0, t1] = [left / pps - 20 / pps, (left + room) / pps + 20 / pps];

  // sound
  useEffect(() => {
    for (const r of rows) {
      const c = wave.current[r.id];
      if (!c || !r.levels) continue;
      const k = window.devicePixelRatio || 1;
      const [w, h] = [Math.round(room * k), Math.round((r.height - 6) * k)];
      if (c.width !== w) c.width = w;
      if (c.height !== h) c.height = h;
      const g = c.getContext("2d")!;
      g.clearRect(0, 0, w, h);
      g.fillStyle = "#6f8fb5";
      const { perSec, data } = r.levels;
      for (let x = 0; x < w; x++) {
        const a = Math.floor(((left + x / k) / pps) * perSec);
        const b = Math.max(a + 1, Math.floor(((left + (x + 1) / k) / pps) * perSec));
        let v = 0;
        for (let i = a; i < b && i < data.length; i++) v = Math.max(v, data[i]);
        if (a >= data.length) break;
        const y = Math.max(1, Math.sqrt(Math.min(1, v)) * h);
        g.fillRect(x, (h - y) / 2, 1, y);
      }
    }
  }, [rows, room, left, pps]);

  // ---------- dragging
  const drag = useRef<{ row: string; id: number; how: "move" | "start" | "end"; x: number; start: number; end: number; on: boolean; d: number } | null>(null);
  const edges = useMemo(() => rows.flatMap((r) => (r.items ?? []).flatMap((i) => [{ row: r.id, id: i.id, t: i.start }, { row: r.id, id: i.id, t: i.end }])), [rows]);
  const near = (e: React.PointerEvent, d: number) => {
    // catch on the playhead and on the edges of blocks in the other rows; Alt = free
    const g = drag.current!;
    if (e.altKey) return [d, null] as const;
    const mine = g.how === "end" ? [g.end + d] : g.how === "start" ? [g.start + d] : [g.start + d, g.end + d];
    let best: [number, number] | null = null;
    for (const t of [now(), 0, ...edges.filter((x) => x.row !== g.row && x.t > t0 && x.t < t1).map((x) => x.t)])
      for (const m of mine) if (Math.abs(t - m) * pps < 7 && (!best || Math.abs(t - m) < Math.abs(best[0]))) best = [t - m, t];
    return best ? ([d + best[0], best[1]] as const) : ([d, null] as const);
  };
  const down = (e: React.PointerEvent, row: string, it: TItem) => {
    if (e.button) return;
    e.stopPropagation();
    const r = e.currentTarget.getBoundingClientRect();
    const grip = Math.min(9, r.width / 4);
    const how = it.fixed ? "move" : e.clientX - r.left < grip ? "start" : r.right - e.clientX < grip ? "end" : "move";
    drag.current = { row, id: it.id, how, x: e.clientX, start: it.start, end: it.end, on: false, d: 0 };
    onSelect({ row, id: it.id });
    if (!it.fixed) e.currentTarget.setPointerCapture(e.pointerId);
  };
  const move = (e: React.PointerEvent) => {
    const g = drag.current;
    if (!g || !(e.buttons & 1)) return;
    if (!g.on && Math.abs(e.clientX - g.x) < 3) return;
    g.on = true;
    const [d, at] = near(e, (e.clientX - g.x) / pps);
    g.d = d;
    setSnap(at);
    onGrab(g.row, g.id, g.how, d, false);
  };
  const up = () => {
    const g = drag.current;
    drag.current = null;
    setSnap(null);
    if (g?.on) onGrab(g.row, g.id, g.how, g.d, true);
  };

  const act = useRef<Act>(null!);
  act.current = { down, move, up, open: (row, id) => onOpen?.(row, id) };

  const scrub = (e: React.PointerEvent) => {
    const x = e.clientX - box.current!.getBoundingClientRect().left - HEAD + box.current!.scrollLeft;
    held.current = performance.now() + 400;
    onSeek(Math.min(len - 0.01, Math.max(0, x / pps)));
  };
  const step = STEPS.find((s) => s * pps >= 64) ?? 3600;
  const ticks: number[] = [];
  for (let t = Math.max(0, Math.floor(t0 / step) * step); t <= Math.min(len, t1); t += step) ticks.push(t);

  return (
    <div className="tml">
      <div className="tml-tools">
        {tools}
        <span className="tml-zoom">
          <button aria-label="Zoom out" title="Zoom out" onClick={() => zoomTo(pps / 1.6)} disabled={!zoom}>−</button>
          <button onClick={() => { setZoom(0); if (box.current) box.current.scrollLeft = 0; setLeft(0); }} disabled={!zoom} title="Show the whole video">All</button>
          <button aria-label="Zoom in" title="Zoom in (or hold Cmd / Ctrl and scroll)" onClick={() => zoomTo(pps * 1.6)}>+</button>
        </span>
      </div>
      <div className="tml-box" ref={box} onScroll={(e) => setLeft(e.currentTarget.scrollLeft)}>
        <div className="tml-in" style={{ width: width + HEAD }}>
          <div
            className="tml-ruler"
            role="slider"
            aria-label="Position in the video"
            aria-valuemin={0}
            aria-valuemax={Math.round(len)}
            aria-valuenow={Math.round(now())}
            tabIndex={0}
            onKeyDown={(e) => { if (e.key === "ArrowLeft" || e.key === "ArrowRight") { e.preventDefault(); onSeek(Math.min(len, Math.max(0, now() + (e.key === "ArrowLeft" ? -1 : 1) * (e.shiftKey ? 1 : 0.04)))); } }}
            onPointerDown={(e) => { if (e.button) return; e.currentTarget.setPointerCapture(e.pointerId); scrub(e); }}
            onPointerMove={(e) => e.buttons & 1 && scrub(e)}
          >
            <span className="tml-corner" />
            {ticks.map((t) => <span key={t} className="tml-tick" style={{ left: HEAD + t * pps }}>{label(t, step)}</span>)}
          </div>
          {rows.map((r) => (
            <div key={r.id} className={`tml-row tml-${r.id}`} style={{ height: r.height }} data-row={r.id}
              onPointerDown={(e) => { if (!e.button && (e.target as HTMLElement).closest(".tml-item, .tml-mark, .tml-name") === null) { onSelect(null); scrub(e); } }}
              onDoubleClick={(e) => { if ((e.target as HTMLElement).closest(".tml-item, .tml-name") === null) r.onAdd?.((e.clientX - box.current!.getBoundingClientRect().left - HEAD + box.current!.scrollLeft) / pps); }}>
              <span className="tml-name">{r.label}</span>
              {r.levels && <canvas ref={(c) => { wave.current[r.id] = c; }} style={{ left: HEAD, width: room, height: r.height - 6 }} aria-hidden />}
              {!r.items?.length && !r.levels && r.hint && <span className="tml-hint" style={{ left: HEAD }}>{r.hint}</span>}
              {r.items && <Blocks row={r.id} items={r.items} pps={pps} t0={t0} t1={t1} chosen={sel?.row === r.id ? sel.id : null} act={act} />}
              {r === rows.find((x) => x.id === "picture") && marks.map((m, i) => m.t > t0 && m.t < t1 && (
                <button key={i} className={`tml-mark ${m.on ? "on" : ""}`} title={m.title} aria-label={m.title} style={{ left: HEAD + m.t * pps }} onPointerDown={(e) => e.stopPropagation()} onClick={m.onClick} />
              ))}
            </div>
          ))}
          {snap !== null && <div className="tml-snap" style={{ left: HEAD + snap * pps }} />}
          <div className="tml-head" ref={head} style={{ left: HEAD }} />
        </div>
      </div>
    </div>
  );
}
