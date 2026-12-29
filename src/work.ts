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
}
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
  chain = chain.then(w.write).then(() => void (failed = null), (e) => void (failed = String(e)));
};
/** Write this a moment from now (a newer call for the same key replaces it). */
export function soon(key: string, write: () => unknown, ms = 500) {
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
