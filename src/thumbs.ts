import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";

/** Small pictures of clips, made one at a time and only while nothing plays. */
const have = new Map<string, string>();
const bad = new Set<string>();
let queue: { key: string; path: string; time: number }[] = [];
const waiting = new Map<string, Set<() => void>>();
let busy = false;
let still = true;
const next = () => {
  if (busy || !still) return;
  while (queue.length && !waiting.get(queue[queue.length - 1].key)?.size) queue.pop(); // no longer on screen
  const q = queue.pop(); // the newest wish first
  if (!q) return;
  busy = true;
  invoke<string>("clip_thumb", { path: q.path, time: q.time })
    .then((u) => {
      if (!u?.startsWith("data:")) return void bad.add(q.key);
      if (have.size > 600) have.delete(have.keys().next().value!);
      have.set(q.key, u);
      waiting.get(q.key)?.forEach((f) => f());
    })
    .catch(() => bad.add(q.key))
    .finally(() => {
      busy = false;
      next();
    });
};
/** The colours of this file changed. */
export function forgetThumbs(path: string) {
  for (const k of [...have.keys(), ...bad]) if (k.startsWith(`${path}|`)) have.delete(k), bad.delete(k);
  for (const [k, l] of waiting) if (k.startsWith(`${path}|`)) {
    if (!queue.some((q) => q.key === k)) queue.push({ key: k, path, time: +k.slice(k.lastIndexOf("|") + 1) });
    l.forEach((f) => f());
  }
  next();
}
export const thumbsRest = (rest: boolean) => {
  still = !rest;
  next();
};
export function useThumb(path: string, time: number): string | undefined {
  const key = `${path}|${time.toFixed(2)}`;
  const [, draw] = useState(0);
  useEffect(() => {
    if (!path || have.has(key) || bad.has(key)) return;
    const f = () => draw((n) => n + 1);
    const s = waiting.get(key) ?? new Set();
    waiting.set(key, s.add(f));
    queue = [...queue.filter((q) => q.key !== key), { key, path, time }];
    next();
    return () => {
      s.delete(f);
      if (!s.size) waiting.delete(key);
    };
  }, [key, path, time]);
  return have.get(key);
}
