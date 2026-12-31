import { invoke } from "@tauri-apps/api/core";
import { open as pickFile, save as pickPlace } from "@tauri-apps/plugin-dialog";
import { useSyncExternalStore } from "react";
import { KEY as CAPTIONS, put } from "./keep";
import { startFilmed } from "./Filmed";
import { check as checkMedia, mediaPaths, moved } from "./relink";
import { freeze, held, onWritten, parts, saveNow, saved } from "./work";

/**
 * Projects. Everything is still kept by itself while you work (work.ts), so closing the app or a
 * crash loses nothing. A project is that work under a name, in a file of its own, saved when you
 * say so. Opening one puts its parts in place of the present ones and draws the app again.
 */
type State = { path: string | null; name: string; /** What each part was when last saved. */ clean: Record<string, string>; /** How big each file was when it was last seen, to know it again. */ sizes?: Record<string, number> };
export type Entry = { path: string; name: string; when: number; aside: boolean };
type Json = Record<string, unknown>;

const KEYS = ["video", "timeline", "edit", "trailer", "photos", "captions"];
const RECENT = "joshgrade.recent";
const FILTER = [{ name: "JoshGrade project", extensions: ["joshgrade"] }];
const stem = (p: string) => (p.split(/[\\/]/).pop() ?? p).replace(/\.[^.]+$/, "");
const read = <T,>(t: string | null | undefined): T | null => {
  try {
    return t ? (JSON.parse(t) as T) : null;
  } catch {
    return null;
  }
};

// ------------------------------------------------------------------ what a project is made of
type Photos = { photos?: string[]; selected?: string | null; settings?: Json; marks?: Json; snapshots?: Json };
/** From the list of every photo ever edited, the ones in this project. */
export function photoPart(catalog: string | null): string {
  const c = read<Photos>(catalog) ?? {};
  const list = c.photos ?? [];
  const only = (m?: Json) => Object.fromEntries(list.filter((p) => m && p in m).map((p) => [p, m![p]]));
  return JSON.stringify({ photos: list, selected: c.selected ?? null, settings: only(c.settings), marks: only(c.marks), snapshots: only(c.snapshots) });
}
/** The finished captions of the videos in this project. */
function captionPart(): string {
  const p = parts();
  const all = KEYS.filter((k) => k !== "photos" && k !== "captions").map((k) => p[k] ?? "").join("\n");
  const out: Json = {};
  for (let i = 0; i < localStorage.length; i++) {
    const k = localStorage.key(i)!;
    if (!k.startsWith(CAPTIONS)) continue;
    const path = k.slice(CAPTIONS.length, k.lastIndexOf("|"));
    if (all.includes(JSON.stringify(path))) out[k] = read(localStorage.getItem(k));
  }
  return JSON.stringify(out);
}
const partOf = (key: string) => (key === "captions" ? captionPart() : parts()[key]);

/** The same work always gives the same text: names in order, without what is only a place on the screen. */
function meaning(key: string, text?: string): string {
  const v = read<Json>(text);
  if (!v) return "";
  const drop = (o: unknown, ...names: string[]) => Object.fromEntries(Object.entries((o ?? {}) as Json).filter(([k]) => !names.includes(k)));
  const some = (...l: unknown[]) => l.some((x) => Array.isArray(x) && x.length > 0);
  let m: unknown = v;
  if (key === "timeline") {
    if (!(v.open as Json)?.scene) return "";
    m = drop(v, "T", "at", "picked");
  } else if (key === "edit") {
    if (!some(v.clips)) return "";
    m = drop(v, "sel");
  } else if (key === "trailer") {
    if (!some(v.lines)) return "";
  } else if (key === "video") {
    const [s, c] = [(v.sync ?? {}) as Json, (v.cap ?? {}) as Json];
    const filmed = Object.keys((v.filmed ?? {}) as Json).length > 0;
    if (!some(s.clips, s.recs, c.items, v.trailerItems)) return filmed ? JSON.stringify(v.filmed) : "";
    m = { ...drop(v, "tab", "cutOpen", ...(filmed ? [] : ["filmed"])), sync: drop(s, "selectedClip"), cap: drop(c, "sel", "model", "language") };
  } else if (key === "photos") {
    if (!some(v.photos)) return "";
    m = { ...drop(v, "selected"), photos: [...(v.photos as string[])].sort() };
  } else if (key === "captions") {
    if (!Object.keys(v).length) return "";
    m = Object.fromEntries(Object.entries(v).map(([k, x]) => [k, (x as Json)?.t]));
  }
  const tidy = (x: unknown): unknown =>
    Array.isArray(x) ? x.map(tidy) : x && typeof x === "object" ? Object.fromEntries(Object.keys(x).sort().filter((k) => (x as Json)[k] != null).map((k) => [k, tidy((x as Json)[k])])) : x;
  return JSON.stringify(tidy(m));
}
/** A short mark of a long text (cyrb53). */
function mark(s: string): string {
  if (!s) return "";
  let [a, b] = [0xdeadbeef, 0x41c6ce57];
  for (let i = 0; i < s.length; i++) {
    const c = s.charCodeAt(i);
    a = Math.imul(a ^ c, 2654435761);
    b = Math.imul(b ^ c, 1597334677);
  }
  a = Math.imul(a ^ (a >>> 16), 2246822507) ^ Math.imul(b ^ (b >>> 13), 3266489909);
  b = Math.imul(b ^ (b >>> 16), 2246822507) ^ Math.imul(a ^ (a >>> 13), 3266489909);
  return `${s.length}.${(4294967296 * (2097151 & b) + (a >>> 0)).toString(36)}`;
}

