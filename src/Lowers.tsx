import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";

/** A name and title on screen. `at` is a moment on the tab's own clock. */
export type Lower = { id: number; name: string; role: string; design: string; side: "left" | "center" | "right"; color: string; at: number; len: number; scale: number };
type Part = { text: string | null; font: string; px: number; spacing: number; x: number; y: number; w: number; h: number; color: string; alpha: number; delay: number; take: number; enter: string };

const DESIGNS = [["box", "Boxes"], ["bar", "Bar"], ["panel", "Dark panel"], ["line", "Line"], ["ribbon", "Ribbon"]];
const COLORS = ["#D8402F", "#E7A928", "#2F6FD8", "#1E9E6A", "#8A4BD0", "#FFFFFF"];

/** What the engine expects, with the start in video time. */
export const plainLower = (l: Lower, start: number) => ({ name: l.name, role: l.role, design: l.design, side: l.side, color: l.color, start, len: l.len, scale: l.scale });

/** One lower third drawn exactly where the export burns it. `t` = seconds since it came in. */
export function LowerView({ l, t, w, h }: { l: Lower; t: number; w: number; h: number }) {
  const [parts, setParts] = useState<Part[]>([]);
  const key = JSON.stringify([l.name, l.role, l.design, l.side, l.color, l.scale, w, h]);
  useEffect(() => {
    let off = false;
    invoke<Part[]>("lower_layout", { lower: plainLower(l, 0), width: w, height: h }).then((p) => !off && setParts(p ?? [])).catch(() => {});
    return () => void (off = true);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key]);
  if (t < 0 || t >= l.len) return null;
  return (
    <svg className="lower" viewBox={`0 0 ${w} ${h}`} aria-hidden style={{ opacity: Math.min(1, (l.len - t) / 0.3) }}>
      {parts.map((p, i) => {
        const k = Math.max(0, Math.min(1, (t - p.delay) / p.take));
        if (!k) return null;
        const e = 1 - (1 - k) ** 3;
        const pad = p.text ? p.h * 0.45 : 0;
        const [x, y, bw, bh] = [p.x - pad, p.y - pad, p.w + pad * 2, p.h + pad * 2];
        const slide = p.text && p.enter === "up" ? (1 - e) * bh : p.text && p.enter === "drop" ? -(1 - e) * bh : 0;
        const open = slide || (p.text && (p.enter === "up" || p.enter === "drop")) ? { x, y, width: bw, height: bh }
          : p.enter === "left" ? { x: x + bw * (1 - e), y, width: bw * e, height: bh }
            : p.enter === "middle" ? { x: x + (bw * (1 - e)) / 2, y, width: bw * e, height: bh }
              : p.enter === "down" ? { x, y, width: bw, height: bh * e }
                : p.enter === "up" ? { x, y: y + bh * (1 - e), width: bw, height: bh * e }
                  : { x, y, width: bw * e, height: bh };
        const id = `lw-${l.id}-${i}`;
        return (
          <g key={i} clipPath={`url(#${id})`} opacity={p.alpha}>
            <clipPath id={id}><rect {...open} /></clipPath>
            {p.text
              ? <text x={p.x} y={p.y + p.h + slide} fontFamily={`"${p.font}"`} fontSize={p.px} letterSpacing={p.spacing} fill={p.color}>{p.text}</text>
              : <rect x={p.x} y={p.y} width={p.w} height={p.h} fill={p.color} />}
          </g>
        );
      })}
    </svg>
  );
}

let nextId = Date.now();

/** The panel for adding and changing them. */
export function LowerList({ list, set, now, clock, show }: {
  list: Lower[];
  set: (l: Lower[]) => void;
  /** Where the playhead is on this tab's clock. */
  now: () => number;
  clock: (t: number) => string;
  /** Move the player there. */
  show?: (l: Lower) => void;
}) {
  const edit = (id: number, p: Partial<Lower>) => set(list.map((l) => (l.id === id ? { ...l, ...p } : l)));
  return (
    <>
      {list.map((l) => (
        <div key={l.id} className="lw-item">
          <div className="lw-top">
            <input type="text" value={l.name} placeholder="Name" aria-label="Name" autoFocus={!l.name} onChange={(e) => edit(l.id, { name: e.target.value })} />
            <button className="link" aria-label={`Remove ${l.name || "name"}`} onClick={() => set(list.filter((x) => x.id !== l.id))}>×</button>
          </div>
          <input type="text" value={l.role} placeholder="Title or church (optional)" aria-label="Title" onChange={(e) => edit(l.id, { role: e.target.value })} />
          <div className="field-row">
            <label className="field"><span>Design</span>
              <select value={l.design} onChange={(e) => edit(l.id, { design: e.target.value })}>{DESIGNS.map(([id, n]) => <option key={id} value={id}>{n}</option>)}</select>
            </label>
            <label className="field"><span>Side</span>
              <select value={l.side} onChange={(e) => edit(l.id, { side: e.target.value as Lower["side"] })}>
                <option value="left">Left</option><option value="center">Centre</option><option value="right">Right</option>
              </select>
            </label>
            <label className="field"><span>Stays (s)</span><input type="number" min={2} max={30} step={0.5} value={l.len} onChange={(e) => edit(l.id, { len: Math.max(1, +e.target.value || 5) })} /></label>
          </div>
          <div className="lw-row">
            {COLORS.map((c) => <button key={c} className={`lw-color ${c === l.color ? "on" : ""}`} style={{ background: c }} aria-label={`Colour ${c}`} aria-pressed={c === l.color} onClick={() => edit(l.id, { color: c })} />)}
            <input type="color" value={l.color} aria-label="Your own colour" onChange={(e) => edit(l.id, { color: e.target.value })} />
          </div>
          <div className="lw-row">
            <button className="link" onClick={() => show?.(l)} disabled={!show} title="Show it in the player">Comes in at {clock(l.at)}</button>
            <button onClick={() => edit(l.id, { at: now() })}>Move to playhead</button>
          </div>
        </div>
      ))}
      <button className="wide" onClick={() => set([...list, { ...(list[list.length - 1] ?? { design: "box", side: "left", color: COLORS[0], len: 5, scale: 1 }), id: nextId++, name: "", role: "", at: now() } as Lower])}>Add a name…</button>
    </>
  );
}
