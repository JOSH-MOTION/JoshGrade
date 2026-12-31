import { CSSProperties, ReactNode, RefObject, useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

type Source = { src: string; reason: string | null };
type Making = { path: string; progress: number; reason: string };
/**
 * What the players show for each video. Heavy camera files (4K, 10-bit, ProRes, H.265, 50 fps…)
 * stutter or stay black in the built-in player, so a light copy is made once and played instead;
 * until it is ready the original is shown. Copies are made one at a time, the wanted one first.
 */
const ready = new Map<string, Source>();
const failed = new Map<string, string>();
const wanted = new Map<string, { path: string; force: boolean }[]>(); // by who asks
const forced = new Set<string>();
let making: Making | null = null;
let busy = false;
const watchers = new Set<() => void>();
const tell = () => watchers.forEach((f) => f());
const next = () => {
  if (busy) return;
  const w = [...wanted.values()].flat().find((x) => !failed.has(x.path) && (!ready.has(x.path) || (x.force && !ready.get(x.path)!.reason)));
  if (!w) return;
  busy = true;
  invoke<Source>("preview_source", w)
    .then((s) => (s?.src ? ready.set(w.path, s) : failed.set(w.path, "no answer")))
    .catch((e) => failed.set(w.path, String(e)))
    .finally(() => {
      busy = false;
      making = null;
      tell();
      next();
    });
};
let heard = false;
/** Say which videos `who` shows now or next, most urgent first. Replaces what it asked for before. */
export function wantLight(who: string, paths: string[]) {
  if (!heard) {
    heard = true;
    listen<Making>("proxy-progress", (e) => { making = e.payload; tell(); });
  }
  wanted.set(who, [...new Set(paths)].map((path) => ({ path, force: forced.has(path) })));
  next();
}
/** This video doesn't play smoothly on this computer: make a light copy even if the file looks easy. */
export function struggles(path: string) {
  if (forced.has(path) || ready.get(path)?.reason) return;
  forced.add(path);
  for (const l of wanted.values()) l.forEach((x) => x.path === path && (x.force = true));
  next();
}
/** The colours of this file changed: it needs another light copy, or none. */
export function forgetLight(path: string) {
  ready.delete(path);
  failed.delete(path);
  tell();
  next();
}
export const playUrl = (path: string) => convertFileSrc(ready.get(path)?.src ?? path);
export function useLight(paths: string[]) {
  const [, draw] = useState(0);
  useEffect(() => {
    const f = () => draw((n) => n + 1);
    watchers.add(f);
    return () => void watchers.delete(f);
  }, []);
  const path = paths[0];
  return {
    url: path ? playUrl(path) : "",
    light: !!path && !!ready.get(path)?.reason,
    making: making && paths.includes(making.path) ? making : null,
    failed: (path && failed.get(path)) || null,
  };
}
export function usePreviewSource(path: string | undefined, live = true) {
  const who = useId();
  useEffect(() => {
    wantLight(who, path && live ? [path] : []);
  }, [who, path, live]);
  useEffect(() => () => wantLight(who, []), [who]);
  return useLight(path ? [path] : []);
}

/**
 * Give a video element its file, and take it away while the player is out of sight, so a hidden
 * player holds no memory and does no work. The place in the video is kept through that, and when
 * the light copy takes over from the original. Also notices when this computer can't keep up.
 */
export function usePlayer(ref: RefObject<HTMLMediaElement | null>, path: string | undefined, url: string, live: boolean, again: unknown = null) {
  const at = useRef<{ path?: string; t: number }>({ t: 0 });
  useLayoutEffect(() => {
    const v = ref.current;
    if (!v) return;
    const note = () => {
      if (v.dataset.path && v.readyState > 0) at.current = { path: v.dataset.path, t: v.currentTime };
    };
    const want = live && path ? url : "";
    if ((v.dataset.url ?? "") !== want) {
      note();
      const going = !v.paused && at.current.path === path && !!want;
      v.dataset.url = want;
      v.dataset.path = path ?? "";
      if (want) {
        give(v, want, at.current.path === path ? at.current.t : 0);
        if (going) v.play().catch(() => {});
      } else empty(v);
    }
    return note;
  }, [ref, path, url, live, again]);
  useEffect(() => watchPlay(() => (live ? ref.current : null)), [ref, live]);
}
const goal = new WeakMap<HTMLMediaElement, number>();
/** Give a player a file and the moment to start from. (Safari's player forgets a moment set before it knows the file.) */
export function give(v: HTMLMediaElement, url: string, t: number) {
  goal.set(v, t);
  v.src = url;
  if (t > 0.01) v.currentTime = t;
  v.addEventListener("loadedmetadata", () => {
    const g = goal.get(v) ?? 0;
    if (v.getAttribute("src") === url && Math.abs(v.currentTime - g) > 0.02) v.currentTime = g;
  }, { once: true });
}
/** Move to a moment, also while the file is still being opened. */
export function to(v: HTMLMediaElement, t: number) {
  goal.set(v, t);
  v.currentTime = t;
}
export function empty(v: HTMLMediaElement) {
  v.pause();
  if (!v.getAttribute("src")) return;
  v.removeAttribute("src");
  v.load();
}
/** Looks once a second at the playing video; when it keeps falling behind, asks for a light copy. */
export function watchPlay(which: () => HTMLMediaElement | null | undefined) {
  let was: { v: HTMLMediaElement; t: number; at: number; drop: number; all: number } | null = null;
  let bad: boolean[] = [];
  const t = setInterval(() => {
    const v = which();
    const path = v?.dataset.path;
    if (!v || !path || v.paused || v.seeking || v.ended || document.hidden) return void (was = null);
    const q = (v as HTMLVideoElement).getVideoPlaybackQuality?.();
    const now = { v, t: v.currentTime, at: performance.now(), drop: q?.droppedVideoFrames ?? 0, all: q?.totalVideoFrames ?? 0 };
    if (was && was.v === v) {
      const wall = (now.at - was.at) / 1000;
      const went = now.t - was.t;
      if (wall < 2 && went >= 0 && went < wall * 1.6) {
        const frames = now.all - was.all;
        bad = [...bad.slice(-7), went < wall * 0.8 || (frames > 8 && (now.drop - was.drop) / frames > 0.15)];
        if (bad.filter(Boolean).length >= 3) {
          bad = [];
          struggles(path);
        }
      }
    }
    was = now;
  }, 1000);
  return () => clearInterval(t);
}

/** The line under a player that says what is happening with the light copy. */
export function PreviewNote({ p }: { p: ReturnType<typeof useLight> }) {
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
