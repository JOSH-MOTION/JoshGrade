import { useEffect, useState, useSyncExternalStore } from "react";
import { invoke } from "@tauri-apps/api/core";
import { forgetLight } from "./preview";
import { forgetThumbs } from "./thumbs";
import { saved } from "./work";

/**
 * How each video was filmed: normal, or in log (C-Log, S-Log, V-Log…), which looks flat and grey
 * until it is turned into a normal picture. Many cameras write it into the file; otherwise it is
 * chosen here. The engine then turns it everywhere: playing, colour, captions and export.
 */
type Log = { id: string; name: string; maker: string };
/** Chosen by hand: a log's id, or "" for a normal picture. Not in here = as the camera says. */
let chosen: Record<string, string> = {};
let all: Log[] = [];
const watchers = new Set<() => void>();
export const useFilmed = () => useSyncExternalStore((w) => (watchers.add(w), () => void watchers.delete(w)), () => chosen);
const tell = () => invoke("video_logs", { files: chosen }).catch(() => {});

/** Before anything of a video is shown. */
export async function startFilmed() {
  chosen = saved<{ filmed?: Record<string, string> }>("video")?.filmed ?? {};
  if (Object.keys(chosen).length) await tell();
}
async function choose(paths: string[], id: string | null) {
  const next = { ...chosen };
  for (const p of paths) id === null ? delete next[p] : (next[p] = id);
  chosen = next;
  await tell();
  paths.forEach((p) => (forgetLight(p), forgetThumbs(p)));
  watchers.forEach((w) => w());
}

export function FilmedIn({ paths, what }: { paths: string[]; /** "this clip", "Camera A". */ what: string }) {
  const now = useFilmed();
  const [list, setList] = useState(all);
  const [said, setSaid] = useState<Record<string, string | null>>({});
  useEffect(() => {
    if (!all.length) invoke<Log[]>("video_log_list").then((l) => setList((all = l ?? []))).catch(() => {});
  }, []);
  const key = paths.join("|");
  useEffect(() => {
    let off = false;
    if (paths.length) invoke<Record<string, string | null>>("video_log_said", { paths }).then((s) => !off && setSaid(s ?? {})).catch(() => {});
    return () => void (off = true);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key]);
  if (!paths.length) return null;
  const name = (id: string) => { const l = list.find((x) => x.id === id); return l ? `${l.maker} ${l.name}` : id; };
  const p = paths[0];
  const camera = said[p]; // undefined = it doesn't say; null = it says that this is normal
  const v = now[p] ?? "auto";
  const makers = [...new Set(list.map((l) => l.maker))];
  return (
    <>
      <label className="field"><span>Filmed in ({what})</span>
        <select aria-label="Filmed in" value={v} onChange={(e) => choose(paths, e.target.value === "auto" ? null : e.target.value)}>
          <option value="auto">{camera ? `${name(camera)} (from the camera)` : "Normal colour"}</option>
          {(camera || v === "") && <option value="">Normal colour</option>}
          {makers.map((m) => <optgroup key={m} label={m}>{list.filter((l) => l.maker === m).map((l) => <option key={l.id} value={l.id}>{l.name}</option>)}</optgroup>)}
        </select>
      </label>
      <p className="save-hint">{
        v !== "auto" && v !== "" ? "Turned into normal colour everywhere, before auto colour. If skin looks too strong or too pale, try the other colour space of the same log."
        : camera && v === "auto" ? "The camera wrote this in the file, so it is already turned into normal colour."
        : "Is the video flat and grey? Then it was filmed in log: choose which one, and JoshGrade turns it into normal colour first."
      }</p>
    </>
  );
}
