import { ReactNode, useEffect, useRef, useState } from "react";

/** Reads "0.42,0.7" (a spot on the picture, as fractions); null for named positions. */
export const point = (p: string): [number, number] | null => {
  const m = p.match(/^([\d.]+),([\d.]+)$/);
  return m ? [+m[1], +m[2]] : null;
};

/**
 * Lets words be dragged to where they should sit. Wrap whatever draws them; it fills the picture.
 * The drag moves the drawing itself, so it stays smooth, and the new spot is reported on release.
 */
export function PlaceLayer({ children, onPlace, onTap, drawn }: { children: ReactNode; onPlace: (position: string) => void; onTap?: () => void; /** Changes when the words have been drawn in their new spot. */ drawn: unknown }) {
  const ref = useRef<HTMLDivElement>(null);
  const from = useRef<{ x: number; y: number; cx: number; cy: number; w: number; h: number } | null>(null);
  const [d, setD] = useState<{ x: number; y: number; mid: boolean } | null>(null);
  // after letting go, hold the words there until they are drawn in the new spot
  const held = useRef(0);
  const release = () => {
    window.clearTimeout(held.current);
    held.current = 0;
    from.current = null;
    setD(null);
  };
  useEffect(() => {
    if (held.current) release();
  }, [drawn]);
  const spot = (e: React.PointerEvent) => {
    const f = from.current!;
    let x = (f.cx + e.clientX - f.x) / f.w;
    const y = Math.min(0.97, Math.max(0.03, (f.cy + e.clientY - f.y) / f.h));
    // catches on the centre line
    const mid = Math.abs(x - 0.5) < 0.018;
    x = mid ? 0.5 : Math.min(0.97, Math.max(0.03, x));
    return { x, y, mid };
  };
  return (
    <div
      ref={ref}
      className={`place ${d ? "moving" : ""}`}
      title="Drag the words to place them"
      onPointerDown={(e) => {
        const box = ref.current!.getBoundingClientRect();
        const parts = [...ref.current!.querySelectorAll(".kinetic text, .tpl-anim")].map((p) => p.getBoundingClientRect()).filter((r) => r.width);
        if (e.button || held.current) return;
        if (!parts.length) return onTap?.();
        const [l, r] = [Math.min(...parts.map((p) => p.left)), Math.max(...parts.map((p) => p.right))];
        const [t, b] = [Math.min(...parts.map((p) => p.top)), Math.max(...parts.map((p) => p.bottom))];
        from.current = { x: e.clientX, y: e.clientY, cx: (l + r) / 2 - box.left, cy: (t + b) / 2 - box.top, w: box.width, h: box.height };
        e.currentTarget.setPointerCapture(e.pointerId);
      }}
      onPointerMove={(e) => {
        const f = from.current;
        if (f && !held.current && (d || Math.hypot(e.clientX - f.x, e.clientY - f.y) > 4)) setD(spot(e));
      }}
      onPointerUp={(e) => {
        if (!from.current || held.current) return;
        if (!d) {
          from.current = null;
          return onTap?.();
        }
        const s = spot(e);
        held.current = window.setTimeout(release, 700);
        onPlace(`${s.x.toFixed(3)},${s.y.toFixed(3)}`);
      }}
      onPointerCancel={release}
    >
      {d?.mid && !held.current && <span className="place-mid" aria-hidden />}
      <div className="place-in" style={d && from.current ? { transform: `translate(${d.x * from.current.w - from.current.cx}px, ${d.y * from.current.h - from.current.cy}px)` } : undefined}>{children}</div>
    </div>
  );
}
