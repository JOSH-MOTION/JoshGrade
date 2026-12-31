import { invoke } from "@tauri-apps/api/core";
import { useSyncExternalStore } from "react";
import { KEY as CAPTIONS, put } from "./keep";
import { missingFiles, parts } from "./work";

/**
 * Files a project uses that aren't where they were. A project only says where its photos and videos
 * are, so when a folder is moved or a drive gets another name they are looked for and the project
 * is told where they are now.
 */
type Json = Record<string, unknown>;
export type Lost = { path: string; size?: number };
export type Found = { path: string; to: string | null; sure: boolean; why: "size" | "several" | null };

const MEDIA = /\.(mp4|mov|m4v|mkv|avi|mxf|mts|m2ts|webm|3gp|insv|lrf|wav|mp3|m4a|aac|aiff?|flac|ogg|opus|caf|wma|bwf|jpe?g|png|webp|bmp|tiff?|heic|heif|hif|psd|dng|cr2|cr3|crw|nef|nrw|arw|srf|sr2|raf|rw2|rwl|orf|pef|srw|x3f|3fr|fff|iiq|erf|kdc|dcr|mrw|mos|cube)$/i;
const isPath = (x: string) => /^(\/|[A-Za-z]:[\\/]|\\\\)/.test(x) && x.length < 1500 && MEDIA.test(x);
const WHERE = ["video", "timeline", "edit", "trailer", "photos"];
const read = (t?: string | null): unknown => {
  try {
    return t ? JSON.parse(t) : null;
  } catch {
    return null;
  }
};

/** Every photo, video, sound and LUT the open project uses. */
export function mediaPaths(): string[] {
  const out = new Set<string>();
  const walk = (x: unknown) => {
    if (typeof x === "string") isPath(x) && out.add(x);
    else if (Array.isArray(x)) x.forEach((y) => walk(y));
    // clips a synced timeline named that were never found aren't part of the work
    else if (x && typeof x === "object") for (const [k, y] of Object.entries(x)) k !== "missing" && walk(y);
  };
  for (const k of WHERE) {
    const v = read(parts()[k]) as Json | null;
    walk(k === "photos" ? v?.photos : v);
  }
  return [...out];
}

/** The same work with other places in it: names as well as values. */
export function moved(files: Map<string, string>): Json {
  // the folders they were in as well: that is where exports are offered to go
  const dir = (p: string) => p.slice(0, Math.max(p.lastIndexOf("/"), p.lastIndexOf("\\")));
  const to = new Map([...[...files].reverse().map(([a, b]) => [dir(a), dir(b)] as [string, string]), ...files]);
  const go = (x: unknown): unknown =>
    typeof x === "string" ? (to.get(x) ?? x)
    : Array.isArray(x) ? x.map(go)
    : x && typeof x === "object" ? Object.fromEntries(Object.entries(x).map(([k, y]) => [to.get(k) ?? k, go(y)]))
    : x;
  // finished captions are kept under the name of their video
  for (let i = 0, n = localStorage.length, keys = Array.from({ length: n }, (_, j) => localStorage.key(j)!); i < n; i++) {
    const k = keys[i];
    if (!k?.startsWith(CAPTIONS)) continue;
    const path = k.slice(CAPTIONS.length, k.lastIndexOf("|"));
    const now = to.get(path);
    if (now) put(`${CAPTIONS}${now}${k.slice(k.lastIndexOf("|"))}`, localStorage.getItem(k)!);
  }
  return Object.fromEntries(["place", ...WHERE].map((k) => [k, go(read(parts()[k]))]).filter(([, v]) => v != null));
}

// ------------------------------------------------------------------ what is missing now
type State = { lost: Lost[]; /** Already found again, without having been asked. */ found: Found[]; back: boolean };
let state: State = { lost: [], found: [], back: false };
const watchers = new Set<() => void>();
const say = (s: State) => {
  state = s;
  watchers.forEach((w) => w());
};
export const useLost = () => useSyncExternalStore((w) => (watchers.add(w), () => void watchers.delete(w)), () => state);

export const search = (lost: Lost[], folders: string[], project: string | null) => invoke<Found[]>("media_find", { lost, folders, project }).then((f) => f ?? []);
/** Look which files are missing. `sizes`: what they were when they were last seen. */
export async function check(sizes: Record<string, number>, project: string | null) {
  const gone = await missingFiles(mediaPaths());
  if (!gone.length) return say({ lost: [], found: [], back: state.lost.length > 0 });
  const lost = gone.map((path) => ({ path, size: sizes[path] }));
  const found = (await search(lost, [], project).catch(() => [] as Found[])).filter((f) => f.to && f.sure);
  say({ lost, found, back: false });
}
