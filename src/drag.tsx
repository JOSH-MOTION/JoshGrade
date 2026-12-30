import { useEffect, useState } from "react";

/** Something carried from a panel to the timeline or the screen, with the mouse. */
export type Load = { kind: "media"; path: string } | { kind: "effect"; id: string } | { kind: "transition"; id: string };
type Held = { load: Load; label: string; x: number; y: number };
let held: Held | null = null;
let draw: ((h: Held | null) => void) | null = null;

/** Call on pointer down; a small movement starts the drag, so clicks still work. */
export function carry(e: React.PointerEvent, load: Load, label: string) {
  if (e.button) return;
  const [x0, y0] = [e.clientX, e.clientY];
  const move = (m: PointerEvent) => {
    if (!held && Math.hypot(m.clientX - x0, m.clientY - y0) < 5) return;
    m.preventDefault();
    held = { load, label, x: m.clientX, y: m.clientY };
    draw?.(held);
    window.dispatchEvent(new CustomEvent("jg-carry", { detail: held }));
  };
  const up = (m: PointerEvent) => {
    window.removeEventListener("pointermove", move);
    window.removeEventListener("pointerup", up);
    window.removeEventListener("pointercancel", up);
    const h = held;
    held = null;
    draw?.(null);
    window.dispatchEvent(new CustomEvent("jg-carry", { detail: null }));
    if (h && m.type === "pointerup") window.dispatchEvent(new CustomEvent("jg-drop", { detail: { ...h, x: m.clientX, y: m.clientY } }));
  };
  window.addEventListener("pointermove", move);
  window.addEventListener("pointerup", up);
  window.addEventListener("pointercancel", up);
}
export function Carried() {
  const [h, set] = useState<Held | null>(null);
  useEffect(() => {
    draw = set;
    return () => void (draw = null);
  }, []);
  return h && <div className="carried" style={{ transform: `translate(${h.x + 12}px, ${h.y + 10}px)` }}>{h.label}</div>;
}
export type Dropped = Held;
