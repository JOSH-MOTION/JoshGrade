import { useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { keys } from "./keys";
import { MissingFiles } from "./MissingFiles";
import { Entry, listProjects, newProject, onAsk, onSay, openAsked, openProject, say, saveProject, saveProjectAs, useProject } from "./project";

function when(ms: number) {
  const d = new Date(ms);
  const day = (x: Date) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
  const ago = Math.round((day(new Date()) - day(d)) / 86400000);
  const t = d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  return ago === 0 ? `Today ${t}` : ago === 1 ? `Yesterday ${t}` : d.toLocaleDateString([], { day: "numeric", month: "short", ...(d.getFullYear() === new Date().getFullYear() ? {} : { year: "numeric" }) });
}

/** The tab on the screen opens its Export window. */
function startExport() {
  if (window.dispatchEvent(new Event("jg-export", { cancelable: true }))) say({ text: "Open a video in Timeline or Edit first, then export it from there." });
}

/** The File menu and the name of the open project, in the bar at the top. */
export function FileMenu() {
  const p = useProject();
  const [open, setOpen] = useState(false);
  const [list, setList] = useState<Entry[] | null>(null);
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    setList(null);
    listProjects().then(setList);
    box.current?.querySelector<HTMLElement>("[role=menuitem]")?.focus();
    const out = (e: PointerEvent) => !box.current?.contains(e.target as Node) && setOpen(false);
    const key = (e: KeyboardEvent) => {
      if (e.key === "Escape") return e.stopPropagation(), setOpen(false), box.current?.querySelector<HTMLElement>(".file-btn")?.focus();
      const step = e.key === "ArrowDown" ? 1 : e.key === "ArrowUp" ? -1 : 0;
      if (!step) return;
      e.preventDefault();
      e.stopPropagation();
      const all = [...(box.current?.querySelectorAll<HTMLElement>("[role=menuitem]:not(:disabled)") ?? [])];
      all[(all.indexOf(document.activeElement as HTMLElement) + step + all.length) % all.length]?.focus();
    };
    window.addEventListener("pointerdown", out, true);
    window.addEventListener("keydown", key, true);
    return () => {
      window.removeEventListener("pointerdown", out, true);
      window.removeEventListener("keydown", key, true);
    };
  }, [open]);
  const item = (label: string, act: () => unknown, hint?: string, extra?: { title?: string; off?: boolean }) => (
    <button role="menuitem" disabled={extra?.off} title={extra?.title} onClick={() => (setOpen(false), void act())}>
      <span>{label}</span>
      {hint && <kbd>{hint}</kbd>}
    </button>
  );
  const kept = list?.filter((e) => !e.aside) ?? [];
  const left = list?.filter((e) => e.aside).slice(0, 5) ?? [];
  return (
    <div className="file" ref={box}>
      <button className="file-btn" aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen(!open)}>File</button>
      <span className="file-name" title={p.path ?? "Not saved as a project yet"} data-tauri-drag-region>
        <span data-tauri-drag-region>{p.name || "Untitled project"}</span>
        {p.dirty && <i role="img" aria-label="Has changes that aren't saved" title="Has changes that aren't saved" />}
      </span>
      {open && (
        <div className="file-menu" role="menu" aria-label="File">
          {item("New project", newProject, keys("N"))}
          {item("Open…", () => openProject(), keys("O"))}
          <hr />
          {item("Save", saveProject, keys("S"))}
          {item("Save as…", saveProjectAs, keys("S", true))}
          <hr />
          {item("Export…", startExport, keys("E"))}
          {item("Find missing files…", () => window.dispatchEvent(new Event("jg-missing")))}
          <hr />
          <h4>Previous projects</h4>
          {list && !kept.length && <p>Projects you save show up here.</p>}
          <div className="file-list">{kept.map((e) => <div key={e.path}>{item(e.name, () => openProject(e), e.path === p.path ? "Open now" : when(e.when), { title: e.path, off: e.path === p.path })}</div>)}</div>
          {!!left.length && (
            <>
              <h4 title="When you choose Don't save, a copy is still kept here for a while">Left without saving</h4>
              {left.map((e) => <div key={e.path}>{item(e.name, () => openProject(e), when(e.when))}</div>)}
            </>
          )}
        </div>
      )}
    </div>
  );
}

/** The question before a project makes room, the short messages, and the keys. Once for the whole app. */
export function ProjectDesk() {
  const [ask, setAsk] = useState<{ name: string; answer: (a: "save" | "no" | "cancel") => void } | null>(null);
  const [note, setNote] = useState<{ text: string; bad?: boolean } | null>(null);
  useEffect(() => {
    let t: ReturnType<typeof setTimeout>;
    onSay((s) => {
      setNote(s);
      clearTimeout(t);
      t = setTimeout(() => setNote(null), s?.bad ? 9000 : 1900);
    });
    onAsk((name, answer) => setAsk({ name, answer: (a) => (setAsk(null), answer(a)) }));
    const was = sessionStorage.getItem("joshgrade.note");
    if (was) {
      sessionStorage.removeItem("joshgrade.note");
      setNote({ text: was });
      t = setTimeout(() => setNote(null), 1900);
    }
    const key = (e: KeyboardEvent) => {
      if (!(e.metaKey || e.ctrlKey) || e.altKey) return;
      const act = { s: e.shiftKey ? saveProjectAs : saveProject, n: e.shiftKey ? null : newProject, o: e.shiftKey ? null : () => openProject(), e: e.shiftKey ? null : startExport }[e.key.toLowerCase()];
      if (!act) return;
      e.preventDefault();
      e.stopPropagation();
      if (!e.repeat && !document.querySelector(".modal-veil")) void act();
    };
    window.addEventListener("keydown", key, true);
    const un = listen("open-project", () => void openAsked());
    void openAsked();
    return () => {
      clearTimeout(t);
      window.removeEventListener("keydown", key, true);
      un.then((f) => f());
    };
  }, []);
  return (
    <>
      {ask && (
        <div className="modal-veil" onKeyDown={(e) => (e.stopPropagation(), e.key === "Escape" && ask.answer("cancel"))}>
          <div className="modal ask-save" role="alertdialog" aria-modal="true" aria-labelledby="ask-save-t" aria-describedby="ask-save-d">
            <h3 id="ask-save-t">Save “{ask.name}” first?</h3>
            <p className="muted" id="ask-save-d">It has changes that aren't saved in a project yet.</p>
            <div className="modal-actions">
              <button className="apart" onClick={() => ask.answer("no")}>Don't save</button>
              <button onClick={() => ask.answer("cancel")}>Cancel</button>
              <button className="primary" autoFocus onClick={() => ask.answer("save")}>Save</button>
            </div>
          </div>
        </div>
      )}
      <MissingFiles />
      {note && <div className={`saved-note ${note.bad ? "bad" : ""}`} role="status">{note.text}</div>}
    </>
  );
}
