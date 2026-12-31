import { useEffect, useRef } from "react";
import { invoke } from "@tauri-apps/api/core";

/**
 * The work in progress, kept on this computer by itself: every change is written a moment after it
 * is made, and Cmd/Ctrl+S writes it at once. Everything is read once, before the app is drawn, so
 * each part can simply start from what was there.
 */
let files: Record<string, string> = {};
export async function openWork() {
  try {
    files = (await Promise.race([invoke<Record<string, string>>("work_load"), new Promise<null>((r) => setTimeout(() => r(null), 4000))])) ?? {};
  } catch {
    files = {}; // nothing kept yet
  }
  // where 0.5 and 0.6 kept these two; moved, so that a new project really starts empty
  for (const [key, was] of [["timeline", "joshgrade-timeline"], ["trailer", "joshgrade-trailer"]]) {
    try {
      const old = localStorage.getItem(was);
      if (!old) continue;
      if (!files[key]) {
        await invoke("work_save", { key, json: old });
        files[key] = old;
      }
      localStorage.removeItem(was);
    } catch {
      /* next time */
    }
  }
}
/** All kept parts as they are now. */
export const parts = () => files;
/** A part that something else writes to disk (the photo list). */
export const setPart = (key: string, json: string) => void (files[key] = json);
/** Called after a part was written. */
let heard: (key: string) => void = () => {};
export const onWritten = (f: (key: string) => void) => void (heard = f);
/** Nothing more is written: another project is taking this one's place. */
let frozen = false;
export function freeze(on: boolean) {
  frozen = on;
  if (on) for (const [k, w] of waiting) clearTimeout(w.timer), waiting.delete(k);
}
/** Work that would be cut off by opening another project, and what to say about it. */
const holds = new Map<string, string>();
export const hold = (key: string, why: string | null) => void (why ? holds.set(key, why) : holds.delete(key));
export const held = () => [...holds.values()][0] ?? null;
export function saved<T>(key: string): T | null {
  try {
    return files[key] ? (JSON.parse(files[key]) as T) : null;
  } catch {
    return null;
  }
}

const waiting = new Map<string, { write: () => unknown; timer: ReturnType<typeof setTimeout> }>();
let chain: Promise<unknown> = Promise.resolve();
let failed: string | null = null;
const run = (key: string) => {
  const w = waiting.get(key);
  if (!w) return;
  waiting.delete(key);
  clearTimeout(w.timer);
  // one after another, so an older copy never lands on a newer one
  chain = chain.then(w.write).then(() => ((failed = null), heard(key)), (e) => void (failed = String(e)));
};
/** Write this a moment from now (a newer call for the same key replaces it). */
export function soon(key: string, write: () => unknown, ms = 500) {
  if (frozen) return;
  const w = waiting.get(key);
  if (w) clearTimeout(w.timer);
  waiting.set(key, { write, timer: setTimeout(() => run(key), ms) });
}
/** Write everything that is waiting, now. Gives the reason if it couldn't be written. */
export async function saveNow(): Promise<string | null> {
  [...waiting.keys()].forEach(run);
  await chain;
  return failed;
}
window.addEventListener("blur", () => void saveNow());
window.addEventListener("pagehide", () => void saveNow());

const tidy = (_: string, x: unknown) => (typeof x === "number" ? Math.round(x * 1e4) / 1e4 : x);
/** Keep `value` under `key` whenever it changes. */
export function useKept(key: string, value: unknown, parts: unknown[]) {
  const first = useRef(true);
  useEffect(() => {
    if (first.current) {
      first.current = false; // that is what was just read
      return;
    }
    if (value == null) return;
    soon(key, () => {
      const json = JSON.stringify(value, tidy);
      files[key] = json;
      return invoke("work_save", { key, json });
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, parts);
}

/** Files of remembered work that can't be reached (a drive that isn't plugged in). */
export const missingFiles = (paths: string[]) => (paths.length ? invoke<string[]>("work_missing", { paths: [...new Set(paths)] }).then((m) => m ?? []).catch(() => []) : Promise.resolve([]));