// ------------------------------------------------------------------ the one that is open
let state: State = { path: null, name: "", clean: {} };
const changed = new Set<string>();
let shown = { name: "", path: null as string | null, dirty: false };
const watchers = new Set<() => void>();
const tell = () => {
  shown = { name: state.name, path: state.path, dirty: changed.size > 0 };
  watchers.forEach((w) => w());
};
export const useProject = () => useSyncExternalStore((w) => (watchers.add(w), () => void watchers.delete(w)), () => shown);
const keepState = () => invoke("work_save", { key: "project", json: JSON.stringify(state) }).catch(() => {});

function check(key: string) {
  const m = mark(meaning(key, partOf(key)));
  if (m === (state.clean[key] ?? "")) changed.delete(key);
  else changed.add(key);
}
/** Compare everything with what was last saved. */
function dirty() {
  KEYS.forEach(check);
  tell();
  return changed.size > 0;
}
const allMarks = () => Object.fromEntries(KEYS.map((k) => [k, mark(meaning(k, partOf(k)))]));

let touched = false;
/** Once, after the kept work was read and before the app is drawn. */
export async function startProject() {
  const s = saved<State>("project");
  if (s) state = { path: s.path ?? null, name: s.name ?? "", clean: s.clean ?? {}, sizes: s.sizes ?? {} };
  await startFilmed();
  parts().photos = photoPart(await invoke<string | null>("catalog_load").catch(() => null));
  dirty();
  for (const e of ["pointerdown", "keydown", "drop"]) window.addEventListener(e, () => (touched = true), { capture: true, once: true });
  onWritten((key) => {
    const k = key.startsWith("captions:") ? "captions" : key;
    if (!KEYS.includes(k) || changed.has(k)) return; // known to have changed: looked at again before leaving
    const was = changed.size;
    check(k);
    // what the app fills in by itself while a project opens is not a change you made
    if (!touched && !was && changed.size) {
      state.clean[k] = mark(meaning(k, partOf(k)));
      changed.clear();
      void keepState();
    }
    if (changed.size !== was) tell();
  });
}

// ------------------------------------------------------------------ messages and the question
type Say = { text: string; bad?: boolean } | null;
let sayTo: (s: Say) => void = () => {};
export const onSay = (f: (s: Say) => void) => void (sayTo = f);
export const say = (s: Say) => sayTo(s);
type Answer = "save" | "no" | "cancel";
let askTo: (name: string, answer: (a: Answer) => void) => void = (_, a) => a("cancel");
export const onAsk = (f: typeof askTo) => void (askTo = f);

