import { useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open as pickPath } from "@tauri-apps/plugin-dialog";
import { lookForMedia, say, reconnect, useProject } from "./project";
import { saveNow } from "./work";
import { Found, search, useLost } from "./relink";

const baseName = (p: string) => p.split(/[\\/]/).pop() ?? p;
const dirName = (p: string) => p.slice(0, Math.max(p.lastIndexOf("/"), p.lastIndexOf("\\")));
const isPhoto = (p: string) => !/\.(mp4|mov|m4v|mkv|avi|mxf|mts|m2ts|webm|3gp|insv|lrf|wav|mp3|m4a|aac|aiff?|flac|ogg|opus|caf|wma|bwf|cube)$/i.test(p);
const files = (n: number) => `${n} file${n === 1 ? "" : "s"}`;

/** Files of this project that can't be found: a line at the bottom, and the window that finds them. */
export function MissingFiles() {
  const { lost, found, back } = useLost();
  const project = useProject();
  const [open, setOpen] = useState(false);
  const [quiet, setQuiet] = useState(false);
  const [got, setGot] = useState<Record<string, Found>>({});
  const [ok, setOk] = useState<Record<string, boolean>>({}); // the ones in doubt that were ticked
  const [seen, setSeen] = useState<number | null>(null); // looking now
  const folder = useRef<string | undefined>(undefined);
  useEffect(() => setGot(Object.fromEntries(found.map((f) => [f.path, f]))), [found]);
  useEffect(() => {
    void lookForMedia();
    const show = async () => {
      await lookForMedia();
      setQuiet(false);
      setOpen(true);
    };
    window.addEventListener("jg-missing", show);
    const un = listen<number>("find-progress", (e) => setSeen((s) => (s === null ? s : e.payload)));
    return () => {
      window.removeEventListener("jg-missing", show);
      un.then((f) => f());
    };
  }, []);
  // a drive that was plugged in meanwhile
  const waiting = lost.length > 0;
  useEffect(() => {
    if (!waiting) return;
    let at = 0;
    const look = () => {
      if (Date.now() - at < 4000) return;
      at = Date.now();
      void lookForMedia();
    };
    window.addEventListener("focus", look);
    return () => window.removeEventListener("focus", look);
  }, [waiting]);
  useEffect(() => {
    if (open && !lost.length && !back) {
      setOpen(false);
      say({ text: "Every file of this project is where it should be" });
    }
  }, [open, lost.length, back]);

  const use = useMemo(() => lost.flatMap((l) => (got[l.path]?.to && (got[l.path].sure || ok[l.path]) ? [[l.path, got[l.path].to!] as [string, string]] : [])), [lost, got, ok]);
  const photos = lost.filter((l) => isPhoto(l.path) && !use.some((u) => u[0] === l.path));
  if (back)
    return (
      <div className="lost-bar" role="status"><span>The missing files are back.</span><button className="primary" autoFocus onClick={async () => (await saveNow(), location.reload())}>Show them</button></div>
    );
  if (!lost.length) return null;

  const look = async (where: string[]) => {
    const left = lost.filter((l) => !got[l.path]?.sure);
    setSeen(0);
    const f = await search(left, where, project.path).catch(() => [] as Found[]);
    setSeen(null);
    const hits = f.filter((x) => x.to);
    setGot((g) => ({ ...g, ...Object.fromEntries(hits.map((x) => [x.path, x])) }));
    if (!hits.length) say({ text: "None of them are in that folder. Try the drive or the folder above it.", bad: true });
  };
  const chooseFolder = async () => {
    const d = await pickPath({ directory: true, title: "Where are the files now? Choose the folder or the drive", defaultPath: folder.current });
    if (typeof d !== "string") return;
    folder.current = d;
    await look([d]);
  };
  const one = async (path: string) => {
    const ext = baseName(path).split(".").pop()!;
    const f = await pickPath({ multiple: false, title: `Where is ${baseName(path)}?`, defaultPath: folder.current, filters: [{ name: ext.toUpperCase(), extensions: [ext.toLowerCase(), ext.toUpperCase()] }] });
    if (typeof f !== "string") return;
    folder.current = dirName(f);
    setGot((g) => ({ ...g, [path]: { path, to: f, sure: true, why: null } }));
    // the others are usually beside it
    const left = lost.filter((l) => l.path !== path && !got[l.path]?.to);
    if (!left.length) return;
    setSeen(0);
    const more = (await search(left, [dirName(f)], project.path).catch(() => [] as Found[])).filter((x) => x.to && x.sure);
    setSeen(null);
    setGot((g) => ({ ...g, ...Object.fromEntries(more.map((x) => [x.path, x])) }));
  };
  const all = use.length === lost.length;

  if (!open)
    return quiet ? null : (
      <div className="lost-bar" role="alert">
        <span>{found.length === lost.length ? `${files(lost.length)} moved, and JoshGrade found ${lost.length === 1 ? "it" : "them all"}.` : `${files(lost.length)} of this project can't be found. Plug in the drive, or show where ${lost.length === 1 ? "it is" : "they are"} now.`}</span>
        {found.length === lost.length ? <button className="primary" onClick={() => reconnect(new Map(use))}>Reconnect</button> : <button className="primary" onClick={() => setOpen(true)}>Find them…</button>}
        <button className="link" onClick={() => setQuiet(true)}>Not now</button>
      </div>
    );
  return (
    <div className="modal-veil" onKeyDown={(e) => (e.stopPropagation(), e.key === "Escape" && seen === null && setOpen(false))}>
      <div className="modal lost" role="dialog" aria-modal="true" aria-labelledby="lost-t">
        <div className="lost-top">
          <h3 id="lost-t">{all ? `Found ${lost.length === 1 ? "it" : `all ${lost.length}`}` : `${files(lost.length)} can't be found`}</h3>
          <p>{all ? "Check that these are the right ones, then reconnect. Your edits stay as they are." : "They were moved or renamed, or their drive isn't plugged in. Choose the folder or drive they are on now; folders inside it are searched too."}</p>
        </div>
        <ul className="lost-list">
          {lost.map((l) => {
            const f = got[l.path];
            const doubt = !!f?.to && !f.sure;
            return (
              <li key={l.path} className={f?.to && !doubt ? "found" : ""}>
                {doubt ? <input type="checkbox" checked={!!ok[l.path]} aria-label={`Use this one for ${baseName(l.path)}`} onChange={(e) => setOk((o) => ({ ...o, [l.path]: e.target.checked }))} /> : <i aria-hidden>{f?.to ? "✓" : "?"}</i>}
                <div title={f?.to ?? l.path}>
                  <b>{baseName(l.path)}</b>
                  <small><bdi>{f?.to ? dirName(f.to) : `was in ${dirName(l.path)}`}</bdi></small>
                  {doubt && <span className="warn-text small">{f.why === "size" ? "Same name, but another size. Tick it only if it is the same one." : "More than one file has this name. Tick it if this is the right one, or choose it yourself."}</span>}
                </div>
                <button disabled={seen !== null} onClick={() => one(l.path)}>Choose…</button>
              </li>
            );
          })}
        </ul>
        <div className="lost-foot">
          {seen !== null ? (
            <><span className="muted" role="status">Looking… {seen ? `${seen.toLocaleString("en")} files so far` : ""}</span><button onClick={() => invoke("media_find_stop")}>Stop</button></>
          ) : (
            <>
              {photos.length > 0 && !all ? <button className="link apart" title="The photo files themselves aren't touched" onClick={() => reconnect(new Map(use), photos.map((p) => p.path))}>Take {photos.length === 1 ? "the missing photo" : `${photos.length} missing photos`} out of the project</button> : <span className="apart" />}
              <button onClick={() => setOpen(false)}>Later</button>
              <button className={use.length ? "" : "primary"} onClick={chooseFolder}>{use.length ? "Look in another folder…" : "Choose the folder or drive…"}</button>
              {use.length > 0 && <button className="primary" onClick={() => reconnect(new Map(use))}>Reconnect {files(use.length)}</button>}
            </>
          )}
        </div>
      </div>
    </div>
  );
}
