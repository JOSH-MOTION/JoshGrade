import { CSSProperties, ReactNode, useEffect, useRef, useState } from "react";
import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

type Source = { src: string; reason: string | null };
const ready = new Map<string, Source>();

/**
 * What the player should show for a video. Heavy camera files (4K, 10-bit, ProRes, H.265…)
 * stutter or stay black in the built-in player, so a light copy is made once and played
 * instead; until it is ready the original is shown.
 */
export function usePreviewSource(path: string | undefined) {
  const [got, setGot] = useState<{ path: string; s: Source } | null>(null);
  const [making, setMaking] = useState<{ path: string; progress: number; reason: string } | null>(null);
  const [failed, setFailed] = useState<{ path: string; why: string } | null>(null);
  useEffect(() => {
    if (!path) return;
    let off = false;
    const known = ready.get(path);
    if (known) {
      setGot({ path, s: known });
      return;
    }
    const un = listen<{ path: string; progress: number; reason: string }>("proxy-progress", (e) => {
      if (!off && e.payload.path === path) setMaking(e.payload);
    });
    invoke<Source>("preview_source", { path })
      .then((s) => {
        if (s?.src) ready.set(path, s);
        if (!off && s?.src) setGot({ path, s });
      })
      .catch((e) => !off && setFailed({ path, why: String(e) }))
      .finally(() => !off && setMaking(null));
    return () => {
      off = true;
      un.then((f) => f());
      setMaking(null);
    };
  }, [path]);
  const s = path && got?.path === path ? got.s : undefined;
  return {
    url: path ? convertFileSrc(s?.src ?? path) : "",
    light: !!s?.reason,
    making: making && making.path === path ? making : null,
    failed: failed && failed.path === path ? failed.why : null,
  };
}

/** The line under a player that says what is happening with the light copy. */
export function PreviewNote({ p }: { p: ReturnType<typeof usePreviewSource> }) {
  if (p.making)
    return (
      <div className="pv-line" role="status">
        <div className="bar"><span style={{ width: `${p.making.progress * 100}%` }} /></div>
        <span>Making a light copy so this plays smoothly ({p.making.reason}). {Math.round(p.making.progress * 100)}%</span>
      </div>
    );
  if (p.failed) return <div className="pv-line warn-text" role="status">Couldn't make a light copy, so this is the original file: {p.failed}</div>;
  if (p.light) return <div className="pv-line">Playing a light copy. Your export uses the original file.</div>;
  return null;
}

/** The biggest frame of this shape that fits the space, so nothing is cropped or stretched. */
export function FitFrame({ ratio, className, style, children }: { ratio: number; className: string; style?: CSSProperties; children: ReactNode | ((w: number, h: number) => ReactNode) }) {
  const ref = useRef<HTMLDivElement>(null);
  const [room, setRoom] = useState({ w: 0, h: 0 });
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setRoom({ w: el.clientWidth, h: el.clientHeight }));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  const w = Math.floor(Math.min(room.w, room.h * ratio));
  return (
    <div className="fit" ref={ref}>
      <div className={className} style={{ ...style, width: w, height: Math.round(w / ratio) }}>{typeof children === "function" ? children(w, Math.round(w / ratio)) : children}</div>
    </div>
  );
}