/** A name for work that has none yet. */
function guess(): string {
  const p = parts();
  const t = read<{ open?: { name?: string } }>(p.timeline)?.open?.name;
  const v = read<{ sync?: { clips?: { path: string }[] }; cap?: { items?: { path: string }[] } }>(p.video);
  const e = read<{ clips?: { path: string }[] }>(p.edit)?.clips?.[0]?.path;
  const ph = read<Photos>(p.photos)?.photos?.[0];
  const first = v?.cap?.items?.[0]?.path ?? e ?? v?.sync?.clips?.[0]?.path;
  const name = state.name || t || (first && stem(first)) || (ph && ph.split(/[\\/]/).slice(-2, -1)[0]) || "Untitled project";
  return name.replace(/[<>:"/\\|?*\x00-\x1f]/g, " ").trim() || "Untitled project";
}

const recent = () => read<string[]>(localStorage.getItem(RECENT)) ?? [];
const remember = (path: string) => put(RECENT, JSON.stringify([path, ...recent().filter((p) => p !== path)].slice(0, 20)));
export const listProjects = () => invoke<Entry[]>("project_list", { recent: recent() }).then((l) => l ?? []).catch(() => [] as Entry[]);

/** How big the files are that are there now; those that aren't keep what was known. */
async function measure() {
  const all = mediaPaths();
  const now = (await invoke<Record<string, number>>("media_sizes", { paths: all }).catch(() => null)) ?? {};
  state.sizes = Object.fromEntries(all.map((p) => [p, now[p] ?? state.sizes?.[p]]).filter((x) => typeof x[1] === "number"));
}
/** Which files of this project are missing, and are they somewhere obvious? */
export async function lookForMedia() {
  await checkMedia(state.sizes ?? {}, state.path);
  await measure();
  await keepState();
}
/** The files were found somewhere else: use them from there. */
export const reconnect = (to: Map<string, string>, without: string[] = []) =>
  one(async () => {
    const why = held();
    if (why) return sayTo({ text: why, bad: true });
    await saveNow();
    const next = moved(to);
    const gone = new Set(without);
    const ph = next.photos as Photos | undefined;
    if (ph?.photos) ph.photos = ph.photos.filter((p) => !gone.has(p));
    const n = to.size;
    await change(next, { path: state.path, name: state.name }, { unsaved: false, clean: "as it was", note: n ? `Reconnected ${n} file${n > 1 ? "s" : ""}` : "Taken out" });
  });

const whole = () =>
  JSON.stringify({
    app: "JoshGrade", v: 1, saved: new Date().toISOString(), sizes: state.sizes ?? {},
    parts: Object.fromEntries(["place", ...KEYS].map((k) => [k, read(partOf(k))]).filter(([, v]) => v != null)),
  });

async function writeTo(path: string): Promise<boolean> {
  const why = await saveNow();
  if (why) return sayTo({ text: `Couldn't save: ${why}`, bad: true }), false;
  const clean = allMarks();
  await measure();
  try {
    await invoke("project_write", { path, json: whole() });
  } catch (e) {
    sayTo({ text: `${e}. Use File, Save as to put it somewhere else.`, bad: true });
    return false;
  }
  state = { path, name: stem(path), clean, sizes: state.sizes };
  remember(path);
  await keepState();
  dirty();
  sayTo({ text: `Saved “${state.name}”` });
  return true;
}
export const saveProject = () => (state.path ? writeTo(state.path) : saveProjectAs());
export async function saveProjectAs(): Promise<boolean> {
  const dir = state.path ? state.path.slice(0, Math.max(state.path.lastIndexOf("/"), state.path.lastIndexOf("\\"))) : await invoke<string>("project_home").catch(() => null);
  const name = `${guess()}.joshgrade`;
  let path = await pickPlace({ title: "Save the project", defaultPath: dir ? `${dir}${dir.includes("\\") ? "\\" : "/"}${name}` : name, filters: FILTER });
  if (!path) return false;
  if (!/\.joshgrade$/i.test(path)) path += ".joshgrade";
  return writeTo(path);
}

/** Before the present work makes room: may it go, and is it being left unsaved? */
async function leave(): Promise<{ unsaved: boolean } | null> {
  const why = held();
  if (why) return sayTo({ text: why, bad: true }), null;
  await saveNow();
  if (!dirty()) return { unsaved: false };
  const a = await new Promise<Answer>((r) => askTo(state.name || "Untitled project", r));
  if (a === "cancel") return null;
  if (a === "no") return { unsaved: true };
  return (await saveProject()) ? { unsaved: false } : null;
}

let busy = false;
const one = async (f: () => Promise<void>) => {
  if (busy) return;
  busy = true;
  try {
    await f();
  } catch (e) {
    freeze(false);
    sayTo({ text: String(e), bad: true });
  } finally {
    busy = false;
  }
};

/** Put `next` in place of the present work and draw the app again. */
async function change(next: Record<string, unknown>, to: { path: string | null; name: string }, how: { unsaved: boolean; clean: boolean | "as it was"; note: string; sizes?: Record<string, number> }) {
  await saveNow();
  if (how.unsaved) await invoke("project_aside", { name: guess(), json: whole() });
  // searches and analyses of the old project stop; exports in Jobs go on
  for (const c of ["media_cancel", "cut_cancel", "trailer_draft_cancel"]) await invoke(c).catch(() => {});
  freeze(true);
  const before = await invoke<string | null>("catalog_load").catch(() => null);
  const all = read<Photos & Json>(before) ?? {};
  const ph = (next.photos ?? {}) as Photos;
  await invoke("catalog_save", {
    json: JSON.stringify({
      ...all, v: 2, photos: ph.photos ?? [], selected: ph.selected ?? null,
      settings: { ...all.settings, ...ph.settings }, marks: { ...all.marks, ...ph.marks }, snapshots: { ...all.snapshots, ...ph.snapshots },
    }),
  });
  const caps = (next.captions ?? {}) as Json;
  for (const [k, v] of Object.entries(caps)) if (k.startsWith(CAPTIONS) && v) put(k, JSON.stringify(v));
  const text = Object.fromEntries(["place", "video", "timeline", "edit", "trailer"].filter((k) => next[k] != null).map((k) => [k, JSON.stringify(next[k])]));
  const clean = how.clean === "as it was" ? state.clean : how.clean ? Object.fromEntries(KEYS.map((k) => [k, next[k] == null ? "" : mark(meaning(k, JSON.stringify(next[k])))])) : {};
  try {
    await invoke("project_swap", { parts: { ...text, project: JSON.stringify({ ...to, clean, sizes: how.sizes ?? {} }) } });
  } catch (e) {
    if (before) await invoke("catalog_save", { json: before }).catch(() => {});
    throw e;
  }
  sessionStorage.setItem("joshgrade.note", how.note);
  location.reload();
  await new Promise(() => {}); // nothing more happens here
}

export const newProject = () =>
  one(async () => {
    const go = await leave();
    if (!go) return;
    // stay in the same room, with the same caption engine and language
    const v = read<{ tab?: string; cap?: { model?: string; language?: string } }>(parts().video);
    await change({ place: read(parts().place), video: { tab: v?.tab, cap: { model: v?.cap?.model, language: v?.cap?.language } } }, { path: null, name: "" }, { unsaved: go.unsaved, clean: true, note: "New project" });
  });

export const openProject = (from?: string | Entry) =>
  one(async () => {
    let [path, aside, name] = typeof from === "object" ? [from.path, from.aside, from.name] : [from ?? null, false, ""];
    if (path && path === state.path) return sayTo({ text: `“${state.name}” is already open` });
    const go = await leave();
    if (!go) return;
    if (!path) {
      const dir = state.path ?? recent()[0];
      const p = await pickFile({ title: "Open a project", multiple: false, filters: FILTER, defaultPath: dir ? dir.slice(0, Math.max(dir.lastIndexOf("/"), dir.lastIndexOf("\\"))) : undefined });
      if (typeof p !== "string") return;
      path = p;
      if (path === state.path && !go.unsaved) return sayTo({ text: `“${state.name}” is already open` });
    }
    const f = JSON.parse(await invoke<string>("project_read", { path })) as { parts: Record<string, unknown>; sizes?: Record<string, number> };
    name ||= stem(path);
    if (!aside) remember(path);
    // work that was left unsaved opens as unsaved work, so it can be given a name now
    await change(f.parts, aside ? { path: null, name } : { path, name }, { unsaved: go.unsaved, clean: !aside, note: `Opened “${name}”`, sizes: f.sizes });
  });

/** A project double-clicked in the Finder or Explorer, now or to start the app. */
export async function openAsked() {
  const p = await invoke<string | null>("project_asked").catch(() => null);
  if (typeof p === "string" && p) await openProject(p);
}
export const isProject = (p: string) => /\.joshgrade$/i.test(p);
